//! What scripts most often do to whole columns, rows and sheets, and with one value for a range.

use compute_api::Workbook;
use mog::run_office_js_with_workbook;
use serde_json::json;

fn run(source: &str) -> serde_json::Value {
    let (workbook, _) = Workbook::blank().expect("blank workbook");
    let source = format!(
        "return await Excel.run(async context => {{
          const sheet = context.workbook.worksheets.getItem('Sheet1');
          {source}
        }});"
    );
    run_office_js_with_workbook(&workbook, &source)
        .expect("script runs")
        .value
}

#[test]
fn whole_columns_take_widths_and_formats() {
    let output = run(r##"
      sheet.getRange("A1:B2").values = [["Revenue", 1], ["Costs", 2]];
      sheet.getRange("A:A").format.columnWidth = 120;
      sheet.getRange("B:B").numberFormat = "#,##0.0";
      sheet.getRange("B:B").format.font.color = "#0000FF";
      sheet.getRange("1:1").format.font.bold = true;
      sheet.getRange().format.font.name = "Arial";
      await context.sync();
      const used = sheet.getRange("B1:B2"), below = sheet.getRange("B40"), head = sheet.getRange("A1");
      used.load("text"); used.format.font.load("color,name"); below.format.font.load("color,name");
      head.format.load("columnWidth"); head.format.font.load("bold");
      await context.sync();
      below.values = 3; below.load("text");
      await context.sync();
      return [used.text, used.format.font.color, below.format.font.color, below.format.font.name,
        head.format.columnWidth, head.format.font.bold, below.text];
    "##);
    assert_eq!(
        output,
        json!([
            [["1.0"], ["2.0"]],
            "#0000FF",
            "#0000FF",
            "Arial",
            120,
            true,
            [["3.0"]]
        ])
    );
}

#[test]
fn one_value_fills_a_range() {
    let output = run(r##"
      const range = sheet.getRange("A1:B2");
      range.values = 4;
      range.numberFormat = "0.00";
      await context.sync();
      range.load("text");
      await context.sync();
      return range.text;
    "##);
    assert_eq!(output, json!([["4.00", "4.00"], ["4.00", "4.00"]]));
}

#[test]
fn autofit_sizes_columns_to_their_text() {
    let output = run(r##"
      sheet.getRange("A1:B1").values = [["A label much longer than the default width", "x"]];
      sheet.getRange("A:B").format.autofitColumns();
      sheet.getUsedRange().format.autofitRows();
      await context.sync();
      const a = sheet.getRange("A1").format, b = sheet.getRange("B1").format;
      a.load("columnWidth"); b.load("columnWidth");
      await context.sync();
      return [a.columnWidth > 150, b.columnWidth < 60];
    "##);
    assert_eq!(output, json!([true, true]));
}
