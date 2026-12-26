/**
 * Mog 1.0 engine compatibility.
 *
 * The kernel was written against the Yrs-backed engine. The 1.0 engine keeps
 * nearly all of the same commands, with three differences this module absorbs
 * so the kernel above it does not change:
 *
 *  1. Edits return `MutationResult` alone, not `[viewportPatches, MutationResult]`.
 *     They are re-wrapped with an empty patch buffer; `ComputeCore` re-reads the
 *     visible cells instead (see `repaintAfterMutation`).
 *  2. A few commands were renamed when Yrs was removed.
 *  3. Yrs sync and cell-level security no longer exist. Reads answer "nothing to
 *     sync" / "no policies"; anything that would claim to sync or enforce a
 *     policy throws, so it cannot silently do nothing.
 */
import type { BridgeTransport } from '@rust-bridge/client';
import { BYTES_TUPLE_COMMANDS } from './command-metadata.gen';
import type { WasmModule } from './types';
import { TransportError } from './errors';

const NO_PATCHES = new Uint8Array(0);

// The legacy generated metadata omits handwritten bridge methods and the
// atomics/style extensions at the end of the generated client. Keep this list
// at the boundary: sheet creation and copying still return [id, mutation],
// and queries (including raw XLSX bytes) must pass through unchanged.
const MUTATION_COMMANDS: ReadonlySet<string> = new Set([
  ...BYTES_TUPLE_COMMANDS,
  'compute_add_comment',
  'compute_clear_range_with_mode',
  'compute_create_custom_cell_style',
  'compute_delete_custom_cell_style',
  'compute_delete_sheet',
  'compute_freeze_columns',
  'compute_freeze_rows',
  'compute_pivot_materialize_mutation',
  'compute_pivot_update_and_materialize',
  'compute_rename_compute_sheet',
  'compute_set_calculation_mode',
  'compute_set_convergence_threshold',
  'compute_set_iterative_calculation',
  'compute_set_max_iterations',
  'compute_set_use_precision_as_displayed',
  'compute_structure_change',
  'compute_update_custom_cell_style',
]);

const RENAMED: Readonly<Record<string, string>> = {
  compute_import_from_xlsx_bytes_deferred: 'compute_import_from_xlsx_bytes',
  compute_relocate_cells_yrs: 'compute_relocate_cells',
  compute_get_cell_id_at_yrs: 'compute_get_cell_id_at',
  compute_get_merges_in_viewport_spatial: 'compute_get_merges_in_range_spatial',
  compute_settle_for_mirror: 'compute_settle_for_store',
};

/** Commands with no 1.0 counterpart whose "nothing here" answer is truthful. */
const ABSENT: Readonly<Record<string, () => unknown>> = {
  // Sync: there is no CRDT log, so there is never anything to send.
  compute_drain_pending_updates: () => [],
  // Undo: 1.0 records one action per edit, so there is no capture window.
  compute_flush_undo_capture: () => [NO_PATCHES, {}],
  // Security: no principals, no policies, full access.
  compute_active_principal: () => null,
  compute_set_active_principal: () => undefined,
  compute_security_active: () => false,
  compute_wb_security_drain_events: () => [],
  compute_wb_security_list_policies: () => [],
};

const UNSUPPORTED: ReadonlySet<string> = new Set([
  // An empty byte array here would let a provider overwrite an existing
  // document with an invalid snapshot and report success.
  'compute_encode_diff',
  'compute_encode_state_vector',
  'compute_current_state_vector',
  'compute_sync_full_state',
  'compute_apply_sync_update',
  'compute_init_from_yrs_state',
  'compute_make_principal',
  'compute_get_all_cells_yrs',
  'compute_set_active_scenario',
  'compute_wb_security_add_policy',
  'compute_wb_security_apply_template',
  'compute_wb_security_effective_access',
  'compute_wb_security_explain_access',
  'compute_wb_security_remove_policy',
  'compute_wb_security_remove_template',
  'compute_wb_security_update_policy',
]);

function withTargetSheet(args: Record<string, unknown>): Record<string, unknown> {
  // 1.0's relocate_cells takes a target sheet; the kernel's same-sheet form omits it.
  const { docId, sheetId, srcStartRow, srcStartCol, srcEndRow, srcEndCol, targetRow, targetCol } =
    args;
  return {
    docId,
    sourceSheetId: sheetId,
    srcStartRow,
    srcStartCol,
    srcEndRow,
    srcEndCol,
    targetSheetId: sheetId,
    targetRow,
    targetCol,
  };
}

// The archived workspace can also build its original WASM package.
export function adaptWasmTransport(inner: BridgeTransport, wasm: WasmModule): BridgeTransport {
  return typeof wasm.compute_settle_for_store === 'function'
    ? createEngineV1CompatTransport(inner)
    : inner;
}

export function createEngineV1CompatTransport(inner: BridgeTransport): BridgeTransport {
  return {
    async call<T = unknown>(command: string, args: Record<string, unknown>): Promise<T> {
      const absent = ABSENT[command];
      if (absent) return absent() as T;
      if (UNSUPPORTED.has(command)) {
        throw new TransportError(command, `${command} is not available on the Mog 1.0 engine`);
      }

      if (command === 'compute_get_cells_in_range_yrs') {
        // The slicer reader looks up values by position and treats a missing
        // row as blank. The identity reader skips format-only cells.
        const cells = await inner.call<Record<string, unknown>[]>(
          'compute_get_range_with_identity',
          args,
        );
        return cells.map(({ row, col, cellId, value, formulaText }) => ({
          row,
          col,
          cellId,
          value,
          formula: formulaText,
          hasData: true,
        })) as T;
      }

      if (command === 'compute_import_from_xlsx_bytes_deferred') {
        // In 1.0 every sheet is already loaded when this returns and the
        // completion call does nothing. Calculate missing formula caches now.
        args = { ...args, doRecalc: true };
      } else if (command === 'compute_relocate_cells' && !('targetSheetId' in args)) {
        args = withTargetSheet(args);
      }
      const target = RENAMED[command] ?? command;
      const result = await inner.call<unknown>(target, args);
      return (MUTATION_COMMANDS.has(command) ? [NO_PATCHES, result] : result) as T;
    },
  };
}
