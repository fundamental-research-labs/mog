mod args;
mod session;

use std::{
    env, fmt, fs,
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
};

use compute_api::Workbook;
use serde::{Deserialize, Serialize};

use crate::diagnostics::Stage;
use args::Args;
use xlsx_api::file_output::{self, Publication};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

pub fn run() -> Result<()> {
    let raw: Vec<String> = env::args().skip(1).collect();
    if raw == ["--session-worker"] {
        return session::worker();
    }
    let args = Args::parse(raw)?;
    if args.help {
        print!("{}", args::HELP);
        return Ok(());
    }
    let request = Request {
        source: match (args.eval, args.script) {
            (Some(source), _) => Some(source),
            (_, Some(path)) => Some(
                fs::read_to_string(&path)
                    .map_err(|e| format!("failed to read script {}: {e}", path.display()))?,
            ),
            _ => None,
        },
        recalculate: args.recalculate,
        output: args.output.map(absolute).transpose()?,
        close: args.close || args.close_all,
        close_all: args.close_all,
        discard: args.discard,
    };
    if args.close_all {
        return session::close_all(&request);
    }
    if let Some(Some(id)) = args.session {
        print_output(&session::execute(&id, &request)?);
    } else {
        let config = Config {
            input: args.input.map(absolute).transpose()?,
            directory: env::current_dir()?,
            request,
        };
        if args.session.is_some() {
            let (id, output) = session::start(config)?;
            // Keep stdout usable in ID=$(mog -s ...), even with an initial script.
            if !output.is_empty() {
                eprintln!("{output}");
            }
            println!("{id}");
        } else {
            let mut state = State::load(&config)?;
            let output = state.apply(&config.request)?;
            if let Some(warning) = state.save()? {
                eprintln!("{warning}");
            }
            print_output(&output);
        }
    }
    Ok(())
}

fn print_output(output: &str) {
    if !output.is_empty() {
        println!("{output}");
    }
}

fn absolute(path: PathBuf) -> Result<PathBuf> {
    Ok(env::current_dir()?.join(path))
}

#[derive(Serialize, Deserialize)]
struct Config {
    input: Option<PathBuf>,
    directory: PathBuf,
    request: Request,
}

#[derive(Default, Serialize, Deserialize)]
struct Request {
    source: Option<String>,
    recalculate: bool,
    output: Option<PathBuf>,
    close: bool,
    /// Ending every session at once (`--close-all`): a session whose file changed on disk ends
    /// without saving instead of staying open, so the newer file is kept.
    #[serde(default)]
    close_all: bool,
    discard: bool,
}

struct State {
    workbook: Workbook,
    output: Option<PathBuf>,
    /// What `output` held when this workbook last read it (at load, or when `-o` chose it).
    seen: Seen,
    directory: PathBuf,
}

/// A file's length and a hash of its bytes, or `None` when there is no file to read (saving there
/// then reports its own error): enough to tell that another writer replaced it.
type Seen = Option<(u64, u64)>;

fn seen(path: &Path) -> Seen {
    let bytes = fs::read(path).ok()?;
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    Some((bytes.len() as u64, hasher.finish()))
}

/// The output file changed after this workbook read it, so saving would replace newer work: for
/// example a fix saved there by a one-shot `mog` run while this session was still open.
#[derive(Debug)]
struct ChangedOnDisk(PathBuf);

impl fmt::Display for ChangedOnDisk {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} changed after this session read it; saving would replace that newer file",
            self.0.display()
        )
    }
}

impl std::error::Error for ChangedOnDisk {}

impl State {
    fn load(config: &Config) -> Result<Self> {
        let stage = Stage::start("load_workbook");
        if let Some(path) = config.request.output.as_ref().or(config.input.as_ref()) {
            validate_output(path)?;
        }
        let output = config
            .request
            .output
            .clone()
            .or_else(|| config.input.clone());
        // Read before the workbook, so a write in between counts as a change.
        let before = output.as_deref().and_then(seen);
        let workbook = if let Some(path) = &config.input {
            Workbook::from_xlsx_path(path.to_str().ok_or("input path must be UTF-8")?)
                .map_err(|e| format!("failed to read {}: {e}", path.display()))?
                .0
        } else {
            Workbook::blank()?.0
        };
        stage.complete();
        Ok(Self {
            workbook,
            output,
            seen: before,
            directory: config.directory.clone(),
        })
    }

    fn apply(&mut self, request: &Request) -> Result<String> {
        if let Some(path) = &request.output {
            validate_output(path)?;
        }
        let output = if let Some(source) = &request.source {
            let output = mog::run_office_js_with_workbook(&self.workbook, source)?;
            if !output.stdout.is_empty() {
                output.stdout
            } else if !output.value.is_null() {
                serde_json::to_string(&output.value)?
            } else {
                String::new()
            }
        } else {
            String::new()
        };
        if request.recalculate || request.source.is_some() {
            let stage = Stage::start("recalculate");
            self.workbook.recalculate()?;
            stage.complete();
        }
        if let Some(path) = &request.output {
            // Choosing a path with -o means saving over what it holds now.
            self.seen = seen(path);
            self.output = Some(path.clone());
        }
        Ok(output)
    }

    fn save(&self) -> Result<Option<String>> {
        let stage = Stage::start("save_workbook");
        let (path, publication) = if let Some(path) = &self.output {
            if seen(path) != self.seen {
                return Err(Box::new(ChangedOnDisk(path.clone())));
            }
            // Follow an existing symlink just as loading the input does.
            let path = if path.exists() {
                fs::canonicalize(path)?
            } else {
                path.clone()
            };
            let publication = self.export(&path)?;
            (path, publication)
        } else {
            // Stage once, then claim an automatic name without overwriting a racer.
            let mut temporary = file_output::temporary_in(&self.directory)?.into_temp_path();
            self.export(&temporary)?;
            let mut index = 1u64;
            loop {
                let name = if index == 1 {
                    "workbook.xlsx".into()
                } else {
                    format!("workbook-{index}.xlsx")
                };
                let path = self.directory.join(name);
                match file_output::publish(temporary, &path, false) {
                    Ok(publication) => break (path, publication),
                    Err(error) if error.error.kind() == std::io::ErrorKind::AlreadyExists => {
                        temporary = error.path;
                        index += 1;
                    }
                    Err(error) => return Err(error.into()),
                }
            }
        };
        stage.complete();
        Ok((publication == Publication::Copied).then(|| format!(
            "warning: saved {} using copy-and-remove because rename is unavailable; replacement was not atomic",
            path.display()
        )))
    }

    fn export(&self, path: &std::path::Path) -> Result<Publication> {
        self.workbook
            .to_xlsx_path_with_publication(path.to_str().ok_or("output path must be UTF-8")?)
            .map_err(|e| format!("failed to save {}: {e}", path.display()).into())
    }
}

fn validate_output(path: &std::path::Path) -> Result<()> {
    if path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_none_or(|ext| !ext.eq_ignore_ascii_case("xlsx"))
    {
        return Err(format!("output must be .xlsx, got {}", path.display()).into());
    }
    Ok(())
}
