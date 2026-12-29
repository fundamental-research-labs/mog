import './storage';
import '../../../apps/spreadsheet/src/infra/styles/globals.css';
import './frame.css';
import * as engine from '@mog-sdk/wasm';
import {
  createSpreadsheetRuntime,
  mountSpreadsheetApp,
  type SpreadsheetAppAttachmentHandle,
  type SpreadsheetRuntime,
} from '../../../runtime/spreadsheet-app/src';
import { runOffice } from './office';
import type { FrameBytes, FrameLook, FrameMessage, FrameRequest, FrameTheme } from './protocol';

// A workbook another page shows in a frame and drives with messages (`protocol.ts`). It loads
// nothing but its own files and saves nothing itself: the page around it owns the workbook.

const book = document.querySelector<HTMLElement>('#book')!;

let runtime: SpreadsheetRuntime;
let app: SpreadsheetAppAttachmentHandle | undefined;
let changes = 0;
let running = 0;

const text = (error: unknown) => (error instanceof Error ? error.message : String(error));
const post = (message: FrameMessage, transfer: Transferable[] = []) =>
  parent.postMessage(message, '*', transfer);

function opened(): SpreadsheetAppAttachmentHandle {
  if (!app) throw new Error('No workbook is open.');
  return app;
}

const setTheme = (theme: FrameTheme) => {
  document.documentElement.dataset.theme = theme;
};

async function open(request: Extract<FrameRequest, { type: 'open' }>): Promise<FrameLook> {
  setTheme(request.theme);
  // The workbook on screen stays until the new one has been read.
  const workbook = await runtime.openWorkbook({
    workbookId: crypto.randomUUID(),
    displayName: request.name,
    source: { kind: 'xlsx-bytes', bytes: request.bytes, fileName: request.name },
  });
  const before = app;
  app = undefined;
  await before?.detach();
  await before?.workbook.dispose();
  const next = mountSpreadsheetApp(book, {
    runtime,
    workbook,
    workspace: {
      mode: 'single-document',
      fileExplorer: false,
      appSwitcher: false,
      settings: false,
    },
    chrome: { fileMenu: false, commandBar: false, statusBar: false },
    commands: {
      save: 'disabled',
      open: 'disabled',
      share: 'disabled',
      export: 'disabled',
      import: 'disabled',
      print: 'disabled',
    },
    featurePolicy: {
      // The workbook is saved for each change, and looking closer is not one.
      capabilities: { zoomInWorkbook: false },
      ribbonVisibility: {
        // With no ribbon, a formula bar that is put away could not be brought back.
        formulaBar: { controls: { hideFormulaBar: false, toggleAiFormulaBar: false } },
      },
    },
    onError: (error: unknown) => post({ event: 'failed', error: text(error) }),
  });
  try {
    await next.ready;
  } catch (error) {
    await next.detach();
    await workbook.dispose();
    throw error;
  }
  app = next;
  workbook.onDirtyChange((state) => {
    if (state.status !== 'dirty' || running) return;
    changes += 1;
    post({ event: 'changed', changes });
  });
  return look();
}

async function look(): Promise<FrameLook> {
  const shown = opened();
  const sheets = await shown.workbook.getWorkbook().getSheetNames();
  const at = shown.view();
  const selected = at.getSelection();
  return {
    sheets,
    sheet: at.getActiveSheet().sheetName ?? null,
    selection: [...selected.selectedRanges],
  };
}

async function answer(request: FrameRequest): Promise<unknown> {
  switch (request.type) {
    case 'open':
      return open(request);
    case 'run': {
      const { workbook } = opened();
      running += 1;
      try {
        return await workbook.applyDirect((id) => runOffice(engine, id, request.code));
      } finally {
        running -= 1;
      }
    }
    case 'bytes': {
      await opened().view().commitEdit();
      const at = changes;
      const bytes = new Uint8Array(await opened().workbook.exportXlsx());
      return { bytes: bytes.buffer, changes: at } satisfies FrameBytes;
    }
    case 'show': {
      const { workbook } = opened();
      const view = opened().view();
      const name = request.sheet ?? view.getActiveSheet().sheetName;
      // The view takes any name it is given, so one that isn't there stops here.
      const sheet = name === undefined ? null : await workbook.getWorkbook().findSheet(name);
      if (!sheet) throw new Error(`This workbook has no sheet named ${name}.`);
      await view.setActiveSheet(sheet.sheetId);
      if (request.range) {
        await view.select({ range: request.range, sheet: sheet.sheetId });
        await view.scrollTo({ range: request.range, sheet: sheet.sheetId });
      }
      return look();
    }
    case 'look':
      return look();
    case 'theme':
      setTheme(request.theme);
      return null;
    case 'focus':
      opened().focus();
      return null;
  }
}

window.addEventListener('message', (event: MessageEvent<FrameRequest & { id: number }>) => {
  if (event.source !== parent || typeof event.data?.id !== 'number') return;
  const { id } = event.data;
  void answer(event.data).then(
    (value) =>
      post(
        { id, ok: true, value },
        event.data.type === 'bytes' ? [(value as FrameBytes).bytes] : [],
      ),
    (error) => post({ id, ok: false, error: text(error) }),
  );
});

createSpreadsheetRuntime({
  host: { persistenceMode: 'host-owned-ephemeral', beforeUnloadPrompt: false },
  onSaveRequest: () => {
    throw new Error('The page around this workbook saves it.');
  },
}).then(
  (created) => {
    runtime = created;
    post({ event: 'ready' });
  },
  (error) => post({ event: 'failed', error: text(error) }),
);
