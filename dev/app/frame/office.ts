/** The engine's Office.js entry points (`dev/engine-v1/src/lib.rs`). */
export type OfficeEngine = {
  office_scripts(): string[];
  office_open(documentId: string): number;
  office_apply(session: number, operations: string): string;
  office_close(session: number): void;
};

export type ScriptOutput = { value: unknown; log: string[] };

const page = globalThis as unknown as { __mogApply?: (operations: string) => string };
let loaded = false;
let last: Promise<unknown> = Promise.resolve();

const shown = (value: unknown) => {
  if (typeof value === 'string') return value;
  try {
    return JSON.stringify(value) ?? String(value);
  } catch {
    return String(value);
  }
};

async function run(
  engine: OfficeEngine,
  documentId: string,
  source: string,
): Promise<ScriptOutput> {
  if (!loaded) {
    // They define `Excel`, `Office` and `OfficeExtension` for the whole page, as in Excel.
    for (const script of engine.office_scripts()) (0, eval)(script);
    loaded = true;
  }
  const session = engine.office_open(documentId);
  const log: string[] = [];
  const write = (...parts: unknown[]) => void log.push(parts.map(shown).join(' '));
  const console = { log: write, info: write, warn: write, error: write, debug: write };
  page.__mogApply = (operations) => engine.office_apply(session, operations);
  try {
    const script = new Function('console', `return (async () => {\n${source}\n})()`) as (
      out: typeof console,
    ) => Promise<unknown>;
    const value = await script(console);
    // What a script returns leaves the page as plain data.
    return { value: value === undefined ? null : JSON.parse(JSON.stringify(value) ?? 'null'), log };
  } finally {
    page.__mogApply = undefined;
    engine.office_close(session);
  }
}

/** Run an Office.js script against an open document. One at a time: they share `Excel`. */
export function runOffice(
  engine: OfficeEngine,
  documentId: string,
  source: string,
): Promise<ScriptOutput> {
  const next = last.then(() => run(engine, documentId, source));
  last = next.catch(() => undefined);
  return next;
}
