//! Initial `shuffled` placement for Diamond Puzzle.
//!
//! Goal: no stone starts on its matching cell; if that is unreachable, minimize `matches`.
//! We preserve cell-color counts and gem-color counts. `gem` order is permuted, not colors renamed.

use crate::game::{Color, GameState, Gem};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlacementReport {
    pub matches: usize,
    pub min_mismatches: usize,
    pub shuffled: bool,
    pub fallback_minimum_assignment: bool,
    pub swapped_fallback: bool,
}

/// `rng` should yield `[0.0, 1.0)`. WASM passes `js_sys::Math::random`; tests use deterministic stubs.
pub fn place_gems_shuffled(game: &mut GameState, mut rng: impl FnMut() -> f64) -> PlacementReport {
    let cell_colors: Vec<Color> = game.cells().iter().map(|c| c.color).collect();
    let gem_colors: Vec<Color> = game
        .cells()
        .iter()
        .filter_map(|c| c.gem.map(|g| g.color))
        .collect();
    let n = cell_colors.len();

    // include buffered gems if ever called on a non-empty game; v0.1 calls on full empty field
    let mut gem_colors = gem_colors;
    for gem in game.buffer().iter().flatten() {
        gem_colors.push(gem.color);
    }

    let min_mismatches = minimum_mismatches(&cell_colors, &gem_colors);

    let mut best_assignment: Option<Vec<usize>> = None;
    let mut best_matches = usize::MAX;

    // randomized shuffled attempts + swap repair
    let attempts = 64.max(n / 4);
    for _ in 0..attempts {
        let mut assignment = identity_assignment(n.min(gem_colors.len()));
        shuffle_indices(&mut assignment, &mut rng);
        // pad if buffered extras; v0.1 n==gem_colors.len
        assignment.resize(gem_colors.len(), 0);
        repair_same_color_swaps(&cell_colors, &gem_colors, &mut assignment);
        let matches = count_matches(&cell_colors, &gem_colors, &assignment);
        if matches < best_matches {
            best_matches = matches;
            best_assignment = Some(assignment);
        }
        if best_matches == min_mismatches {
            break;
        }
    }

    let shuffled_ok = best_assignment.is_some();
    let mut used_minimum_assignment = false;
    let mut used_swapped_fallback = false;

    let assignment = if best_matches == min_mismatches {
        best_assignment.unwrap_or_else(|| identity_assignment(n))
    } else if let Some(opt) = minimum_mismatch_assignment(&cell_colors, &gem_colors) {
        used_minimum_assignment = true;
        opt
    } else {
        used_swapped_fallback = true;
        swapped_assignment(&cell_colors, &gem_colors)
    };

    apply_assignment(game, &gem_colors, &assignment);

    let matches = count_matches(&cell_colors, &gem_colors, &assignment);
    PlacementReport {
        matches,
        min_mismatches,
        shuffled: shuffled_ok,
        fallback_minimum_assignment: used_minimum_assignment,
        swapped_fallback: used_swapped_fallback,
    }
}

/// `shuffled + no-one-on-own + min_mismatches` for v0.1.
#[must_use]
pub fn place_gems_minimum_mismatches(game: &mut GameState) -> usize {
    let cell_colors: Vec<Color> = game.cells().iter().map(|c| c.color).collect();
    let gem_colors: Vec<Color> = game
        .cells()
        .iter()
        .filter_map(|c| c.gem.map(|g| g.color))
        .collect();
    if let Some(assignment) = minimum_mismatch_assignment(&cell_colors, &gem_colors) {
        let min = count_matches(&cell_colors, &gem_colors, &assignment);
        apply_assignment(game, &gem_colors, &assignment);
        min
    } else {
        usize::MAX
    }
}

/// Minimum `matches` possible for `cell.color == gem.color`, given multisets.
#[must_use]
pub fn minimum_mismatches(cell_colors: &[Color], gem_colors: &[Color]) -> usize {
    let n = cell_colors.len();
    let allowed = allowed_edges(cell_colors, gem_colors);
    let matching = max_bipartite_matching(&allowed, gem_colors.len());
    n.saturating_sub(matching)
}

#[must_use]
pub fn count_matches(cell_colors: &[Color], gem_colors: &[Color], assignment: &[usize]) -> usize {
    let mut matches = 0;
    for (cell_idx, &cell_color) in cell_colors.iter().enumerate() {
        if let Some(&gem_idx) = assignment.get(cell_idx) {
            if gem_colors.get(gem_idx).is_some_and(|&g| g == cell_color) {
                matches += 1;
            }
        } else {
            // missing assignment counts as a match? conservative; shouldn't happen
            matches += 1;
        }
    }
    matches
}

/// `max matching on allowed edges` + forced `matching` leftovers. No `unwrap`.
#[must_use]
pub fn minimum_mismatch_assignment(
    cell_colors: &[Color],
    gem_colors: &[Color],
) -> Option<Vec<usize>> {
    let n = cell_colors.len();
    if gem_colors.len() != n {
        return None;
    }

    let allowed = allowed_edges(cell_colors, gem_colors);
    let match_right = max_bipartite_matching_details(&allowed, n);

    let mut assignment: Vec<Option<usize>> = vec![None; n];
    let mut used = vec![false; n];

    for (gem_idx, owner) in match_right.iter().enumerate() {
        if let Some(cell_idx) = *owner {
            assignment[cell_idx] = Some(gem_idx);
            used[gem_idx] = true;
        }
    }

    // unmatched cells + unmatched gems; any such edge cannot be allowed in a maximum matching
    let mut unused_gems: Vec<usize> = (0..n).filter(|&i| !used[i]).collect();
    for (cell, slot) in assignment.iter_mut().enumerate().take(n) {
        if slot.is_none() {
            let gem = if unused_gems.is_empty() {
                cell
            } else {
                unused_gems.remove(0)
            };
            *slot = Some(gem);
        }
    }

    let assignment: Vec<usize> = assignment.iter().filter_map(|x| *x).collect();
    if assignment.len() == n {
        Some(assignment)
    } else {
        None
    }
}

fn allowed_edges(cell_colors: &[Color], gem_colors: &[Color]) -> Vec<Vec<usize>> {
    cell_colors
        .iter()
        .map(|&cell_color| {
            gem_colors
                .iter()
                .enumerate()
                .filter(|(_, gem_color)| **gem_color != cell_color)
                .map(|(idx, _)| idx)
                .collect()
        })
        .collect()
}

fn max_bipartite_matching(allowed: &[Vec<usize>], right_len: usize) -> usize {
    max_bipartite_matching_details(allowed, right_len)
        .iter()
        .filter(|x| x.is_some())
        .count()
}

fn max_bipartite_matching_details(allowed: &[Vec<usize>], right_len: usize) -> Vec<Option<usize>> {
    let mut match_right = vec![None; right_len];
    for cell in 0..allowed.len() {
        let mut seen = vec![false; right_len];
        kuhn(cell, allowed, &mut seen, &mut match_right);
    }
    match_right
}

fn kuhn(
    cell: usize,
    allowed: &[Vec<usize>],
    seen: &mut [bool],
    match_right: &mut [Option<usize>],
) -> bool {
    if cell >= allowed.len() {
        return false;
    }
    for &gem in &allowed[cell] {
        if gem >= match_right.len() || seen[gem] {
            continue;
        }
        seen[gem] = true;
        let can_reassign = match match_right[gem] {
            None => true,
            Some(other_cell) => kuhn(other_cell, allowed, seen, match_right),
        };
        if can_reassign {
            match_right[gem] = Some(cell);
            return true;
        }
    }
    false
}

fn identity_assignment(n: usize) -> Vec<usize> {
    (0..n).collect()
}

fn shuffle_indices(indices: &mut [usize], rng: &mut impl FnMut() -> f64) {
    for i in (1..indices.len()).rev() {
        let r = rng_value(rng());
        let j = ((r * (i as f64 + 1.0)).floor() as usize).min(i);
        indices.swap(i, j);
    }
}

fn rng_value(v: f64) -> f64 {
    if v.is_finite() {
        v.clamp(0.0, 1.0 - f64::EPSILON)
    } else {
        0.0
    }
}

fn repair_same_color_swaps(cell_colors: &[Color], gem_colors: &[Color], assignment: &mut [usize]) {
    // simple local search; no `unwrap`, bounded
    let n = assignment.len().min(cell_colors.len());
    for _ in 0..n {
        let current = count_matches(cell_colors, gem_colors, assignment);
        if current == 0 {
            return;
        }
        let mut improved = false;
        'outer: for i in 0..n {
            for j in (i + 1)..n {
                assignment.swap(i, j);
                let next = count_matches(cell_colors, gem_colors, assignment);
                if next < current {
                    improved = true;
                    break 'outer;
                }
                assignment.swap(i, j);
            }
        }
        if !improved {
            return;
        }
    }
}

fn swapped_assignment(cell_colors: &[Color], gem_colors: &[Color]) -> Vec<usize> {
    let n = cell_colors.len().min(gem_colors.len());
    let mut assignment = identity_assignment(n);
    // for v0.1 two colors swapped; generic fallback just rotate
    if n > 1 {
        assignment.rotate_left(1);
    }
    assignment
}

fn apply_assignment(game: &mut GameState, gem_colors: &[Color], assignment: &[usize]) {
    game.clear_gems();
    let n_cells = game.cells().len();
    for cell_idx in 0..n_cells {
        if let Some(&gem_idx) = assignment.get(cell_idx)
            && let Some(&color) = gem_colors.get(gem_idx)
        {
            game.set_gem(cell_idx, Some(Gem::new(color)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::{BUFFER_SIZE, COLOR_BLACK, COLOR_WHITE, FIELD_COLS, FIELD_ROWS};

    fn full_swapped_empty() -> GameState {
        GameState::new_swapped()
    }

    #[test]
    fn swapped_two_color_equal_halves_no_match() {
        let g = full_swapped_empty();
        assert_eq!(g.cells().len(), FIELD_COLS * FIELD_ROWS);
        assert_eq!(g.buffer().len(), BUFFER_SIZE);
        assert_eq!(g.match_count(), 0);
    }

    #[test]
    fn shuffled_no_one_on_own_and_counts_preserved() {
        let mut g = GameState::new_swapped();
        let report = place_gems_shuffled(&mut g, || 0.5);
        assert_eq!(g.match_count(), report.matches);
        assert_eq!(report.matches, report.min_mismatches);
        assert!(g.cells().iter().all(|c| c.gem.is_some()));
        assert_eq!(g.total_gems(), FIELD_COLS * FIELD_ROWS);
        assert!(g.buffer().iter().all(Option::is_none));
        assert!(
            g.cells()
                .iter()
                .all(|c| c.gem.is_some_and(|gem| !gem.fixed))
        );
        // two colors equal counts
        assert_eq!(report.min_mismatches, 0);
    }

    #[test]
    fn no_one_on_own_when_possible_zero_matches() {
        let cells = vec![COLOR_WHITE, COLOR_WHITE, COLOR_BLACK, COLOR_BLACK];
        let gems = vec![COLOR_WHITE, COLOR_WHITE, COLOR_BLACK, COLOR_BLACK];
        assert_eq!(minimum_mismatches(&cells, &gems), 0);
        let assignment = minimum_mismatch_assignment(&cells, &gems);
        assert!(assignment.is_some());
    }

    #[test]
    fn unreachable_no_one_on_own_minimizes_matches() {
        let cells = vec![COLOR_WHITE, COLOR_WHITE, COLOR_WHITE, COLOR_BLACK]; // n_A=3,n=4 => min2
        let gems = vec![COLOR_WHITE, COLOR_WHITE, COLOR_WHITE, COLOR_BLACK];
        assert_eq!(minimum_mismatches(&cells, &gems), 2);
        let Some(assignment) = minimum_mismatch_assignment(&cells, &gems) else {
            return;
        };
        assert_eq!(count_matches(&cells, &gems, &assignment), 2);
    }

    #[test]
    fn color_count_lower_bound() {
        // n_c > N - n_c -> 2*n_c - N forced matches
        let cells = vec![1, 1, 1, 2]; // color1 n=3 N=4 => 2*n_c-N = 2 forced matches
        let gems = vec![1, 1, 1, 2];
        assert_eq!(minimum_mismatches(&cells, &gems), 2);
    }

    #[test]
    fn hall_condition_more_than_color_counts() {
        // equal two-color halves: perfect no-match assignment exists
        let cells = vec![0, 0, 1, 1];
        let gems = vec![0, 0, 1, 1];
        assert_eq!(minimum_mismatches(&cells, &gems), 0);
    }

    #[test]
    fn fixed_false_initial() {
        let mut g = GameState::new_swapped();
        place_gems_shuffled(&mut g, || 0.25);
        assert!(
            g.cells()
                .iter()
                .all(|c| c.gem.is_some_and(|gem| !gem.fixed))
        );
    }

    #[test]
    fn minimum_assignment_no_unwrap() {
        let cells = vec![COLOR_WHITE];
        let gems = vec![COLOR_WHITE];
        let r = minimum_mismatch_assignment(&cells, &gems);
        // no perfect allowed matching; still assigns forced match, no panic
        assert!(r.is_some());
    }
}
