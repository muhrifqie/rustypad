//! Plain geometry for the tab bar and the drop zones, kept apart from GPUI so it can be tested.

use crate::SplitDirection;
use crate::tree::Rect;

pub(crate) const TAB_MIN: f32 = 96.0;
pub(crate) const TAB_MAX: f32 = 270.0;

/// The x of each tab when laid one after another with `gap` between them.
#[cfg(test)]
pub(crate) fn positions(widths: &[f32], gap: f32) -> Vec<f32> {
    let mut x = 0.0;
    widths
        .iter()
        .map(|w| {
            let at = x;
            x += w + gap;
            at
        })
        .collect()
}

/// Where a dragged tab goes when the pointer is at `x`: the number of other tabs whose centre is left of it. `skip` is
/// the dragged tab's own index (or `usize::MAX` when it comes from another pane).
pub(crate) fn insert_index(xs: &[f32], ws: &[f32], skip: usize, x: f32) -> usize {
    xs.iter().zip(ws).enumerate().filter(|(i, (tx, tw))| *i != skip && **tx + **tw / 2.0 < x).count()
}

/// Where a tab dropped on a pane goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zone {
    /// Into the pane, as a new tab.
    Center,
    /// A new pane on that side.
    Edge(SplitDirection),
}

/// The drop zone under (`x`, `y`) in a pane's content `rect`: an edge when near one, else the middle.
pub(crate) fn zone(rect: Rect, x: f32, y: f32) -> Zone {
    if rect.w <= 0.0 || rect.h <= 0.0 {
        return Zone::Center;
    }
    let u = ((x - rect.x) / rect.w).clamp(0.0, 1.0);
    let v = ((y - rect.y) / rect.h).clamp(0.0, 1.0);
    let edges = [
        (u, SplitDirection::Left),
        (1.0 - u, SplitDirection::Right),
        (v, SplitDirection::Up),
        (1.0 - v, SplitDirection::Down),
    ];
    let (d, dir) = edges.into_iter().min_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
    if d < 0.25 { Zone::Edge(dir) } else { Zone::Center }
}

/// The highlight for a drop zone: the half a new pane would take, or the whole pane a little inset.
pub(crate) fn zone_rect(rect: Rect, zone: Zone) -> Rect {
    let r = rect.inset(6.0);
    match zone {
        Zone::Center => r,
        Zone::Edge(SplitDirection::Left) => Rect::new(r.x, r.y, r.w / 2.0, r.h),
        Zone::Edge(SplitDirection::Right) => Rect::new(r.x + r.w / 2.0, r.y, r.w / 2.0, r.h),
        Zone::Edge(SplitDirection::Up) => Rect::new(r.x, r.y, r.w, r.h / 2.0),
        Zone::Edge(SplitDirection::Down) => Rect::new(r.x, r.y + r.h / 2.0, r.w, r.h / 2.0),
    }
}

#[cfg(test)]
mod tests {
    use super::{Zone, insert_index, positions, zone, zone_rect};
    use crate::SplitDirection;
    use crate::tree::Rect;

    #[test]
    fn insertion_follows_centres() {
        let ws = [100.0, 100.0, 100.0];
        let xs = positions(&ws, 0.0);
        assert_eq!(xs, vec![0.0, 100.0, 200.0]);
        assert_eq!(insert_index(&xs, &ws, usize::MAX, 10.0), 0);
        assert_eq!(insert_index(&xs, &ws, usize::MAX, 160.0), 2);
        // dragging tab 0 right past tab 1's centre
        assert_eq!(insert_index(&xs, &ws, 0, 140.0), 0);
        assert_eq!(insert_index(&xs, &ws, 0, 160.0), 1);
        assert_eq!(insert_index(&xs, &ws, 0, 290.0), 2);
    }

    #[test]
    fn zones() {
        let r = Rect::new(0.0, 0.0, 400.0, 400.0);
        assert_eq!(zone(r, 200.0, 200.0), Zone::Center);
        assert_eq!(zone(r, 10.0, 200.0), Zone::Edge(SplitDirection::Left));
        assert_eq!(zone(r, 390.0, 200.0), Zone::Edge(SplitDirection::Right));
        assert_eq!(zone(r, 200.0, 5.0), Zone::Edge(SplitDirection::Up));
        assert_eq!(zone(r, 200.0, 399.0), Zone::Edge(SplitDirection::Down));
        let half = zone_rect(r, Zone::Edge(SplitDirection::Right));
        assert_eq!(half, Rect::new(200.0, 6.0, 194.0, 388.0));
    }
}
