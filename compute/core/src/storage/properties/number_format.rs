//! The number format a cell shows its value with, without the rest of its format.

use std::borrow::Cow;

use cell_types::{CellId, SheetId};
use domain_types::CellFormat;
use rustc_hash::FxHashMap;

use super::cascade::get_workbook_base_format;
use super::row_col::{get_col_format, get_row_format};
use crate::cells::{FormatRangeLayer, SheetStore};
use crate::identity::GridIndex;
use crate::storage::WorkbookStorage;

/// The number formats of one sheet. Each answer is the one
/// [`get_effective_format_preloaded`](super::get_effective_format_preloaded) gives: every layer
/// either sets the number format or leaves it, so the highest one that sets it is the answer and
/// nothing else needs merging.
pub(crate) struct NumberFormats<'a> {
    storage: &'a WorkbookStorage,
    sheet_id: &'a SheetId,
    grid: Option<&'a GridIndex>,
    store: &'a SheetStore,
    base: Option<String>,
    columns: FxHashMap<u32, Option<String>>,
    row: Option<(u32, Option<String>)>,
}

impl<'a> NumberFormats<'a> {
    pub(crate) fn new(
        storage: &'a WorkbookStorage,
        sheet_id: &'a SheetId,
        grid: Option<&'a GridIndex>,
        store: &'a SheetStore,
    ) -> Self {
        Self {
            storage,
            sheet_id,
            grid,
            store,
            base: get_workbook_base_format(storage).number_format,
            columns: FxHashMap::default(),
            row: None,
        }
    }

    /// `table` is the number format of a table or pivot table style at this position.
    pub(crate) fn at(
        &mut self,
        cell_id: Option<&CellId>,
        row: u32,
        col: u32,
        table: Option<&str>,
    ) -> Cow<'a, str> {
        if let Some(code) = cell_id.and_then(|id| self.own(id)) {
            return Cow::Borrowed(code);
        }
        if let Some(code) = self.ranges(row, col, FormatRangeLayer::Direct) {
            return Cow::Borrowed(code);
        }
        if let Some(code) = table {
            return Cow::Owned(code.to_string());
        }
        if let Some(code) = self.ranges(row, col, FormatRangeLayer::Inherited) {
            return Cow::Borrowed(code);
        }
        let on_row = match &self.row {
            Some((cached, code)) if *cached == row => code.clone(),
            _ => {
                let code = get_row_format(self.storage, self.sheet_id, row, self.grid)
                    .and_then(|format| format.number_format);
                self.row = Some((row, code.clone()));
                code
            }
        };
        let code = on_row.or_else(|| self.column(col).clone());
        code.map_or(Cow::Borrowed("General"), Cow::Owned)
    }

    fn own(&self, id: &CellId) -> Option<&'a str> {
        let stored = self
            .storage
            .sheet_metadata
            .get(self.sheet_id)?
            .cell_properties
            .get(id)?;
        let code = |format: &'a CellFormat| format.number_format.as_deref();
        match stored.format(&self.storage.metadata.style_palette) {
            // An imported style is complete: what it leaves out is General, not inherited.
            Some((format, imported)) => code(format).or(imported.then_some("General")),
            None => stored.has_imported_style().then_some("General"),
        }
    }

    fn ranges(&self, row: u32, col: u32, layer: FormatRangeLayer) -> Option<&'a str> {
        if self.store.format_ranges().is_empty() {
            return None;
        }
        self.store
            .format_ranges_at_layer(row, col, Some(layer))
            .into_iter()
            .rev()
            .find_map(|(_, format)| format.number_format.as_deref())
    }

    fn column(&mut self, col: u32) -> &Option<String> {
        self.columns.entry(col).or_insert_with(|| {
            get_col_format(self.storage, self.sheet_id, col, self.grid)
                .and_then(|format| format.number_format)
                .or_else(|| {
                    let imported = self.store.col_range_xlsx_style_id_cache();
                    self.store
                        .col_format_ranges_at(col)
                        .into_iter()
                        .rev()
                        .filter(|(id, _)| !imported.contains_key(id))
                        .find_map(|(_, format)| format.number_format.clone())
                })
                .or_else(|| self.base.clone())
        })
    }
}
