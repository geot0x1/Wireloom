//! Basic geometry plus the fixed metrics used to draw connectors.
//!
//! Connector geometry lives in the IR because pin anchors depend on it: the router, the HTML
//! viewer and every backend must agree on where each pin's wire leaves the drawing.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

impl Point {
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
}

impl std::ops::Add for Point {
    type Output = Point;
    fn add(self, o: Point) -> Point {
        Point::new(self.x + o.x, self.y + o.y)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Size {
    pub w: f64,
    pub h: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn intersects(&self, o: &Rect) -> bool {
        self.x < o.x + o.w && o.x < self.x + self.w && self.y < o.y + o.h && o.y < self.y + self.h
    }

    pub fn inflate(&self, d: f64) -> Rect {
        Rect {
            x: self.x - d,
            y: self.y - d,
            w: self.w + 2.0 * d,
            h: self.h + 2.0 * d,
        }
    }
}

/// Direction in which a wire leaves a pin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Dir {
    Left,
    Right,
    Up,
    Down,
}

impl Dir {
    pub fn parse(s: &str) -> Option<Dir> {
        match s {
            "left" => Some(Dir::Left),
            "right" => Some(Dir::Right),
            "up" => Some(Dir::Up),
            "down" => Some(Dir::Down),
            _ => None,
        }
    }

    pub fn vector(self) -> Point {
        match self {
            Dir::Left => Point::new(-1.0, 0.0),
            Dir::Right => Point::new(1.0, 0.0),
            Dir::Up => Point::new(0.0, -1.0),
            Dir::Down => Point::new(0.0, 1.0),
        }
    }

    pub fn is_horizontal(self) -> bool {
        matches!(self, Dir::Left | Dir::Right)
    }
}

/// Rough width of `text` in px for a sans-serif font. Used for sizing boxes before any browser
/// can measure the text; deliberately generous.
pub fn text_width(text: &str, font_size: f64) -> f64 {
    text.chars()
        .map(|c| {
            if c.is_ascii_uppercase() || !c.is_ascii() {
                0.68
            } else {
                0.58
            }
        })
        .sum::<f64>()
        * font_size
}

/// Length of a pad label, 10 px lettering, as it is drawn and checked.
pub fn pad_label_len(text: &str) -> f64 {
    text_width(text, 10.0) * 0.9
}

pub fn round_up(v: f64, step: f64) -> f64 {
    (v / step).ceil() * step
}

/// Pitch of the drawing grid, in px. Every pin's wire end, every node origin and every bend
/// lies on it, so two pins can always be joined by a straight wire. Pins are 16 px apart
/// (4 steps). The viewer snaps to the same grid.
pub const GRID: f64 = 4.0;

/// Nearest grid line to `v`.
pub fn snap(v: f64) -> f64 {
    (v / GRID).round() * GRID
}

/// Whether `v` lies on a grid line.
pub fn on_grid(v: f64) -> bool {
    (v - snap(v)).abs() < 1e-6
}

/// Side of a splice (knot) node. Its centre, where the wires meet, is half of this from its
/// origin, which is a whole number of grid steps.
pub const SPLICE: f64 = 2.0 * GRID;

/// Standard length of the straight stub a wire runs out of a pin before its first bend.
pub const PIN_STUB: f64 = 12.0;

/// Metrics for drawing a connector. Computed once during lowering.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConnectorGeom {
    pub size: Size,
    pub header_h: f64,
    /// Cavity face grid (mating view), relative to the node origin.
    pub face: Rect,
    pub cell: f64,
    /// Baseline of the view caption under the face grid.
    pub caption_y: f64,
    /// Top of the first pin-list row.
    pub rows_top: f64,
    pub row_h: f64,
    /// Pin-name column x (left aligned) and label column x.
    pub name_x: f64,
    pub label_x: f64,
}

impl ConnectorGeom {
    pub const CELL: f64 = 16.0;
    pub const ROW_H: f64 = 16.0;
    pub const HEADER_H: f64 = 34.0;
    pub const FONT: f64 = 11.0;

    /// Lays out a connector with `rows × cols` cavities and the given pin names / labels.
    pub fn compute(
        rows: u32,
        cols: u32,
        header: &[&str],
        pins: &[(&str, Option<&str>)],
    ) -> ConnectorGeom {
        let cell = Self::CELL;
        let pad = 10.0;
        let face_w = f64::from(cols) * cell;
        let face_h = f64::from(rows) * cell;
        let name_w = pins
            .iter()
            .map(|(n, _)| text_width(n, Self::FONT))
            .fold(0.0, f64::max);
        let label_w = pins
            .iter()
            .filter_map(|(_, l)| *l)
            .map(|l| text_width(l, Self::FONT))
            .fold(0.0, f64::max);
        let header_w = header
            .iter()
            .map(|h| text_width(h, 12.0))
            .fold(0.0, f64::max);
        let caption_w = text_width("REAR VIEW · wire side", 8.0);
        let rows_w = pad + name_w + if label_w > 0.0 { 12.0 + label_w } else { 0.0 } + pad;
        let width = round_up(
            [
                face_w + 2.0 * pad,
                rows_w,
                header_w + 2.0 * pad,
                caption_w + 2.0 * pad,
                100.0,
            ]
            .into_iter()
            .fold(0.0, f64::max),
            2.0 * GRID,
        );
        let face = Rect {
            x: snap((width - face_w) / 2.0),
            y: Self::HEADER_H + 8.0,
            w: face_w,
            h: face_h,
        };
        let caption_y = face.y + face_h + 12.0;
        // Row centres (the pins' wire ends) fall on the grid: ROW_H / 2 is a whole number of steps.
        let rows_top = round_up(caption_y + 8.0, GRID);
        let height = round_up(rows_top + pins.len() as f64 * Self::ROW_H + 6.0, 2.0 * GRID);
        ConnectorGeom {
            size: Size {
                w: width,
                h: height,
            },
            header_h: Self::HEADER_H,
            face,
            cell,
            caption_y,
            rows_top,
            row_h: Self::ROW_H,
            name_x: pad,
            label_x: pad + name_w + 12.0,
        }
    }

    /// Vertical centre of pin-list row `i`.
    pub fn row_center(&self, i: usize) -> f64 {
        self.rows_top + (i as f64 + 0.5) * self.row_h
    }
}

/// Fixed size of the title block frame.
pub const TITLE_BLOCK: Size = Size { w: 400.0, h: 120.0 };

/// Height of a `style banner` title, across the top of each sheet.
pub const BANNER_H: f64 = 56.0;
