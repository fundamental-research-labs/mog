use domain_types::CellData;
use rustc_hash::FxHashMap;

/// The cells of a sheet by position. Those with an identity arrive in row order; those that ranges,
/// spills, merges and pivot tables add join them at the end.
#[derive(Default)]
pub(super) struct SheetCells {
    positions: Vec<(u32, u32)>,
    cells: Vec<CellData>,
    added: Vec<CellData>,
    added_at: FxHashMap<(u32, u32), usize>,
}

impl SheetCells {
    pub(super) fn reserve(&mut self, cells: usize) {
        self.positions.reserve(cells);
        self.cells.reserve(cells);
    }

    /// Add a cell after every one appended so far. A later one at the same position replaces it.
    pub(super) fn append(&mut self, at: (u32, u32), cell: CellData) {
        debug_assert!(self.positions.last().is_none_or(|last| *last <= at));
        if self.positions.last() == Some(&at) {
            self.positions.pop();
            self.cells.pop();
        }
        self.positions.push(at);
        self.cells.push(cell);
    }

    pub(super) fn get_mut(&mut self, at: &(u32, u32)) -> Option<&mut CellData> {
        match self.positions.binary_search(at) {
            Ok(index) => self.cells.get_mut(index),
            Err(_) => self.added.get_mut(*self.added_at.get(at)?),
        }
    }

    pub(super) fn insert(&mut self, at: (u32, u32), cell: CellData) {
        match self.get_mut(&at) {
            Some(existing) => *existing = cell,
            None => {
                self.added_at.insert(at, self.added.len());
                self.added.push(cell);
            }
        }
    }

    pub(super) fn into_rows(self) -> Vec<CellData> {
        if self.added.is_empty() {
            return self.cells;
        }
        let position = |cell: &CellData| (cell.row, cell.col);
        let mut added = self.added;
        // Ranges add their cells row by row, so they are usually in order already.
        if !added.is_sorted_by_key(position) {
            added.sort_by_cached_key(position);
        }
        let mut cells = Vec::with_capacity(self.cells.len() + added.len());
        let mut added = added.into_iter().peekable();
        for cell in self.cells {
            while let Some(earlier) = added.next_if(|next| position(next) < position(&cell)) {
                cells.push(earlier);
            }
            cells.push(cell);
        }
        cells.extend(added);
        cells
    }
}
