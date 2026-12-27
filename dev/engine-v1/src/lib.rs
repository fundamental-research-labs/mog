//! WASM binding layer for compute-core.
//!
//! All bindings are auto-generated from `#[bridge::api]` annotations on
//! `ComputeService` (engine methods), the stateless bridge types in
//! `bridge_pure.rs`, and the `ClockBridge` clock descriptor.

use wasm_bindgen::prelude::*;

// Re-export the clean Rust API facade for downstream consumers.
// Binding crates (PyO3, CLI) should use compute_api directly instead of
// the FFI-shaped bridge surface below.
pub use compute_api;

/// Initialize the WASM module — sets the panic hook and tracing subscriber.
/// Called automatically by the generated WASM glue code on module init.
#[wasm_bindgen(start)]
pub fn wasm_start() {
    console_error_panic_hook::set_once();

    // Route tracing spans/events to browser console (console.log/warn/error).
    // Do not attach a fmt timer here. Any formatter path that reaches
    // `std::time::SystemTime::now()` traps on wasm32-unknown-unknown, and the
    // browser console already records event time for interactive debugging.
    use tracing_subscriber::prelude::*;
    let fmt_layer = tracing_subscriber::fmt::layer()
        .with_ansi(false)
        .without_time()
        .with_writer(tracing_web::MakeWebConsoleWriter::new());
    tracing_subscriber::registry().with(fmt_layer).init();
}

// Import stateless bridge types so generated pure methods can call Type::method().
use compute_core::bridge_pure::{
    CfBridge, ChartBridge, ClockBridge, FormatBridge, PivotBridge, SchemaBridge, TableBridge,
    VersioningBridge,
};
// Import ComputeService + Dispatch for the generated lifecycle and engine methods.
use compute_api::ComputeService;

// Import types used in engine method signatures (bare identifiers in descriptors).
// The generated module uses `use super::*;` so these must be in scope here.
// Not all types are used by every descriptor target, so allow unused.
#[allow(unused_imports)]
use cell_types::*;
#[allow(unused_imports)]
use compute_core::engine_types::*;
#[allow(unused_imports)]
use compute_core::engine_types::{bindings, cell_ops, sparklines};
#[allow(unused_imports)]
use formula_types::*;
#[allow(unused_imports)]
use snapshot_types::*;
#[allow(unused_imports)]
use value_types::*;
// Table bridge types: bare names used in generated TableBridge descriptors.
// Includes Slicer/SlicerCache/TableColumn (used by engine descriptors) and additional
// types needed by TableBridge pure function descriptors.
#[allow(unused_imports)]
use compute_table::types::{
    DynamicFilter, FilterCriteria, FilterDropdownData, RowVisibility, Slicer, SlicerCache,
    SlicerSortOrder, SortSpec, Table, TableBoolOption, TableCellFormat, TableColumn, TableRange,
    TableStructureChange, TableStyleDef, TableTopBottomFilter,
};
// Chart bridge types: bare names used in generated ChartBridge descriptors.
#[allow(unused_imports)]
use compute_stats::{Point, RegressionMethod, RegressionOutput};
// CF bridge types: used in generated CfBridge descriptors.
#[allow(unused_imports)]
use compute_cf::types::{CFColorScale, CFDataBar, CFIconSetName};
// XLSX parser bridge type: merged into compute-core WASM module.
#[allow(unused_imports)]
use xlsx_api::bridge::XlsxParser;

// ---------------------------------------------------------------------------
// Generated bindings (~200+ functions)
// ---------------------------------------------------------------------------

bridge_wasm::generate!(
    compute_api::__bridge_descriptor_ComputeService_service_lifecycle,
    compute_api::__bridge_descriptor_ComputeService_core,
    compute_api::__bridge_descriptor_ComputeService_core_cells,
    compute_api::__bridge_descriptor_ComputeService_core_undo,
    compute_api::__bridge_descriptor_ComputeService_core_theme,
    compute_api::__bridge_descriptor_ComputeService_viewport,
    compute_api::__bridge_descriptor_ComputeService_tables,
    compute_api::__bridge_descriptor_ComputeService_features,
    compute_api::__bridge_descriptor_ComputeService_formatting,
    compute_api::__bridge_descriptor_ComputeService_structural,
    compute_api::__bridge_descriptor_ComputeService_queries,
    compute_api::__bridge_descriptor_ComputeService_cell_semantics,
    compute_api::__bridge_descriptor_ComputeService_search,
    compute_api::__bridge_descriptor_ComputeService_atomics,
    compute_api::__bridge_descriptor_ComputeService_layout,
    compute_api::__bridge_descriptor_ComputeService_objects,
    compute_api::__bridge_descriptor_ComputeService_objects_annotations,
    compute_api::__bridge_descriptor_ComputeService_objects_comments,
    compute_api::__bridge_descriptor_ComputeService_objects_floating,
    compute_api::__bridge_descriptor_ComputeService_objects_groups,
    compute_api::__bridge_descriptor_ComputeService_objects_hyperlinks,
    compute_api::__bridge_descriptor_ComputeService_objects_pivots,
    compute_api::__bridge_descriptor_ComputeService_objects_z_order,
    compute_api::__bridge_descriptor_ComputeService_delegations,
    compute_api::__bridge_descriptor_ComputeService_viewport_registry,
    compute_api::__bridge_descriptor_ComputeService_export,
    compute_api::__bridge_descriptor_ComputeService_styles,
    compute_api::__bridge_descriptor_ComputeService_screenshot,
    compute_core::__bridge_descriptor_PivotBridge_pivot,
    compute_core::__bridge_descriptor_TableBridge_table,
    compute_core::__bridge_descriptor_ChartBridge_chart,
    compute_core::__bridge_descriptor_FormatBridge_format,
    compute_core::__bridge_descriptor_SchemaBridge_schema_utils,
    compute_core::__bridge_descriptor_CfBridge_cf_presets,
    compute_core::__bridge_descriptor_ClockBridge_clock,
    compute_core::__bridge_descriptor_VersioningBridge_versioning,
    xlsx_api::__bridge_descriptor_XlsxParser_0,
);

// ---------------------------------------------------------------------------
// Office.js on an open document
// ---------------------------------------------------------------------------

std::thread_local! {
    static OFFICE: std::cell::RefCell<std::collections::HashMap<u32, mog::OfficeHost>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
    static NEXT_OFFICE: std::cell::Cell<u32> = const { std::cell::Cell::new(1) };
}

/// The scripts that make `Excel.run`, in the order they are evaluated.
#[wasm_bindgen]
pub fn office_scripts() -> Vec<String> {
    mog::OFFICE_JS.iter().map(|script| script.to_string()).collect()
}

/// Start an Office.js session on the document the app has open. It shares that document's
/// engine, so what a script writes is what the grid shows once it re-reads the cells.
#[wasm_bindgen]
pub fn office_open(doc_id: &str) -> Result<u32, JsError> {
    let workbook = __REGISTRY_COMPUTESERVICE.with(|open| {
        open.borrow()
            .get(doc_id)
            .map(ComputeService::workbook)
            .ok_or_else(|| JsError::new(&format!("instance not found: {doc_id}")))
    })?;
    let id = NEXT_OFFICE.replace(NEXT_OFFICE.get() + 1);
    OFFICE.with(|sessions| sessions.borrow_mut().insert(id, mog::OfficeHost::new(workbook)));
    Ok(id)
}

/// Run one `context.sync()` batch.
#[wasm_bindgen]
pub fn office_apply(session: u32, operations: &str) -> Result<String, JsError> {
    OFFICE.with(|sessions| {
        sessions
            .borrow()
            .get(&session)
            .map(|host| host.apply(operations))
            .ok_or_else(|| JsError::new("This Office.js session is closed."))
    })
}

#[wasm_bindgen]
pub fn office_close(session: u32) {
    OFFICE.with(|sessions| sessions.borrow_mut().remove(&session));
}
