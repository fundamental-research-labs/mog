import '../../../apps/spreadsheet/src/infra/styles/globals.css';
import './preview.css';
import {
  createSpreadsheetRuntime,
  mountSpreadsheetApp,
  type SpreadsheetAppAttachmentHandle,
  type SpreadsheetRuntime,
  type SpreadsheetSaveRequest,
  type SpreadsheetSaveResult,
} from '../../../runtime/spreadsheet-app/src';
import sample from '../../../runtime/embed/public/showcase.xlsx?url';

const open = document.querySelector<HTMLButtonElement>('#open')!;
const save = document.querySelector<HTMLButtonElement>('#save')!;
const file = document.querySelector<HTMLInputElement>('#file')!;
const name = document.querySelector<HTMLElement>('#filename')!;
const status = document.querySelector<HTMLElement>('#status')!;
const book = document.querySelector<HTMLElement>('#book')!;
let runtime: SpreadsheetRuntime;
let app: SpreadsheetAppAttachmentHandle | undefined;
let dirty = false;

function message(text: string, error = false) {
  status.textContent = text;
  status.classList.toggle('error', error);
}

function failed(error: unknown) {
  console.error(error);
  message(
    error instanceof Error ? error.message : 'Workbook operation failed. Try another file.',
    true,
  );
}

function busy(value: boolean) {
  open.disabled = value;
  save.disabled = value || !app;
  book.inert = value;
}

async function load(source: File) {
  if (!/\.xlsx$/i.test(source.name)) {
    message('Choose an .xlsx workbook.', true);
    return;
  }
  if (app) await app.view().commitEdit();
  if (dirty && !confirm('Discard unsaved changes and open another workbook?')) return;

  busy(true);
  message('Opening…');
  try {
    // Keep the current session until the replacement has parsed successfully.
    const workbook = await runtime.openWorkbook({
      workbookId: crypto.randomUUID(),
      displayName: source.name,
      source: { kind: 'xlsx-bytes', bytes: await source.arrayBuffer(), fileName: source.name },
    });
    const previous = app;
    await previous?.detach();
    app = undefined;
    await previous?.workbook.dispose();

    const next = mountSpreadsheetApp(book, {
      runtime,
      workbook,
      workspace: {
        mode: 'single-document',
        fileExplorer: false,
        appSwitcher: false,
        settings: false,
      },
      chrome: { fileMenu: false },
      commands: {
        save: 'host',
        open: 'disabled',
        share: 'disabled',
        export: 'disabled',
        import: 'disabled',
        print: 'disabled',
      },
      onError: failed,
    });
    try {
      await next.ready;
    } catch (error) {
      await next.detach();
      await workbook.dispose();
      throw error;
    }
    app = next;
    name.textContent = source.name;
    document.title = source.name + ' · Mog 1.0';
    dirty = false;
    message('Autosave off');
    workbook.onDirtyChange((state) => {
      dirty = state.status === 'dirty';
      if (dirty) message('Unsaved changes');
    });
    workbook.onSaveStateChange((state) => {
      if (state.status === 'error') failed(state.error);
    });
  } catch (error) {
    console.error(error);
    message('Could not open this workbook. Choose a valid .xlsx file.', true);
  } finally {
    busy(false);
    app?.focus();
  }
}

function download({ bytes, ...receipt }: SpreadsheetSaveRequest): SpreadsheetSaveResult {
  const link = document.createElement('a');
  link.download = (name.textContent ?? 'Workbook').replace(/\.xlsx$/i, '') + ' - copy.xlsx';
  link.href = URL.createObjectURL(
    new Blob([new Uint8Array(bytes)], {
      type: 'application/vnd.openxmlformats-officedocument.spreadsheetml.sheet',
    }),
  );
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), 60000);
  // The browser owns the save destination. It cannot confirm the final disk write.
  message('Download requested · Check Downloads');
  return { status: 'saved', ...receipt };
}

async function saveCopy() {
  if (!app || save.disabled) return;
  busy(true);
  try {
    message('Exporting…');
    // A large XLSX export can occupy the main thread for several seconds.
    // Give the browser a chance to paint the disabled controls and status.
    await new Promise<void>((resolve) => requestAnimationFrame(() => setTimeout(resolve, 0)));
    const result = await app.workbook.requestSave();
    if (result.status !== 'saved') failed(result.error);
  } catch (error) {
    failed(error);
  } finally {
    busy(false);
    app.focus();
  }
}

async function start() {
  runtime = await createSpreadsheetRuntime({
    host: { persistenceMode: 'host-owned-ephemeral', beforeUnloadPrompt: false },
    onSaveRequest: download,
  });
  open.onclick = () => file.click();
  file.onchange = () => {
    const selected = file.files?.[0];
    file.value = '';
    if (selected) void load(selected).catch(failed);
  };
  save.onclick = saveCopy;
  window.addEventListener('beforeunload', (event) => {
    if (dirty) event.preventDefault();
  });
  window.addEventListener(
    'keydown',
    (event) => {
      if (!(event.metaKey || event.ctrlKey) || event.altKey) return;
      const key = event.key.toLowerCase();
      if (key !== 's' && key !== 'o') return;
      event.preventDefault();
      event.stopImmediatePropagation();
      if (key === 's') void saveCopy();
      else open.click();
    },
    true,
  );
  const response = await fetch(sample);
  if (!response.ok) throw new Error('Sample unavailable. Open an .xlsx file.');
  await load(new File([await response.blob()], 'Showcase.xlsx'));
}

void start().catch((error) => {
  if (runtime) open.disabled = false;
  failed(error);
});
