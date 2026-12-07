//! Pure Diamond Puzzle state machine. No DOM, no WASM, no I/O, no `unwrap`.
//!
//! `diapuzzle` v0.1 starts on a rectangular 10x10 field. Arbitrary shapes are intentionally
//! left as a future extension; `cells` are stored row-major.

pub const FIELD_COLS: usize = 10;
pub const FIELD_ROWS: usize = 10;
pub const BUFFER_SIZE: usize = 10;

pub const COLOR_WHITE: u8 = 0;
pub const COLOR_BLACK: u8 = 1;

pub type Color = u8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Gem {
    pub color: Color,
    /// `true` only when this gem is on a matching cell. Fixed gems cannot be moved.
    pub fixed: bool,
}

impl Gem {
    #[must_use]
    pub fn new(color: Color) -> Self {
        Self {
            color,
            fixed: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Cell {
    pub color: Color,
    pub gem: Option<Gem>,
}

impl Cell {
    #[must_use]
    pub fn new(color: Color) -> Self {
        Self { color, gem: None }
    }

    #[must_use]
    pub fn is_matching(&self) -> bool {
        self.gem.is_some_and(|gem| gem.color == self.color)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Selected {
    Field { row: usize, col: usize },
    Buffer { index: usize },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameState {
    cells: Vec<Cell>,
    buffer: Vec<Option<Gem>>,
    selected: Option<Selected>,
    width: usize,
    height: usize,
}

impl Default for GameState {
    fn default() -> Self {
        Self::new()
    }
}

impl GameState {
    /// v0.1: 10x10, top half white, bottom half black, full field, swapped start, empty buffer.
    /// `shuffled`/`no-one-on-own` initialization is implemented separately in `placement`.
    #[must_use]
    pub fn new() -> Self {
        Self::new_swapped()
    }

    #[must_use]
    pub fn new_empty() -> Self {
        let mut cells = Vec::with_capacity(FIELD_COLS * FIELD_ROWS);
        for row in 0..FIELD_ROWS {
            let color = if row < FIELD_ROWS / 2 {
                COLOR_WHITE
            } else {
                COLOR_BLACK
            };
            for _col in 0..FIELD_COLS {
                cells.push(Cell::new(color));
            }
        }
        Self {
            cells,
            buffer: vec![None; BUFFER_SIZE],
            selected: None,
            width: FIELD_COLS,
            height: FIELD_ROWS,
        }
    }

    /// Deterministic baseline: every stone is on the opposite color, so no stone is on its own cell.
    #[must_use]
    pub fn new_swapped() -> Self {
        let mut game = Self::new_empty();
        for cell in &mut game.cells {
            let opposite = if cell.color == COLOR_WHITE {
                COLOR_BLACK
            } else {
                COLOR_WHITE
            };
            cell.gem = Some(Gem::new(opposite));
        }
        game
    }

    #[must_use]
    pub fn width(&self) -> usize {
        self.width
    }

    #[must_use]
    pub fn height(&self) -> usize {
        self.height
    }

    #[must_use]
    pub fn cells(&self) -> &[Cell] {
        &self.cells
    }

    #[must_use]
    pub fn cell(&self, row: usize, col: usize) -> Option<Cell> {
        self.index(row, col)
            .and_then(|idx| self.cells.get(idx).copied())
    }

    #[must_use]
    pub fn new_shuffled(rng: impl FnMut() -> f64) -> Self {
        let mut game = Self::new_swapped();
        let _report = crate::placement::place_gems_shuffled(&mut game, rng);
        game
    }

    #[must_use]
    pub fn buffer(&self) -> &[Option<Gem>] {
        &self.buffer
    }

    #[must_use]
    pub fn selected(&self) -> Option<Selected> {
        self.selected
    }

    #[must_use]
    pub fn index(&self, row: usize, col: usize) -> Option<usize> {
        if row < self.height && col < self.width {
            Some(row * self.width + col)
        } else {
            None
        }
    }

    pub(crate) fn clear_gems(&mut self) {
        for cell in &mut self.cells {
            cell.gem = None;
        }
        self.buffer.fill(None);
        self.selected = None;
    }

    pub(crate) fn set_gem(&mut self, cell_idx: usize, gem: Option<Gem>) {
        if let Some(cell) = self.cells.get_mut(cell_idx) {
            cell.gem = gem;
        }
    }

    // ---------------- clicks ----------------

    pub fn handle_cell_click(&mut self, row: usize, col: usize) {
        let Some(idx) = self.index(row, col) else {
            return;
        };
        let cell = self.cells[idx];
        let clicked_gem = cell.gem;

        // fixed gems are no-op; out-of-bounds already returned
        if clicked_gem.is_some_and(|gem| gem.fixed) {
            return;
        }

        if let Some(selected) = self.selected {
            match selected {
                Selected::Field {
                    row: s_row,
                    col: s_col,
                } if s_row == row && s_col == col => {
                    self.selected = None;
                }
                Selected::Field {
                    row: s_row,
                    col: s_col,
                } => {
                    // target cell has gem -> can't move; but can switch selection to another movable gem
                    if cell.gem.is_some() {
                        if clicked_gem.is_some_and(|gem| !gem.fixed) {
                            self.selected = Some(Selected::Field { row, col });
                        }
                        return;
                    }
                    if self.try_move_field_to_field(s_row, s_col, row, col) {
                        return;
                    }
                    // move failed; try re-select source/target appropriately
                    if clicked_gem.is_some_and(|gem| !gem.fixed) {
                        self.selected = Some(Selected::Field { row, col });
                    }
                }
                Selected::Buffer { index } => {
                    // target cell has gem -> can't move
                    if cell.gem.is_some() {
                        if clicked_gem.is_some_and(|gem| !gem.fixed) {
                            self.selected = Some(Selected::Field { row, col });
                        }
                        return;
                    }
                    self.try_move_buffer_to_field(index, row, col);
                }
            }
        } else if clicked_gem.is_some_and(|gem| !gem.fixed) {
            self.selected = Some(Selected::Field { row, col });
        }
    }

    pub fn handle_buffer_click(&mut self, index: usize) {
        if index >= self.buffer.len() {
            return;
        }

        if let Some(selected) = self.selected {
            match selected {
                Selected::Field { row, col } => {
                    // `field -> buffer` requires empty target buffer cell
                    if self.try_move_field_to_buffer(row, col, index) {
                        return;
                    }
                }
                Selected::Buffer { index: s_idx } if s_idx == index => {
                    self.selected = None;
                    return;
                }
                Selected::Buffer { index: s_idx } => {
                    if self.try_move_buffer_to_buffer(s_idx, index) {
                        return;
                    }
                }
            }
        }

        // no selection, or move failed: select movable buffer gem
        if self.buffer[index].is_some() {
            self.selected = Some(Selected::Buffer { index });
        }
    }

    // ---------------- movement ----------------

    #[must_use]
    pub fn can_move_to_cell(&self, gem: Gem, row: usize, col: usize) -> bool {
        if gem.fixed {
            return false;
        }
        let Some(idx) = self.index(row, col) else {
            return false;
        };
        let cell = self.cells[idx];
        cell.gem.is_none() && cell.color == gem.color
    }

    #[must_use]
    pub fn can_move_to_buffer(&self, gem: Gem, buffer_index: usize) -> bool {
        !gem.fixed && buffer_index < self.buffer.len() && self.buffer[buffer_index].is_none()
    }

    fn try_move_field_to_field(
        &mut self,
        from_row: usize,
        from_col: usize,
        to_row: usize,
        to_col: usize,
    ) -> bool {
        let Some(from_idx) = self.index(from_row, from_col) else {
            return false;
        };
        let Some(to_idx) = self.index(to_row, to_col) else {
            return false;
        };

        let Some(gem) = self.cells[from_idx].gem else {
            return false;
        };
        if !self.can_move_to_cell(gem, to_row, to_col) {
            return false;
        }
        // target is empty matching cell; source occupied movable
        if self.cells[from_idx].gem.is_none() {
            return false;
        }

        self.cells[from_idx].gem = None;
        self.cells[to_idx].gem = Some(Gem {
            color: gem.color,
            fixed: true,
        });
        self.selected = None;
        true
    }

    fn try_move_buffer_to_field(&mut self, buffer_idx: usize, row: usize, col: usize) -> bool {
        let Some(gem) = self.buffer.get(buffer_idx).copied().flatten() else {
            return false;
        };
        let gem = Gem {
            color: gem.color,
            fixed: false,
        };
        if !self.can_move_to_cell(gem, row, col) {
            return false;
        }
        let Some(cell_idx) = self.index(row, col) else {
            return false;
        };

        self.buffer[buffer_idx] = None;
        self.cells[cell_idx].gem = Some(Gem {
            color: gem.color,
            fixed: true,
        });
        self.selected = None;
        true
    }

    fn try_move_field_to_buffer(&mut self, row: usize, col: usize, buffer_idx: usize) -> bool {
        let Some(cell_idx) = self.index(row, col) else {
            return false;
        };
        let Some(gem) = self.cells[cell_idx].gem else {
            self.selected = None;
            return false;
        };
        if !self.can_move_to_buffer(gem, buffer_idx) {
            return false;
        }

        self.cells[cell_idx].gem = None;
        self.buffer[buffer_idx] = Some(Gem {
            color: gem.color,
            fixed: false,
        });
        self.selected = None;
        true
    }

    fn try_move_buffer_to_buffer(&mut self, from_idx: usize, to_idx: usize) -> bool {
        if from_idx == to_idx || to_idx >= self.buffer.len() {
            return false;
        }
        let Some(gem) = self.buffer.get(from_idx).copied().flatten() else {
            return false;
        };
        if self.buffer[to_idx].is_some() {
            return false;
        }

        self.buffer[from_idx] = None;
        self.buffer[to_idx] = Some(Gem {
            color: gem.color,
            fixed: false,
        });
        self.selected = None;
        true
    }

    // ---------------- status ----------------

    #[must_use]
    pub fn total_gems(&self) -> usize {
        self.cells.iter().filter(|c| c.gem.is_some()).count()
            + self.buffer.iter().filter(|g| g.is_some()).count()
    }

    #[must_use]
    pub fn match_count(&self) -> usize {
        self.cells.iter().filter(|c| c.is_matching()).count()
    }

    /// Goal for v0.1: all gems on main field, every cell matching its gem, all fixed, buffer empty.
    #[must_use]
    pub fn is_solved(&self) -> bool {
        let total = self.total_gems();
        total == self.cells.len()
            && self.buffer.iter().all(Option::is_none)
            && self.cells.iter().all(|cell| {
                cell.gem
                    .is_some_and(|gem| gem.color == cell.color && gem.fixed)
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find_movable(game: &GameState) -> Option<(usize, usize, Gem)> {
        for row in 0..game.height() {
            for col in 0..game.width() {
                if let Some(cell) = game.cell(row, col)
                    && let Some(gem) = cell.gem
                    && !gem.fixed
                    && gem.color != cell.color
                {
                    return Some((row, col, gem));
                }
            }
        }
        None
    }

    fn find_empty_matching(game: &GameState, color: Color) -> Option<(usize, usize)> {
        for row in 0..game.height() {
            for col in 0..game.width() {
                if let Some(cell) = game.cell(row, col)
                    && cell.gem.is_none()
                    && cell.color == color
                {
                    return Some((row, col));
                }
            }
        }
        None
    }

    #[test]
    fn new_shuffled_full_no_one_on_own() {
        let g = GameState::new_shuffled(|| 0.5);
        assert_eq!(g.total_gems(), FIELD_COLS * FIELD_ROWS);
        assert_eq!(g.match_count(), 0); // v0.1 two-color equal-halves `min_mismatches == 0`
        assert!(g.cells().iter().all(|c| c.gem.is_some()));
    }

    #[test]
    fn start_field_shape_halves_and_buffer() {
        let g = GameState::new();
        assert_eq!(g.width(), FIELD_COLS);
        assert_eq!(g.height(), FIELD_ROWS);
        assert_eq!(g.cells().len(), FIELD_COLS * FIELD_ROWS);
        assert_eq!(g.buffer().len(), BUFFER_SIZE);
        assert!(g.buffer().iter().all(Option::is_none));
        assert_eq!(g.total_gems(), FIELD_COLS * FIELD_ROWS);

        // top half white, bottom half black
        assert_eq!(g.cell(0, 0).map(|c| c.color), Some(COLOR_WHITE));
        assert_eq!(
            g.cell(FIELD_ROWS / 2, 0).map(|c| c.color),
            Some(COLOR_BLACK)
        );
    }

    #[test]
    fn swapped_start_no_one_on_own_and_not_solved() {
        let g = GameState::new_swapped();
        assert_eq!(g.match_count(), 0);
        assert!(!g.is_solved());
        // counts preserved
        let white_gems = g
            .cells()
            .iter()
            .filter(|c| c.gem.is_some_and(|gem| gem.color == COLOR_WHITE))
            .count()
            + g.buffer()
                .iter()
                .filter(|g| g.is_some_and(|gem| gem.color == COLOR_WHITE))
                .count();
        assert_eq!(white_gems, FIELD_ROWS / 2 * FIELD_COLS);
    }

    #[test]
    fn click_nonfixed_movable_gem_selects_then_moves_to_empty_matching() {
        let mut g = GameState::new_empty();
        g.cells[0] = Cell {
            color: COLOR_WHITE,
            gem: Some(Gem::new(COLOR_BLACK)),
        };
        let tr = FIELD_ROWS / 2;
        let tc = 0;
        let Some(target_idx) = g.index(tr, tc) else {
            return;
        };
        g.cells[target_idx] = Cell::new(COLOR_BLACK);

        g.handle_cell_click(0, 0);
        assert_eq!(g.selected(), Some(Selected::Field { row: 0, col: 0 }));

        g.handle_cell_click(tr, tc);
        assert_eq!(g.selected(), None);
        assert!(g.cell(0, 0).is_some_and(|cell| cell.gem.is_none()));
        assert!(g.cell(tr, tc).is_some_and(|cell| {
            cell.gem
                .is_some_and(|gem| gem.color == COLOR_BLACK && gem.fixed)
        }));
    }

    #[test]
    fn cannot_move_to_wrong_color_or_nonempty() {
        let mut g = GameState::new_empty();
        // construct minimal scenario in first two cells (same row) + matching target elsewhere
        g.cells[0] = Cell {
            color: COLOR_WHITE,
            gem: Some(Gem::new(COLOR_BLACK)),
        };
        g.cells[1] = Cell {
            color: COLOR_WHITE,
            gem: Some(Gem::new(COLOR_WHITE)),
        };
        // black gem on white source; target white empty required for black
        g.handle_cell_click(0, 0);
        // no empty black matching here; can't move onto wrong color cell 1
        g.handle_cell_click(0, 1);
        assert!(g.cell(0, 0).is_some_and(|c| c.gem.is_some()));
        assert!(g.cell(0, 1).is_some_and(|c| c.gem.is_some()));
    }

    #[test]
    fn field_to_buffer_requires_empty_and_movable_then_buffer_to_field_locks() {
        let mut g = GameState::new_swapped();
        let Some((r, c, gem)) = find_movable(&g) else {
            return;
        };
        let color = gem.color;

        g.handle_cell_click(r, c);
        g.handle_buffer_click(0);
        assert!(g.buffer()[0].is_some_and(|b| b.color == color && !b.fixed));
        assert!(g.cell(r, c).is_some_and(|cell| cell.gem.is_none()));

        // select buffered gem
        g.handle_buffer_click(0);
        assert_eq!(g.selected(), Some(Selected::Buffer { index: 0 }));

        // need empty matching cell; free one by moving a gem out if needed
        if let Some((tr, tc)) = find_empty_matching(&g, color) {
            g.handle_cell_click(tr, tc);
            assert!(g.buffer()[0].is_none());
            assert!(
                g.cell(tr, tc)
                    .is_some_and(|cell| cell.gem.is_some_and(|gem| gem.fixed))
            );
            // fixed no-op
            let before = g.clone();
            g.handle_cell_click(tr, tc);
            assert_eq!(g, before);
        }
    }

    #[test]
    fn buffer_to_buffer_movable_not_locked() {
        let mut g = GameState::new_swapped();
        let Some((r, c, _)) = find_movable(&g) else {
            return;
        };
        g.handle_cell_click(r, c);
        g.handle_buffer_click(0);
        g.handle_buffer_click(0); // select
        g.handle_buffer_click(1); // move
        assert!(g.buffer()[0].is_none());
        assert!(g.buffer()[1].is_some_and(|gem| !gem.fixed));
    }

    #[test]
    fn out_of_bounds_noop_and_no_unwrap() {
        let mut g = GameState::new_swapped();
        let before = g.clone();
        g.handle_cell_click(999, 999);
        g.handle_buffer_click(999);
        assert_eq!(g, before);
        assert!(g.cell(999, 999).is_none());
        assert!(g.index(999, 999).is_none());
    }

    #[test]
    fn is_solved_requires_all_matching_fixed_and_buffer_empty() {
        let mut g = GameState::new_empty();
        for cell in &mut g.cells {
            cell.gem = Some(Gem {
                color: cell.color,
                fixed: true,
            });
        }
        assert!(g.is_solved());
        assert!(g.buffer().iter().all(Option::is_none));

        // break one
        let len = g.cells.len();
        if let Some(last) = g.cells.get_mut(len - 1) {
            last.gem = Some(Gem {
                color: COLOR_WHITE,
                fixed: true,
            });
        }
        assert!(!g.is_solved());
    }
}
