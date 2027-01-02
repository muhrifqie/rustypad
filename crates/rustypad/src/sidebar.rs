//! The panel at the left: the pinned files, then a folder with its files, or the files opened last while no folder is
//! chosen. What is done to a file is the window's work (`workspace/files.rs`); only its new name is typed here.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use gpui_kit::component::Sizable as _;
use gpui_kit::component::input::{Escape, Input, InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use inal_ui::icons::{IconName, icon};
use inal_ui::widgets::icon_button;
use inal_ui::{TEXT, Theme, ui};

use crate::document;
use crate::float;
use crate::notice;
use crate::sound::Tone;

const WIDTH: f32 = 232.;
const ROW: f32 = 26.;
/// A folder with more in it shows its first ones.
const MOST: usize = 2_000;
/// So many files of the folder are offered by the quick jump.
const INDEX: usize = 5_000;
/// What tools fill with files nobody opens by hand.
const SKIPPED: [&str; 4] = [".git", "node_modules", "target", "__pycache__"];

pub enum SidebarEvent {
    Open(PathBuf),
    PickFolder,
    LeaveFolder,
    Close,
    /// The menu of what `target` tells, at the pointer.
    Menu(Point<Pixels>),
    /// A name was typed for the job; the answer comes back with `named`.
    Named(Job, String),
    ByTime(bool),
    /// The keyboard is free again.
    Done,
}

/// What a name is typed for.
#[derive(Clone, Debug, PartialEq)]
pub enum Job {
    /// `pinned`: in the row among the pinned files, not the one in the list.
    Rename { path: PathBuf, pinned: bool },
    /// A new file in this folder.
    New(PathBuf),
}

/// What the menu is about: a row, or with no `path` the folder itself.
#[derive(Clone)]
pub struct Target {
    pub path: Option<PathBuf>,
    pub dir: bool,
    pub pinned_row: bool,
    pub root: Option<PathBuf>,
}

struct Naming {
    job: Job,
    input: Entity<InputState>,
    wrong: bool,
    _sub: Subscription,
}

enum Row {
    Label(&'static str),
    Node { depth: usize, node: Node, pinned: bool, place: Option<SharedString> },
    /// Where the name of a new file is typed.
    New { depth: usize },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub path: PathBuf,
    pub name: SharedString,
    pub dir: bool,
    /// When it changed last.
    pub at: Option<SystemTime>,
}

pub struct Sidebar {
    root: Option<PathBuf>,
    recent: Vec<PathBuf>,
    /// The folders that were read, and why one could not be.
    read: BTreeMap<PathBuf, Result<Vec<Node>, String>>,
    open: BTreeSet<PathBuf>,
    pinned: Vec<PathBuf>,
    by_time: bool,
    rows: Vec<Row>,
    filter: Entity<InputState>,
    /// Every file under the folder, read while something is searched for.
    all: Option<Vec<Node>>,
    walk: Option<Task<()>>,
    naming: Option<Naming>,
    target: Option<Target>,
    menu_open: bool,
    /// The row under the pointer.
    over: Option<usize>,
    /// The open files with text that is not saved.
    dirty: Vec<PathBuf>,
    /// The file in front.
    front: Option<PathBuf>,
    scroll: UniformListScrollHandle,
    _subs: Vec<Subscription>,
}

impl EventEmitter<SidebarEvent> for Sidebar {}

/// Folders first, then by name as people sort it.
fn list(dir: &Path) -> Result<Vec<Node>, String> {
    if cfg!(target_family = "wasm") {
        let names: &[(&str, bool)] = if dir.ends_with("akun") { &[("capcut.txt", false), ("canva.txt", false)] } else { &[("akun", true), ("catatan.md", false), ("stok.csv", false)] };
        return Ok(names.iter().map(|(n, d)| Node { path: dir.join(n), name: (*n).into(), dir: *d, at: None }).collect());
    }
    let mut all: Vec<Node> = std::fs::read_dir(dir)
        .map_err(|e| document::io_message(&e))?
        .flatten()
        .filter_map(|e| {
            let (path, name) = (e.path(), e.file_name().to_string_lossy().into_owned());
            let dir = e.file_type().ok().is_some_and(|t| t.is_dir()) || path.is_dir();
            let at = e.metadata().ok().and_then(|m| m.modified().ok());
            (!(dir && SKIPPED.contains(&name.as_str()))).then(|| Node { path, name: name.into(), dir, at })
        })
        .collect();
    all.sort_by(|a, b| b.dir.cmp(&a.dir).then_with(|| crate::text_tools::natural_cmp(&a.name, &b.name)));
    all.truncate(MOST);
    Ok(all)
}

/// Every file under `root`, the near ones first.
pub fn index(root: &Path) -> Vec<PathBuf> {
    walk(root).into_iter().map(|n| n.path).collect()
}

fn walk(root: &Path) -> Vec<Node> {
    let (mut files, mut dirs) = (Vec::new(), std::collections::VecDeque::from([root.to_path_buf()]));
    while let Some(dir) = dirs.pop_front() {
        for node in list(&dir).unwrap_or_default() {
            // (a link to a folder may lead back up)
            if node.dir && !node.path.is_symlink() {
                dirs.push_back(node.path);
            } else if !node.dir {
                files.push(node);
            }
        }
        if files.len() >= INDEX || cfg!(target_family = "wasm") {
            break;
        }
    }
    files.truncate(INDEX);
    files
}

fn file_node(path: &Path) -> Node {
    Node { path: path.to_path_buf(), name: path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned().into(), dir: false, at: None }
}

/// Every word is somewhere in the name.
fn fits(name: &str, words: &[String]) -> bool {
    let name = name.to_lowercase();
    words.iter().all(|w| name.contains(w.as_str()))
}

/// Folders stay first and in order, the file changed last comes before the others.
fn newest_first(nodes: &mut [Node]) {
    nodes.sort_by_key(|n| (!n.dir, std::cmp::Reverse(n.at.filter(|_| !n.dir))));
}

impl Sidebar {
    pub fn new(root: Option<PathBuf>, recent: Vec<PathBuf>, pinned: Vec<PathBuf>, by_time: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Cari nama berkas"));
        let subs = vec![
            cx.observe_global::<Theme>(|_, cx| cx.notify()),
            cx.subscribe(&filter, |this, _, e: &InputEvent, cx| {
                if matches!(e, InputEvent::Change) {
                    this.look(cx);
                }
            }),
        ];
        let mut this = Self {
            root: None,
            recent,
            read: BTreeMap::new(),
            open: BTreeSet::new(),
            pinned,
            by_time,
            rows: Vec::new(),
            filter,
            all: None,
            walk: None,
            naming: None,
            target: None,
            menu_open: false,
            over: None,
            dirty: Vec::new(),
            front: None,
            scroll: UniformListScrollHandle::new(),
            _subs: subs,
        };
        this.set_root(root, cx);
        this
    }

    pub fn set_root(&mut self, root: Option<PathBuf>, cx: &mut Context<Self>) {
        self.read.clear();
        self.open.clear();
        self.open.extend(root.clone());
        self.root = root;
        self.naming = None;
        self.refresh(cx);
    }

    pub fn set_lists(&mut self, recent: Vec<PathBuf>, pinned: Vec<PathBuf>, cx: &mut Context<Self>) {
        if self.recent != recent || self.pinned != pinned {
            (self.recent, self.pinned) = (recent, pinned);
            self.lay_out(cx);
        }
    }

    pub fn set_menu_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if self.menu_open != open {
            self.menu_open = open;
            cx.notify();
        }
    }

    pub fn set_front(&mut self, front: Option<PathBuf>, dirty: Vec<PathBuf>, cx: &mut Context<Self>) {
        if self.front != front || self.dirty != dirty {
            (self.front, self.dirty) = (front, dirty);
            cx.notify();
        }
    }

    /// Reads every open folder again.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        for dir in self.open.clone() {
            self.read_dir(dir, cx);
        }
        self.all = None;
        self.look(cx);
    }

    fn words(&self, cx: &App) -> Vec<String> {
        self.filter.read(cx).value().to_lowercase().split_whitespace().map(String::from).collect()
    }

    /// Shows what the search field asks for; the first letter has the whole folder read.
    fn look(&mut self, cx: &mut Context<Self>) {
        let searched = !self.words(cx).is_empty();
        if !searched {
            (self.all, self.walk) = (None, None);
        } else if self.all.is_none()
            && let Some(root) = self.root.clone()
        {
            self.walk = Some(cx.spawn(async move |this, cx| {
                let found = cx.background_executor().spawn(async move { walk(&root) }).await;
                let _ = this.update(cx, |this, cx| {
                    this.all = Some(found);
                    this.lay_out(cx);
                });
            }));
        }
        self.lay_out(cx);
    }

    fn read_dir(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let of = dir.clone();
            let found = cx.background_executor().spawn(async move { list(&of) }).await;
            let _ = this.update(cx, |this, cx| {
                // (another folder may have been chosen meanwhile)
                if this.open.contains(&dir) {
                    this.read.insert(dir, found);
                    this.lay_out(cx);
                }
            });
        })
        .detach();
    }

    fn lay_out(&mut self, cx: &mut Context<Self>) {
        let words = self.words(cx);
        self.rows.clear();
        self.over = None;
        let root = self.root.clone();
        let place = |path: &Path| path.parent().filter(|p| root.as_deref() != Some(*p)).and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned().into());
        let pins: Vec<Row> = self
            .pinned
            .iter()
            .map(|p| file_node(p))
            .filter(|n| fits(&n.name, &words))
            .map(|n| Row::Node { depth: 0, place: place(&n.path), node: n, pinned: true })
            .collect();
        if !pins.is_empty() {
            self.rows.push(Row::Label("Disematkan"));
            self.rows.extend(pins);
            self.rows.push(Row::Label(if root.is_some() { "Isi folder" } else { "Terakhir dibuka" }));
        }
        let top = self.rows.len();
        match &root {
            Some(root) if words.is_empty() => {
                if self.naming.as_ref().is_some_and(|n| n.job == Job::New(root.clone())) {
                    self.rows.push(Row::New { depth: 0 });
                }
                self.add_rows(root, 0);
            }
            Some(_) => {
                let mut found: Vec<Node> = self.all.iter().flatten().filter(|n| fits(&n.name, &words)).cloned().collect();
                if self.by_time {
                    newest_first(&mut found);
                }
                self.rows.extend(found.into_iter().map(|n| Row::Node { depth: 0, place: place(&n.path), node: n, pinned: false }));
            }
            None => {
                let listed = self.recent.iter().filter(|r| !self.pinned.iter().any(|p| document::same_path(p, r)));
                let nodes: Vec<Row> =
                    listed.map(|p| file_node(p)).filter(|n| fits(&n.name, &words)).map(|node| Row::Node { depth: 0, node, pinned: false, place: None }).collect();
                self.rows.extend(nodes);
            }
        }
        if top > 0 && self.rows.len() == top {
            self.rows.pop();
        }
        cx.notify();
    }

    fn add_rows(&mut self, dir: &Path, depth: usize) {
        let Some(Ok(mut nodes)) = self.read.get(dir).cloned() else { return };
        if self.by_time {
            newest_first(&mut nodes);
        }
        for node in nodes {
            let deeper = node.dir && self.open.contains(&node.path);
            let path = node.path.clone();
            self.rows.push(Row::Node { depth, node, pinned: false, place: None });
            if deeper {
                if self.naming.as_ref().is_some_and(|n| n.job == Job::New(path.clone())) {
                    self.rows.push(Row::New { depth: depth + 1 });
                }
                self.add_rows(&path, depth + 1);
            }
        }
    }

    fn click(&mut self, row: usize, cx: &mut Context<Self>) {
        let Some(Row::Node { node, .. }) = self.rows.get(row) else { return };
        let node = node.clone();
        if !node.dir {
            return cx.emit(SidebarEvent::Open(node.path));
        }
        if self.open.remove(&node.path) {
            self.lay_out(cx);
        } else {
            self.open.insert(node.path.clone());
            self.read_dir(node.path, cx);
        }
    }

    // ---- names -----------------------------------------------------------------------------------------------------

    pub fn target(&self) -> Option<Target> {
        self.target.clone()
    }

    pub fn job_under_pointer(&self) -> Option<Job> {
        match self.rows.get(self.over?)? {
            Row::Node { node, pinned, .. } if !node.dir => Some(Job::Rename { path: node.path.clone(), pinned: *pinned }),
            _ => None,
        }
    }

    /// Opens the field for the job's name, in the row it is about.
    pub fn start(&mut self, job: Job, window: &mut Window, cx: &mut Context<Self>) {
        let name = match &job {
            Job::Rename { path, .. } => file_node(path).name,
            Job::New(dir) => {
                self.filter.update(cx, |f, cx| f.set_value("", window, cx));
                (self.all, self.walk) = (None, None);
                if self.open.insert(dir.clone()) {
                    self.read_dir(dir.clone(), cx);
                }
                SharedString::default()
            }
        };
        // (the ending stays unless it is meant)
        let stem = match name.rfind('.') {
            Some(0) | None => name.len(),
            Some(dot) => dot,
        };
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Nama berkas").default_value(name));
        input.update(cx, |i, cx| {
            i.focus(window, cx);
            i.set_selected_range(0..stem, cx);
        });
        let sub = cx.subscribe_in(&input, window, |this, input, e: &InputEvent, window, cx| match e {
            InputEvent::PressEnter { .. } => this.send_name(cx),
            // like Explorer: a click elsewhere takes the name, another program in front does not
            InputEvent::Blur if window.is_window_active() => {
                if input.read(cx).value().trim().is_empty() { this.stop_naming(cx) } else { this.send_name(cx) }
            }
            InputEvent::Change => {
                if let Some(n) = &mut this.naming {
                    n.wrong = false;
                    cx.notify();
                }
            }
            _ => {}
        });
        self.naming = Some(Naming { job, input, wrong: false, _sub: sub });
        self.lay_out(cx);
        if let Some(i) = self.rows.iter().position(|r| self.is_named(r)) {
            self.scroll.scroll_to_item(i, ScrollStrategy::Nearest);
        }
    }

    fn is_named(&self, row: &Row) -> bool {
        match (self.naming.as_ref().map(|n| &n.job), row) {
            (Some(Job::New(_)), Row::New { .. }) => true,
            (Some(Job::Rename { path, pinned }), Row::Node { node, pinned: here, .. }) => pinned == here && *path == node.path,
            _ => false,
        }
    }

    fn send_name(&mut self, cx: &mut Context<Self>) {
        if let Some(n) = &self.naming {
            cx.emit(SidebarEvent::Named(n.job.clone(), n.input.read(cx).value().to_string()));
        }
    }

    fn stop_naming(&mut self, cx: &mut Context<Self>) {
        self.naming = None;
        self.lay_out(cx);
    }

    /// What came of the name that was sent. One that was refused stays to be mended while the keyboard is still there.
    pub fn named(&mut self, done: Result<(), String>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(n) = &mut self.naming else { return };
        let here = n.input.read(cx).focus_handle(cx).is_focused(window);
        let failed = done.is_err();
        if let Err(why) = done {
            notice::say(why, Tone::Error, cx);
        }
        if failed && here {
            n.wrong = true;
            return cx.notify();
        }
        self.stop_naming(cx);
        if here {
            cx.emit(SidebarEvent::Done);
        }
    }

    fn escape(&mut self, _: &Escape, window: &mut Window, cx: &mut Context<Self>) {
        if self.naming.is_some() {
            self.stop_naming(cx);
        } else {
            self.filter.update(cx, |f, cx| f.set_value("", window, cx));
            self.look(cx);
        }
        cx.stop_propagation();
        cx.emit(SidebarEvent::Done);
    }

    fn menu(&mut self, row: Option<usize>, at: Point<Pixels>, cx: &mut Context<Self>) {
        let root = self.root.clone();
        self.target = match row.and_then(|i| self.rows.get(i)) {
            Some(Row::Node { node, pinned, .. }) => Some(Target { path: Some(node.path.clone()), dir: node.dir, pinned_row: *pinned, root }),
            _ if root.is_some() => Some(Target { path: None, dir: true, pinned_row: false, root }),
            _ => return,
        };
        cx.emit(SidebarEvent::Menu(at));
    }

    // ---- drawing ---------------------------------------------------------------------------------------------------

    fn name_field(&self, naming: &Naming, cx: &App) -> Div {
        let p = Theme::get(cx).palette();
        div()
            .flex_1()
            .min_w_0()
            .h(ui(ROW - 2.))
            .flex()
            .items_center()
            .rounded(ui(4.))
            .border_1()
            .border_color(if naming.wrong { p.danger } else { p.accent })
            .bg(p.tile_bg)
            .child(Input::new(&naming.input).xsmall().appearance(false).bordered(false).focus_bordered(false).w_full().text_size(ui(TEXT)))
    }

    fn render_row(&self, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let p = *Theme::get(cx).palette();
        let Some(row) = self.rows.get(i) else { return div().into_any_element() };
        // (the list would make a row only as wide as its name; the panel has a border of 1)
        let line = |depth: usize| div().h(ui(ROW)).w(ui(WIDTH - 12.) - px(1.)).mx(ui(6.)).pl(ui(6. + 14. * depth as f32)).pr(ui(6.)).flex().items_center().gap(ui(5.)).rounded(ui(5.));
        let gap = || div().w(ui(12.)).flex_none();
        let (depth, node, pinned, place) = match row {
            Row::Label(text) => return line(0).text_color(p.text_tertiary).child(*text).into_any_element(),
            Row::New { depth } => {
                let field = self.naming.as_ref().map(|n| self.name_field(n, cx));
                return line(*depth).child(gap()).child(icon(IconName::FilePlus, ui(14.), p.accent)).children(field).into_any_element();
            }
            Row::Node { depth, node, pinned, place } => (*depth, node, *pinned, place.clone()),
        };
        let open = node.dir && self.open.contains(&node.path);
        let front = self.front.as_ref().is_some_and(|f| document::same_path(f, &node.path));
        let glyph = match (node.dir, open) {
            (true, true) => icon(IconName::FolderOpen, ui(14.), p.accent),
            (true, false) => icon(IconName::Folder, ui(14.), p.accent),
            _ => icon(if pinned { IconName::Pin } else { IconName::FileText }, ui(14.), if front { p.accent } else { p.text_tertiary }),
        };
        if let Some(naming) = self.naming.as_ref().filter(|_| self.is_named(row)) {
            return line(depth).child(gap()).child(glyph).child(self.name_field(naming, cx)).into_any_element();
        }
        let dirty = !node.dir && self.dirty.iter().any(|d| document::same_path(d, &node.path));
        let full: SharedString = node.path.display().to_string().into();
        line(depth)
            .id(i)
            .cursor_pointer()
            .map(|d| if front { d.bg(Hsla { a: 0.14, ..p.accent }).text_color(p.text) } else { d.text_color(p.text_secondary).hover(move |s| s.bg(p.hover).text_color(p.text)) })
            .child(gap().when(node.dir, |d| d.child(icon(if open { IconName::ChevronDown } else { IconName::ChevronRight }, ui(12.), p.text_tertiary))))
            .child(glyph)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .gap(ui(6.))
                    .child(div().min_w_0().truncate().child(node.name.clone()))
                    .children(place.map(|t| div().flex_1().min_w(ui(24.)).truncate().text_color(p.text_tertiary).child(t))),
            )
            .when(dirty, |d| d.child(div().size(ui(7.)).flex_none().rounded_full().bg(p.accent)))
            // (it would lie over the menu)
            .when(!self.menu_open, |d| {
                d.tooltip(move |window, cx| inal_ui::widgets::tooltip(if dirty { format!("{full} (belum disimpan)").into() } else { full.clone() }, None, window, cx))
            })
            .on_hover(cx.listener(move |this, over: &bool, _, _| {
                if *over {
                    this.over = Some(i);
                } else if this.over == Some(i) {
                    this.over = None;
                }
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.menu(Some(i), e.position, cx);
                }),
            )
            .on_click(cx.listener(move |this, _, _, cx| this.click(i, cx)))
            .into_any_element()
    }

    /// The search field, and for a folder the order of its files and a new one.
    fn render_tools(&self, cx: &mut Context<Self>) -> Div {
        let p = *Theme::get(cx).palette();
        let (sort, fresh, clear) = (cx.weak_entity(), cx.weak_entity(), cx.weak_entity());
        let by_time = self.by_time;
        let searched = !self.filter.read(cx).value().is_empty();
        let root = self.root.clone();
        div()
            .flex_none()
            .pl(ui(8.))
            .pr(ui(4.))
            .pb(ui(6.))
            .flex()
            .items_center()
            .gap(ui(2.))
            .child(
                float::field(false, false, cx)
                    .pl(ui(7.))
                    .child(icon(IconName::Search, ui(13.), p.text_tertiary))
                    .child(div().flex_1().min_w_0().child(Input::new(&self.filter).xsmall().appearance(false).bordered(false).focus_bordered(false).w_full().text_size(ui(TEXT))))
                    .when(searched, |d| {
                        d.child(icon_button("side-clear", IconName::X).size(ui(20.)).tooltip("Hapus pencarian").on_click(move |_, window, cx| {
                            clear.update(cx, |this, cx| {
                                this.filter.update(cx, |f, cx| f.set_value("", window, cx));
                                this.look(cx);
                            })
                            .ok();
                        }))
                    }),
            )
            .when_some(root, |d, root| {
                d.child(
                    icon_button("side-sort", IconName::ArrowUpDown)
                        .active(by_time)
                        .tooltip(if by_time { "Urutan: terakhir diubah. Klik untuk menurut nama" } else { "Urutan: nama. Klik untuk terakhir diubah" })
                        .on_click(move |_, _, cx| {
                            sort.update(cx, |this, cx| {
                                this.by_time = !this.by_time;
                                this.lay_out(cx);
                                cx.emit(SidebarEvent::ByTime(this.by_time));
                            })
                            .ok();
                        }),
                )
                .child(icon_button("side-new", IconName::FilePlus).tooltip("Berkas baru").on_click(move |_, window, cx| {
                    fresh.update(cx, |this, cx| this.start(Job::New(root.clone()), window, cx)).ok();
                }))
            })
    }
}

impl Render for Sidebar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = *Theme::get(cx).palette();
        let (weak, rooted) = (cx.weak_entity(), self.root.is_some());
        let title: SharedString = match &self.root {
            Some(r) => r.file_name().unwrap_or(r.as_os_str()).to_string_lossy().into_owned().into(),
            None => "Berkas terakhir".into(),
        };
        let tell = |id: &'static str, glyph: IconName, tip: &'static str, make: fn() -> SidebarEvent| {
            let weak = weak.clone();
            icon_button(id, glyph).tooltip(tip).on_click(move |_, _, cx| {
                weak.update(cx, |_, cx| cx.emit(make())).ok();
            })
        };
        let again = weak.clone();
        let head = div()
            .h(ui(34.))
            .flex_none()
            .pl(ui(12.))
            .pr(ui(4.))
            .flex()
            .items_center()
            .child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::MEDIUM).text_color(p.text).child(title))
            .child(tell("side-pick", IconName::FolderOpen, "Pilih folder", || SidebarEvent::PickFolder))
            .when(rooted, |d| {
                d.child(icon_button("side-refresh", IconName::RefreshCw).tooltip("Muat ulang").on_click(move |_, _, cx| {
                    again.update(cx, |this, cx| this.refresh(cx)).ok();
                }))
                .child(tell("side-leave", IconName::ListOrdered, "Kembali ke berkas terakhir", || SidebarEvent::LeaveFolder))
            })
            .child(tell("side-close", IconName::X, "Tutup panel", || SidebarEvent::Close));
        let wrong = self.root.as_ref().and_then(|r| self.read.get(r)?.as_ref().err().cloned());
        let body = if self.rows.is_empty() {
            let searched = !self.words(cx).is_empty();
            let words = match (&self.root, wrong) {
                (_, Some(e)) => e,
                (Some(_), _) if searched && self.all.is_none() => "Mencari…".into(),
                _ if searched => "Tidak ada berkas dengan nama itu.".into(),
                (Some(r), _) if self.read.contains_key(r) => "Folder ini kosong.".into(),
                (Some(_), _) => "Membaca…".into(),
                (None, _) => "Belum ada berkas yang dibuka. Pilih folder untuk melihat isinya di sini.".into(),
            };
            div()
                .p(ui(12.))
                .flex()
                .flex_col()
                .items_start()
                .gap(ui(10.))
                .text_color(p.text_secondary)
                .child(words)
                .when(!rooted && !searched, |d| d.child(float::button("side-pick-first", "Pilih folder", true, true, cx).on_click(cx.listener(|_, _, _, cx| cx.emit(SidebarEvent::PickFolder)))))
                .into_any_element()
        } else {
            let rows = cx.processor(|this, range: Range<usize>, _, cx| range.map(|i| this.render_row(i, cx)).collect::<Vec<_>>());
            uniform_list("side-rows", self.rows.len(), rows).track_scroll(&self.scroll).flex_1().min_h_0().into_any_element()
        };
        div()
            .id("sidebar")
            .w(ui(WIDTH))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .text_size(ui(TEXT))
            .border_r_1()
            .border_color(p.divider)
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .on_mouse_down(MouseButton::Right, cx.listener(|this, e: &MouseDownEvent, _, cx| this.menu(None, e.position, cx)))
            .capture_action(cx.listener(Self::escape))
            .child(head)
            .child(self.render_tools(cx))
            .child(body)
    }
}

#[cfg(test)]
mod tests {
    use super::{fits, index, list, newest_first};

    #[test]
    fn the_file_changed_last_leads_behind_the_folders() {
        let at = |n: u64| Some(std::time::UNIX_EPOCH + std::time::Duration::from_secs(n));
        let node = |name: &'static str, dir, at| super::Node { path: name.into(), name: name.into(), dir, at };
        let mut all = [node("a", true, at(1)), node("b", true, at(9)), node("x", false, at(2)), node("y", false, at(5)), node("z", false, None)];
        newest_first(&mut all);
        assert_eq!(all.map(|n| n.name.to_string()), ["a", "b", "y", "x", "z"]);
        assert!(fits("Stok CapCut.txt", &["cap".into(), "stok".into()]) && !fits("stok.txt", &["cap".into()]));
    }

    #[test]
    fn folders_come_first_and_tool_folders_stay_out() {
        let dir = std::env::temp_dir().join(format!("rustypad-side-{}", std::process::id()));
        for d in ["b", "node_modules", ".git"] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
        }
        for f in ["a10.txt", "a2.txt", "b/c.txt", "node_modules/x.js"] {
            std::fs::write(dir.join(f), "").unwrap();
        }
        let names: Vec<String> = list(&dir).unwrap().into_iter().map(|n| n.name.to_string()).collect();
        assert_eq!(names, ["b", "a2.txt", "a10.txt"]);
        let files: Vec<String> = index(&dir).into_iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(files, ["a2.txt", "a10.txt", "c.txt"]);
        assert!(list(&dir.join("x")).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
