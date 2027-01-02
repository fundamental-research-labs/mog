//! Reading what changed in a workbook that stays open, and references that must survive there.

use super::super::*;
use super::helpers::*;
use serde_json::{Value, json};
use value_types::CellValue;

fn read(engine: &mut ComputeEngine, all: bool) -> Value {
    serde_json::from_str(&engine.read_changed_cells(all).unwrap()).unwrap()
}

#[test]
fn only_cells_that_show_something_else_are_read_again() {
    let (mut engine, _) = ComputeEngine::from_snapshot(simple_snapshot()).unwrap();
    let first = read(&mut engine, true);
    assert_eq!(first[0]["full"], true);
    assert_eq!(
        first[0]["cells"],
        json!([
            [0, 0, 10.0, "10", null],
            [0, 1, 20.0, "20", null],
            [1, 0, 30.0, "30", "=A1+B1"]
        ])
    );
    let nothing = read(&mut engine, false);
    assert_eq!(nothing[0]["full"], false);
    assert_eq!(nothing[0]["cells"], json!([]));

    engine
        .set_cell(&sheet_id(), cell_id_a1(), 0, 0, "15".into())
        .unwrap();
    let edited = read(&mut engine, false);
    assert_eq!(
        edited[0]["cells"],
        json!([[0, 0, 15.0, "15", null], [1, 0, 35.0, "35", "=A1+B1"]])
    );

    engine
        .set_cell(&sheet_id(), cell_id_b1(), 0, 1, "".into())
        .unwrap();
    let cleared = read(&mut engine, false);
    assert_eq!(cleared[0]["removed"], json!([[0, 1]]));
    assert_eq!(cleared[0]["cells"], json!([[1, 0, 15.0, "15", "=A1+B1"]]));
}

/// `=` ignores the case of text and a number format shows only in the text: a reader sees both.
#[test]
fn a_change_of_case_or_of_format_is_a_change() {
    let (mut engine, _) = ComputeEngine::from_snapshot(simple_snapshot()).unwrap();
    let set = |engine: &mut ComputeEngine, value: &str| {
        engine
            .set_cell(&sheet_id(), cell_id_a1(), 0, 0, value.into())
            .unwrap();
    };
    set(&mut engine, "Other");
    read(&mut engine, true);
    set(&mut engine, "OTHER");
    assert_eq!(
        read(&mut engine, false)[0]["cells"][0],
        json!([0, 0, "OTHER", "OTHER", null])
    );
    engine
        .set_format_for_ranges(
            &sheet_id(),
            &[(0, 1, 0, 1)],
            &domain_types::CellFormat {
                number_format: Some("0.00".into()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(
        read(&mut engine, false)[0]["cells"],
        json!([[0, 1, 20.0, "20.00", null]])
    );
}

#[test]
fn cleared_history_cannot_be_undone() {
    let (mut engine, _) = ComputeEngine::from_snapshot(simple_snapshot()).unwrap();
    engine
        .set_cell(&sheet_id(), cell_id_a1(), 0, 0, "15".into())
        .unwrap();
    assert_eq!(engine.get_undo_state().undo_depth, 1);
    engine.clear_undo_history().unwrap();
    assert!(!engine.can_undo());
    assert_eq!(cell_value_at(&engine, &sheet_id(), 0, 0), num(15.0));
}

/// A large block of numbers is stored by position. Its cells have no identity until a formula names
/// one, and that formula has to find it after rows move, on its sheet or on another.
#[test]
fn a_reference_into_a_stored_range_survives_moved_rows() {
    use cell_types::{ColId, PayloadEncoding, RangeAnchor, RangeKind, RowId};
    let mut snapshot = empty_bulk_snapshot();
    let mut data = snapshot.sheets[0].clone();
    data.id = SheetId::from_raw(0x9001).to_uuid_string();
    data.name = "Data".into();
    data.rows = 512;
    data.cols = 1;
    let rows: Vec<_> = (1..=512).map(RowId::from_raw).collect();
    let col = ColId::from_raw(513);
    data.ranges.push(crate::snapshot::RangeData {
        range_id: cell_types::RangeId::from_raw(0x1234),
        kind: RangeKind::Data,
        anchor: RangeAnchor::Elastic {
            start_row: rows[0],
            end_row: rows[511],
            start_col: col,
            end_col: col,
        },
        encoding: PayloadEncoding::F64Le,
        payload: (1..=512)
            .flat_map(|value| (value as f64).to_le_bytes())
            .collect(),
        row_axis: None,
        col_axis: None,
        row_ids: rows,
        col_ids: vec![col],
    });
    snapshot.sheets[0].cells.push(crate::snapshot::CellData {
        cell_id: cell_id_b1().to_uuid_string(),
        row: 9,
        col: 1,
        value: CellValue::Null,
        formula: Some("=Data!A300*2".into()),
        identity_formula: None,
        array_ref: None,
    });
    snapshot.sheets.push(data);
    let (mut engine, _) = ComputeEngine::from_snapshot(snapshot).unwrap();
    let named = |engine: &ComputeEngine, name: &str| {
        *engine
            .cell_store()
            .sheet_ids()
            .find(|id| engine.get_sheet_name(id).as_deref() == Some(name))
            .unwrap()
    };
    let data = named(&engine, "Data");
    let model = *engine
        .cell_store()
        .sheet_ids()
        .find(|id| **id != data)
        .unwrap();
    let insert = |engine: &mut ComputeEngine, sheet: &SheetId| {
        engine
            .structure_change(
                sheet,
                &formula_types::StructureChange::InsertRows {
                    at: 4,
                    count: 3,
                    new_row_ids: Vec::new(),
                },
            )
            .unwrap();
    };
    let shown = |engine: &mut ComputeEngine| {
        read(engine, true)
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|sheet| sheet["cells"].as_array().unwrap().clone())
            .find(|cell| !cell[4].is_null())
            .unwrap()
    };
    insert(&mut engine, &model);
    assert_eq!(
        shown(&mut engine),
        json!([12, 1, 600.0, "600", "=Data!A300*2"])
    );
    insert(&mut engine, &data);
    assert_eq!(
        shown(&mut engine),
        json!([12, 1, 600.0, "600", "=Data!A303*2"])
    );
}

/// The value has to follow the formula at once, not when the file is next opened, also when the cell
/// it lost was empty.
#[test]
fn a_formula_that_lost_its_cell_to_a_partial_delete_shows_it() {
    let mut snapshot = simple_snapshot();
    for (id, row, formula) in [(0x7001, 0, "=SUM(C1:E5)"), (0x7002, 1, "=C5+1")] {
        snapshot.sheets[0].cells.push(crate::snapshot::CellData {
            cell_id: cell_types::CellId::from_raw(id).to_uuid_string(),
            row,
            col: 5,
            value: CellValue::Null,
            formula: Some(formula.into()),
            identity_formula: None,
            array_ref: None,
        });
    }
    let (mut engine, _) = ComputeEngine::from_snapshot(snapshot).unwrap();
    engine
        .delete_cells_with_shift(&sheet_id(), 0, 1, 10, 2, true)
        .unwrap();
    assert_eq!(
        read(&mut engine, true)[0]["cells"],
        json!([
            [0, 0, 10.0, "10", null],
            [0, 3, "#REF!", "#REF!", "=SUM(#REF!)"],
            [1, 0, "#REF!", "#REF!", "=A1+#REF!"],
            [1, 3, "#REF!", "#REF!", "=#REF!+1"]
        ])
    );
}
