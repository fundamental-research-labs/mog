//! Office.js for a host that has its own JavaScript engine, such as a browser.
//!
//! The host evaluates [`OFFICE_JS`] in order in a scope whose `__mogApply` calls
//! [`OfficeHost::apply`], and scripts then use `Excel.run` as they do in the CLI.

use compute_api::Workbook;

use crate::host::Host;

/// The Office.js layer, in the order it must be evaluated.
pub const OFFICE_JS: &[&str] = &[
    include_str!("bootstrap.js"),
    include_str!("enums.js"),
    include_str!("format.js"),
    include_str!("tables.js"),
    include_str!("range_content.js"),
    include_str!("range_navigation.js"),
    include_str!("sort_filter.js"),
    include_str!("validation.js"),
    include_str!("worksheets.js"),
    include_str!("borders.js"),
    include_str!("names.js"),
    include_str!("table_collections.js"),
    include_str!("range_ops.js"),
    include_str!("freeze.js"),
    include_str!("comments.js"),
    include_str!("conditional.js"),
    include_str!("pivot.js"),
    include_str!("table_filters.js"),
    include_str!("range_queries.js"),
    include_str!("functions.js"),
];

/// One script's Office.js session on an open workbook.
pub struct OfficeHost(Host);

impl OfficeHost {
    pub fn new(workbook: Workbook) -> Self {
        Self(Host::new(workbook))
    }

    /// Run one `context.sync()` batch: operations in, results out, both JSON.
    pub fn apply(&self, operations: &str) -> String {
        self.0.apply_json(operations)
    }
}
