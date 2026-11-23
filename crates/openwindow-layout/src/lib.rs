//! Pure, OS-independent tiling layouts: given an area and a window count, return one
//! rectangle per window (by index). No I/O, so every layout is unit-testable.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn right(&self) -> f64 {
        self.x + self.width
    }

    pub fn bottom(&self) -> f64 {
        self.y + self.height
    }

    pub fn center(&self) -> (f64, f64) {
        (self.x + self.width / 2.0, self.y + self.height / 2.0)
    }

    pub fn inset(&self, amount: f64) -> Rect {
        let amount = amount.min(self.width / 2.0).min(self.height / 2.0).max(0.0);
        Rect::new(
            self.x + amount,
            self.y + amount,
            self.width - 2.0 * amount,
            self.height - 2.0 * amount,
        )
    }

    pub fn intersects(&self, other: &Rect) -> bool {
        self.x < other.right()
            && other.x < self.right()
            && self.y < other.bottom()
            && other.y < self.bottom()
    }

    /// Area of the overlap with `other` (0 when disjoint).
    pub fn intersection_area(&self, other: &Rect) -> f64 {
        let w = self.right().min(other.right()) - self.x.max(other.x);
        let h = self.bottom().min(other.bottom()) - self.y.max(other.y);
        if w > 0.0 && h > 0.0 {
            w * h
        } else {
            0.0
        }
    }

    pub fn contains_point(&self, x: f64, y: f64) -> bool {
        x >= self.x && x <= self.right() && y >= self.y && y <= self.bottom()
    }

    /// True when every edge differs by at most `tolerance` points.
    pub fn approx_eq(&self, other: &Rect, tolerance: f64) -> bool {
        (self.x - other.x).abs() <= tolerance
            && (self.y - other.y).abs() <= tolerance
            && (self.width - other.width).abs() <= tolerance
            && (self.height - other.height).abs() <= tolerance
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Layout {
    /// Binary space partitioning that alternates split direction (Hyprland "dwindle").
    #[default]
    Dwindle,
    /// One main pane on the left, remaining windows stacked on the right (xmonad "Tall").
    Tall,
    /// One main pane on top, remaining windows side by side below.
    Wide,
    /// Every window fills the area; only the focused one is visible.
    Fullscreen,
}

impl Layout {
    /// Next layout in the cycle dwindle, tall, wide, fullscreen.
    pub fn next(self) -> Layout {
        match self {
            Layout::Dwindle => Layout::Tall,
            Layout::Tall => Layout::Wide,
            Layout::Wide => Layout::Fullscreen,
            Layout::Fullscreen => Layout::Dwindle,
        }
    }

    pub fn parse(name: &str) -> Option<Layout> {
        match name {
            "dwindle" | "bsp" => Some(Layout::Dwindle),
            "tall" => Some(Layout::Tall),
            "wide" => Some(Layout::Wide),
            "fullscreen" => Some(Layout::Fullscreen),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct Params {
    /// Space between adjacent windows.
    pub gap: f64,
    /// Space between windows and the area edge.
    pub outer_gap: f64,
    /// Share of the area given to the main pane / first split, in (0, 1).
    pub main_ratio: f64,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            gap: 8.0,
            outer_gap: 8.0,
            main_ratio: 0.5,
        }
    }
}

/// One rectangle per window, in window order. Empty for zero windows.
pub fn compute(layout: Layout, area: Rect, count: usize, params: Params) -> Vec<Rect> {
    if count == 0 {
        return Vec::new();
    }
    let area = area.inset(params.outer_gap);
    let ratio = params.main_ratio.clamp(0.1, 0.9);
    match layout {
        Layout::Fullscreen => vec![area; count],
        Layout::Dwindle => dwindle(area, count, params.gap, ratio),
        Layout::Tall => main_and_stack(area, count, params.gap, ratio, false),
        Layout::Wide => main_and_stack(area, count, params.gap, ratio, true),
    }
}

fn dwindle(area: Rect, count: usize, gap: f64, ratio: f64) -> Vec<Rect> {
    let mut rects = Vec::with_capacity(count);
    let mut rest = area;
    for i in 0..count {
        if i == count - 1 {
            rects.push(rest);
            break;
        }
        // Split along the longer side so panes stay close to square.
        if rest.width >= rest.height {
            let first = ((rest.width - gap) * ratio).max(0.0);
            rects.push(Rect::new(rest.x, rest.y, first, rest.height));
            rest = Rect::new(
                rest.x + first + gap,
                rest.y,
                (rest.width - first - gap).max(0.0),
                rest.height,
            );
        } else {
            let first = ((rest.height - gap) * ratio).max(0.0);
            rects.push(Rect::new(rest.x, rest.y, rest.width, first));
            rest = Rect::new(
                rest.x,
                rest.y + first + gap,
                rest.width,
                (rest.height - first - gap).max(0.0),
            );
        }
    }
    rects
}

fn main_and_stack(area: Rect, count: usize, gap: f64, ratio: f64, horizontal: bool) -> Vec<Rect> {
    if count == 1 {
        return vec![area];
    }
    let (main, stack) = if horizontal {
        let h = ((area.height - gap) * ratio).max(0.0);
        (
            Rect::new(area.x, area.y, area.width, h),
            Rect::new(
                area.x,
                area.y + h + gap,
                area.width,
                (area.height - h - gap).max(0.0),
            ),
        )
    } else {
        let w = ((area.width - gap) * ratio).max(0.0);
        (
            Rect::new(area.x, area.y, w, area.height),
            Rect::new(
                area.x + w + gap,
                area.y,
                (area.width - w - gap).max(0.0),
                area.height,
            ),
        )
    };
    let n = count - 1;
    let mut rects = vec![main];
    for i in 0..n {
        let rect = if horizontal {
            let w = (stack.width - gap * (n as f64 - 1.0)) / n as f64;
            Rect::new(stack.x + i as f64 * (w + gap), stack.y, w, stack.height)
        } else {
            let h = (stack.height - gap * (n as f64 - 1.0)) / n as f64;
            Rect::new(stack.x, stack.y + i as f64 * (h + gap), stack.width, h)
        };
        rects.push(rect);
    }
    rects
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Rect = Rect::new(0.0, 25.0, 1600.0, 900.0);

    fn params(gap: f64) -> Params {
        Params {
            gap,
            outer_gap: gap,
            main_ratio: 0.5,
        }
    }

    fn assert_tiles(layout: Layout, n: usize) {
        let p = params(10.0);
        let rects = compute(layout, AREA, n, p);
        assert_eq!(rects.len(), n);
        let bounds = AREA.inset(p.outer_gap);
        for (i, a) in rects.iter().enumerate() {
            assert!(
                a.width > 0.0 && a.height > 0.0,
                "{layout:?} n={n} window {i} is empty"
            );
            assert!(
                a.x >= bounds.x - 1e-6 && a.right() <= bounds.right() + 1e-6,
                "{layout:?} n={n} x overflow"
            );
            assert!(
                a.y >= bounds.y - 1e-6 && a.bottom() <= bounds.bottom() + 1e-6,
                "{layout:?} n={n} y overflow"
            );
            for b in &rects[i + 1..] {
                assert!(
                    !a.inset(-0.0).intersects(b),
                    "{layout:?} n={n} windows overlap: {a:?} {b:?}"
                );
            }
        }
    }

    #[test]
    fn tiling_layouts_never_overlap_or_overflow() {
        for layout in [Layout::Dwindle, Layout::Tall, Layout::Wide] {
            for n in 1..=12 {
                assert_tiles(layout, n);
            }
        }
    }

    #[test]
    fn zero_windows_yield_nothing() {
        assert!(compute(Layout::Dwindle, AREA, 0, Params::default()).is_empty());
    }

    #[test]
    fn single_window_fills_the_inset_area() {
        for layout in [
            Layout::Dwindle,
            Layout::Tall,
            Layout::Wide,
            Layout::Fullscreen,
        ] {
            let rects = compute(layout, AREA, 1, params(10.0));
            assert_eq!(rects, vec![AREA.inset(10.0)]);
        }
    }

    #[test]
    fn dwindle_leaves_exactly_the_gap_between_two_windows() {
        let rects = compute(Layout::Dwindle, AREA, 2, params(10.0));
        assert!((rects[1].x - rects[0].right() - 10.0).abs() < 1e-9);
    }

    #[test]
    fn tall_puts_main_left_and_stacks_the_rest() {
        let rects = compute(Layout::Tall, AREA, 3, params(0.0));
        assert_eq!(rects[0].height, AREA.height);
        assert_eq!(rects[1].x, rects[2].x);
        assert!(rects[2].y > rects[1].y);
    }

    #[test]
    fn fullscreen_stacks_every_window_on_the_same_rect() {
        let rects = compute(Layout::Fullscreen, AREA, 3, params(5.0));
        assert!(rects.iter().all(|r| *r == rects[0]));
    }

    #[test]
    fn oversized_gaps_do_not_produce_negative_sizes() {
        let rects = compute(
            Layout::Dwindle,
            Rect::new(0.0, 0.0, 100.0, 100.0),
            6,
            params(60.0),
        );
        assert!(rects.iter().all(|r| r.width >= 0.0 && r.height >= 0.0));
    }

    #[test]
    fn layouts_cycle_through_all_four() {
        let mut l = Layout::Dwindle;
        let mut seen = Vec::new();
        for _ in 0..4 {
            seen.push(l);
            l = l.next();
        }
        assert_eq!(l, Layout::Dwindle);
        seen.dedup();
        assert_eq!(seen.len(), 4);
    }

    #[test]
    fn intersection_area_of_overlapping_and_disjoint_rects() {
        let a = Rect::new(0.0, 0.0, 10.0, 10.0);
        assert_eq!(a.intersection_area(&Rect::new(5.0, 5.0, 10.0, 10.0)), 25.0);
        assert_eq!(a.intersection_area(&Rect::new(10.0, 0.0, 5.0, 5.0)), 0.0);
    }

    #[test]
    fn parses_layout_names() {
        assert_eq!(Layout::parse("bsp"), Some(Layout::Dwindle));
        assert_eq!(Layout::parse("nope"), None);
    }
}
