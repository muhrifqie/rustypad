//! The typing animation, as in RustyFiles' terminal: the caret glides to where it goes, blinks softly, and typed letters
//! fade in. It lies over the editor and draws the caret in place of the editor's own, which only jumps.

use std::ops::Range;
use std::time::Duration;

use gpui_kit::base::input::{DiagnosticColors, InputEditorStyle};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::input::{EditorState, InputEditsEvent, RopeExt as _, TextDecoration, TextDecorationCollection};
use gpui_kit::*;
use inal_ui::motion::ease::{ease_out_cubic, smoothstep};
use inal_ui::motion::{Clock, Motion, Spring};
use inal_ui::Theme;
use web_time::Instant;

use crate::block::{self, Block, Cell};

/// Critically damped and quick (about 70 ms to settle), so it never runs past a letter.
const GLIDE: Spring = Spring::critical(55.0);
/// Blink cycle: on, fade out, off, fade in.
const BLINK_ON: f32 = 0.55;
const BLINK_FADE: f32 = 0.16;
const BLINK_OFF: f32 = 0.28;
/// After this long without typing the caret stops blinking (no frames for an idle window).
const BLINK_IDLE: Duration = Duration::from_secs(20);
const BLINK_STEP: Duration = Duration::from_millis(33);
/// How long a typed letter takes to appear.
const LETTER: Duration = Duration::from_millis(150);
/// More than this at once is a paste: it is simply there.
const LETTER_MAX: usize = 8;
const WIDTH: Pixels = px(2.);
/// The pointer moved less than this: a click.
const CLICK: Pixels = px(4.);
/// How often the text moves on while a block is dragged past its edge.
const SCROLL_STEP: Duration = Duration::from_millis(40);

/// Alt and the mouse: a block from where the button went down.
struct Drag {
    from: Cell,
    /// Where the button went down, in the window and in the text.
    down: Point<Pixels>,
    offset: usize,
    shift: bool,
    moved: bool,
    pointer: Point<Pixels>,
}

pub struct Caret {
    editor: Entity<EditorState>,
    clock: Clock,
    x: Motion,
    y: Motion,
    /// Where it is going, in the text's own coordinates: scrolling does not make it glide.
    at: Option<Point<Pixels>>,
    epoch: Instant,
    letters: Vec<(Range<usize>, Instant)>,
    fading: TextDecorationCollection,
    /// A letter frame is on its way.
    stepping: bool,
    wake: Option<Task<()>>,
    /// Wheel travel not yet turned into a zoom step.
    wheel: f32,
    block: Option<Block>,
    drag: Option<Drag>,
    scroller: Option<Task<()>>,
    /// One letter's width.
    cell: Pixels,
    /// Added to the text's size.
    pub zoom: f32,
    _sub: Subscription,
}

/// Ctrl and the wheel: this many points more.
pub struct Zoom(pub f32);

impl EventEmitter<Zoom> for Caret {}

impl Caret {
    pub fn new(editor: Entity<EditorState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let fading = editor.update(cx, |s, cx| s.create_decorations_collection(Vec::new(), cx));
        let sub = cx.subscribe_in(&editor, window, |this, _, e: &InputEditsEvent, window, cx| this.typed(e, window, cx));
        Self {
            editor,
            clock: Clock::new(),
            x: Motion::at(GLIDE, 0.),
            y: Motion::at(GLIDE, 0.),
            at: None,
            epoch: Instant::now(),
            letters: Vec::new(),
            fading,
            stepping: false,
            wake: None,
            wheel: 0.,
            block: None,
            drag: None,
            scroller: None,
            cell: px(8.),
            zoom: 0.,
            _sub: sub,
        }
    }

    fn typed(&mut self, e: &InputEditsEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !Theme::get(cx).animate() {
            return;
        }
        for (edit, _) in e.edits() {
            let (from, old, new) = (edit.start_byte, edit.old_end_byte, edit.new_end_byte);
            // letters after the edit move with it; those it touches are done
            self.letters.retain(|(r, _)| r.end <= from || r.start >= old);
            for (r, _) in &mut self.letters {
                if r.start >= old {
                    *r = r.start - old + new..r.end - old + new;
                }
            }
            if new > from && new - from <= LETTER_MAX {
                self.letters.push((from..new, Instant::now()));
            }
        }
        self.step_letters(window, cx);
    }

    fn step_letters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = Instant::now();
        self.letters.retain(|(_, since)| now.duration_since(*since) < LETTER);
        let marks = self.letters.iter().map(|(r, since)| {
            let t = now.duration_since(*since).as_secs_f32() / LETTER.as_secs_f32();
            TextDecoration::new(r.clone(), HighlightStyle { fade_out: Some(1. - ease_out_cubic(t)), ..Default::default() })
        });
        self.fading.set(marks.collect(), cx);
        if !self.letters.is_empty() && !self.stepping {
            self.stepping = true;
            cx.on_next_frame(window, |this, window, cx| {
                this.stepping = false;
                this.step_letters(window, cx);
            });
        }
    }

    pub fn block(&self, cx: &App) -> Option<&Block> {
        self.block.as_ref().filter(|b| b.is_current(self.editor.read(cx)))
    }

    pub fn set_block(&mut self, anchor: Cell, head: Cell, cx: &mut Context<Self>) {
        self.block = Some(self.editor.update(cx, |s, cx| Block::select(anchor, head, s, cx)));
        cx.notify();
    }

    pub fn end_block(&mut self, cx: &mut Context<Self>) {
        self.block = None;
        cx.notify();
    }

    /// The line and column under the pointer, also past the line's end or below the last line.
    fn cell_at(&self, at: Point<Pixels>, cx: &App) -> (Cell, usize) {
        let s = self.editor.read(cx);
        let (input, text) = (s.input_bounds(), s.text());
        let mut y = at.y.clamp(input.top(), input.bottom() - px(1.));
        if let Some(last) = s.row_bounds(text.lines_len().saturating_sub(1)) {
            y = y.min(last.bottom() - px(1.));
        }
        let (offset, _) = s.index_for_mouse_position(point(at.x, y));
        let mut cell = block::cell_of(text, offset);
        if offset == text.line_end_offset(cell.row) && let Some(end) = s.range_to_bounds(&(offset..offset)) {
            cell.col += ((at.x - end.left()) / self.cell).round().max(0.) as usize;
        }
        (cell, offset)
    }

    fn mouse_down(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.read(cx).focus_handle(cx).focus(window, cx);
        let (from, offset) = self.cell_at(e.position, cx);
        self.drag = Some(Drag { from, down: e.position, offset, shift: e.modifiers.shift, moved: false, pointer: e.position });
        if e.modifiers.shift {
            self.set_block(from, from, cx);
        }
        cx.notify();
    }

    fn mouse_move(&mut self, e: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(drag) = &mut self.drag else { return };
        if e.pressed_button != Some(MouseButton::Left) {
            return self.mouse_up(cx);
        }
        drag.pointer = e.position;
        drag.moved |= (e.position.x - drag.down.x).abs() > CLICK || (e.position.y - drag.down.y).abs() > CLICK;
        if !drag.moved {
            return;
        }
        self.drag_on(cx);
        if self.past_edge(cx).is_some() && self.scroller.is_none() {
            self.scroller = Some(cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(SCROLL_STEP).await;
                    if !this.update(cx, |this, cx| this.scroll_on(cx)).unwrap_or(false) {
                        break;
                    }
                }
            }));
        }
    }

    fn mouse_up(&mut self, cx: &mut Context<Self>) {
        self.scroller = None;
        // Alt and a click: one more caret
        if let Some(drag) = self.drag.take().filter(|d| !d.moved && !d.shift) {
            self.editor.update(cx, |s, cx| s.add_selection(drag.offset..drag.offset, cx));
        }
    }

    fn drag_on(&mut self, cx: &mut Context<Self>) {
        let Some((from, pointer)) = self.drag.as_ref().map(|d| (d.from, d.pointer)) else { return };
        let (to, _) = self.cell_at(pointer, cx);
        if self.block(cx).is_none_or(|b| (b.anchor, b.head) != (from, to)) {
            self.set_block(from, to, cx);
        }
    }

    /// How far the text should move: the pointer is dragged above or below it.
    fn past_edge(&self, cx: &App) -> Option<Pixels> {
        let (at, input) = (self.drag.as_ref()?.pointer.y, self.editor.read(cx).input_bounds());
        let line = self.editor.read(cx).line_height()?;
        if at < input.top() {
            Some(line)
        } else {
            (at > input.bottom()).then_some(-line)
        }
    }

    /// False when there is nothing left to do.
    fn scroll_on(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(by) = self.past_edge(cx) else {
            self.scroller = None;
            return false;
        };
        self.drag_on(cx);
        self.editor.update(cx, |s, cx| {
            let y = (s.scroll_y_f64() + f64::from(f32::from(by))).min(0.);
            s.set_scroll_y_f64(y, cx);
        });
        true
    }

    /// The part of the block past the lines' ends, which the editor does not paint.
    fn paint_block(&self, clip: Bounds<Pixels>, window: &mut Window, cx: &App) {
        let Some(block) = self.block(cx) else { return };
        let (s, cols) = (self.editor.read(cx), block.cols());
        let color = cx.theme().selection;
        window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
            for row in block.rows().filter(|row| s.row_bounds(*row).is_some()) {
                let end = s.text().line_end_offset(row);
                let width = block::width(&s.text().slice_line(row).to_string());
                let (from, Some(b)) = (cols.start.max(width), s.range_to_bounds(&(end..end))) else { continue };
                if from < cols.end {
                    let left = b.left() + self.cell * (from - width) as f32;
                    window.paint_quad(fill(Bounds::new(point(left, b.top()), size(self.cell * (cols.end - from) as f32, b.size.height)), color));
                }
            }
        });
    }

    fn paint(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let font = Theme::get(cx).fonts.mono(FontWeight::NORMAL, FontStyle::Normal);
        let font = window.text_system().resolve_font(&font);
        if let Ok(cell) = window.text_system().ch_advance(font, px(Theme::get(cx).fonts.mono_size + self.zoom)) {
            self.cell = cell;
        }
        let (carets, clip, line, scroll) = {
            let s = self.editor.read(cx);
            // a caret of the block may stand past its line's end
            let block = self.block(cx);
            let past = |head: usize| block.map_or(px(0.), |b| self.cell * b.head.col.saturating_sub(block::cell_of(s.text(), head).col) as f32);
            let (Some(main), Some(text), Some(line)) = (s.prepaint_caret_geometry(), s.text_bounds(), s.line_height()) else { return };
            let main = main.cursor_bounds();
            // the editor draws one caret per selection; the others stay where they are
            let others = s.selections().into_iter().skip(1).filter_map(|(r, reversed)| {
                let head = if reversed { r.start } else { r.end };
                let b = s.range_to_bounds(&(head..head))?;
                Some(point(b.left() + past(head), b.top() + (line - main.size.height) / 2.))
            });
            let first = main.origin + point(past(s.cursor()), px(0.));
            let carets: Vec<Point<Pixels>> = std::iter::once(first).chain(others).collect();
            let input = s.input_bounds();
            let left = text.left() + s.line_number_width() - px(1.);
            let clip = Bounds::from_corners(point(left, input.top()), input.bottom_right());
            (carets, clip, main.size.height, point(s.scroll_offset().x, px(s.scroll_y_f64() as f32)))
        };
        self.paint_block(clip, window, cx);
        let focused = self.editor.read(cx).focus_handle(cx).is_focused(window) && window.is_window_active();
        let now = Instant::now();
        self.clock.tick(now);
        let t = self.clock.now();
        let animate = Theme::get(cx).animate();
        let origin = self.editor.read(cx).input_bounds().origin;
        let to = carets[0] - origin - scroll;
        if self.at != Some(to) {
            // across the page it jumps: a caret flying over the text only distracts
            let near = |from: Point<Pixels>| (from.y - to.y).abs() <= line * 4. && (from.x - to.x).abs() <= line * 24.;
            let glide = animate && focused && self.at.is_some_and(near);
            self.x.set_target(to.x.into(), t, glide);
            self.y.set_target(to.y.into(), t, glide);
            self.at = Some(to);
            self.epoch = now;
        }
        if !focused {
            self.wake = None;
            self.epoch = now;
            return;
        }
        let idle = now.duration_since(self.epoch);
        let (alpha, wait) = if animate && idle < BLINK_IDLE { blink(idle.as_secs_f32()) } else { (1., None) };
        let here = origin + scroll + point(px(self.x.value(t)), px(self.y.value(t)));
        let color = Theme::get(cx).palette().accent;
        window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
            for at in std::iter::once(here).chain(carets.into_iter().skip(1)) {
                window.paint_quad(fill(Bounds::new(at, size(WIDTH, line)), Hsla { a: color.a * alpha, ..color }));
            }
        });
        if self.x.running(t) || self.y.running(t) {
            self.wake = None;
            cx.on_next_frame(window, |_, _, cx| cx.notify());
        } else {
            self.wake = wait.map(|wait| {
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(wait).await;
                    let _ = this.update(cx, |_, cx| cx.notify());
                })
            });
        }
    }

    /// Not the line numbers.
    fn is_text(&self, at: Point<Pixels>, cx: &App) -> bool {
        let s = self.editor.read(cx);
        s.text_bounds().is_some_and(|text| at.x >= text.left() + s.line_number_width() - px(1.))
    }

    /// Ctrl and the wheel zoom, whatever is under the pointer in the text.
    fn zoom(&mut self, e: &ScrollEvent, cx: &mut Context<Self>) {
        let by = match e.delta {
            ScrollDelta::Lines(l) => l.y.signum(),
            ScrollDelta::Pixels(p) => {
                self.wheel += f32::from(p.y) / 40.;
                let whole = self.wheel.trunc();
                self.wheel -= whole;
                whole.clamp(-3., 3.)
            }
        };
        if by != 0. {
            cx.emit(Zoom(by));
        }
    }
}

/// How visible the caret is `t` seconds after it last moved, and when to look again.
fn blink(t: f32) -> (f32, Option<Duration>) {
    let cycle = BLINK_ON + BLINK_FADE + BLINK_OFF + BLINK_FADE;
    let t = t % cycle;
    let until = |end: f32| Some(Duration::from_secs_f32((end - t).max(0.005)));
    if t < BLINK_ON {
        (1., until(BLINK_ON))
    } else if t < BLINK_ON + BLINK_FADE {
        (1. - smoothstep((t - BLINK_ON) / BLINK_FADE), Some(BLINK_STEP))
    } else if t < cycle - BLINK_FADE {
        (0., until(cycle - BLINK_FADE))
    } else {
        (smoothstep((t - cycle + BLINK_FADE) / BLINK_FADE), Some(BLINK_STEP))
    }
}

/// The editor's colours without its caret. Given to it between its layout and its painting, every frame: its render puts
/// the theme's own back.
fn no_caret(cx: &App) -> InputEditorStyle {
    let t = cx.theme();
    let style = &t.highlight_theme.style;
    InputEditorStyle {
        foreground: t.foreground,
        muted_foreground: t.muted_foreground,
        background: style.editor_background.unwrap_or_else(|| t.input_background()),
        border: t.border,
        selection: t.selection,
        caret: transparent_black(),
        diagnostics: DiagnosticColors::default(),
        highlight_styles: t.highlight_theme.clone(),
        editor_invisible: style.editor_invisible,
        editor_active_line: style.editor_active_line,
        editor_gutter_background: style.editor_gutter_background,
        fold_icon_renderer: None,
    }
}

impl Render for Caret {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (this, editor) = (cx.entity(), self.editor.clone());
        canvas(
            move |bounds, window, cx| {
                let style = no_caret(cx);
                editor.update(cx, |s, _| s.set_editor_style(style));
                window.insert_hitbox(bounds, HitboxBehavior::Normal)
            },
            move |bounds, hitbox, window, cx| {
                this.update(cx, |this, cx| this.paint(window, cx));
                // before the editor, whose own block stops at every line's end
                window.on_mouse_event({
                    let this = this.clone();
                    move |e: &MouseDownEvent, phase, window, cx| {
                        let alt = e.button == MouseButton::Left && e.modifiers.alt && !e.modifiers.control;
                        if phase == DispatchPhase::Capture && alt && hitbox.is_hovered(window) && this.read(cx).is_text(e.position, cx) {
                            cx.stop_propagation();
                            this.update(cx, |this, cx| this.mouse_down(e, window, cx));
                        }
                    }
                });
                if this.read(cx).drag.is_some() {
                    window.on_mouse_event({
                        let this = this.clone();
                        move |e: &MouseMoveEvent, phase, _, cx| {
                            if phase == DispatchPhase::Capture {
                                this.update(cx, |this, cx| this.mouse_move(e, cx));
                            }
                        }
                    });
                    window.on_mouse_event({
                        let this = this.clone();
                        move |_: &MouseUpEvent, phase, _, cx| {
                            if phase == DispatchPhase::Capture {
                                this.update(cx, |this, cx| this.mouse_up(cx));
                            }
                        }
                    });
                }
                window.on_mouse_event(move |e: &ScrollEvent, phase, _, cx| {
                    // before the editor scrolls
                    if phase == DispatchPhase::Capture && e.modifiers.control && bounds.contains(&e.position) {
                        cx.stop_propagation();
                        this.update(cx, |this, cx| this.zoom(e, cx));
                    }
                });
            },
        )
        .absolute()
        .inset_0()
    }
}

#[cfg(test)]
mod tests {
    use super::blink;

    #[test]
    fn the_blink_is_soft_and_starts_visible() {
        assert_eq!(blink(0.).0, 1.);
        assert_eq!(blink(0.8).0, 0.);
        let half = blink(0.63).0;
        assert!(half > 0.3 && half < 0.7);
        assert!((0..400).all(|i| blink(i as f32 / 100.).1.is_some_and(|d| !d.is_zero())));
    }
}
