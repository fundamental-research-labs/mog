use std::borrow::Cow;
use std::collections::HashSet;

use domain_types::{
    AuthoredStyleRun, CellData as DomainCellData, CellValue as DomainValue, DataTableRegion,
    SheetData,
};
use ooxml_types::worksheet::CellFormula;
use value_types::CellError;

use super::super::SharedStringsWriter;
use super::sheet_formulas::{
    current_formula_metadata, data_table_formula_text, data_table_master_formula_map,
    is_data_table_body_formula, shared_formula_export_plan,
};
use super::style_remap::StyleExportRemapper;
use crate::write::sheet::{CellData, CellValue, SheetWriter};

pub(super) fn apply_cells(
    writer: &mut SheetWriter,
    sheet_data: &SheetData,
    shared_strings: &mut SharedStringsWriter,
    data_table_body_positions: &HashSet<(u32, u32)>,
    data_table_regions: &[DataTableRegion],
    emit_cell_metadata_refs: bool,
    style_remapper: &StyleExportRemapper,
) {
    visit_cells(
        sheet_data,
        shared_strings,
        data_table_body_positions,
        data_table_regions,
        emit_cell_metadata_refs,
        style_remapper,
        |cell| {
            writer.add_cell(cell);
        },
    );
    apply_authored_style_runs(writer, sheet_data, style_remapper);
}

/// Use the same canonical conversion for SST planning and worksheet emission.
pub(super) fn visit_cells(
    sheet_data: &SheetData,
    shared_strings: &mut SharedStringsWriter,
    data_table_body_positions: &HashSet<(u32, u32)>,
    data_table_regions: &[DataTableRegion],
    emit_cell_metadata_refs: bool,
    style_remapper: &StyleExportRemapper,
    mut visit: impl FnMut(CellData),
) {
    let data_table_master_formulas = data_table_master_formula_map(data_table_regions);
    let shared_formula_plan = shared_formula_export_plan(&sheet_data.cells);
    let _shared_formula_diagnostics = &shared_formula_plan.diagnostics;
    let authored_style_at = |row: u32, col: u32| -> Option<u32> {
        sheet_data
            .authored_style_runs
            .iter()
            .filter(|run| {
                row >= run.start_row
                    && row <= run.end_row
                    && col >= run.start_col
                    && col <= run.end_col
            })
            .map(|run| run.style_id)
            .next_back()
    };
    for cell in &sheet_data.cells {
        let key = (cell.row, cell.col);
        let master_formula = data_table_master_formulas.get(&key);
        let is_data_table_master = master_formula.is_some()
            || cell.cell_formula.as_ref().is_some_and(|formula| {
                formula.t == ooxml_types::worksheet::CellFormulaType::DataTable
            });
        let style_id = cell
            .style_id
            .or_else(|| authored_style_at(cell.row, cell.col));
        // Data Table body cells carry a synthesized `=TABLE(r2, r1)` formula
        // in the data model. The OOXML representation only emits
        // `<f t="dataTable">` on the master cell.
        let (formula, cell_formula) = if data_table_body_positions.contains(&key)
            || is_data_table_body_formula(cell, is_data_table_master)
        {
            (None, None)
        } else if let Some(cell_formula) = master_formula {
            let formula = match &cell.formula {
                Some(formula) => Cow::Borrowed(formula.as_str()),
                None => Cow::Owned(data_table_formula_text(cell_formula)),
            };
            (Some(formula), Some(cell_formula))
        } else {
            (
                cell.formula.as_deref().map(Cow::Borrowed),
                shared_formula_plan
                    .metadata_for(cell.row, cell.col)
                    .or_else(|| current_formula_metadata(cell)),
            )
        };
        visit(convert_cell_with_metadata_refs(
            ExportedCell {
                cell,
                style_id,
                formula: formula.as_deref(),
                cell_formula,
            },
            shared_strings,
            emit_cell_metadata_refs,
            style_remapper,
        ));
    }
}

/// Add the strings that [`visit_cells`] refers to, in the order it meets them.
pub(super) fn plan_shared_strings(
    sheet_data: &SheetData,
    shared_strings: &mut SharedStringsWriter,
    data_table_body_positions: &HashSet<(u32, u32)>,
    data_table_regions: &[DataTableRegion],
) {
    let data_table_master_formulas = data_table_master_formula_map(data_table_regions);
    for cell in &sheet_data.cells {
        let DomainValue::Text(text) = &cell.value else {
            continue;
        };
        let key = (cell.row, cell.col);
        let is_master = data_table_master_formulas.contains_key(&key);
        let in_body = data_table_body_positions.contains(&key)
            || is_data_table_body_formula(
                cell,
                is_master
                    || cell.cell_formula.as_ref().is_some_and(|formula| {
                        formula.t == ooxml_types::worksheet::CellFormulaType::DataTable
                    }),
            );
        if in_body {
            add_shared_string(cell, text, None, shared_strings);
        } else if cell.formula.is_none() && !is_master {
            add_shared_string(cell, text, current_formula_metadata(cell), shared_strings);
        }
    }
}

/// The shared string of a text cell without a formula, or none when its text is written in place.
fn add_shared_string(
    cell: &DomainCellData,
    text: &str,
    cell_formula: Option<&CellFormula>,
    shared_strings: &mut SharedStringsWriter,
) -> Option<usize> {
    if is_authored_empty_formula(cell_formula)
        || compatible_date_lexical_value(cell).is_some()
        || cell.formula_result_type == Some(6)
    {
        return None;
    }
    Some(match current_rich_string(cell, text) {
        Some(rich) => shared_strings.add_rich_shared_string(rich),
        None => shared_strings.add(text),
    })
}

fn apply_authored_style_runs(
    writer: &mut SheetWriter,
    sheet_data: &SheetData,
    style_remapper: &StyleExportRemapper,
) {
    for run in &sheet_data.authored_style_runs {
        if let Some(style_id) = style_remapper
            .emitted_cell_xf_id(run.style_id)
            .or_else(|| (run.style_id == 0).then_some(0))
        {
            writer.add_authored_style_run(AuthoredStyleRun {
                start_row: run.start_row,
                start_col: run.start_col,
                end_row: run.end_row,
                end_col: run.end_col,
                style_id,
            });
        }
    }
}

/// Convert a domain `CellData` into a writer `CellData`.
#[cfg(test)]
pub(super) fn convert_cell(
    cell: &DomainCellData,
    shared_strings: &mut SharedStringsWriter,
) -> CellData {
    let style_count = cell.style_id.map_or(0, |id| {
        id.checked_add(1).expect("test style ID must fit a palette")
    });
    let style_remapper = StyleExportRemapper::palette_projection(style_count);
    convert_cell_with_metadata_refs(
        ExportedCell {
            cell,
            style_id: cell.style_id,
            formula: cell.formula.as_deref(),
            cell_formula: cell.cell_formula.as_ref(),
        },
        shared_strings,
        true,
        &style_remapper,
    )
}

/// A cell with what the worksheet writes for its style and formula, which its data table, shared
/// formula or style run can decide.
struct ExportedCell<'a> {
    cell: &'a DomainCellData,
    style_id: Option<u32>,
    formula: Option<&'a str>,
    cell_formula: Option<&'a CellFormula>,
}

fn convert_cell_with_metadata_refs(
    ExportedCell {
        cell,
        style_id,
        formula,
        cell_formula,
    }: ExportedCell<'_>,
    shared_strings: &mut SharedStringsWriter,
    emit_cell_metadata_refs: bool,
    style_remapper: &StyleExportRemapper,
) -> CellData {
    let style_index = style_id.and_then(|id| style_remapper.emitted_cell_xf_id(id));

    let authored_numeric_value = matching_authored_numeric_value(cell);
    let imported_rich_error = cell.imported_rich_error.filter(|rich| {
        emit_cell_metadata_refs
            && cell.vm == Some(rich.vm)
            && matches!(&cell.value, DomainValue::Error(error, _) if *error == rich.semantic)
    });
    let fallback_error = |error: CellError| imported_rich_error.map_or(error, |rich| rich.fallback);
    let value = match (&cell.value, formula) {
        (_, Some(formula)) => {
            let cached = if cell.has_empty_cached_value {
                // Keep an authored empty `<v/>` distinct from a typed
                // semantic placeholder such as Boolean(false) or an error.
                // The writer uses this empty text cache to emit `<v/>`, while
                // `formula_type_hint` retains the original cell `t`.
                Some(Box::new(CellValue::FormulaString(String::new())))
            } else {
                match &cell.value {
                    DomainValue::Number(n) => Some(Box::new(CellValue::Number(n.get()))),
                    DomainValue::Text(s) => {
                        Some(Box::new(CellValue::FormulaString(s.as_ref().to_string())))
                    }
                    DomainValue::Boolean(b) => Some(Box::new(CellValue::Boolean(*b))),
                    DomainValue::Error(_, _) if authored_numeric_value.is_some() => {
                        Some(Box::new(CellValue::Number(0.0)))
                    }
                    DomainValue::Error(e, _) => Some(Box::new(CellValue::Error(
                        fallback_error(*e).as_str().to_string(),
                    ))),
                    _ => None,
                }
            };
            CellValue::Formula {
                formula: formula.to_string(),
                cached_value: cached,
                cell_formula: cell_formula.cloned(),
            }
        }
        (value, None) if is_authored_empty_formula(cell_formula) => {
            let cached = if cell.has_empty_cached_value {
                Some(Box::new(CellValue::FormulaString(String::new())))
            } else {
                match value {
                    DomainValue::Number(n) => Some(Box::new(CellValue::Number(n.get()))),
                    DomainValue::Text(s) => {
                        Some(Box::new(CellValue::FormulaString(s.as_ref().to_string())))
                    }
                    DomainValue::Boolean(b) => Some(Box::new(CellValue::Boolean(*b))),
                    DomainValue::Error(_, _) if authored_numeric_value.is_some() => {
                        Some(Box::new(CellValue::Number(0.0)))
                    }
                    DomainValue::Error(e, _) => Some(Box::new(CellValue::Error(
                        fallback_error(*e).as_str().to_string(),
                    ))),
                    _ => None,
                }
            };
            CellValue::Formula {
                formula: String::new(),
                cached_value: cached,
                cell_formula: cell_formula.cloned(),
            }
        }
        (DomainValue::Number(n), None) => CellValue::Number(n.get()),
        (DomainValue::Text(s), None) => {
            match add_shared_string(cell, s, cell_formula, shared_strings) {
                Some(index) => CellValue::String(index),
                None => CellValue::FormulaString(s.as_ref().to_string()),
            }
        }
        (DomainValue::Boolean(b), None) => CellValue::Boolean(*b),
        (DomainValue::Error(CellError::Num, _), None) if authored_numeric_value.is_some() => {
            CellValue::Number(0.0)
        }
        (DomainValue::Error(e, _), None) => {
            CellValue::Error(fallback_error(*e).as_str().to_string())
        }
        _ => CellValue::Empty,
    };

    let formula_type_hint = cell.formula_result_type.and_then(|t| match t {
        6 => Some("str".to_string()),
        4 => Some("e".to_string()),
        3 => Some("b".to_string()),
        7 => Some("d".to_string()),
        _ => None,
    });

    CellData {
        row: cell.row,
        col: cell.col,
        value,
        style_index,
        original_value: if cell.has_empty_cached_value {
            Some(String::new())
        } else {
            authored_numeric_value
        },
        force_recalc: current_force_recalc(cell),
        cell_metadata_index: emit_cell_metadata_refs
            .then_some(cell.cell_metadata_index)
            .flatten(),
        vm: if cell.imported_rich_error.is_some() && imported_rich_error.is_none() {
            None
        } else {
            emit_cell_metadata_refs.then_some(cell.vm).flatten()
        },
        preserve_space_formula: cell.formula_cache_provenance.state.is_current()
            && cell.formula_cache_provenance.formula_preserve_space,
        preserve_space_value: cell.formula_cache_provenance.state.is_current()
            && cell.formula_cache_provenance.value_preserve_space,
        explicit_type: None,
        formula_type_hint,
        phonetic: cell.phonetic,
        date_lexical_value: compatible_date_lexical_value(cell),
    }
}

/// For a cell without a formula.
fn is_authored_empty_formula(cell_formula: Option<&CellFormula>) -> bool {
    cell_formula.is_some_and(|formula| {
        formula.t == ooxml_types::worksheet::CellFormulaType::Normal && formula.text.is_empty()
    })
}

fn current_force_recalc(cell: &DomainCellData) -> bool {
    cell.formula_cache_provenance.state.is_current() && cell.formula_cache_provenance.force_recalc
}

fn compatible_date_lexical_value(cell: &DomainCellData) -> Option<String> {
    let date = cell.date_lexical_value.as_ref()?;
    match &cell.value {
        DomainValue::Text(s) if s.as_ref() == date => Some(date.clone()),
        _ => None,
    }
}

fn current_rich_string(
    cell: &DomainCellData,
    text: &str,
) -> Option<domain_types::RichSharedString> {
    let rich = cell.rich_string.as_ref()?;
    (rich.plain_text == text).then(|| rich.clone())
}

fn matching_authored_numeric_value(cell: &DomainCellData) -> Option<String> {
    let original = cell.original_value.as_ref()?;
    let parsed = original.parse::<f64>().ok()?;

    match &cell.value {
        DomainValue::Number(current) if parsed.is_finite() && parsed == current.get() => {
            Some(original.clone())
        }
        DomainValue::Error(CellError::Num, _) if !parsed.is_finite() => Some(original.clone()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use value_types::FiniteF64;

    fn text_cell(value: &str, original_sst_index: Option<u32>) -> DomainCellData {
        DomainCellData {
            row: 0,
            col: 0,
            value: DomainValue::Text(Arc::from(value)),
            original_sst_index,
            original_value: original_sst_index.map(|idx| idx.to_string()),
            ..Default::default()
        }
    }

    fn number_cell(value: f64, original_value: Option<&str>) -> DomainCellData {
        DomainCellData {
            row: 0,
            col: 0,
            value: DomainValue::Number(FiniteF64::must(value)),
            original_value: original_value.map(str::to_string),
            ..Default::default()
        }
    }

    #[test]
    fn original_numeric_value_is_preserved_when_it_matches_current_value() {
        let mut shared_strings = SharedStringsWriter::new();
        let converted = convert_cell(
            &number_cell(7.039265000250605e27, Some("7.039265000250605e+27")),
            &mut shared_strings,
        );

        assert_eq!(
            converted.original_value.as_deref(),
            Some("7.039265000250605e+27")
        );
    }

    #[test]
    fn authored_non_finite_numeric_value_is_preserved_for_canonical_num_error() {
        let mut shared_strings = SharedStringsWriter::new();
        let cell = DomainCellData {
            row: 0,
            col: 0,
            value: DomainValue::Error(CellError::Num, None),
            original_value: Some("NaN".to_string()),
            ..Default::default()
        };

        let converted = convert_cell(&cell, &mut shared_strings);

        assert!(matches!(&converted.value, CellValue::Number(_)));
        assert_eq!(converted.original_value.as_deref(), Some("NaN"));
    }

    #[test]
    fn stale_non_finite_numeric_value_is_ignored_for_non_num_error() {
        let mut shared_strings = SharedStringsWriter::new();
        let cell = DomainCellData {
            row: 0,
            col: 0,
            value: DomainValue::Error(CellError::Value, None),
            original_value: Some("NaN".to_string()),
            ..Default::default()
        };

        let converted = convert_cell(&cell, &mut shared_strings);

        assert!(matches!(&converted.value, CellValue::Error(e) if e == "#VALUE!"));
        assert_eq!(converted.original_value, None);
    }

    #[test]
    fn stale_original_numeric_value_is_ignored() {
        let mut shared_strings = SharedStringsWriter::new();
        let converted = convert_cell(&number_cell(2.0, Some("1.0")), &mut shared_strings);

        assert_eq!(converted.original_value, None);
    }

    #[test]
    fn empty_text_cell_derives_shared_string_entry() {
        let mut shared_strings = SharedStringsWriter::with_capacity(1);
        let converted = convert_cell(&text_cell("", Some(0)), &mut shared_strings);

        assert!(matches!(&converted.value, CellValue::String(0)));
        assert_eq!(converted.explicit_type, None);
        assert_eq!(shared_strings.total_count(), 1);
    }

    #[test]
    fn original_sst_index_is_ignored_for_current_text_export() {
        let mut shared_strings = SharedStringsWriter::with_capacity(1);
        let converted = convert_cell(&text_cell("current", Some(99)), &mut shared_strings);

        assert!(matches!(&converted.value, CellValue::String(0)));
        assert!(!matches!(&converted.value, CellValue::String(99)));
    }

    #[test]
    fn stale_original_sst_index_does_not_seed_shared_strings() {
        let mut shared_strings = SharedStringsWriter::with_capacity(1);
        let converted = convert_cell(&text_cell("new", Some(0)), &mut shared_strings);

        assert!(matches!(&converted.value, CellValue::String(0)));
    }

    #[test]
    fn explicit_empty_formula_cached_value_converts_to_empty_original_value() {
        let mut shared_strings = SharedStringsWriter::new();
        let cell = DomainCellData {
            row: 0,
            col: 0,
            value: DomainValue::Null,
            formula: Some("A2".to_string()),
            has_empty_cached_value: true,
            ..Default::default()
        };

        let converted = convert_cell(&cell, &mut shared_strings);

        assert_eq!(converted.original_value.as_deref(), Some(""));
        assert!(matches!(
            converted.value,
            CellValue::Formula {
                cached_value: Some(_),
                ..
            }
        ));
    }
    #[test]
    fn rich_error_fallback_requires_current_semantic_value_and_vm() {
        let mut strings = SharedStringsWriter::new();
        let mut cell = DomainCellData {
            value: DomainValue::Error(CellError::Spill, None),
            vm: Some(3),
            imported_rich_error: Some(domain_types::ImportedRichError {
                vm: 3,
                semantic: CellError::Spill,
                fallback: CellError::Value,
            }),
            ..Default::default()
        };
        let converted = convert_cell(&cell, &mut strings);
        assert!(matches!(converted.value, CellValue::Error(error) if error == "#VALUE!"));
        assert_eq!(converted.vm, Some(3));
        cell.value = DomainValue::Error(CellError::Div0, None);
        let converted = convert_cell(&cell, &mut strings);
        assert!(matches!(converted.value, CellValue::Error(error) if error == "#DIV/0!"));
        assert_eq!(converted.vm, None);
        cell.value = DomainValue::Error(CellError::Spill, None);
        cell.vm = Some(4);
        let converted = convert_cell(&cell, &mut strings);
        assert!(matches!(converted.value, CellValue::Error(error) if error == "#SPILL!"));
        assert_eq!(converted.vm, None);
    }
}
