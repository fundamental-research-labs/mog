import { useCallback, useEffect, useState } from 'react';

import type { WorkbookInternal } from '@mog-sdk/contracts/api';
import type { SheetId } from '@mog-sdk/contracts/core';

import { useFrozenPanes } from '../../../hooks/view/use-frozen-panes';
import { useFeatureGate, useUIStore } from '../../../infra/context';
import {
  zoomBesideFrozen,
  zoomLevelToScale,
  zoomScaleToLevel,
} from '../../../infra/utils/zoom-utils';

export function useSheetZoomState(wb: WorkbookInternal, activeSheetId: SheetId, viewWidth: number) {
  const inWorkbook = useFeatureGate('capabilities', 'zoomInWorkbook');
  const uiZoomLevel = useUIStore((s) => s.zoomLevels[activeSheetId]);
  const setZoomLevel = useUIStore((s) => s.setZoomLevel);
  const frozenWidth = useFrozenWidth(wb, activeSheetId, !inWorkbook);
  const persistedZoomLevel =
    zoomScaleToLevel(wb.mirror.getViewOptions(activeSheetId).zoomScale) ?? 1.0;
  const currentZoom = uiZoomLevel ?? zoomBesideFrozen(persistedZoomLevel, frozenWidth, viewWidth);

  const persistZoomLevel = useCallback(
    (sheetId: string, level: number) => {
      if (!inWorkbook) return;
      void wb
        .getSheetById(sheetId as SheetId)
        .settings.set('zoomScale', zoomLevelToScale(level))
        .catch((error) => {
          console.warn('[SpreadsheetGrid] Failed to persist sheet zoom:', error);
        });
    },
    [wb, inWorkbook],
  );

  useEffect(() => {
    // In a view of its own, only a zoom the person chose is kept: the rest follows the view's width.
    if (inWorkbook && uiZoomLevel === undefined && persistedZoomLevel !== 1.0) {
      setZoomLevel(activeSheetId, persistedZoomLevel);
    }
  }, [activeSheetId, inWorkbook, persistedZoomLevel, setZoomLevel, uiZoomLevel]);

  return { currentZoom, setZoomLevel, persistZoomLevel };
}

/** How wide the sheet's frozen columns are at 100%; 0 until it is known, or when nobody asks. */
function useFrozenWidth(wb: WorkbookInternal, sheetId: SheetId, asked: boolean): number {
  const { cols } = useFrozenPanes(sheetId).frozenPanes;
  const [measured, setMeasured] = useState<{ sheetId: SheetId; width: number }>();

  useEffect(() => {
    if (!asked) return;
    let current = true;
    const ws = wb.getSheetById(sheetId);
    const measure = async () => {
      const widths = cols > 0 ? await ws.layout.getColWidthsBatch(0, cols - 1) : [];
      if (current) setMeasured({ sheetId, width: widths.reduce((sum, [, px]) => sum + px, 0) });
    };
    const update = () =>
      void measure().catch((error) => {
        console.warn('[SpreadsheetGrid] Failed to measure frozen columns:', error);
      });
    update();
    const stop = ws.on('column:width-changed', update);
    return () => {
      current = false;
      stop();
    };
  }, [asked, cols, sheetId, wb]);

  return measured?.sheetId === sheetId ? measured.width : 0;
}
