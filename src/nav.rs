//! Where the user is in the layout's folder tree: the open folder and the
//! selected tile. Pure state over a `&Layout`; drawing is in `tile_view.rs`.

use crate::layout::{Item, Layout};
use std::ops::Range;

pub const COLS: usize = 4;
pub const ROWS: usize = 3;
/// Tiles on one page.
pub const PER_PAGE: usize = COLS * ROWS;

/// Between the parts of the header path.
const SEPARATOR: &str = " › ";

#[derive(Clone, Copy, Debug)]
pub enum Dir {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Debug, Default)]
pub struct Nav {
    /// Index of the opened folder at each level, starting at the root.
    path: Vec<usize>,
    /// Index of the selected item in the open folder, over all its pages.
    selected: usize,
}

/// The items of the folder `path` leads to, if every step is a folder.
fn items_at<'a>(layout: &'a Layout, path: &[usize]) -> Option<&'a [Item]> {
    let mut items = layout.items.as_slice();
    for &index in path {
        match items.get(index)? {
            Item::Folder { items: inner, .. } => items = inner,
            _ => return None,
        }
    }
    Some(items)
}

/// The names of the folders along `path`, as far as it leads through folders.
fn folder_names<'a>(layout: &'a Layout, path: &[usize]) -> Vec<&'a str> {
    let mut items = layout.items.as_slice();
    let mut names = Vec::with_capacity(path.len());
    for &index in path {
        let Some(Item::Folder { name, items: inner, .. }) = items.get(index) else { break };
        names.push(name.as_str());
        items = inner;
    }
    names
}

impl Nav {
    /// The items of the open folder (all pages).
    pub fn current_items<'a>(&self, layout: &'a Layout) -> &'a [Item] {
        items_at(layout, &self.path).unwrap_or(&layout.items)
    }

    /// The layout title followed by the name of each opened folder.
    pub fn path_names<'a>(&self, layout: &'a Layout) -> Vec<&'a str> {
        let mut names = vec![layout.title.as_str()];
        names.extend(folder_names(layout, &self.path));
        names
    }

    /// The header path, e.g. `Home › Ground floor › Kitchen`.
    pub fn breadcrumb(&self, layout: &Layout) -> String {
        join_path(&self.path_names(layout))
    }

    pub fn selected(&self) -> usize {
        self.selected
    }

    /// Pages of the open folder; an empty folder still has one.
    pub fn page_count(&self, layout: &Layout) -> usize {
        self.current_items(layout).len().div_ceil(PER_PAGE).max(1)
    }

    /// The page the selection is on, counted from 0.
    pub fn page(&self) -> usize {
        self.selected / PER_PAGE
    }

    /// Indexes of the items on the current page.
    pub fn page_range(&self, layout: &Layout) -> Range<usize> {
        let len = self.current_items(layout).len();
        let start = (self.page() * PER_PAGE).min(len);
        start..(start + PER_PAGE).min(len)
    }

    /// Moves the selection by one tile. Left in the first column and Right in
    /// the last one change the page, staying in the same row where the other
    /// page has it. Moves that lead nowhere are ignored.
    pub fn move_dir(&mut self, layout: &Layout, dir: Dir) {
        let len = self.current_items(layout).len();
        if len == 0 {
            return;
        }
        let last = len - 1;
        let page_start = self.page() * PER_PAGE;
        let slot = self.selected - page_start;
        let (row, col) = (slot / COLS, slot % COLS);
        match dir {
            Dir::Up if row > 0 => self.selected -= COLS,
            // Onto a shorter last row: its last tile.
            Dir::Down if row + 1 < ROWS && page_start + (row + 1) * COLS <= last => {
                self.selected = (self.selected + COLS).min(last);
            }
            Dir::Left if col > 0 => self.selected -= 1,
            // Earlier pages are always full, so the tile exists.
            Dir::Left if page_start > 0 => self.selected -= 1 + COLS * (ROWS - 1),
            Dir::Right if col + 1 < COLS && self.selected < last => self.selected += 1,
            Dir::Right if col + 1 == COLS && page_start + PER_PAGE <= last => {
                self.selected = (page_start + PER_PAGE + row * COLS).min(last);
            }
            _ => {}
        }
    }

    /// Goes `delta` pages forward or back, keeping the position on the page
    /// where the new page has a tile there.
    pub fn page_by(&mut self, layout: &Layout, delta: isize) {
        let len = self.current_items(layout).len();
        let page = self.page().saturating_add_signed(delta).min(self.page_count(layout) - 1);
        if len > 0 && page != self.page() {
            self.selected = (page * PER_PAGE + self.selected % PER_PAGE).min(len - 1);
        }
    }

    /// A on the selected tile: opens a folder (and returns `None`), or
    /// returns the control, sensor or camera for the caller to act on.
    pub fn enter<'a>(&mut self, layout: &'a Layout) -> Option<&'a Item> {
        match self.current_items(layout).get(self.selected)? {
            Item::Folder { .. } => {
                self.path.push(self.selected);
                self.selected = 0;
                None
            }
            item => Some(item),
        }
    }

    /// B: returns to the parent folder with the folder that was open
    /// selected. `false` at the root, where there is nothing to go back to.
    pub fn back(&mut self) -> bool {
        match self.path.pop() {
            Some(index) => {
                self.selected = index;
                true
            }
            None => false,
        }
    }

    /// Follows a reload from `old` to `new`: stays in the open folder when
    /// `new` has the same folders at the same places along the path,
    /// otherwise returns to the root.
    pub fn retarget(&mut self, old: &Layout, new: &Layout) {
        let kept = items_at(new, &self.path).is_some()
            && folder_names(old, &self.path) == folder_names(new, &self.path);
        if !kept {
            *self = Nav::default();
        }
        self.selected = self.selected.min(self.current_items(new).len().saturating_sub(1));
    }
}

/// Joins path names the way the header shows them.
pub fn join_path(names: &[&str]) -> String {
    names.join(SEPARATOR)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout;
    use std::fs;

    fn fixture(name: &str) -> Layout {
        let path = format!("{}/layouts/valid/{name}", env!("CARGO_MANIFEST_DIR"));
        layout::parse(&fs::read_to_string(path).unwrap()).unwrap()
    }

    /// A root with `count` lights.
    fn lights(count: usize) -> Layout {
        let items: Vec<_> = (0..count)
            .map(|i| format!(r#"{{"type": "control", "entity": "light.lamp_{i}"}}"#))
            .collect();
        layout::parse(&format!(r#"{{"version": 1, "items": [{}]}}"#, items.join(","))).unwrap()
    }

    fn at(selected: usize) -> Nav {
        Nav { path: Vec::new(), selected }
    }

    /// The selection after `dir` from `selected`.
    fn moved(layout: &Layout, selected: usize, dir: Dir) -> usize {
        let mut nav = at(selected);
        nav.move_dir(layout, dir);
        nav.selected()
    }

    #[test]
    fn three_levels_down_with_a_and_back_up_with_b() {
        let layout = fixture("nested-8-deep.json");
        let mut nav = Nav::default();
        let paths = ["Home", "Home › Level 1", "Home › Level 1 › Level 2", "Home › Level 1 › Level 2 › Level 3"];

        assert_eq!(nav.breadcrumb(&layout), paths[0]);
        for path in &paths[1..] {
            assert!(nav.enter(&layout).is_none());
            assert_eq!(nav.breadcrumb(&layout), *path);
        }
        for path in paths[..3].iter().rev() {
            assert!(nav.back());
            assert_eq!(nav.breadcrumb(&layout), *path);
        }
        assert!(!nav.back());
        assert_eq!(nav.breadcrumb(&layout), "Home");
    }

    #[test]
    fn breadcrumb_starts_with_the_layout_title() {
        let layout = fixture("optional-fields.json");
        let mut nav = Nav::default();
        nav.enter(&layout);
        assert_eq!(nav.breadcrumb(&layout), "My house › Kitchen");
        assert_eq!(nav.path_names(&layout), ["My house", "Kitchen"]);
    }

    #[test]
    fn thirteen_items_are_twelve_on_page_1_and_one_on_page_2() {
        let layout = fixture("folder-13-items.json");
        let mut nav = Nav::default();
        assert_eq!(nav.page_count(&layout), 1);
        nav.enter(&layout);
        assert_eq!(nav.breadcrumb(&layout), "Home › Lights");
        assert_eq!(nav.current_items(&layout).len(), 13);

        assert_eq!((nav.page(), nav.page_count(&layout)), (0, 2));
        assert_eq!(nav.page_range(&layout), 0..12);
        nav.page_by(&layout, 1);
        assert_eq!((nav.page(), nav.page_count(&layout)), (1, 2));
        assert_eq!(nav.page_range(&layout), 12..13);
        assert_eq!(nav.selected(), 12);
    }

    #[test]
    fn page_by_keeps_the_position_and_stops_at_the_ends() {
        let layout = lights(30);
        let mut nav = at(7);
        nav.page_by(&layout, 1);
        assert_eq!(nav.selected(), 19);
        // The last page has 6 tiles; position 7 does not exist there.
        nav.page_by(&layout, 1);
        assert_eq!(nav.selected(), 29);
        nav.page_by(&layout, 1);
        assert_eq!(nav.selected(), 29);
        nav.page_by(&layout, -1);
        assert_eq!(nav.selected(), 17);
        nav.page_by(&layout, -1);
        nav.page_by(&layout, -1);
        assert_eq!(nav.selected(), 5);
    }

    #[test]
    fn moves_inside_the_grid() {
        let layout = lights(12);
        assert_eq!(moved(&layout, 5, Dir::Up), 1);
        assert_eq!(moved(&layout, 5, Dir::Down), 9);
        assert_eq!(moved(&layout, 5, Dir::Left), 4);
        assert_eq!(moved(&layout, 5, Dir::Right), 6);
        // The edges of a single page lead nowhere.
        assert_eq!(moved(&layout, 1, Dir::Up), 1);
        assert_eq!(moved(&layout, 9, Dir::Down), 9);
        assert_eq!(moved(&layout, 4, Dir::Left), 4);
        assert_eq!(moved(&layout, 7, Dir::Right), 7);
    }

    #[test]
    fn moves_onto_a_shorter_last_row() {
        // Rows: 0–3, 4–6.
        let layout = lights(7);
        assert_eq!(moved(&layout, 1, Dir::Down), 5);
        assert_eq!(moved(&layout, 3, Dir::Down), 6);
        assert_eq!(moved(&layout, 6, Dir::Right), 6);
        assert_eq!(moved(&layout, 5, Dir::Down), 5);
    }

    #[test]
    fn left_and_right_edges_change_page() {
        // Pages: 0–11, 12–23, 24–29 (rows 24–27 and 28–29).
        let layout = lights(30);
        // Right in the last column: first column of the next page, same row.
        assert_eq!(moved(&layout, 3, Dir::Right), 12);
        assert_eq!(moved(&layout, 7, Dir::Right), 16);
        assert_eq!(moved(&layout, 19, Dir::Right), 28);
        // ... clamped to the last tile where that row does not exist.
        assert_eq!(moved(&layout, 23, Dir::Right), 29);
        // Left in the first column: last column of the previous page, same row.
        assert_eq!(moved(&layout, 12, Dir::Left), 3);
        assert_eq!(moved(&layout, 28, Dir::Left), 19);
        assert_eq!(moved(&layout, 20, Dir::Left), 11);
        // No page before the first or after the last.
        assert_eq!(moved(&layout, 0, Dir::Left), 0);
        assert_eq!(moved(&layout, 27, Dir::Right), 27);
        // Up and Down never change page.
        assert_eq!(moved(&layout, 13, Dir::Up), 13);
        assert_eq!(moved(&layout, 9, Dir::Down), 9);
    }

    #[test]
    fn right_from_a_full_page_to_a_one_tile_page() {
        let layout = fixture("folder-13-items.json");
        let mut nav = Nav::default();
        nav.enter(&layout);
        for _ in 0..3 {
            nav.move_dir(&layout, Dir::Right);
        }
        nav.move_dir(&layout, Dir::Down);
        assert_eq!(nav.selected(), 7);
        nav.move_dir(&layout, Dir::Right);
        assert_eq!((nav.selected(), nav.page()), (12, 1));
        nav.move_dir(&layout, Dir::Left);
        assert_eq!((nav.selected(), nav.page()), (3, 0));
    }

    const TWO_ROOMS: &str = r#"{"version": 1, "items": [
        {"type": "control", "entity": "light.hall"},
        {"type": "folder", "name": "Kitchen", "items": [
            {"type": "sensor", "entity": "sensor.kitchen_co2"},
            {"type": "control", "entity": "light.kitchen"}
        ]},
        {"type": "folder", "name": "Attic", "items": []}
    ]}"#;

    #[test]
    fn back_selects_the_folder_that_was_open() {
        let layout = layout::parse(TWO_ROOMS).unwrap();
        let mut nav = Nav::default();
        nav.move_dir(&layout, Dir::Right);
        assert!(nav.enter(&layout).is_none());
        assert_eq!(nav.selected(), 0);
        nav.move_dir(&layout, Dir::Right);
        assert_eq!(nav.selected(), 1);
        assert!(nav.back());
        assert_eq!(nav.selected(), 1);
        assert_eq!(nav.breadcrumb(&layout), "Home");
    }

    #[test]
    fn back_at_the_root_is_false_and_changes_nothing() {
        let layout = layout::parse(TWO_ROOMS).unwrap();
        let mut nav = at(2);
        assert!(!nav.back());
        assert_eq!(nav.selected(), 2);
    }

    #[test]
    fn enter_returns_controls_and_sensors_without_moving() {
        let layout = layout::parse(TWO_ROOMS).unwrap();
        let mut nav = Nav::default();
        assert!(matches!(nav.enter(&layout), Some(Item::Control { entity, .. }) if entity == "light.hall"));
        assert_eq!(nav.breadcrumb(&layout), "Home");
        nav.move_dir(&layout, Dir::Right);
        nav.enter(&layout);
        assert!(matches!(nav.enter(&layout), Some(Item::Sensor { entity, .. }) if entity == "sensor.kitchen_co2"));
        assert_eq!(nav.breadcrumb(&layout), "Home › Kitchen");
    }

    #[test]
    fn empty_folder_opens_and_ignores_input() {
        let layout = layout::parse(TWO_ROOMS).unwrap();
        let mut nav = at(2);
        assert!(nav.enter(&layout).is_none());
        assert_eq!(nav.breadcrumb(&layout), "Home › Attic");
        assert!(nav.current_items(&layout).is_empty());
        assert_eq!((nav.page(), nav.page_count(&layout)), (0, 1));
        assert_eq!(nav.page_range(&layout), 0..0);

        for dir in [Dir::Up, Dir::Down, Dir::Left, Dir::Right] {
            nav.move_dir(&layout, dir);
        }
        nav.page_by(&layout, 1);
        assert!(nav.enter(&layout).is_none());
        assert_eq!(nav.breadcrumb(&layout), "Home › Attic");
        assert!(nav.back());
        assert_eq!(nav.selected(), 2);
    }

    #[test]
    fn reload_with_a_vanished_path_resets_to_the_root() {
        let old = fixture("nested-8-deep.json");
        let mut nav = Nav::default();
        for _ in 0..3 {
            nav.enter(&old);
        }
        // `example.json` has folders two levels deep only.
        let new = fixture("example.json");
        nav.retarget(&old, &new);
        assert_eq!(nav.breadcrumb(&new), "Home");
        assert_eq!(nav.selected(), 0);
        assert!(!nav.back());
    }

    #[test]
    fn reload_with_another_folder_at_the_same_place_resets_to_the_root() {
        let old = layout::parse(TWO_ROOMS).unwrap();
        let new = layout::parse(&TWO_ROOMS.replace("Kitchen", "Cellar")).unwrap();
        let mut nav = at(1);
        nav.enter(&old);
        nav.retarget(&old, &new);
        assert_eq!(nav.breadcrumb(&new), "Home");
    }

    #[test]
    fn reload_with_the_same_path_stays_and_clamps_the_selection() {
        let old = layout::parse(TWO_ROOMS).unwrap();
        let mut nav = at(1);
        nav.enter(&old);
        nav.move_dir(&old, Dir::Right);
        assert_eq!(nav.selected(), 1);

        // Same folders, but the kitchen lost its light.
        let new = layout::parse(&TWO_ROOMS.replace(
            r#",
            {"type": "control", "entity": "light.kitchen"}"#,
            "",
        ))
        .unwrap();
        assert_eq!(new.items.len(), 3);
        nav.retarget(&old, &new);
        assert_eq!(nav.breadcrumb(&new), "Home › Kitchen");
        assert_eq!(nav.current_items(&new).len(), 1);
        assert_eq!(nav.selected(), 0);
    }
}
