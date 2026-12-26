/**
 * ViewportFetchManager — fetches the engine's binary projection for each pane.
 *
 * Scrolling reuses prefetched cells. A mutation invalidates the prefetch cache
 * and forces a fresh read before the kernel publishes the edit. Both paths use
 * the same sequence token so an older read cannot overwrite a newer projection.
 *
 * Buffer ownership: The ViewportCoordinator is the sole owner of each viewport's
 * BinaryViewportBuffer. This class never stores or caches coordinator references —
 * it looks them up from the registry on every operation. This eliminates zombie
 * reference hazards when the registry disposes a coordinator.
 *
 * Lifecycle: created by ComputeCore, destroyed when ComputeCore is destroyed.
 */

import type { BridgeTransport } from '@rust-bridge/client';
import type { ViewportRefreshDetails } from '@mog-sdk/contracts/api';

import type { CellAccessor, ViewportBounds } from '../wire/binary-viewport-buffer';
import type {
  ReadonlyBinaryViewportBuffer,
  ViewportCoordinator,
} from '../wire/viewport-coordinator';
import { ViewportCoordinatorRegistry } from '../wire/viewport-coordinator-registry';
import type {
  PrefetchConfig,
  PrefetchBounds,
  ViewportPrefetchState,
  ViewportScrollBehavior,
} from '../wire/viewport-prefetch';
import {
  canSkipRefetch,
  boundsEqual,
  computePrefetchBounds,
  isWithinPrefetch,
  normalizeViewportBounds,
} from '../wire/viewport-prefetch';

// WASM projects the entire window on the UI thread after each edit. The old
// native budget of 1,000 extra rows per side made a single edit read hundreds
// of thousands of slots. Keep about one screen of runway on the moving axis.
const ROW_RUNWAY = 48;
const COL_RUNWAY = 24;
const CROSS_AXIS_RUNWAY = 8;

function isHorizontalOnlyMovement(
  current: PrefetchBounds,
  previous: PrefetchBounds | null,
): boolean {
  return (
    previous !== null &&
    current.startRow === previous.startRow &&
    current.endRow === previous.endRow &&
    (current.startCol !== previous.startCol || current.endCol !== previous.endCol)
  );
}

function prefetchConfigForMovement(
  scrollBehavior: ViewportScrollBehavior,
  visibleBounds: PrefetchBounds,
  lastVisibleBounds: PrefetchBounds | null,
): PrefetchConfig {
  switch (scrollBehavior) {
    case 'none':
      return { overscanRows: 0, overscanCols: 0 };
    case 'vertical-only':
      return { overscanRows: ROW_RUNWAY, overscanCols: 0 };
    case 'horizontal-only':
      return { overscanRows: 0, overscanCols: COL_RUNWAY };
    case 'free':
      return isHorizontalOnlyMovement(visibleBounds, lastVisibleBounds)
        ? { overscanRows: CROSS_AXIS_RUNWAY, overscanCols: COL_RUNWAY }
        : { overscanRows: ROW_RUNWAY, overscanCols: CROSS_AXIS_RUNWAY };
  }
}

function toRefreshBounds(bounds: PrefetchBounds): ViewportRefreshDetails['visibleBounds'] {
  return {
    startRow: bounds.startRow,
    startCol: bounds.startCol,
    endRow: bounds.endRow,
    endCol: bounds.endCol,
  };
}

function buildViewportRefreshDetails(input: {
  viewportId: string;
  sheetId: string;
  visibleBounds: PrefetchBounds;
  prefetchBounds: PrefetchBounds | null;
  scrollBehavior: ViewportScrollBehavior;
  fetched: boolean;
  cacheHit: boolean;
  delta: boolean;
  projectionChanged: boolean;
  superseded: boolean;
  reason: ViewportRefreshDetails['reason'];
}): ViewportRefreshDetails {
  return {
    viewportId: input.viewportId,
    sheetId: input.sheetId,
    visibleBounds: toRefreshBounds(input.visibleBounds),
    prefetchBounds: input.prefetchBounds ? toRefreshBounds(input.prefetchBounds) : null,
    scrollBehavior: input.scrollBehavior,
    fetched: input.fetched,
    cacheHit: input.cacheHit,
    delta: input.delta,
    projectionChanged: input.projectionChanged,
    superseded: input.superseded,
    reason: input.reason,
  };
}

// ---------------------------------------------------------------------------
// ViewportFetchManager class
// ---------------------------------------------------------------------------

export class ViewportFetchManager {
  // --- State (moved from ComputeCore) ---

  /**
   * Per-viewport prefetch state map. Each viewport region (frozen-corner,
   * frozen-rows, frozen-cols, main) has its own prefetch bounds and dirty tracking.
   *
   * Coordinators are NOT cached here — they are looked up from the registry
   * on every operation to avoid zombie references.
   */
  private perViewportState: Map<string, ViewportPrefetchState> = new Map();

  /** Per-viewport CellAccessor cache — one flyweight per viewport buffer. */
  private perViewportAccessors: Map<string, CellAccessor> = new Map();

  /** Monotonic request token per viewport. Older movement fetches are discarded. */
  private perViewportFetchSeq: Map<string, number> = new Map();

  /** Monotonic visible-window token per viewport. Prevents stale fetches clobbering layout. */
  private perViewportVisibleSeq: Map<string, number> = new Map();

  constructor(
    private transport: BridgeTransport,
    private docId: string,
    private coordinatorRegistry: ViewportCoordinatorRegistry,
    private readonly getShowFormulasForSheet: (sheetId: string) => boolean,
  ) {}

  // ===========================================================================
  // Private helpers
  // ===========================================================================

  /**
   * Get or create per-viewport prefetch state.
   * Ensures the coordinator is registered but does NOT cache it.
   * Always returns a defined state — eliminates `| undefined` narrowing issues.
   */
  private getOrCreateState(
    viewportId: string,
    sheetId: string,
    scrollBehavior: ViewportScrollBehavior,
  ): ViewportPrefetchState {
    const existing = this.perViewportState.get(viewportId);
    if (existing) return existing;

    // Register with the coordinator registry — the coordinator owns the buffer.
    const coordinator = this.coordinatorRegistry.register(viewportId);
    coordinator.setSheetId(sheetId);
    // Tag the buffer with its scroll behavior so the accessor's moveTo gate
    // knows whether to clip backward overscan into frozen panes (free=both
    // axes, vertical-only=row only, horizontal-only=col not gated, none=no-op).
    coordinator.setScrollBehavior(scrollBehavior);

    const state: ViewportPrefetchState = {
      viewportId,
      scrollBehavior,
      prefetchBounds: null,
      lastVisibleBounds: null,
      prefetchDirtyState: { staleCells: new Set(), dirtyRegion: null },
    };
    this.perViewportState.set(viewportId, state);
    return state;
  }

  /**
   * Keep the engine's viewport registry in sync with the kernel's panes.
   *
   * `compute_update_viewport_bounds` is intentionally not used here: Rust
   * treats updates for unknown viewport IDs as no-ops. A refresh is the first
   * lifecycle point for many web viewports, so the movement pipeline must
   * establish the first-class viewport identity before fetching data.
   */
  private async syncViewportRegistration(
    viewportId: string,
    sheetId: string,
    bounds: PrefetchBounds,
  ): Promise<void> {
    await this.transport.call<void>('compute_register_viewport', {
      docId: this.docId,
      viewportId,
      sheetId,
      startRow: bounds.startRow,
      startCol: bounds.startCol,
      endRow: bounds.endRow,
      endCol: bounds.endCol,
    });
  }

  private stripSheetId(bounds: ViewportBounds): PrefetchBounds {
    return normalizeViewportBounds({
      startRow: bounds.startRow,
      startCol: bounds.startCol,
      endRow: bounds.endRow,
      endCol: bounds.endCol,
    });
  }

  private setVisibleWindow(viewportId: string, sheetId: string, bounds: PrefetchBounds): number {
    const visibleSeq = (this.perViewportVisibleSeq.get(viewportId) ?? 0) + 1;
    this.perViewportVisibleSeq.set(viewportId, visibleSeq);

    this.coordinatorRegistry.get(viewportId)?.setVisibleWindow({
      sheetId,
      startRow: bounds.startRow,
      startCol: bounds.startCol,
      endRow: bounds.endRow,
      endCol: bounds.endCol,
    });

    return visibleSeq;
  }

  private latestVisibleBoundsFor(
    coordinator: ViewportCoordinator,
    fallback: PrefetchBounds,
  ): PrefetchBounds {
    const visibleWindow = coordinator.base.getVisibleWindow();
    return visibleWindow ? this.stripSheetId(visibleWindow) : fallback;
  }

  /**
   * Force refreshes bypass refresh(), so mirror the committed coordinator
   * buffer back into the per-viewport cache that render/devtools consumers read.
   */
  private markForceRefreshedViewportFresh(coordinator: ViewportCoordinator): void {
    const vpState = this.perViewportState.get(coordinator.viewportId);
    if (!vpState) return;

    const refreshedBufferBounds = coordinator.base.getBounds();
    const visibleWindow = coordinator.base.getVisibleWindow();

    if (refreshedBufferBounds) {
      vpState.prefetchBounds = this.stripSheetId(refreshedBufferBounds);
    }
    if (visibleWindow) {
      vpState.lastVisibleBounds = this.stripSheetId(visibleWindow);
    }
    vpState.prefetchDirtyState = { staleCells: new Set(), dirtyRegion: null };
  }

  private resolveForceRefreshTarget(coordinator: ViewportCoordinator): {
    sheetId: string;
    fetchBounds: PrefetchBounds;
  } | null {
    const bufferBounds = coordinator.base.getBounds();
    const visibleWindow = coordinator.base.getVisibleWindow();

    if (
      bufferBounds &&
      coordinator.base.hasBuffer() &&
      (!visibleWindow ||
        isWithinPrefetch(this.stripSheetId(visibleWindow), this.stripSheetId(bufferBounds)))
    ) {
      return {
        sheetId: bufferBounds.sheetId,
        fetchBounds: this.stripSheetId(bufferBounds),
      };
    }

    if (!visibleWindow) return null;

    const visibleBounds = this.stripSheetId(visibleWindow);
    const vpState = this.perViewportState.get(coordinator.viewportId);
    const prefetchConfig = prefetchConfigForMovement(
      vpState?.scrollBehavior ?? 'free',
      visibleBounds,
      vpState?.lastVisibleBounds ?? null,
    );
    const sheetDims = { maxRow: 1048576, maxCol: 16384 };

    return {
      sheetId: visibleWindow.sheetId,
      fetchBounds: computePrefetchBounds(visibleBounds, sheetDims, prefetchConfig),
    };
  }

  /**
   * Fetch a complete bounded window. The legacy delta merge discards pixel
   * positions, icons and data bars, and its base is shared between all panes
   * on a sheet. A full read preserves geometry even with frozen panes.
   */
  private async fetchWindow(
    coordinator: ViewportCoordinator,
    sheetId: string,
    bounds: PrefetchBounds,
    fetchSeq: number,
  ): Promise<'cancelled' | 'superseded' | 'committed'> {
    const { viewportId } = coordinator;
    const current = () =>
      this.perViewportFetchSeq.get(viewportId) === fetchSeq &&
      this.coordinatorRegistry.get(viewportId) === coordinator;
    await this.syncViewportRegistration(viewportId, sheetId, bounds);
    if (!current()) return 'cancelled';

    const fetchEpoch = coordinator.startFetch();
    // Rust uses exclusive end bounds. A one-row frozen pane must read one row.
    const buffer = await this.transport.call<Uint8Array>('compute_get_viewport_binary', {
      docId: this.docId,
      sheetId,
      startRow: bounds.startRow,
      startCol: bounds.startCol,
      endRow: bounds.endRow + 1,
      endCol: bounds.endCol + 1,
      showFormulas: this.getShowFormulasForSheet(sheetId),
    });
    if (!current()) return 'superseded';
    coordinator.commitFetch(buffer, fetchEpoch);
    return 'committed';
  }

  private async forceRefreshCoordinator(coordinator: ViewportCoordinator): Promise<void> {
    const target = this.resolveForceRefreshTarget(coordinator);
    if (!target) return;

    const fetchSeq = (this.perViewportFetchSeq.get(coordinator.viewportId) ?? 0) + 1;
    this.perViewportFetchSeq.set(coordinator.viewportId, fetchSeq);

    const { sheetId, fetchBounds } = target;
    // A concurrent move may supersede this request. It must fetch fresh
    // cells even when the new position was inside the pre-edit buffer.
    const state = this.perViewportState.get(coordinator.viewportId);
    if (state) {
      state.prefetchBounds = null;
      state.lastVisibleBounds = null;
    }
    if (
      (await this.fetchWindow(coordinator, sheetId, fetchBounds, fetchSeq)) === 'committed' &&
      this.perViewportFetchSeq.get(coordinator.viewportId) === fetchSeq
    ) {
      this.markForceRefreshedViewportFresh(coordinator);
    }
  }

  // ===========================================================================
  // Public API (moved from ComputeCore)
  // ===========================================================================

  /**
   * Refresh data for a single viewport region.
   *
   * Called on scroll, resize, sheet switch — never by a mutation code path.
   */
  async refresh(
    viewportId: string,
    sheetId: string,
    bounds: { startRow: number; startCol: number; endRow: number; endCol: number },
    scrollBehavior: ViewportScrollBehavior = 'free',
  ): Promise<ViewportRefreshDetails> {
    const vpState = this.getOrCreateState(viewportId, sheetId, scrollBehavior);
    const fetchSeq = (this.perViewportFetchSeq.get(viewportId) ?? 0) + 1;
    this.perViewportFetchSeq.set(viewportId, fetchSeq);
    const previousPrefetchBounds = vpState.prefetchBounds;

    // Update scroll behavior (may change on viewport config change)
    if (vpState.scrollBehavior !== scrollBehavior) {
      vpState.scrollBehavior = scrollBehavior;
      this.coordinatorRegistry.get(viewportId)?.setScrollBehavior(scrollBehavior);
    }

    const visibleBounds: PrefetchBounds = {
      startRow: bounds.startRow,
      startCol: bounds.startCol,
      endRow: bounds.endRow,
      endCol: bounds.endCol,
    };

    // Keep the reader's visible-window gate in sync with the current layout
    // before any async registration/fetch work can lag behind rapid scroll.
    const coordinator = this.coordinatorRegistry.get(viewportId)!;
    const visibleSeq = this.setVisibleWindow(viewportId, sheetId, visibleBounds);

    // Smart skip: check if this viewport can skip refetch based on scroll direction
    if (canSkipRefetch(scrollBehavior, visibleBounds, vpState.lastVisibleBounds)) {
      if (vpState.prefetchBounds) {
        await this.syncViewportRegistration(viewportId, sheetId, vpState.prefetchBounds);
      }
      if (this.perViewportFetchSeq.get(viewportId) !== fetchSeq) {
        return buildViewportRefreshDetails({
          viewportId,
          sheetId,
          visibleBounds,
          prefetchBounds: vpState.prefetchBounds,
          scrollBehavior,
          fetched: false,
          cacheHit: false,
          delta: false,
          projectionChanged: false,
          superseded: true,
          reason: 'superseded',
        });
      }
      vpState.lastVisibleBounds = this.latestVisibleBoundsFor(coordinator, visibleBounds);
      return buildViewportRefreshDetails({
        viewportId,
        sheetId,
        visibleBounds,
        prefetchBounds: vpState.prefetchBounds,
        scrollBehavior,
        fetched: false,
        cacheHit: true,
        delta: false,
        projectionChanged: false,
        superseded: false,
        reason: 'smartSkip',
      });
    }

    // Prefetch containment check: if visible bounds within existing prefetch, skip
    if (
      vpState.prefetchBounds &&
      coordinator.hasBuffer() &&
      isWithinPrefetch(visibleBounds, vpState.prefetchBounds)
    ) {
      await this.syncViewportRegistration(viewportId, sheetId, vpState.prefetchBounds);
      if (this.perViewportFetchSeq.get(viewportId) !== fetchSeq) {
        return buildViewportRefreshDetails({
          viewportId,
          sheetId,
          visibleBounds,
          prefetchBounds: vpState.prefetchBounds,
          scrollBehavior,
          fetched: false,
          cacheHit: false,
          delta: false,
          projectionChanged: false,
          superseded: true,
          reason: 'superseded',
        });
      }
      vpState.lastVisibleBounds = this.latestVisibleBoundsFor(coordinator, visibleBounds);
      return buildViewportRefreshDetails({
        viewportId,
        sheetId,
        visibleBounds,
        prefetchBounds: vpState.prefetchBounds,
        scrollBehavior,
        fetched: false,
        cacheHit: true,
        delta: false,
        projectionChanged: false,
        superseded: false,
        reason: 'prefetchHit',
      });
    }

    // Need to fetch — compute per-viewport prefetch bounds
    const prefetchConfig = prefetchConfigForMovement(
      scrollBehavior,
      visibleBounds,
      vpState.lastVisibleBounds,
    );
    const sheetDims = { maxRow: 1048576, maxCol: 16384 };
    const prefetch = computePrefetchBounds(visibleBounds, sheetDims, prefetchConfig);

    const outcome = await this.fetchWindow(coordinator, sheetId, prefetch, fetchSeq);
    if (outcome !== 'committed' || this.perViewportFetchSeq.get(viewportId) !== fetchSeq) {
      return buildViewportRefreshDetails({
        viewportId,
        sheetId,
        visibleBounds,
        prefetchBounds: prefetch,
        scrollBehavior,
        fetched: outcome !== 'cancelled',
        cacheHit: false,
        delta: false,
        projectionChanged:
          !previousPrefetchBounds || !boundsEqual(previousPrefetchBounds, prefetch),
        superseded: true,
        reason: 'superseded',
      });
    }

    vpState.prefetchBounds = prefetch;
    vpState.lastVisibleBounds =
      this.perViewportVisibleSeq.get(viewportId) === visibleSeq
        ? visibleBounds
        : this.latestVisibleBoundsFor(coordinator, visibleBounds);
    vpState.prefetchDirtyState = { staleCells: new Set(), dirtyRegion: null };

    return buildViewportRefreshDetails({
      viewportId,
      sheetId,
      visibleBounds,
      prefetchBounds: prefetch,
      scrollBehavior,
      fetched: true,
      cacheHit: false,
      delta: false,
      projectionChanged: !previousPrefetchBounds || !boundsEqual(previousPrefetchBounds, prefetch),
      superseded: false,
      reason: 'fullFetch',
    });
  }

  /**
   * Mirror a layout-visible window into the TS viewport buffer synchronously.
   * This does not register or fetch Rust prefetch bounds.
   */
  updateVisibleWindow(
    viewportId: string,
    sheetId: string,
    bounds: { startRow: number; startCol: number; endRow: number; endCol: number },
  ): void {
    if (!this.coordinatorRegistry.get(viewportId)) return;
    this.setVisibleWindow(viewportId, sheetId, bounds);
  }

  /**
   * Get the per-viewport binary buffer (read-only) for a specific viewport region.
   * Returns null if the viewport hasn't been registered or fetched yet.
   */
  getBuffer(viewportId: string): ReadonlyBinaryViewportBuffer | null {
    return this.coordinatorRegistry.get(viewportId)?.base ?? null;
  }

  /**
   * Get or create a CellAccessor for a specific viewport region.
   * The accessor is a flyweight bound to the viewport's binary buffer.
   * Returns undefined if the viewport hasn't been created yet.
   */
  getAccessor(viewportId: string): CellAccessor | undefined {
    // Check cache first
    const cached = this.perViewportAccessors.get(viewportId);
    if (cached) return cached;

    // Create from coordinator's read-only buffer
    const coordinator = this.coordinatorRegistry.get(viewportId);
    if (!coordinator) {
      return undefined;
    }

    const accessor = coordinator.base.createAccessor();
    this.perViewportAccessors.set(viewportId, accessor);
    return accessor;
  }

  /**
   * Get all per-viewport states. Used for debugging and testing.
   */
  getPerViewportStates(): ReadonlyMap<string, ViewportPrefetchState> {
    return this.perViewportState;
  }

  /**
   * Force-refresh all registered viewports by fetching fresh data from Rust
   * and committing it. This triggers 'fetch-committed' on each coordinator,
   * which causes VPI rebuilds in the renderer.
   *
   * Called after structural changes (insert/delete rows/cols) to ensure the
   * VPI reflects shifted dimensions. Must be called AFTER the structural
   * mutation completes — Rust already has the correct post-mutation state.
   */
  async forceRefreshAllViewports(): Promise<void> {
    const coordinators = this.coordinatorRegistry.getAllCoordinators();
    const refreshes: Promise<void>[] = [];

    for (const coordinator of coordinators) {
      refreshes.push(this.forceRefreshCoordinator(coordinator));
    }

    await Promise.all(refreshes);
  }

  /**
   * Force-refresh registered viewports for one sheet after a view option changes.
   *
   * This bypasses prefetch-hit skipping so display-shape settings such as
   * showFormulas take effect immediately for already-visible cells.
   */
  async forceRefreshSheetViewports(sheetId: string): Promise<void> {
    const coordinators = this.coordinatorRegistry.getAllCoordinators();
    const refreshes: Promise<void>[] = [];

    for (const coordinator of coordinators) {
      const target = this.resolveForceRefreshTarget(coordinator);
      if (!target || target.sheetId !== sheetId) continue;

      refreshes.push(this.forceRefreshCoordinator(coordinator));
    }

    await Promise.all(refreshes);
  }

  /**
   * Invalidate all per-viewport prefetch bounds.
   * Called on structural changes to mark prefetch cache as stale so the
   * next *scroll* fetches fresh data. This is not "triggering a fetch" —
   * it's marking cache as stale.
   */
  invalidateAllPrefetch(): void {
    for (const vpState of this.perViewportState.values()) {
      vpState.prefetchBounds = null;
      vpState.lastVisibleBounds = null;
      vpState.prefetchDirtyState = { staleCells: new Set(), dirtyRegion: null };
    }
  }

  /**
   * Clear all per-viewport state for a sheet switch.
   * Removes all viewport prefetch state, and accessor caches.
   */
  clear(): void {
    this.perViewportState.clear();
    this.perViewportAccessors.clear();
    this.perViewportFetchSeq.clear();
    this.perViewportVisibleSeq.clear();
    this.coordinatorRegistry.clear();
  }

  /**
   * Remove a specific viewport's state (for unregister).
   */
  removeViewport(viewportId: string): void {
    this.perViewportState.delete(viewportId);
    this.perViewportAccessors.delete(viewportId);
    this.perViewportFetchSeq.delete(viewportId);
    this.perViewportVisibleSeq.delete(viewportId);
    this.coordinatorRegistry.unregister(viewportId);
  }

  /**
   * Dispose: clean up resources.
   */
  dispose(): void {
    // No pending timers to cancel after retry removal.
  }
}
