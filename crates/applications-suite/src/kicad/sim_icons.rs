//! The Spice Simulator's toolbar icons, drawn at KiCad 7's 24 px: Run/Stop's blue play
//! triangle, Add Signals' plot, Probe's pen, Tune's needle and Sim Command's gear, plus
//! the tuner's trash can and a plot tab's close box. Insensitive, every stroke is the
//! theme's insensitive grey.
use crate::desktop_scene::Painter;
use cw_scene::{Color, Rect};

const DARK: Color = Color::rgb(77, 77, 77);
const BLUE: Color = Color::rgb(23, 132, 208);
const OFF: Color = Color::rgb(176, 176, 176);

fn ink(on: bool, c: Color) -> Color {
    if on {
        c
    } else {
        OFF
    }
}

/// Run/Stop Simulation: a solid blue triangle pointing right.
pub fn run(p: &mut Painter, x: i32, y: i32, on: bool) {
    p.path(
        vec![(x + 4, y + 1), (x + 22, y + 12), (x + 4, y + 23)],
        ink(on, BLUE),
    );
}

/// Add Signals: an axis corner with a square wave in blue.
pub fn add_signals(p: &mut Painter, x: i32, y: i32, on: bool) {
    p.line(
        vec![(x + 2, y + 1), (x + 2, y + 21), (x + 23, y + 21)],
        ink(on, DARK),
        1,
    );
    p.line(
        vec![
            (x + 4, y + 18),
            (x + 8, y + 18),
            (x + 8, y + 6),
            (x + 13, y + 6),
            (x + 13, y + 18),
            (x + 17, y + 18),
            (x + 17, y + 6),
            (x + 21, y + 6),
            (x + 21, y + 18),
        ],
        ink(on, BLUE),
        1,
    );
}

/// Probe: a pen held at 45°, its tip down-left.
pub fn probe(p: &mut Painter, x: i32, y: i32, on: bool) {
    let c = ink(on, DARK);
    p.line(vec![(x + 2, y + 22), (x + 7, y + 17)], c, 2);
    p.path(
        vec![
            (x + 6, y + 14),
            (x + 17, y + 3),
            (x + 21, y + 7),
            (x + 10, y + 18),
        ],
        c,
    );
    p.line(
        vec![
            (x + 17, y + 3),
            (x + 20, y),
            (x + 23, y + 3),
            (x + 20, y + 6),
        ],
        c,
        1,
    );
}

/// Tune: a needle, its point down-left.
pub fn tune(p: &mut Painter, x: i32, y: i32, on: bool) {
    let c = ink(on, DARK);
    p.line(vec![(x + 3, y + 22), (x + 16, y + 8)], c, 1);
    p.line(vec![(x + 15, y + 9), (x + 20, y + 3)], c, 3);
}

/// Sim Command: a gear of eight teeth around a hole.
pub fn gear(p: &mut Painter, x: i32, y: i32, on: bool) {
    let c = ink(on, DARK);
    let (cx, cy) = (x + 12, y + 12);
    for (dx, dy) in [
        (0, -9),
        (6, -6),
        (9, 0),
        (6, 6),
        (0, 9),
        (-6, 6),
        (-9, 0),
        (-6, -6),
    ] {
        p.box_(Rect::new(cx + dx - 2, cy + dy - 2, 5, 5), c, 1);
    }
    p.circle(cx, cy, 8, c);
    p.circle(cx, cy, 3, Color::rgb(250, 250, 250));
}

/// The tuner's remove button: a trash can.
pub fn trash(p: &mut Painter, x: i32, y: i32) {
    let c = Color::rgb(46, 46, 46);
    p.box_(Rect::new(x + 5, y + 5, 14, 2), c, 0);
    p.box_(Rect::new(x + 9, y + 3, 6, 2), c, 0);
    p.path(
        vec![
            (x + 6, y + 8),
            (x + 18, y + 8),
            (x + 17, y + 21),
            (x + 7, y + 21),
        ],
        c,
    );
}

/// A plot tab's close box: a small framed cross.
pub fn tab_close(p: &mut Painter, x: i32, y: i32, active: bool) {
    let c = if active {
        Color::rgb(20, 20, 20)
    } else {
        Color::rgb(130, 130, 130)
    };
    p.border(Rect::new(x, y, 11, 11), Color::TRANSPARENT, 0, c);
    p.line(vec![(x + 3, y + 3), (x + 8, y + 8)], c, 1);
    p.line(vec![(x + 8, y + 3), (x + 3, y + 8)], c, 1);
}
