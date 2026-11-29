//! Office.js `Range.getImage()` and `RangeFormat.autofitColumns/autofitRows()`
//! through the shipped QuickJS and compute-api path.

use compute_api::Workbook;
use mog::run_office_js_with_workbook;
use serde_json::Value;

fn blank_workbook() -> Workbook {
    Workbook::blank().expect("blank workbook").0
}

fn run(workbook: &Workbook, script: &str) -> Value {
    run_office_js_with_workbook(workbook, script)
        .expect("script should succeed")
        .value
}

fn base64_decode(text: &str) -> Vec<u8> {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::new();
    let mut buffer = 0u32;
    let mut bits = 0;
    for byte in text.bytes().filter(|b| *b != b'=') {
        let value = ALPHABET
            .iter()
            .position(|c| *c == byte)
            .expect("standard base64 alphabet") as u32;
        buffer = (buffer << 6) | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
        }
    }
    out
}

/// PNG width and height from the IHDR chunk.
fn png_size(base64: &str) -> (u32, u32) {
    let bytes = base64_decode(base64);
    assert_eq!(
        &bytes[..8],
        b"\x89PNG\r\n\x1a\n",
        "getImage must return a PNG"
    );
    let width = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
    let height = u32::from_be_bytes(bytes[20..24].try_into().unwrap());
    (width, height)
}

const LONG_TEXT: &str = "Elevated procedure and acute-care use remains above plan";

fn table_script(wrap: bool) -> String {
    format!(
        r##"
        return await Excel.run(async context => {{
          const sheet = context.workbook.worksheets.getItem("Sheet1");
          const header = sheet.getRange("A1:D1");
          header.values = [["Theme", "Thesis", "Evidence", "Confidence"]];
          header.format.font.bold = true;
          header.format.fill.color = "#1F3864";
          header.format.font.color = "#FFFFFF";
          const body = sheet.getRange("A2:D3");
          body.values = [
            ["{LONG_TEXT}", "{LONG_TEXT}", "{LONG_TEXT}", "High"],
            ["{LONG_TEXT}", "{LONG_TEXT}", "{LONG_TEXT}", "Medium"]
          ];
          body.format.wrapText = {wrap};
          const image = sheet.getRange("A1:D3").getImage();
          const rows = sheet.getRange("A2");
          rows.format.load("rowHeight");
          await context.sync();
          return {{ image: image.value, rowHeight: rows.format.rowHeight }};
        }});
        "##
    )
}

#[test]
fn get_image_returns_png_with_wrapped_rows_grown_like_excel() {
    let wrapped = run(&blank_workbook(), &table_script(true));
    let plain = run(&blank_workbook(), &table_script(false));

    let (wrapped_w, wrapped_h) = png_size(wrapped["image"].as_str().unwrap());
    let (plain_w, plain_h) = png_size(plain["image"].as_str().unwrap());
    assert_eq!(
        wrapped_w, plain_w,
        "column widths are unchanged by wrapping"
    );
    assert!(
        wrapped_h > plain_h * 2,
        "wrapped text in narrow default columns should draw tall rows: {wrapped_h} vs {plain_h}"
    );
    // Rendering is a read: the stored row height stays at the default.
    assert_eq!(wrapped["rowHeight"], plain["rowHeight"]);
}

#[test]
fn get_image_keeps_stored_row_heights() {
    let workbook = blank_workbook();
    let value = run(
        &workbook,
        &format!(
            r#"
            return await Excel.run(async context => {{
              const sheet = context.workbook.worksheets.getItem("Sheet1");
              const cell = sheet.getRange("A1");
              cell.values = [["{LONG_TEXT}"]];
              cell.format.wrapText = true;
              const before = sheet.getRange("A1").getImage();
              cell.format.rowHeight = 15.5;
              const after = sheet.getRange("A1").getImage();
              await context.sync();
              return {{ before: before.value, after: after.value }};
            }});
            "#
        ),
    );
    let (_, auto_h) = png_size(value["before"].as_str().unwrap());
    let (_, stored_h) = png_size(value["after"].as_str().unwrap());
    assert!(
        auto_h > stored_h,
        "a stored row height is drawn as stored: {auto_h} vs {stored_h}"
    );
}

#[test]
fn get_image_rejects_ranges_over_the_limit_and_accepts_the_limit() {
    let workbook = blank_workbook();
    let value = run(
        &workbook,
        r#"
        return await Excel.run(async context => {
          const sheet = context.workbook.worksheets.getItem("Sheet1");
          sheet.getRange("A1").values = [["x"]];
          const atLimit = sheet.getRange("A1:A1000").getImage();
          await context.sync();
          const codes = [];
          for (const address of ["A1:A1001", "A1:GS1", "A:A"]) {
            try {
              sheet.getRange(address).getImage();
              await context.sync();
              codes.push("ok");
            } catch (error) {
              codes.push(error.code + ": " + error.message);
            }
          }
          return { atLimit: atLimit.value.length > 0, codes };
        });
        "#,
    );
    assert_eq!(value["atLimit"], true);
    let codes: Vec<&str> = value["codes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c.as_str().unwrap())
        .collect();
    assert!(codes[0].starts_with("InvalidArgument: getImage supports at most 1000 rows"));
    assert!(
        codes[1].starts_with("InvalidArgument:"),
        "201 columns: {}",
        codes[1]
    );
    assert!(
        codes[2].starts_with("InvalidArgument:"),
        "whole column: {}",
        codes[2]
    );
}

#[test]
fn autofit_columns_and_rows_size_to_content() {
    let workbook = blank_workbook();
    let value = run(
        &workbook,
        &format!(
            r#"
            return await Excel.run(async context => {{
              const sheet = context.workbook.worksheets.getItem("Sheet1");
              sheet.getRange("A1").values = [["{LONG_TEXT}"]];
              sheet.getRange("B1").values = [["{LONG_TEXT}"]];
              sheet.getRange("B1").format.wrapText = true;
              const a = sheet.getRange("A1");
              const b = sheet.getRange("B1");
              a.format.load("columnWidth");
              b.format.load("rowHeight");
              await context.sync();
              const before = {{ width: a.format.columnWidth, height: b.format.rowHeight }};

              sheet.getRange("A:A").format.autofitColumns();
              sheet.getRange("B1").format.autofitRows();
              // An empty range is a no-op, not an error.
              sheet.getRange("Z100:Z200").format.autofitColumns();
              sheet.getRange("Z100:Z200").format.autofitRows();
              const a2 = sheet.getRange("A1");
              const b2 = sheet.getRange("B1");
              const z = sheet.getRange("Z100");
              a2.format.load("columnWidth");
              b2.format.load("rowHeight");
              z.format.load("columnWidth,rowHeight");
              await context.sync();
              return {{
                before,
                after: {{ width: a2.format.columnWidth, height: b2.format.rowHeight }},
                empty: {{ width: z.format.columnWidth, height: z.format.rowHeight }}
              }};
            }});
            "#
        ),
    );
    let before_w = value["before"]["width"].as_f64().unwrap();
    let after_w = value["after"]["width"].as_f64().unwrap();
    let before_h = value["before"]["height"].as_f64().unwrap();
    let after_h = value["after"]["height"].as_f64().unwrap();
    assert!(
        after_w > before_w * 2.0,
        "column fits long text: {before_w} -> {after_w}"
    );
    assert!(
        after_h > before_h * 2.0,
        "wrapped row grows: {before_h} -> {after_h}"
    );
    assert_eq!(value["empty"]["width"].as_f64().unwrap(), before_w);
    assert_eq!(value["empty"]["height"].as_f64().unwrap(), 15.0);
}
