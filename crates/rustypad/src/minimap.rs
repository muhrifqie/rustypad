//! The whole text in small at its right edge. A click or a drag goes there.

use std::cell::Cell;
use std::collections::BTreeSet;
use std::rc::Rc;

use gpui_kit::component::input::{EditorState, RopeExt as _};
use gpui_kit::*;
use inal_ui::{Theme, ui};

pub const WIDTH: f32 = 84.;
const PAD: f32 = 6.;
/// One line, its gap included, and one letter.
const LINE: f32 = 3.;
const LETTER: f32 = 1.;

/// The first line drawn: a text too long for the height slides along with the scrolling.
fn first_row(lines: usize, fits: usize, top: usize, seen: usize) -> usize {
    let (spare, way) = (lines.saturating_sub(fits), lines.saturating_sub(seen));
    if spare == 0 || way == 0 { 0 } else { (top.min(way) as f32 / way as f32 * spare as f32) as usize }
}

/// The runs of letters in a line, as columns.
fn runs(line: impl Iterator<Item = char>, most: usize) -> Vec<(usize, usize)> {
    let (mut found, mut start, mut col) = (Vec::new(), None, 0);
    for c in line {
        if col >= most || c == '\n' {
            break;
        }
        if c.is_whitespace() {
            found.extend(start.take().map(|s| (s, col)));
            col += if c == '\t' { 4 } else { 1 };
        } else {
            start.get_or_insert(col);
            col += 1;
        }
    }
    found.extend(start.map(|s| (s, col.min(most))));
    found
}

/// `held`: the button went down on it and is not up yet.
pub fn minimap(editor: Entity<EditorState>, marked: BTreeSet<usize>, held: Rc<Cell<bool>>) -> impl IntoElement {
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |bounds, hitbox, window, cx| {
            let p = *Theme::get(cx).palette();
            let state = editor.read(cx);
            let text = state.text();
            let lines = text.lines_len();
            let seen = state.visible_row_range().unwrap_or(0..1);
            let fits = (f32::from(bounds.size.height) / LINE) as usize;
            let first = first_row(lines, fits, seen.start, seen.len());
            let y = |row: usize| bounds.top() + px((row - first) as f32 * LINE);
            let left = bounds.left() + ui(PAD);
            let most = (f32::from(bounds.size.width - 2. * ui(PAD)) / LETTER).max(0.) as usize;
            let ink = Hsla { a: if p.dark { 0.42 } else { 0.38 }, ..p.text_secondary };
            let (from, to) = (seen.start.max(first), seen.end.min(first + fits));
            if lines > seen.len() && from < to {
                let band = Bounds::new(point(bounds.left(), y(from)), size(bounds.size.width, px((to - from) as f32 * LINE)));
                window.paint_quad(fill(band, Hsla { a: 0.14, ..p.accent }));
            }
            for row in first..(first + fits).min(lines) {
                if marked.contains(&row) {
                    window.paint_quad(fill(Bounds::new(point(bounds.left(), y(row)), size(bounds.size.width, px(LINE - 1.))), Hsla { a: 0.5, ..p.accent }));
                }
                for (a, b) in runs(text.slice_line(row).chars(), most) {
                    window.paint_quad(fill(Bounds::new(point(left + px(a as f32 * LETTER), y(row)), size(px((b - a) as f32 * LETTER), px(LINE - 1.))), ink));
                }
            }
            let go = {
                let editor = editor.clone();
                move |at: Point<Pixels>, cx: &mut App| {
                    editor.update(cx, |s, cx| {
                        let row = first as f32 + (f32::from(at.y - bounds.top()) / LINE).max(0.);
                        let top = (row - seen.len() as f32 / 2.).clamp(0., lines.saturating_sub(seen.len()) as f32);
                        let y = f64::from(top) / lines.max(1) as f64 * s.content_height_f64();
                        s.set_scroll_y_f64(-y, cx);
                    });
                }
            };
            if held.get() {
                let (held, go) = (held.clone(), go.clone());
                window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture && held.get() {
                        if e.pressed_button == Some(MouseButton::Left) { go(e.position, cx) } else { held.set(false) }
                        cx.stop_propagation();
                    }
                });
            }
            window.on_mouse_event({
                let held = held.clone();
                move |_: &MouseUpEvent, _, _, _| held.set(false)
            });
            window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble && e.button == MouseButton::Left && hitbox.is_hovered(window) {
                    held.set(true);
                    window.prevent_default();
                    cx.stop_propagation();
                    go(e.position, cx);
                }
            });
        },
    )
    .w(ui(WIDTH))
    .h_full()
    .flex_none()
}

#[cfg(test)]
mod tests {
    use super::{first_row, runs};

    #[test]
    fn a_long_text_slides_from_end_to_end() {
        assert_eq!(first_row(50, 100, 10, 20), 0);
        assert_eq!(first_row(1000, 100, 0, 20), 0);
        assert_eq!(first_row(1000, 100, 980, 20), 900);
        assert_eq!(first_row(5, 2, 0, 9), 0);
    }

    #[test]
    fn words_are_runs() {
        assert_eq!(runs("  ab c\n".chars(), 80), [(2, 4), (5, 6)]);
        assert_eq!(runs("\tabcdef".chars(), 6), [(4, 6)]);
    }
}
