import { readFile } from 'node:fs/promises';
import { createRequire } from 'node:module';
import { createEngineV1CompatTransport } from '../engine-v1-compat';
import { createTransport } from '../factory.browser';
import { createWasmTransport } from '../wasm-transport';

describe('Mog 1.0 compatibility', () => {
  it('calculates uncached formulas, edits, undoes, redoes and reloads saved XLSX bytes in WASM', async () => {
    const require = createRequire(import.meta.url);
    const wasm = await readFile(require.resolve('@mog-sdk/wasm/wasm'));
    const bridge = await createTransport({ wasmModule: await WebAssembly.compile(wasm) });
    const docId = 'showcase';
    const snapshot = { sheets: [], named_ranges: [], tables: [] };
    const xlsxData = await readFile(
      new URL('../../../../runtime/embed/public/showcase.xlsx', import.meta.url),
    );
    await bridge.call('compute_init', { docId, snapshot, layoutMetrics: null });
    try {
      const loaded = await bridge.call('compute_import_from_xlsx_bytes_deferred', {
        docId,
        xlsxData,
      });
      expect(loaded).toEqual([
        new Uint8Array(),
        expect.objectContaining({ recalc: expect.anything() }),
      ]);
      const sheetId = await bridge.call<string>('compute_get_first_sheet_id', { docId });
      const read = (row: number) =>
        bridge.call<number>('compute_get_cell_value', { docId, sheetId, row, col: 2 });
      // C18 is SUM(C8:C17), and the source XLSX contains no cached result.
      expect(await read(17)).toBe(21_000_000);
      const original = await read(7);
      const edit = await bridge.call('compute_set_cell_value_parsed', {
        docId,
        sheetId,
        row: 7,
        col: 2,
        rawInput: String(original + 10),
      });
      expect(edit).toEqual([
        new Uint8Array(),
        expect.objectContaining({ recalc: expect.anything() }),
      ]);
      expect(await read(17)).toBe(21_000_010);
      await bridge.call('compute_undo', { docId });
      expect(await read(17)).toBe(21_000_000);
      await bridge.call('compute_redo', { docId });
      expect(await read(17)).toBe(21_000_010);
      const saved = await bridge.call<Uint8Array>('compute_export_to_xlsx_bytes', { docId });
      expect([...saved.slice(0, 2)]).toEqual([0x50, 0x4b]);
      const other = 'reopened';
      await bridge.call('compute_init', { docId: other, snapshot, layoutMetrics: null });
      try {
        await bridge.call('compute_import_from_xlsx_bytes_deferred', {
          docId: other,
          xlsxData: saved,
        });
        const first = await bridge.call<string>('compute_get_first_sheet_id', { docId: other });
        expect(
          await bridge.call('compute_get_cell_value', {
            docId: other,
            sheetId: first,
            row: 17,
            col: 2,
          }),
        ).toBe(21_000_010);
      } finally {
        await bridge.call('compute_destroy', { docId: other });
      }
    } finally {
      await bridge.call('compute_destroy', { docId });
    }
  });

  it('preserves tuples with IDs while adapting primitive mutation returns missed by legacy codegen', async () => {
    const result = { recalc: {} };
    const bridge = createEngineV1CompatTransport(
      createWasmTransport(() => ({
        compute_create_sheet: () => ['sheet-id', result],
        compute_rename_compute_sheet: () => result,
        compute_clear_range_with_mode: () => result,
        compute_structure_change: () => result,
        compute_pivot_materialize_mutation: () => result,
        compute_freeze_rows: () => result,
        compute_settle_for_store: () => result,
      })),
    );
    expect(await bridge.call('compute_create_sheet', {})).toEqual(['sheet-id', result]);
    for (const command of [
      'compute_rename_compute_sheet',
      'compute_clear_range_with_mode',
      'compute_structure_change',
      'compute_pivot_materialize_mutation',
      'compute_freeze_rows',
      'compute_settle_for_mirror',
    ]) {
      expect(await bridge.call(command, {})).toEqual([new Uint8Array(), result]);
    }
  });

  it('preserves the positional WASM ABI for both relocation forms', async () => {
    const bridge = createEngineV1CompatTransport(
      createWasmTransport(() => ({
        compute_relocate_cells: (...args) => ({ data: args }),
      })),
    );
    const rect = { srcStartRow: 1, srcStartCol: 2, srcEndRow: 3, srcEndCol: 4 };
    const target = { targetRow: 5, targetCol: 6 };
    expect(
      await bridge.call('compute_relocate_cells', { docId: 'd', sheetId: 's', ...rect, ...target }),
    ).toEqual([new Uint8Array(), { data: ['d', 's', 1, 2, 3, 4, 's', 5, 6] }]);
    expect(
      await bridge.call('compute_relocate_cells_yrs', {
        docId: 'd',
        sourceSheetId: 's',
        ...rect,
        targetSheetId: 't',
        ...target,
      }),
    ).toEqual([new Uint8Array(), { data: ['d', 's', 1, 2, 3, 4, 't', 5, 6] }]);
  });

  it('never reports successful Yrs persistence or policy enforcement', async () => {
    const bridge = createEngineV1CompatTransport(createWasmTransport(() => ({})));
    expect(await bridge.call('compute_drain_pending_updates', {})).toEqual([]);
    for (const command of [
      'compute_encode_diff',
      'compute_sync_full_state',
      'compute_apply_sync_update',
      'compute_wb_security_add_policy',
    ]) {
      await expect(bridge.call(command, {})).rejects.toThrow('not available on the Mog 1.0 engine');
    }
  });
});
