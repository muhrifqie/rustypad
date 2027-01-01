//! Selecting a block: the same columns of many lines, straight down also where a line is too short for them. The editor
//! knows only places in the text, so what lies past a line's end is kept here, and filled with spaces once written in.

use std::ops::Range;

use gpui_kit::component::input::{EditorState, Rope, RopeExt as _};
use gpui_kit::*;
use unicode_width::UnicodeWidthChar as _;

const TAB: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    pub row: usize,
    pub col: usize,
}

/// Runs from `anchor` to `head`, where the caret is.
#[derive(Clone, Debug)]
pub struct Block {
    pub anchor: Cell,
    pub head: Cell,
    /// The editor's selections it gave: once they differ, something else was selected and the block is over.
    set: Vec<(Range<usize>, bool)>,
}

/// A change of whole lines, and where each line's caret goes.
pub struct BlockEdit {
    pub range: Range<usize>,
    pub text: String,
    pub carets: Vec<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Erase {
    Selected,
    Back,
    Forward,
}

impl Block {
    pub fn select(anchor: Cell, head: Cell, s: &mut EditorState, cx: &mut Context<EditorState>) -> Self {
        let mut block = Self { anchor, head, set: Vec::new() };
        let text = s.text().clone();
        let (cols, rows) = (block.cols(), block.rows());
        let others = rows.filter(|row| *row != head.row);
        let ranges = std::iter::once(head.row).chain(others).map(|row| {
            let (line, start) = (text.slice_line(row).to_string(), text.line_start_offset(row));
            (start + byte_at(&line, cols.start).0..start + byte_at(&line, cols.end).0, head.col < anchor.col)
        });
        s.set_selections(ranges.collect(), cx);
        block.set = s.selections();
        block
    }

    pub fn is_current(&self, s: &EditorState) -> bool {
        s.selections() == self.set
    }

    pub fn rows(&self) -> Range<usize> {
        self.anchor.row.min(self.head.row)..self.anchor.row.max(self.head.row) + 1
    }

    pub fn cols(&self) -> Range<usize> {
        self.anchor.col.min(self.head.col)..self.anchor.col.max(self.head.col)
    }

    /// Some line ends before the block starts.
    pub fn has_short_lines(&self, text: &Rope) -> bool {
        self.rows().any(|row| width(&text.slice_line(row).to_string()) < self.cols().start)
    }

    /// Writes `new(line number in the block)` over the block.
    pub fn write(&self, text: &Rope, new: impl Fn(usize) -> String) -> BlockEdit {
        self.rewrite(text, self.cols(), new)
    }

    /// The change, and the column the block shrinks to.
    pub fn erase(&self, text: &Rope, what: Erase) -> (BlockEdit, usize) {
        let cols = self.cols();
        let cols = match what {
            Erase::Back if cols.is_empty() => cols.start.saturating_sub(1)..cols.start,
            Erase::Forward if cols.is_empty() => cols.start..cols.start + 1,
            _ => cols,
        };
        (self.rewrite(text, cols.clone(), |_| String::new()), cols.start)
    }

    fn rewrite(&self, text: &Rope, cols: Range<usize>, new: impl Fn(usize) -> String) -> BlockEdit {
        let rows = self.rows();
        let range = text.line_start_offset(rows.start)..text.line_end_offset(rows.end - 1);
        let (mut out, mut carets) = (String::new(), Vec::new());
        for (i, row) in rows.enumerate() {
            if i > 0 {
                out.push('\n');
            }
            let (line, new) = (text.slice_line(row).to_string(), new(i));
            let (from, to) = (byte_at(&line, cols.start).0, byte_at(&line, cols.end).0);
            out.push_str(&line[..from]);
            if !new.is_empty() {
                out.extend(std::iter::repeat_n(' ', cols.start.saturating_sub(width(&line))));
                out.push_str(&new);
            }
            carets.push(range.start + out.len());
            out.push_str(&line[to..]);
        }
        BlockEdit { range, text: out, carets }
    }

    pub fn copy(&self, text: &Rope) -> String {
        let cols = self.cols();
        let lines = self.rows().map(|row| {
            let line = text.slice_line(row).to_string();
            line[byte_at(&line, cols.start).0..byte_at(&line, cols.end).0].to_string()
        });
        lines.collect::<Vec<_>>().join("\n")
    }
}

/// The block the editor's carets already stand in, such as after typing in one; else the main selection's two ends.
pub fn ends(s: &EditorState) -> (Cell, Cell) {
    let text = s.text();
    let cells = |(r, reversed): &(Range<usize>, bool)| {
        let (a, h) = (cell_of(text, r.start), cell_of(text, r.end));
        if *reversed { (h, a) } else { (a, h) }
    };
    let all = s.selections();
    let (anchor, head) = cells(&all[0]);
    let mut rows = vec![head.row];
    for (a, h) in all[1..].iter().map(cells) {
        if a.row != h.row || (a.col, h.col) != (anchor.col, head.col) {
            return (anchor, head);
        }
        rows.push(h.row);
    }
    let (first, last) = (*rows.iter().min().unwrap_or(&0), *rows.iter().max().unwrap_or(&0));
    if all.len() == 1 || last - first + 1 != all.len() || (head.row != first && head.row != last) {
        return (anchor, head);
    }
    (Cell { row: if head.row == first { last } else { first }, ..anchor }, head)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Left,
    Right,
    WordLeft,
    WordRight,
    Home,
    End,
}

/// Where a caret at byte `at` of the line goes. It never leaves the line.
pub fn step(line: &str, at: usize, step: Step) -> usize {
    let word = |c: &char| c.is_alphanumeric() || *c == '_';
    let (before, after) = line.split_at(at);
    let len = |c: char| c.len_utf8();
    match step {
        Step::Left => at - before.chars().next_back().map_or(0, len),
        Step::Right => at + after.chars().next().map_or(0, len),
        Step::WordLeft => before.trim_end_matches(|c| !word(&c)).trim_end_matches(|c| word(&c)).len(),
        Step::WordRight => line.len() - after.trim_start_matches(|c| !word(&c)).trim_start_matches(|c| word(&c)).len(),
        Step::Home => 0,
        Step::End => line.len(),
    }
}

pub fn cell_of(text: &Rope, offset: usize) -> Cell {
    let row = text.offset_to_point(offset).row;
    let line = text.slice_line(row).to_string();
    Cell { row, col: width(&line[..(offset - text.line_start_offset(row)).min(line.len())]) }
}

pub fn width(line: &str) -> usize {
    byte_at(line, usize::MAX).1
}

/// The last place at or before column `col`: its byte and the column it really has.
fn byte_at(line: &str, col: usize) -> (usize, usize) {
    let mut at = 0;
    for (i, c) in line.char_indices() {
        let next = at + if c == '\t' { TAB - at % TAB } else { c.width().unwrap_or(0) };
        if next > col {
            return (i, at);
        }
        at = next;
    }
    (line.len(), at)
}

#[cfg(test)]
mod tests {
    // (not a glob: gpui's own `test` macro would shadow the built-in one)
    use super::{Block, BlockEdit, Cell, Erase, Rope, byte_at, width};

    fn block(anchor: (usize, usize), head: (usize, usize)) -> Block {
        Block { anchor: Cell { row: anchor.0, col: anchor.1 }, head: Cell { row: head.0, col: head.1 }, set: Vec::new() }
    }

    fn done(text: &str, e: &BlockEdit) -> String {
        format!("{}{}{}", &text[..e.range.start], e.text, &text[e.range.end..])
    }

    #[test]
    fn short_lines_are_filled_up_when_written_in() {
        let text = "panjang\na\n\nempat";
        let e = block((3, 4), (0, 4)).write(&Rope::from(text), |_| "|".into());
        assert_eq!(done(text, &e), "panj|ang\na   |\n    |\nempa|t");
        assert_eq!(e.carets, [5, 14, 20, 26]);
        // a block with a width is replaced
        let e = block((0, 1), (1, 3)).write(&Rope::from(text), |i| i.to_string());
        assert_eq!(done(text, &e), "p0jang\na1\n\nempat");
    }

    #[test]
    fn erasing_leaves_short_lines_alone() {
        let text = "abcdef\nab\nabcd";
        let rope = Rope::from(text);
        let (e, col) = block((0, 4), (2, 4)).erase(&rope, Erase::Back);
        assert_eq!((done(text, &e).as_str(), col), ("abcef\nab\nabc", 3));
        let (e, col) = block((0, 1), (2, 3)).erase(&rope, Erase::Selected);
        assert_eq!((done(text, &e).as_str(), col), ("adef\na\nad", 1));
        let (e, _) = block((0, 2), (2, 2)).erase(&rope, Erase::Forward);
        assert_eq!(done(text, &e), "abdef\nab\nabd");
    }

    #[test]
    fn copies_a_column() {
        assert_eq!(block((0, 2), (2, 4)).copy(&Rope::from("abcdef\nab\nabc")), "cd\n\nc");
    }

    #[test]
    fn tabs_and_wide_letters_take_their_room() {
        assert_eq!(width("a\tb"), 5);
        assert_eq!(width("日本"), 4);
        assert_eq!(byte_at("日本", 3), (3, 2));
        assert_eq!(byte_at("a\tb", 2), (1, 1));
    }
}
