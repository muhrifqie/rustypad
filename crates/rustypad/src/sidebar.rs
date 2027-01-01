//! The panel at the left: a folder with its files, or the files opened last while no folder is chosen.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::path::{Path, PathBuf};

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use inal_ui::icons::{IconName, icon};
use inal_ui::widgets::icon_button;
use inal_ui::{TEXT, Theme, ui};

use crate::document;
use crate::float;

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
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub path: PathBuf,
    pub name: SharedString,
    pub dir: bool,
}

pub struct Sidebar {
    root: Option<PathBuf>,
    recent: Vec<PathBuf>,
    /// The folders that were read, and why one could not be.
    read: BTreeMap<PathBuf, Result<Vec<Node>, String>>,
    open: BTreeSet<PathBuf>,
    /// What is drawn: how deep, and what.
    rows: Vec<(usize, Node)>,
    /// The file in front.
    front: Option<PathBuf>,
    scroll: UniformListScrollHandle,
}

impl EventEmitter<SidebarEvent> for Sidebar {}

/// Folders first, then by name as people sort it.
fn list(dir: &Path) -> Result<Vec<Node>, String> {
    if cfg!(target_family = "wasm") {
        let names: &[(&str, bool)] = if dir.ends_with("akun") { &[("capcut.txt", false), ("canva.txt", false)] } else { &[("akun", true), ("catatan.md", false), ("stok.csv", false)] };
        return Ok(names.iter().map(|(n, d)| Node { path: dir.join(n), name: (*n).into(), dir: *d }).collect());
    }
    let mut all: Vec<Node> = std::fs::read_dir(dir)
        .map_err(|e| document::io_message(&e))?
        .flatten()
        .filter_map(|e| {
            let (path, name) = (e.path(), e.file_name().to_string_lossy().into_owned());
            let dir = e.file_type().ok().is_some_and(|t| t.is_dir()) || path.is_dir();
            (!(dir && SKIPPED.contains(&name.as_str()))).then(|| Node { path, name: name.into(), dir })
        })
        .collect();
    all.sort_by(|a, b| b.dir.cmp(&a.dir).then_with(|| crate::text_tools::natural_cmp(&a.name, &b.name)));
    all.truncate(MOST);
    Ok(all)
}

/// Every file under `root`, the near ones first.
pub fn index(root: &Path) -> Vec<PathBuf> {
    let (mut files, mut dirs) = (Vec::new(), std::collections::VecDeque::from([root.to_path_buf()]));
    while let Some(dir) = dirs.pop_front() {
        for node in list(&dir).unwrap_or_default() {
            // (a link to a folder may lead back up)
            if node.dir && !node.path.is_symlink() {
                dirs.push_back(node.path);
            } else if !node.dir {
                files.push(node.path);
            }
        }
        if files.len() >= INDEX || cfg!(target_family = "wasm") {
            break;
        }
    }
    files.truncate(INDEX);
    files
}

impl Sidebar {
    pub fn new(root: Option<PathBuf>, recent: Vec<PathBuf>, cx: &mut Context<Self>) -> Self {
        cx.observe_global::<Theme>(|_, cx| cx.notify()).detach();
        let mut this = Self {
            root: None,
            recent,
            read: BTreeMap::new(),
            open: BTreeSet::new(),
            rows: Vec::new(),
            front: None,
            scroll: UniformListScrollHandle::new(),
        };
        this.set_root(root, cx);
        this
    }

    pub fn set_root(&mut self, root: Option<PathBuf>, cx: &mut Context<Self>) {
        self.read.clear();
        self.open.clear();
        self.open.extend(root.clone());
        self.root = root;
        self.refresh(cx);
    }

    pub fn set_recent(&mut self, recent: Vec<PathBuf>, cx: &mut Context<Self>) {
        if self.recent != recent {
            self.recent = recent;
            self.lay_out(cx);
        }
    }

    pub fn set_front(&mut self, front: Option<PathBuf>, cx: &mut Context<Self>) {
        if self.front != front {
            self.front = front;
            cx.notify();
        }
    }

    /// Reads every open folder again.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        for dir in self.open.clone() {
            self.read_dir(dir, cx);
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
        self.rows.clear();
        match self.root.clone() {
            Some(root) => self.add_rows(&root, 0),
            None => {
                let name = |p: &PathBuf| Node { path: p.clone(), name: p.file_name().unwrap_or(p.as_os_str()).to_string_lossy().into_owned().into(), dir: false };
                self.rows = self.recent.iter().map(|p| (0, name(p))).collect();
            }
        }
        cx.notify();
    }

    fn add_rows(&mut self, dir: &Path, depth: usize) {
        let Some(Ok(nodes)) = self.read.get(dir).cloned() else { return };
        for node in nodes {
            let deeper = node.dir && self.open.contains(&node.path);
            let path = node.path.clone();
            self.rows.push((depth, node));
            if deeper {
                self.add_rows(&path, depth + 1);
            }
        }
    }

    fn click(&mut self, row: usize, cx: &mut Context<Self>) {
        let Some((_, node)) = self.rows.get(row).cloned() else { return };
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

    fn render_row(&self, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let p = *Theme::get(cx).palette();
        let (depth, node) = &self.rows[i];
        let open = node.dir && self.open.contains(&node.path);
        let front = self.front.as_ref().is_some_and(|f| document::same_path(f, &node.path));
        let full: SharedString = node.path.display().to_string().into();
        div()
            .id(i)
            .h(ui(ROW))
            .mx(ui(6.))
            .pl(ui(6. + 14. * *depth as f32))
            .pr(ui(6.))
            .flex()
            .items_center()
            .gap(ui(5.))
            .rounded(ui(5.))
            .cursor_pointer()
            .map(|d| if front { d.bg(Hsla { a: 0.14, ..p.accent }).text_color(p.text) } else { d.text_color(p.text_secondary).hover(move |s| s.bg(p.hover).text_color(p.text)) })
            .child(div().w(ui(12.)).flex_none().when(node.dir, |d| d.child(icon(if open { IconName::ChevronDown } else { IconName::ChevronRight }, ui(12.), p.text_tertiary))))
            .child(match (node.dir, open) {
                (true, true) => icon(IconName::FolderOpen, ui(14.), p.accent),
                (true, false) => icon(IconName::Folder, ui(14.), p.accent),
                _ => icon(IconName::FileText, ui(14.), if front { p.accent } else { p.text_tertiary }),
            })
            .child(div().flex_1().min_w_0().truncate().child(node.name.clone()))
            .tooltip(move |window, cx| inal_ui::widgets::tooltip(full.clone(), None, window, cx))
            .on_click(cx.listener(move |this, _, _, cx| this.click(i, cx)))
            .into_any_element()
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
            let words = match (&self.root, wrong) {
                (_, Some(e)) => e,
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
                .when(!rooted, |d| d.child(float::button("side-pick-first", "Pilih folder", true, true, cx).on_click(cx.listener(|_, _, _, cx| cx.emit(SidebarEvent::PickFolder)))))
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
            .child(head)
            .child(body)
    }
}

#[cfg(test)]
mod tests {
    use super::{index, list};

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
