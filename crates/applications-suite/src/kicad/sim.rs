//! KiCad 7's Spice Simulator window: plot tabs over the schematic's analysis commands,
//! each run through `cw_eda::spice`, its signals and cursors, the tuners, the console,
//! the Simulation Command, Add Signals and SPICE Netlist dialogs, and the workbook and
//! CSV files, laid out as KiCad 7.0.11 lays them out at 1280x800 (its window maximized
//! under a 19 px title bar: every y here is the reference's less 19).
//!
//! # The plot canvas
//!
//! A tab's plot is drawn on the canvas KiCad's plot panel is (content 1,116 698x473 in
//! the maximized window; screen 1,135), whose interaction is
//! `kicad:sim:plot:<n>:<x0>:<x1>:<w>:<lin|log>`: the tab's number, the visible x range
//! (Rust's shortest round-trip float text; the run's full range unless zoomed), the
//! canvas width in pixels and the x scale. The plot frame (wxMathPlot's axes box) runs
//! from canvas x [`FRAME_X`] = 81 to `w - 81` (617 at 698: 536 px) and from canvas y
//! [`FRAME_Y`] = 51 to `h - 52` (421 at 473: 370 px). A pointer at canvas x `px` (an `at`
//! of `a` thousandths is `px = a * w / 1000`) stands for
//! `t = clamp((px - 81) / (w - 162), 0, 1)` of the way across, which is `x0 + t (x1 - x0)`
//! on a linear axis and `10^(log x0 + t (log x1 - log x0))` on the AC plot's logarithmic
//! one. At 698 px: `a = 1000 (81 + 536 t) / 698`, so the frame spans `a` = 116.0..884.0
//! and its middle (where Show Cursor puts a cursor: the range's middle, AC's geometric
//! middle) is `a` = 500. Pressing within [`GRAB`] px of a cursor's line grabs it and
//! dragging moves it; the Cursors grid follows live.
use super::sim_icons as icons;
use super::widgets::{self as w, chrome, MenuItem};
use super::{act, Dialog, Kicad};
use crate::desktop_scene::{shared::Align, DesktopTheme, Painter};
use crate::{AppEffect, PointerPhase};
use cw_eda::netlist;
use cw_eda::num::{log10, parse_value, pow10};
use cw_eda::spice::{self, Analysis};
use cw_scene::{Color, Primitive, Rect};
use serde::{Deserialize, Serialize};

/// Longest a stored trace may be; longer results are thinned evenly for drawing (the
/// CSV export simulates the deck again for every point).
pub const TRACE_LIMIT: usize = 2001;
/// The plot frame's distance from the canvas's left and right edges.
pub const FRAME_X: i32 = 81;
/// The plot frame's distance from the canvas's top edge.
pub const FRAME_Y: i32 = 51;
/// The plot frame's distance from the canvas's bottom edge.
pub const FRAME_BOTTOM: i32 = 52;
/// How near a press must be to a cursor's line to grab it, in pixels.
pub const GRAB: f64 = 6.0;
/// wxMathPlot's fit leaves 3% of the data's range above and below it.
const Y_EXTRA: f64 = 0.03;
/// KiCad 7's trace colours, in the order it hands them out.
const PALETTE: [Color; 12] = [
    Color::rgb(0xE4, 0x1A, 0x1C),
    Color::rgb(0x37, 0x7E, 0xB8),
    Color::rgb(0x4D, 0xAF, 0x4A),
    Color::rgb(0x98, 0x4E, 0xA3),
    Color::rgb(0xFF, 0x7F, 0x00),
    Color::rgb(0xFF, 0xFF, 0x33),
    Color::rgb(0xA6, 0x56, 0x28),
    Color::rgb(0xF7, 0x81, 0xBF),
    Color::rgb(0x66, 0xC2, 0xA5),
    Color::rgb(0xFC, 0x8D, 0x62),
    Color::rgb(0x8D, 0xA0, 0xCB),
    Color::rgb(0xE7, 0x8A, 0xC3),
];
const SASH: Color = Color::rgb(199, 199, 199);
const GROUND: Color = Color::rgb(250, 250, 250);
const EMPTY: Color = Color::rgb(234, 234, 234);
const OFF_INK: Color = Color::rgb(160, 160, 160);
const MAG: &str = " (mag)";
const PHASE: &str = " (phase)";

// The 20 px simulator icons in `icons.rs` drew the old simulator's small toolbar; this
// window draws KiCad 7's 24 px ones (`sim_icons.rs`). Kept referenced until `icons.rs`
// (another frame's file) drops them.
const _: [w::Icon; 5] = [
    super::icons::run,
    super::icons::probe,
    super::icons::cursor,
    super::icons::settings,
    super::icons::add_signals,
];

// ---- numbers as KiCad writes them -------------------------------------------------------

fn floor(x: f64) -> f64 {
    let t = x as i64 as f64;
    if t > x {
        t - 1.0
    } else {
        t
    }
}
fn ceil(x: f64) -> f64 {
    -floor(-x)
}
fn strip_zeros(s: &str) -> String {
    if !s.contains('.') {
        return s.to_owned();
    }
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}
/// C's `%g` at `prec` significant digits: what C++'s default ostream writes for a double
/// (`prec` 6), as KiCad's CSV export does.
pub fn fmt_g(v: f64, prec: usize) -> String {
    if v == 0.0 {
        return if v.is_sign_negative() { "-0" } else { "0" }.into();
    }
    if v.is_nan() {
        return "nan".into();
    }
    if v.is_infinite() {
        return if v > 0.0 { "inf" } else { "-inf" }.into();
    }
    let p = prec.max(1);
    let e = format!("{:.*e}", p - 1, v);
    let (mant, exp) = e.split_once('e').unwrap_or((&e, "0"));
    let x: i32 = exp.parse().unwrap_or(0);
    if x < -4 || x >= p as i32 {
        format!(
            "{}e{}{:02}",
            strip_zeros(mant),
            if x < 0 { '-' } else { '+' },
            x.unsigned_abs()
        )
    } else {
        let d = (p as i32 - 1 - x).max(0) as usize;
        strip_zeros(&format!("{v:.d$}"))
    }
}
/// KiCad's `SPICE_VALUE::ToSpiceString`: the value scaled into 1..1000 by an SI prefix,
/// `%g`, then the prefix as SPICE writes it (`2.5m`, `167.852m`, `1k`, `1Meg`).
pub fn spice_string(v: f64) -> String {
    if !v.is_finite() {
        return fmt_g(v, 6);
    }
    let mut base = v;
    let mut prefix = 0i32;
    while base.abs() >= 1000.0 {
        base *= 0.001;
        prefix += 3;
    }
    while base != 0.0 && base.abs() < 1.0 {
        base *= 1000.0;
        prefix -= 3;
    }
    let suffix = match prefix {
        -15 => "f",
        -12 => "p",
        -9 => "n",
        -6 => "u",
        -3 => "m",
        3 => "k",
        6 => "Meg",
        9 => "G",
        12 => "T",
        _ => "",
    };
    format!("{}{suffix}", fmt_g(base, 6))
}
/// C's `%.5e`, as ngspice prints its reference value (`0.00000e+00`).
fn fmt_e5(v: f64) -> String {
    let e = format!("{v:.5e}");
    let (mant, exp) = e.split_once('e').unwrap_or((&e, "0"));
    let x: i32 = exp.parse().unwrap_or(0);
    format!(
        "{mant}e{}{:02}",
        if x < 0 { '-' } else { '+' },
        x.unsigned_abs()
    )
}
/// wxMathPlot's SI suffix for a tick label (KiCad's `getSISuffix`).
fn si_suffix(x: f64, unit: &str) -> (i32, String) {
    const POWERS: [(i32, &str); 10] = [
        (-18, "a"),
        (-15, "f"),
        (-12, "p"),
        (-9, "n"),
        (-6, "u"),
        (-3, "m"),
        (0, ""),
        (3, "k"),
        (6, "M"),
        (9, "G"),
    ];
    if x == 0.0 {
        return (0, unit.to_owned());
    }
    for (e, s) in POWERS {
        let r = pow10(e as f64);
        if x.abs() >= r && x.abs() < r * 1000.0 {
            return (e, format!("{s}{unit}"));
        }
    }
    (0, unit.to_owned())
}
/// KiCad's `countDecimalDigits`: the decimals a tick needs, up to `max`.
fn decimal_digits(x: f64, max: i32) -> usize {
    if x.is_nan() {
        return 0;
    }
    let mut k = ((x - floor(x)) * pow10(max as f64)) as i64;
    while k != 0 && (k % 10 == 0 || k % 10 == 9) {
        k /= 10;
    }
    let mut n = 0;
    while k != 0 {
        n += 1;
        k /= 10;
    }
    n
}
/// A linear axis's labels: one SI suffix for the axis, from its largest visible value,
/// and as many decimals as the finest tick needs.
fn lin_labels(ticks: &[f64], abs_max: f64, unit: &str) -> Vec<String> {
    let (power, suffix) = si_suffix(abs_max, unit);
    let sf = pow10(power as f64);
    let digits = ticks
        .iter()
        .map(|t| decimal_digits(t / sf, 3))
        .max()
        .unwrap_or(0);
    ticks
        .iter()
        .map(|t| format!("{:.digits$}{suffix}", t / sf))
        .collect()
}
/// A logarithmic axis's label: each decade with its own suffix (`1Hz`, `10kHz`).
fn log_label(v: f64, unit: &str) -> String {
    let (power, suffix) = si_suffix(v, unit);
    let x = v / pow10(power as f64);
    let d = decimal_digits(x, 3);
    format!("{x:.d$}{suffix}")
}
/// wxMathPlot's ticks: of the steps that cut the range into 10..20 parts, the one a
/// round number fits best; the tick nearest zero moved onto it.
fn compute_ticks(vmin: f64, vmax: f64) -> Vec<f64> {
    let span = (vmax - vmin).abs();
    if !span.is_finite() || span <= 0.0 {
        return vec![];
    }
    let mut min_err = 1e12;
    let mut best = 1.0;
    for i in (10..=20).step_by(2) {
        let cur = span / i as f64;
        let base = pow10(floor(log10(cur)));
        let step = floor(cur / base) * base;
        let err = (cur - step).abs();
        if err < min_err {
            min_err = err;
            best = step;
        }
    }
    if best <= 0.0 {
        return vec![];
    }
    let mut v = floor(vmin / best) * best;
    let mut zero = 1e8f64;
    let mut ticks = vec![];
    while v < vmax && ticks.len() < 200 {
        ticks.push(v);
        zero = zero.min(v.abs());
        v += best;
    }
    if zero <= best {
        for t in &mut ticks {
            *t -= zero;
        }
    }
    ticks
}

// ---- results ------------------------------------------------------------------------

/// One simulated quantity. Values are f64 bit patterns: exact in every snapshot, so a
/// cursor reads what the engine computed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trace {
    pub name: String,
    /// The value (an AC run's: its gain in dB).
    pub y: Vec<u64>,
    /// AC phase in degrees; empty for every other analysis.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub phase: Vec<u64>,
}
/// What a run produced, thinned to [`TRACE_LIMIT`] points for drawing.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plot {
    /// `op`, `dc`, `ac` or `tran`.
    pub kind: String,
    pub x_label: String,
    pub x: Vec<u64>,
    pub traces: Vec<Trace>,
    /// Points the engine reported (the console's "No. of Data Rows").
    #[serde(default)]
    pub points: usize,
}
pub fn bits(v: f64) -> u64 {
    v.to_bits()
}
pub fn val(b: u64) -> f64 {
    f64::from_bits(b)
}
/// Linear interpolation over sorted `xs`, exactly as `cw_eda::spice::SimResult::value_at`.
fn interpolate(xs: &[f64], ys: &[f64], at: f64) -> Option<f64> {
    if xs.is_empty() {
        return ys.first().copied();
    }
    let i = xs.partition_point(|v| *v < at);
    if i == 0 {
        return ys.first().copied();
    }
    if i >= xs.len() || i >= ys.len() {
        return ys.last().copied();
    }
    let (x0, x1) = (xs[i - 1], xs[i]);
    let (y0, y1) = (ys[i - 1], ys[i]);
    Some(if x1 == x0 {
        y1
    } else {
        y0 + (y1 - y0) * (at - x0) / (x1 - x0)
    })
}
/// A Signals row's name split into the signal and the part of it shown: an AC signal is
/// two rows, `V(/out) (mag)` and `V(/out) (phase)`.
fn split_row(row: &str) -> (&str, Part) {
    if let Some(b) = row.strip_suffix(MAG) {
        (b, Part::Mag)
    } else if let Some(b) = row.strip_suffix(PHASE) {
        (b, Part::Phase)
    } else {
        (row, Part::Value)
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Value,
    Mag,
    Phase,
}
impl Plot {
    pub fn trace(&self, name: &str) -> Option<&Trace> {
        self.traces
            .iter()
            .find(|t| t.name.eq_ignore_ascii_case(name))
    }
    pub fn xs(&self) -> Vec<f64> {
        self.x.iter().map(|b| val(*b)).collect()
    }
    /// The values a Signals row plots.
    pub fn row(&self, row: &str) -> Option<Vec<f64>> {
        let (base, part) = split_row(row);
        let t = self.trace(base)?;
        let v = if part == Part::Phase { &t.phase } else { &t.y };
        Some(v.iter().map(|b| val(*b)).collect())
    }
    /// A row's value at `x`, linearly interpolated as KiCad's cursor reads it.
    pub fn value_at(&self, row: &str, x: f64) -> Option<f64> {
        interpolate(&self.xs(), &self.row(row)?, x)
    }
    fn from_result(r: &spice::SimResult) -> Plot {
        let kind = analysis_kind(&r.analysis);
        let n = r.x.len();
        let stride = n.div_ceil(TRACE_LIMIT).max(1);
        let keep: Vec<usize> = if n == 0 {
            vec![0]
        } else {
            let mut v: Vec<usize> = (0..n).step_by(stride).collect();
            if v.last() != Some(&(n - 1)) {
                v.push(n - 1);
            }
            v
        };
        let x = if n == 0 {
            vec![]
        } else {
            keep.iter().map(|i| bits(r.x[*i])).collect()
        };
        let traces = r
            .signals
            .iter()
            .map(|s| {
                if kind == "ac" {
                    Trace {
                        name: s.name.clone(),
                        y: keep
                            .iter()
                            .filter(|i| **i < s.re.len())
                            .map(|i| bits(s.db(*i)))
                            .collect(),
                        phase: keep
                            .iter()
                            .filter(|i| **i < s.re.len())
                            .map(|i| bits(s.phase_deg(*i)))
                            .collect(),
                    }
                } else {
                    Trace {
                        name: s.name.clone(),
                        y: keep
                            .iter()
                            .filter_map(|i| s.re.get(*i))
                            .map(|v| bits(*v))
                            .collect(),
                        phase: vec![],
                    }
                }
            })
            .collect();
        Plot {
            kind: kind.into(),
            x_label: x_caption(kind).into(),
            x,
            traces,
            points: n,
        }
    }
}
fn analysis_kind(a: &Analysis) -> &'static str {
    match a {
        Analysis::Op => "op",
        Analysis::Dc { .. } => "dc",
        Analysis::Ac { .. } => "ac",
        Analysis::Tran { .. } => "tran",
    }
}
/// The analysis a command (or a block of directives) asks for: `tran`, `ac`, `dc`, `op`.
pub fn kind_of(command: &str) -> &'static str {
    for line in command.lines() {
        let head = line
            .split_whitespace()
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        match head.as_str() {
            ".tran" => return "tran",
            ".ac" => return "ac",
            ".dc" => return "dc",
            ".op" => return "op",
            _ => {}
        }
    }
    "tran"
}
fn x_caption(kind: &str) -> &'static str {
    match kind {
        "ac" => "Frequency",
        "dc" => "Voltage (swept)",
        "op" => "",
        _ => "Time",
    }
}
/// The axis captions: left, right.
fn y_captions(kind: &str) -> (&'static str, &'static str) {
    match kind {
        "ac" => ("Gain", "Phase"),
        "op" => ("", ""),
        _ => ("Voltage", "Current"),
    }
}
/// KiCad's SIM_TYPE numbering, which the workbook records.
fn sim_type(kind: &str) -> u32 {
    match kind {
        "ac" => 1,
        "dc" => 2,
        "op" => 5,
        _ => 9,
    }
}
/// Whether a row is drawn against the right-hand axis (a current, or an AC phase).
fn on_right(kind: &str, row: &str) -> bool {
    let (base, part) = split_row(row);
    if kind == "ac" {
        part == Part::Phase
    } else {
        base.starts_with("I(") || base.starts_with("i(")
    }
}

/// ngspice's "Initial Transient Solution" table for a KiCad deck: the nodes in the order
/// the device lines name them, with the `.probe alli` probe node ngspice puts in front of
/// each resistor's, capacitor's and inductor's second terminal, then the branches
/// (capacitors, inductors, voltage sources, resistors), each with its value at the first
/// time point.
fn initial_solution(deck: &str, r: &spice::SimResult) -> Vec<(String, f64)> {
    let at0 = |name: &str| {
        r.signal(name)
            .and_then(|s| s.re.first().copied())
            .unwrap_or(0.0)
    };
    let ground = |n: &str| n == "0" || n.eq_ignore_ascii_case("gnd");
    let mut nodes: Vec<(String, f64)> = vec![];
    let push = |nodes: &mut Vec<(String, f64)>, name: String, v: f64| {
        if !nodes.iter().any(|(n, _)| *n == name) {
            nodes.push((name, v));
        }
    };
    let mut branches: [Vec<(String, f64)>; 4] = Default::default();
    for line in deck.lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        if words.len() < 3 || words[0].starts_with('.') || words[0].starts_with('*') {
            continue;
        }
        let dev = words[0].to_ascii_lowercase();
        let (a, b) = (words[1], words[2]);
        let probed = matches!(dev.as_bytes()[0], b'r' | b'c' | b'l');
        if !ground(a) {
            push(&mut nodes, a.to_ascii_lowercase(), at0(&format!("V({a})")));
        }
        if probed {
            let vb = if ground(b) {
                0.0
            } else {
                at0(&format!("V({b})"))
            };
            push(
                &mut nodes,
                format!("probe_int_{}_{dev}", b.to_ascii_lowercase()),
                vb,
            );
        }
        if !ground(b) {
            push(&mut nodes, b.to_ascii_lowercase(), at0(&format!("V({b})")));
        }
        let slot = match dev.as_bytes()[0] {
            b'c' => 0,
            b'l' => 1,
            b'v' => 2,
            b'r' => 3,
            _ => continue,
        };
        branches[slot].push((format!("{dev}#branch"), at0(&format!("I({})", words[0]))));
    }
    nodes.extend(branches.into_iter().flatten());
    nodes
}

// ---- state ----------------------------------------------------------------------------

fn yes() -> bool {
    true
}
/// One plot tab: `Plot<number> - <KIND>`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlotTab {
    pub number: u32,
    /// Its analysis command (`.tran 10u 5m`).
    pub command: String,
    /// The deck its last run simulated, kept so an export can simulate it again.
    #[serde(default)]
    pub deck: String,
    #[serde(default)]
    pub plot: Option<Plot>,
    /// Signals rows, sorted as KiCad sorts its list.
    #[serde(default)]
    pub signals: Vec<String>,
    /// Each row's colour: the first of KiCad's palette no other row had when it was added.
    #[serde(default)]
    pub colors: Vec<(String, u8)>,
    /// Rows showing a cursor, and where (x, f64 bits).
    #[serde(default)]
    pub cursors: Vec<(String, u64)>,
    #[serde(default = "yes")]
    pub grid: bool,
    #[serde(default)]
    pub legend: bool,
    #[serde(default)]
    pub dotted: bool,
    #[serde(default)]
    pub white: bool,
    /// The visible x range when zoomed (f64 bits); `None` fits the data.
    #[serde(default)]
    pub zoom: Option<(u64, u64)>,
}
impl PlotTab {
    fn new(number: u32, command: &str) -> Self {
        Self {
            number,
            command: command.to_owned(),
            deck: String::new(),
            plot: None,
            signals: vec![],
            colors: vec![],
            cursors: vec![],
            grid: true,
            legend: false,
            dotted: false,
            white: false,
            zoom: None,
        }
    }
    pub fn kind(&self) -> &'static str {
        kind_of(&self.command)
    }
    pub fn title(&self) -> String {
        format!("Plot{} - {}", self.number, self.kind().to_ascii_uppercase())
    }
    fn color(&self, row: &str) -> Color {
        let i = self
            .colors
            .iter()
            .find(|(n, _)| n == row)
            .map(|(_, c)| *c as usize)
            .or_else(|| self.signals.iter().position(|s| s == row))
            .unwrap_or(0);
        PALETTE[i % PALETTE.len()]
    }
    /// Give a new row the first colour no row has.
    fn assign_color(&mut self, row: &str) {
        self.colors
            .retain(|(n, _)| self.signals.contains(n) && n != row);
        let free = (0..PALETTE.len() as u8)
            .find(|c| !self.colors.iter().any(|(_, k)| k == c))
            .unwrap_or(0);
        self.colors.push((row.to_owned(), free));
    }
    fn cursor(&self, row: &str) -> Option<f64> {
        self.cursors
            .iter()
            .find(|(n, _)| n == row)
            .map(|(_, b)| val(*b))
    }
    /// The x range on screen.
    fn x_range(&self) -> Option<(f64, f64)> {
        if let Some((a, b)) = self.zoom {
            return Some((val(a), val(b)));
        }
        let p = self.plot.as_ref()?;
        let (a, b) = (val(*p.x.first()?), val(*p.x.last()?));
        (b > a).then_some((a, b))
    }
    /// Add a signal's rows (an AC signal's two), keeping the list sorted.
    fn add(&mut self, signal: &str) -> bool {
        let rows: Vec<String> = if self.kind() == "ac" {
            vec![format!("{signal}{MAG}"), format!("{signal}{PHASE}")]
        } else {
            vec![signal.to_owned()]
        };
        let mut added = false;
        for r in rows {
            if !self.signals.contains(&r) {
                self.signals.push(r.clone());
                self.assign_color(&r);
                added = true;
            }
        }
        self.signals.sort();
        added
    }
}
/// A tuner in the Tune pane: the part, and its slider's top, value and bottom as typed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tuner {
    pub reference: String,
    pub max: String,
    pub value: String,
    pub min: String,
}
impl Tuner {
    /// The slider's position, 0 (bottom) to 100 (top).
    fn slider(&self) -> i32 {
        let (Some(lo), Some(hi), Some(v)) = (
            parse_value(&self.min),
            parse_value(&self.max),
            parse_value(&self.value),
        ) else {
            return 50;
        };
        if hi <= lo {
            return 50;
        }
        (((v - lo) / (hi - lo)) * 100.0 + 0.5).clamp(0.0, 100.0) as i32
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SimState {
    /// The analysis, as the schematic's SPICE directive (`.tran 10u 5m`).
    pub command: String,
    #[serde(default)]
    pub tabs: Vec<PlotTab>,
    /// The tab in front.
    #[serde(default)]
    pub current: usize,
    /// The number the last plot tab was given.
    #[serde(default)]
    pub next_plot: u32,
    pub log: Vec<String>,
    /// The schematic's probe tool is armed.
    pub probing: bool,
    /// The schematic's tune tool is armed.
    #[serde(default)]
    pub tuning: bool,
    /// A run has finished: Add Signals, Probe and Tune become sensitive.
    #[serde(default)]
    pub ran: bool,
    /// The workbook has changed since it was saved.
    #[serde(default)]
    pub dirty: bool,
    /// Where the workbook was saved or opened from.
    #[serde(default)]
    pub workbook: Option<String>,
    #[serde(default)]
    pub tuners: Vec<Tuner>,
}
impl SimState {
    pub fn tab(&self) -> Option<&PlotTab> {
        self.tabs.get(self.current)
    }
    fn tab_mut(&mut self) -> Option<&mut PlotTab> {
        self.tabs.get_mut(self.current)
    }
}

/// The simulator window's own state: the selected Signals row, its popup menu, the tuner
/// field being typed in and the cursor being dragged.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SimUi {
    #[serde(default)]
    pub selected: Option<String>,
    /// The Signals row whose popup menu is open, and its highlighted item (1 Remove
    /// Signal, 2 Show/Hide Cursor; 0 none).
    #[serde(default)]
    pub popup: Option<String>,
    #[serde(default)]
    pub popup_item: u8,
    /// The tuner field typed into: `<ref>:value`, `<ref>:max` or `<ref>:min`.
    #[serde(default)]
    pub focus: Option<String>,
    /// The row whose cursor is being dragged.
    #[serde(default)]
    pub drag: Option<String>,
}

// ---- layout -------------------------------------------------------------------------

/// Where everything sits in a frame `w` x `h` (KiCad 7 maximized: 1280x781).
struct Layout {
    lw: u32,
    notebook: Rect,
    canvas: Rect,
    console: Rect,
    rx: i32,
    rw: u32,
    list: Rect,
    cursors_label: i32,
    grid: Rect,
    tune_label: i32,
    tune: i32,
}
const TOP: i32 = 90;
fn layout(w: u32, h: u32) -> Layout {
    let lw = ((u64::from(w) * 700 / 1280) as u32).max(200);
    let body = h.saturating_sub(TOP as u32).max(420);
    let nb_h = body.saturating_sub(186 + 5).max(140);
    let rx = lw as i32 + 5;
    let rw = w.saturating_sub(rx as u32).max(100);
    let sig_h = body.saturating_sub(415).max(60);
    let cy = TOP + sig_h as i32 + 5;
    let ty = cy + 210;
    Layout {
        lw,
        notebook: Rect::new(0, TOP, lw, nb_h),
        canvas: Rect::new(1, TOP + 26, lw - 2, nb_h - 27),
        console: Rect::new(1, TOP + nb_h as i32 + 6, lw - 2, 184),
        rx,
        rw,
        list: Rect::new(rx, TOP + 23, rw, sig_h - 23),
        cursors_label: cy + 5,
        grid: Rect::new(rx, cy + 23, rw, 182),
        tune_label: ty + 5,
        tune: ty + 23,
    }
}
/// The toolbar's buttons: name, description, x, width, command.
const TOOLS: [(&str, &str, i32, u32, &str); 5] = [
    (
        "Run/Stop Simulation",
        "Run Simulation",
        4,
        172,
        "kicad:sim:run",
    ),
    (
        "Add Signals",
        "Add signals to plot",
        176,
        112,
        "kicad:sim:signals",
    ),
    (
        "Probe",
        "Probe signals on the schematic",
        288,
        76,
        "kicad:sim:probe",
    ),
    ("Tune", "Tune component values", 364, 76, "kicad:sim:tune"),
    (
        "Sim Command",
        "Simulation command and settings",
        440,
        132,
        "kicad:sim:settings",
    ),
];

/// Mark everything painted since `mark` that announces nothing as presentational: text
/// wxWidgets draws in its own widgets (the plot, the lists, the console), which GTK does
/// not expose.
fn quiet(p: &mut Painter, mark: usize) {
    for n in &mut p.scene.nodes[mark..] {
        if n.semantic.is_none() {
            n.semantic = Some(cw_scene::Semantic {
                role: "presentation".into(),
                label: String::new(),
                value: None,
                disabled: false,
                focusable: false,
            });
        }
    }
}
/// A region that takes clicks but which the reference does not announce.
fn hidden_region(p: &mut Painter, r: Rect, target: &str, label: &str) {
    p.region(r, target, label);
    w::announce(p, "presentation", None);
}
/// A dashed line, as wxWidgets' long-dash pen draws a cursor.
fn dashed(p: &mut Painter, a: (i32, i32), b: (i32, i32), c: Color) {
    let (on, off) = (10, 6);
    if a.1 == b.1 {
        let mut x = a.0.min(b.0);
        let end = a.0.max(b.0);
        while x < end {
            let len = on.min(end - x).max(1) as u32;
            p.hline(x, a.1, len, c);
            x += on + off;
        }
    } else {
        let mut y = a.1.min(b.1);
        let end = a.1.max(b.1);
        while y < end {
            let len = on.min(end - y).max(1) as u32;
            p.vline(a.0, y, len, c);
            y += on + off;
        }
    }
}

/// A y axis: the affine map from values to wxMathPlot's plot coordinates (the data's
/// range is 0..1 before any slave rescaling) and its ticks.
struct YAxis {
    sc: f64,
    off: f64,
    ticks: Vec<f64>,
    labels: Vec<String>,
}
impl YAxis {
    fn pc(&self, v: f64) -> f64 {
        (v + self.off) * self.sc
    }
}
fn data_range(rows: &[Vec<f64>]) -> Option<(f64, f64)> {
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for r in rows {
        for v in r {
            if v.is_finite() {
                lo = lo.min(*v);
                hi = hi.max(*v);
            }
        }
    }
    if !lo.is_finite() {
        return None;
    }
    if hi - lo <= 0.0 {
        let d = if hi == 0.0 { 1.0 } else { hi.abs() * 0.1 };
        lo -= d;
        hi += d;
    }
    Some((lo, hi))
}
fn master_axis(range: (f64, f64), unit: &str) -> YAxis {
    let (lo, hi) = range;
    let sc = 1.0 / (hi - lo);
    let off = -lo;
    let (vlo, vhi) = (-Y_EXTRA / sc - off, (1.0 + Y_EXTRA) / sc - off);
    let ticks = compute_ticks(vlo, vhi);
    let labels = lin_labels(&ticks, vlo.abs().max(vhi.abs()), unit);
    YAxis {
        sc,
        off,
        ticks,
        labels,
    }
}
/// wxMathPlot's slave axis (KiCad's `computeSlaveTicks`): rescaled so that its ticks fall
/// on the master's, at a round step.
fn slave_axis(range: (f64, f64), master: &YAxis, unit: &str) -> YAxis {
    if master.ticks.len() < 2 {
        return master_axis(range, unit);
    }
    let (lo, hi) = range;
    let sc0 = 1.0 / (hi - lo);
    let off0 = -lo;
    let p0 = master.pc(master.ticks[0]);
    let p1 = master.pc(master.ticks[1]);
    let dy = (p1 / sc0 - off0) - (p0 / sc0 - off0);
    if dy <= 0.0 || !dy.is_finite() {
        return master_axis(range, unit);
    }
    let exp = floor(log10(dy));
    let base = dy / pow10(exp);
    let step = ceil(2.0 * base) / 2.0 * pow10(exp);
    let minvv = floor((-Y_EXTRA / sc0 - off0) / step) * step;
    let sc = sc0 * dy / step;
    let off = p0 / sc - minvv;
    let ticks: Vec<f64> = master
        .ticks
        .iter()
        .map(|t| master.pc(*t) / sc - off)
        .collect();
    let abs_max = ticks.iter().fold(0.0f64, |m, t| m.max(t.abs()));
    let labels = lin_labels(&ticks, abs_max, unit);
    YAxis {
        sc,
        off,
        ticks,
        labels,
    }
}

fn sim_menus(k: &Kicad) -> Vec<(&'static str, Vec<MenuItem>)> {
    let ok = |t: &str| -> Result<String, &'static str> { Ok(t.to_owned()) };
    let ran = |t: &str| -> Result<String, &'static str> {
        if k.session.sim.ran {
            Ok(t.to_owned())
        } else {
            Err("run a simulation first")
        }
    };
    vec![
        (
            "File",
            vec![
                MenuItem::new("New Plot", "Ctrl+N", ok("kicad:sim:newplot")),
                MenuItem::new("Open Workbook...", "Ctrl+O", ok("kicad:sim:openwbk")).sep(),
                MenuItem::new("Save Workbook", "Ctrl+S", ok("kicad:sim:savewbk")),
                MenuItem::new(
                    "Save Workbook As...",
                    "Shift+Ctrl+S",
                    ok("kicad:sim:savewbkas"),
                ),
                MenuItem::new(
                    "Export Current Plot as PNG...",
                    "",
                    ok("kicad:sim:exportpng"),
                )
                .sep(),
                MenuItem::new(
                    "Export Current Plot as CSV...",
                    "",
                    ok("kicad:sim:exportcsv"),
                ),
                MenuItem::new("Close", "Ctrl+W", ok("kicad:sim:close")).sep(),
            ],
        ),
        (
            "Simulation",
            vec![
                MenuItem::new("Run Simulation", "Ctrl+R", ok("kicad:sim:run")),
                MenuItem::new("Add Signals…", "Ctrl+A", ran("kicad:sim:signals")).sep(),
                MenuItem::new("Probe from schematics", "Ctrl+P", ran("kicad:sim:probe")),
                MenuItem::new("Tune Component Value", "Ctrl+T", ran("kicad:sim:tune")),
                MenuItem::new("Show SPICE Netlist…", "", ok("kicad:sim:netlist")).sep(),
                MenuItem::new("Settings…", "", ok("kicad:sim:settings")).sep(),
            ],
        ),
        (
            "View",
            vec![
                MenuItem::new("Zoom In", "", ok("kicad:sim:view:zoomin")),
                MenuItem::new("Zoom Out", "", ok("kicad:sim:view:zoomout")),
                MenuItem::new("Fit on Screen", "", ok("kicad:sim:view:fit")),
                MenuItem::new("Show Grid", "", ok("kicad:sim:view:grid")).sep(),
                MenuItem::new("Show Legend", "", ok("kicad:sim:view:legend")),
                MenuItem::new("Dotted Current/Phase", "", ok("kicad:sim:view:dotted")).sep(),
                MenuItem::new("White Background", "", ok("kicad:sim:view:white")),
            ],
        ),
    ]
}
/// The menus' labels, for the tests.
#[cfg(test)]
pub fn menu_labels(k: &Kicad) -> Vec<(String, Vec<String>)> {
    sim_menus(k)
        .into_iter()
        .map(|(t, items)| (t.to_owned(), items.into_iter().map(|i| i.label).collect()))
        .collect()
}

/// Parse a modifier key chord into its modifiers (sorted) and key, lowercased.
fn chord(key: &str) -> (bool, bool, String) {
    let parts: Vec<String> = key.split('+').map(|s| s.to_ascii_lowercase()).collect();
    let (mods, last) = parts.split_at(parts.len().saturating_sub(1));
    let ctrl = mods
        .iter()
        .any(|m| m == "ctrl" || m == "meta" || m == "cmd");
    let shift = mods.iter().any(|m| m == "shift");
    (ctrl, shift, last.first().cloned().unwrap_or_default())
}

impl Kicad {
    // ---- window ------------------------------------------------------------------
    /// " [Unsaved] — Spice Simulator", "* [Unsaved] — …" once changed, "<workbook> — …"
    /// once saved and "*<workbook> — …" changed again.
    pub(super) fn sim_title(&self, theme: DesktopTheme) -> String {
        let sim = &self.session.sim;
        let star = if sim.dirty && theme != DesktopTheme::Macos {
            "*"
        } else {
            ""
        };
        let name = match &sim.workbook {
            Some(path) => {
                let file = path.rsplit('/').next().unwrap_or(path);
                file.strip_suffix(".wbk").unwrap_or(file).to_owned()
            }
            None => " [Unsaved]".to_owned(),
        };
        format!("{star}{name} — Spice Simulator")
    }
    pub(super) fn sim_accepts_text(&self) -> bool {
        self.frame == super::Frame::Simulator && self.ui.sim.focus.is_some()
    }
    /// Text typed into the focused tuner field.
    pub(super) fn sim_text(&mut self, text: &str) -> Result<Vec<AppEffect>, String> {
        let focus = self.ui.sim.focus.clone().ok_or("no field is focused")?;
        let all = std::mem::take(&mut self.ui.select_all);
        let field = self
            .tuner_field(&focus)
            .ok_or("the focused field is gone")?;
        if all {
            field.clear();
        }
        super::super::push_bounded(field, text, 64);
        Ok(vec![])
    }
    fn tuner_field(&mut self, focus: &str) -> Option<&mut String> {
        let (r, f) = focus.rsplit_once(':')?;
        let t = self
            .session
            .sim
            .tuners
            .iter_mut()
            .find(|t| t.reference == r)?;
        match f {
            "value" => Some(&mut t.value),
            "max" => Some(&mut t.max),
            "min" => Some(&mut t.min),
            _ => None,
        }
    }

    // ---- simulation --------------------------------------------------------------------
    fn project_name(&self) -> String {
        self.session
            .project
            .as_ref()
            .map(|p| p.name.clone())
            .unwrap_or_else(|| "untitled".into())
    }
    /// The schematic with every tuner's value in place of its part's.
    fn tuned_schematic(&self) -> cw_eda::schematic::Schematic {
        let mut s = self.session.schematic.clone();
        for t in &self.session.sim.tuners {
            if let Some(sym) = s.symbols.iter_mut().find(|x| x.reference() == t.reference) {
                sym.set_field("Value", &t.value);
            }
        }
        s
    }
    /// The deck KiCad would simulate for `command`.
    fn deck_for(&self, command: &str) -> Result<netlist::SpiceDeck, String> {
        netlist::spice_netlist(&self.tuned_schematic(), &self.project_name(), Some(command))
    }
    /// The command the frame starts from: the current tab's, else the sheet's.
    fn current_command(&self) -> String {
        if let Some(t) = self.session.sim.tab() {
            return t.command.clone();
        }
        if !self.session.sim.command.trim().is_empty() {
            return self.session.sim.command.clone();
        }
        self.session
            .schematic
            .sim_command()
            .map(|t| t.text.clone())
            .unwrap_or_default()
    }
    fn new_tab(&mut self, command: &str) {
        let sim = &mut self.session.sim;
        sim.next_plot += 1;
        sim.tabs.push(PlotTab::new(sim.next_plot, command));
        sim.current = sim.tabs.len() - 1;
    }
    /// Run the current tab's command (making the first tab from the sheet's directive);
    /// `quietly` is a tuner's re-run, whose console starts as ngspice's background thread
    /// reports.
    fn run_simulation(&mut self, quietly: bool) {
        if self.session.sim.tabs.is_empty() {
            let command = self.current_command();
            if command.trim().is_empty() {
                self.open_sim_settings();
                return;
            }
            self.new_tab(&command);
        }
        let command = self.current_command();
        let mut log: Vec<String> = if quietly {
            vec!["Background thread stopped with timeout = 0".into()]
        } else {
            vec![
                "Note: No compatibility mode selected!".into(),
                "Circuit: KiCad schematic".into(),
            ]
        };
        let deck = match self.deck_for(&command) {
            Ok(d) => d,
            Err(e) => {
                log.extend(e.lines().map(|l| format!("Error: {l}")));
                self.session.sim.log = log;
                self.ui.status = "Simulation failed".into();
                return;
            }
        };
        let result = spice::parse(&deck.text).and_then(|c| {
            let a = c.analyses.first().cloned().unwrap_or(Analysis::Op);
            c.simulate(&a)
        });
        match result {
            Ok(r) => {
                log.push("Doing analysis at TEMP = 27.000000 and TNOM = 27.000000".into());
                log.push("Using SPARSE 1.3 as Direct Linear Solver".into());
                let plot = Plot::from_result(&r);
                if plot.kind == "tran" {
                    log.push("Initial Transient Solution".into());
                    log.push("--------------------------".into());
                    log.push(format!("{:<39}{:>7}", "Node", "Voltage"));
                    log.push(format!("{:<39}{:>7}", "----", "-------"));
                    for (name, v) in initial_solution(&deck.text, &r) {
                        log.push(format!("{name:<39}{:>7}", fmt_g(v, 6)));
                    }
                }
                if plot.kind == "op" {
                    for t in &plot.traces {
                        let v = t.y.first().map(|b| val(*b)).unwrap_or(0.0);
                        log.push(format!("{} = {}", t.name, fmt_g(v, 6)));
                    }
                } else {
                    let first = r.x.first().copied().unwrap_or(0.0);
                    log.push(format!(" Reference value :  {}\r", fmt_e5(first)));
                    log.push(format!("No. of Data Rows : {}", r.x.len()));
                }
                let sim = &mut self.session.sim;
                sim.ran = true;
                if let Some(tab) = sim.tab_mut() {
                    // Rows the new results no longer have drop off the plot.
                    tab.signals.retain(|s| plot.row(s).is_some());
                    let keep = tab.signals.clone();
                    tab.cursors.retain(|(n, _)| keep.contains(n));
                    tab.plot = Some(plot);
                    tab.deck = deck.text.clone();
                }
                sim.log = log;
                self.ui.status = format!("Simulation complete ({})", command.trim());
            }
            Err(e) => {
                log.extend(e.lines().map(str::to_owned));
                self.session.sim.log = log;
                self.ui.status = "Simulation failed".into();
            }
        }
    }
    /// The signals the current tab's last run offers, sorted (an AC run's voltages only).
    fn offered_signals(&self) -> Vec<String> {
        let Some(tab) = self.session.sim.tab() else {
            return vec![];
        };
        let Some(p) = &tab.plot else {
            return vec![];
        };
        let mut v: Vec<String> = p
            .traces
            .iter()
            .map(|t| t.name.clone())
            .filter(|n| p.kind != "ac" || n.starts_with("V("))
            .collect();
        v.sort();
        v
    }
    /// A signal added to the current tab (from Add Signals or the schematic's probe).
    pub(super) fn add_signal(&mut self, signal: &str) -> Result<(), String> {
        let name = self
            .offered_signals()
            .into_iter()
            .find(|s| s.eq_ignore_ascii_case(signal))
            .ok_or_else(|| format!("{signal} is not a signal of this simulation"))?;
        let sim = &mut self.session.sim;
        let tab = sim.tab_mut().ok_or("no plot is open")?;
        if tab.add(&name) {
            sim.dirty = true;
        }
        Ok(())
    }
    /// The schematic's probe clicked on a net: its voltage goes on the plot.
    pub(super) fn probe_net(&mut self, net: &str) -> Result<(), String> {
        let conn = cw_eda::connectivity::analyze(&self.session.schematic);
        let node = conn
            .nets
            .iter()
            .find(|n| n.name == net)
            .map(netlist::deck_node)
            .unwrap_or_else(|| netlist::spice_node(net));
        let signal = format!("V({node})");
        self.add_signal(&signal)?;
        self.ui.status = format!("Probed {signal}");
        Ok(())
    }
    /// The schematic's tune tool clicked on a part: a tuner for it in the Tune pane.
    pub(super) fn add_tuner(&mut self, reference: &str, value: &str) -> Result<(), String> {
        if self
            .session
            .sim
            .tuners
            .iter()
            .any(|t| t.reference == reference)
        {
            return Ok(());
        }
        let v = parse_value(value).ok_or_else(|| format!("{reference}'s value is not a number"))?;
        self.session.sim.tuners.push(Tuner {
            reference: reference.to_owned(),
            max: spice_string(v * 2.0),
            value: spice_string(v),
            min: spice_string(v / 2.0),
        });
        self.ui.status = format!("Tuning {reference}");
        Ok(())
    }

    // ---- commands ----------------------------------------------------------------------
    fn need_run(&self) -> Result<(), String> {
        if self.session.sim.ran {
            Ok(())
        } else {
            Err("run a simulation first".into())
        }
    }
    fn tab_index(&self, n: &str) -> Result<usize, String> {
        let n: u32 = n.parse().map_err(|_| "bad plot number")?;
        self.session
            .sim
            .tabs
            .iter()
            .position(|t| t.number == n)
            .ok_or_else(|| format!("there is no Plot{n}"))
    }
    pub(super) fn sim_command(
        &mut self,
        window: u64,
        rest: &str,
    ) -> Result<Vec<AppEffect>, String> {
        let (head, arg) = rest.split_once(':').unwrap_or((rest, ""));
        if head != "tuner" {
            self.ui.sim.focus = None;
        }
        if !matches!(head, "remove" | "cursor") && !(head == "signal" && arg.ends_with(":context"))
        {
            self.ui.sim.popup = None;
        }
        match head {
            "run" => {
                self.run_simulation(false);
                Ok(vec![])
            }
            "settings" => {
                self.open_sim_settings();
                Ok(vec![])
            }
            "signals" => {
                self.need_run()?;
                self.ui.dialog = Some(Dialog::AddSignals {
                    chosen: vec![],
                    name: String::new(),
                    added: false,
                });
                self.ui.focus = None;
                Ok(vec![])
            }
            "probe" => {
                self.need_run()?;
                self.session.sim.probing = true;
                self.session.sim.tuning = false;
                self.ui.status = "Click a wire or pin in the schematic to plot it".into();
                self.launch_frame(window, "sch")
            }
            "tune" => {
                self.need_run()?;
                self.session.sim.tuning = true;
                self.session.sim.probing = false;
                self.ui.status = "Click a part in the schematic to tune its value".into();
                self.launch_frame(window, "sch")
            }
            "netlist" => {
                let command = self.current_command();
                let text = match self.deck_for(&command) {
                    Ok(d) => d.text,
                    Err(e) => e,
                };
                self.ui.dialog = Some(Dialog::SimNetlist { text });
                Ok(vec![])
            }
            "newplot" => {
                let command = self.current_command();
                if command.trim().is_empty() {
                    return Err("set up a simulation command first".into());
                }
                self.new_tab(&command);
                self.session.sim.dirty = true;
                Ok(vec![])
            }
            "openwbk" => {
                self.session.project.as_ref().ok_or("No project is open")?;
                self.open_file_dialog("open", "");
                Ok(vec![])
            }
            "savewbk" => {
                if let Some(path) = self.session.sim.workbook.clone() {
                    return self.write_workbook(window, &path);
                }
                let name = format!("{}.wbk", self.project_name());
                self.open_file_dialog("wbk", &name);
                Ok(vec![])
            }
            "savewbkas" => {
                let name = match &self.session.sim.workbook {
                    Some(p) => p.rsplit('/').next().unwrap_or(p).to_owned(),
                    None => format!("{}.wbk", self.project_name()),
                };
                self.open_file_dialog("wbk", &name);
                Ok(vec![])
            }
            "exportcsv" => {
                let tab = self.session.sim.tab().ok_or("there is no plot to export")?;
                if tab.deck.is_empty() {
                    return Err("run the simulation before exporting its plot".into());
                }
                self.open_file_dialog("csv", "");
                Ok(vec![])
            }
            "exportpng" | "close" => Err(w::NOT_SIMULATED.into()),
            "view" => self.sim_view(arg),
            "tab" => {
                let i = self.tab_index(arg)?;
                self.session.sim.current = i;
                self.ui.sim.selected = None;
                Ok(vec![])
            }
            "tabclose" => {
                let i = self.tab_index(arg)?;
                let sim = &mut self.session.sim;
                sim.tabs.remove(i);
                if sim.current >= i && sim.current > 0 {
                    sim.current -= 1;
                }
                sim.current = sim.current.min(sim.tabs.len().saturating_sub(1));
                sim.dirty = true;
                Ok(vec![])
            }
            "signal" => {
                if let Some(name) = arg.strip_suffix(":context") {
                    self.signal_row(name)?;
                    self.ui.sim.selected = Some(name.to_owned());
                    self.ui.sim.popup = Some(name.to_owned());
                    self.ui.sim.popup_item = 0;
                } else {
                    self.signal_row(arg)?;
                    self.ui.sim.selected = Some(arg.to_owned());
                }
                Ok(vec![])
            }
            "remove" => {
                self.signal_row(arg)?;
                let sim = &mut self.session.sim;
                if let Some(tab) = sim.tab_mut() {
                    tab.signals.retain(|s| s != arg);
                    tab.colors.retain(|(s, _)| s != arg);
                    tab.cursors.retain(|(s, _)| s != arg);
                }
                sim.dirty = true;
                self.ui.sim.popup = None;
                if self.ui.sim.selected.as_deref() == Some(arg) {
                    self.ui.sim.selected = None;
                }
                Ok(vec![])
            }
            "cursor" => {
                self.signal_row(arg)?;
                self.ui.sim.popup = None;
                let tab = self.session.sim.tab_mut().ok_or("no plot is open")?;
                if let Some(i) = tab.cursors.iter().position(|(n, _)| n == arg) {
                    tab.cursors.remove(i);
                } else {
                    let (a, b) = tab.x_range().ok_or("run the simulation first")?;
                    let mid = if tab.kind() == "ac" && a > 0.0 {
                        pow10((log10(a) + log10(b)) / 2.0)
                    } else {
                        (a + b) / 2.0
                    };
                    tab.cursors.push((arg.to_owned(), bits(mid)));
                }
                Ok(vec![])
            }
            "tuner" => self.tuner_command(arg),
            other => Err(format!("unknown simulator command {other}")),
        }
    }
    fn signal_row(&self, name: &str) -> Result<(), String> {
        let tab = self.session.sim.tab().ok_or("no plot is open")?;
        if tab.signals.iter().any(|s| s == name) {
            Ok(())
        } else {
            Err(format!("{name} is not on the plot"))
        }
    }
    fn sim_view(&mut self, arg: &str) -> Result<Vec<AppEffect>, String> {
        let tab = self.session.sim.tab_mut().ok_or("there is no plot")?;
        match arg {
            "grid" => tab.grid = !tab.grid,
            "legend" => tab.legend = !tab.legend,
            "dotted" => tab.dotted = !tab.dotted,
            "white" => tab.white = !tab.white,
            "fit" => tab.zoom = None,
            "zoomin" | "zoomout" => {
                let (a, b) = tab.x_range().ok_or("run the simulation first")?;
                let f = if arg == "zoomin" { 0.25 } else { -0.5 };
                tab.zoom = if tab.kind() == "ac" && a > 0.0 {
                    let (la, lb) = (log10(a), log10(b));
                    let d = (lb - la) * f;
                    Some((bits(pow10(la + d)), bits(pow10(lb - d))))
                } else {
                    let d = (b - a) * f;
                    Some((bits(a + d), bits(b - d)))
                };
            }
            other => return Err(format!("unknown view command {other}")),
        }
        Ok(vec![])
    }
    fn tuner_command(&mut self, arg: &str) -> Result<Vec<AppEffect>, String> {
        let (r, what) = arg.rsplit_once(':').ok_or("bad tuner")?;
        let i = self
            .session
            .sim
            .tuners
            .iter()
            .position(|t| t.reference == r)
            .ok_or_else(|| format!("{r} is not being tuned"))?;
        match what {
            "value" | "max" | "min" => {
                self.ui.sim.focus = Some(arg.to_owned());
                self.ui.select_all = false;
                Ok(vec![])
            }
            "slider" => Ok(vec![]),
            "remove" => {
                self.session.sim.tuners.remove(i);
                self.ui.sim.focus = None;
                Ok(vec![])
            }
            "save" => {
                let t = self.session.sim.tuners[i].clone();
                let before = self.session.schematic.clone();
                self.session.sch_history.record(&before);
                let sym = self
                    .session
                    .schematic
                    .symbols
                    .iter_mut()
                    .find(|s| s.reference() == t.reference)
                    .ok_or_else(|| format!("{} is not on the sheet", t.reference))?;
                sym.set_field("Value", &t.value);
                self.session.sch_dirty = true;
                self.ui.status = format!("{} set to {}", t.reference, t.value);
                Ok(vec![])
            }
            other => Err(format!("unknown tuner control {other}")),
        }
    }
    /// Enter in a tuner field: the value re-runs the simulation, the range moves the
    /// slider.
    fn tuner_enter(&mut self) -> Result<Vec<AppEffect>, String> {
        let focus = self.ui.sim.focus.clone().ok_or("no field is focused")?;
        let text = self.tuner_field(&focus).cloned().unwrap_or_default();
        let v = parse_value(&text).ok_or_else(|| format!("'{text}' is not a value"))?;
        if let Some(f) = self.tuner_field(&focus) {
            *f = spice_string(v);
        }
        if focus.ends_with(":value") && self.session.sim.ran {
            self.run_simulation(true);
        }
        Ok(vec![])
    }
    pub(super) fn sim_key(&mut self, window: u64, key: &str) -> Result<Vec<AppEffect>, String> {
        if self.ui.sim.focus.is_some() {
            match key {
                "Enter" | "Return" => return self.tuner_enter(),
                "Backspace" => {
                    let focus = self.ui.sim.focus.clone().unwrap_or_default();
                    let all = std::mem::take(&mut self.ui.select_all);
                    if let Some(f) = self.tuner_field(&focus) {
                        if all {
                            f.clear();
                        } else {
                            f.pop();
                        }
                    }
                    return Ok(vec![]);
                }
                "Escape" => {
                    self.ui.sim.focus = None;
                    return Ok(vec![]);
                }
                // The caret of a tuner's field stays at the end of its text.
                "End" => return Ok(vec![]),
                "Ctrl+a" | "Ctrl+A" | "Meta+a" => {
                    self.ui.select_all = true;
                    return Ok(vec![]);
                }
                _ => {}
            }
        }
        if let Some(row) = self.ui.sim.popup.clone() {
            return match key {
                "Escape" => {
                    self.ui.sim.popup = None;
                    Ok(vec![])
                }
                "Down" | "ArrowDown" => {
                    self.ui.sim.popup_item = if self.ui.sim.popup_item == 1 { 2 } else { 1 };
                    Ok(vec![])
                }
                "Up" | "ArrowUp" => {
                    self.ui.sim.popup_item = if self.ui.sim.popup_item == 2 { 1 } else { 2 };
                    Ok(vec![])
                }
                "Enter" | "Return" => match self.ui.sim.popup_item {
                    1 => self.sim_command(window, &format!("remove:{row}")),
                    2 => self.sim_command(window, &format!("cursor:{row}")),
                    _ => {
                        self.ui.sim.popup = None;
                        Ok(vec![])
                    }
                },
                _ => Ok(vec![]),
            };
        }
        let (ctrl, shift, k) = chord(key);
        let command = match (ctrl, shift, k.as_str()) {
            (true, false, "r") => "run",
            (true, false, "a") => "signals",
            (true, false, "p") => "probe",
            (true, false, "t") => "tune",
            (true, false, "n") => "newplot",
            (true, false, "o") => "openwbk",
            (true, false, "s") => "savewbk",
            (true, true, "s") => "savewbkas",
            (true, false, "w") => "close",
            (false, false, "f5") => "run",
            _ => return Err(format!("unsupported simulator key {key}")),
        };
        self.sim_command(window, command)
    }
    /// A pointer on the plot canvas or a tuner's slider.
    pub(super) fn sim_pointer(
        &mut self,
        phase: PointerPhase,
        rest: &str,
        x: i32,
        y: i32,
    ) -> Result<Vec<AppEffect>, String> {
        self.ui.sim.popup = None;
        if let Some(r) = rest
            .strip_prefix("tuner:")
            .and_then(|r| r.strip_suffix(":slider"))
        {
            return self.slider_pointer(phase, r, y);
        }
        let args: Vec<&str> = rest
            .strip_prefix("plot:")
            .ok_or("not a simulator surface")?
            .split(':')
            .collect();
        let num = |i: usize| -> Result<f64, String> {
            args.get(i)
                .and_then(|v| v.parse::<f64>().ok())
                .ok_or_else(|| "bad plot".to_owned())
        };
        let (x0, x1, width) = (num(1)?, num(2)?, num(3)?);
        let log = args.get(4) == Some(&"log");
        let fw = (width - 2.0 * FRAME_X as f64).max(1.0);
        let t = ((x as f64 - FRAME_X as f64) / fw).clamp(0.0, 1.0);
        let logs = log && x0 > 0.0 && x1 > 0.0;
        let at = if logs {
            pow10(log10(x0) + (log10(x1) - log10(x0)) * t)
        } else {
            x0 + (x1 - x0) * t
        };
        // Where a value's line is on the canvas.
        let column = |v: f64| -> f64 {
            let u = if logs {
                (log10(v.max(1e-300)) - log10(x0)) / (log10(x1) - log10(x0))
            } else {
                (v - x0) / (x1 - x0)
            };
            FRAME_X as f64 + u * fw
        };
        let Some(tab) = self.session.sim.tab_mut() else {
            return Ok(vec![]);
        };
        match phase {
            PointerPhase::Down => {
                // KiCad's cursor is grabbed by its line, a few pixels either side.
                let near = tab
                    .cursors
                    .iter()
                    .map(|c| ((column(val(c.1)) - x as f64).abs(), c))
                    .filter(|(d, _)| *d <= GRAB)
                    .min_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal))
                    .map(|(_, c)| c.0.clone());
                if let Some(row) = near {
                    if let Some(c) = tab.cursors.iter_mut().find(|c| c.0 == row) {
                        c.1 = bits(at);
                    }
                    self.ui.sim.drag = Some(row);
                }
            }
            PointerPhase::Move | PointerPhase::Up => {
                if let Some(row) = self.ui.sim.drag.clone() {
                    if let Some(c) = tab.cursors.iter_mut().find(|c| c.0 == row) {
                        c.1 = bits(at);
                    }
                }
                if phase == PointerPhase::Up {
                    self.ui.sim.drag = None;
                }
            }
            PointerPhase::Cancel => self.ui.sim.drag = None,
        }
        Ok(vec![])
    }
    fn slider_pointer(
        &mut self,
        phase: PointerPhase,
        r: &str,
        y: i32,
    ) -> Result<Vec<AppEffect>, String> {
        let t = self
            .session
            .sim
            .tuners
            .iter_mut()
            .find(|t| t.reference == r)
            .ok_or_else(|| format!("{r} is not being tuned"))?;
        let (lo, hi) = (
            parse_value(&t.min).ok_or("bad minimum")?,
            parse_value(&t.max).ok_or("bad maximum")?,
        );
        let pos = ((84 - y) as f64 / 84.0).clamp(0.0, 1.0);
        let pos = (pos * 100.0 + 0.5) as i32 as f64 / 100.0;
        if phase != PointerPhase::Cancel {
            t.value = spice_string(lo + (hi - lo) * pos);
        }
        if phase == PointerPhase::Up && self.session.sim.ran {
            self.run_simulation(true);
        }
        Ok(vec![])
    }

    // ---- dialogs -----------------------------------------------------------------------
    fn open_file_dialog(&mut self, purpose: &str, name: &str) {
        self.ui.dialog = Some(Dialog::SimFile {
            purpose: purpose.into(),
            name: name.into(),
            error: String::new(),
        });
        self.ui.focus = Some("filename".into());
    }
    /// Settings… and Sim Command: the Simulation Command dialog on the current command's
    /// tab, filled from it.
    fn open_sim_settings(&mut self) {
        let cmd = self.current_command();
        let words: Vec<&str> = cmd.split_whitespace().collect();
        let get = |i: usize| words.get(i).map(|s| s.to_string()).unwrap_or_default();
        let head = words
            .first()
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        let one_line = cmd.trim().lines().count() <= 1;
        let tab = match head.as_str() {
            ".ac" if one_line => 0,
            ".dc" if one_line => 1,
            ".op" if one_line => 2,
            ".tran" if one_line => 3,
            "" => 3,
            _ => 4,
        };
        let is = |t: u8| tab == t;
        let source = self
            .session
            .schematic
            .symbols
            .iter()
            .find(|s| {
                s.lib().is_some_and(|l| {
                    matches!(
                        l.spice,
                        cw_eda::symbols::Spice::VoltageSource
                            | cw_eda::symbols::Spice::CurrentSource
                    )
                })
            })
            .map(|s| s.reference().to_owned())
            .unwrap_or_default();
        let pick = |t: u8, i: usize| if is(t) { get(i) } else { String::new() };
        let fields = vec![
            ("points".to_owned(), pick(0, 2)),
            ("fstart".to_owned(), pick(0, 3)),
            ("fstop".to_owned(), pick(0, 4)),
            ("dcsource".to_owned(), if is(1) { get(1) } else { source }),
            ("dcstart".to_owned(), pick(1, 2)),
            ("dcstop".to_owned(), pick(1, 3)),
            ("dcstep".to_owned(), pick(1, 4)),
            ("tstep".to_owned(), pick(3, 1)),
            ("tstop".to_owned(), pick(3, 2)),
            ("tstart".to_owned(), pick(3, 3)),
            ("directives".to_owned(), cmd.trim().to_owned()),
        ];
        self.ui.dialog = Some(Dialog::SimSettings {
            tab,
            fields,
            error: String::new(),
            off: 0,
        });
        self.ui.focus = match tab {
            0 => Some("points".into()),
            3 => Some("tstep".into()),
            4 => Some("directives".into()),
            _ => None,
        };
    }
    pub(super) fn sim_dialog(&mut self, window: u64, rest: &str) -> Result<Vec<AppEffect>, String> {
        let dialog = self.ui.dialog.clone().ok_or("no dialog is open")?;
        let (cmd, arg) = rest.split_once(':').unwrap_or((rest, ""));
        match dialog {
            Dialog::SimSettings {
                tab,
                mut fields,
                off,
                ..
            } => match cmd {
                "tab" => {
                    let t: u8 = arg.parse().map_err(|_| "bad tab")?;
                    self.ui.dialog = Some(Dialog::SimSettings {
                        tab: t.min(4),
                        fields,
                        error: String::new(),
                        off,
                    });
                    self.ui.focus = None;
                    Ok(vec![])
                }
                "check" => {
                    let i: u8 = arg.parse().map_err(|_| "bad check box")?;
                    self.ui.dialog = Some(Dialog::SimSettings {
                        tab,
                        fields,
                        error: String::new(),
                        off: off ^ (1 << i.min(7)),
                    });
                    Ok(vec![])
                }
                "load" => {
                    let text = self
                        .session
                        .schematic
                        .sim_command()
                        .map(|t| t.text.clone())
                        .unwrap_or_default();
                    if let Some(f) = fields.iter_mut().find(|(k, _)| k == "directives") {
                        f.1 = text;
                    }
                    self.ui.dialog = Some(Dialog::SimSettings {
                        tab,
                        fields,
                        error: String::new(),
                        off,
                    });
                    Ok(vec![])
                }
                "swap" | "combo" => Ok(vec![]),
                "ok" => {
                    let get = |k: &str| {
                        fields
                            .iter()
                            .find(|(n, _)| n == k)
                            .map(|(_, v)| v.trim().to_owned())
                            .unwrap_or_default()
                    };
                    let (numbers, optional): (&[&str], &[&str]) = match tab {
                        0 => (&["points", "fstart", "fstop"], &[]),
                        1 => (&["dcstart", "dcstop", "dcstep"], &[]),
                        3 => (&["tstep", "tstop"], &["tstart"]),
                        _ => (&[], &[]),
                    };
                    for n in numbers.iter().chain(optional) {
                        let v = get(n);
                        if (v.is_empty() && optional.contains(n)) || parse_value(&v).is_some() {
                            continue;
                        }
                        self.ui.dialog = Some(Dialog::SimSettings {
                            tab,
                            error: format!("'{v}' is not a valid value"),
                            fields,
                            off,
                        });
                        return Ok(vec![]);
                    }
                    let command = match tab {
                        0 => format!(
                            ".ac dec {} {} {}",
                            get("points"),
                            get("fstart"),
                            get("fstop")
                        ),
                        1 => format!(
                            ".dc {} {} {} {}",
                            get("dcsource"),
                            get("dcstart"),
                            get("dcstop"),
                            get("dcstep")
                        ),
                        2 => ".op".to_owned(),
                        3 => {
                            let init = get("tstart");
                            if init.is_empty() {
                                format!(".tran {} {}", get("tstep"), get("tstop"))
                            } else {
                                format!(".tran {} {} {init}", get("tstep"), get("tstop"))
                            }
                        }
                        _ => get("directives"),
                    };
                    if command.trim().is_empty() {
                        self.ui.dialog = Some(Dialog::SimSettings {
                            tab,
                            error: "No simulation command".into(),
                            fields,
                            off,
                        });
                        return Ok(vec![]);
                    }
                    self.apply_sim_command(&command);
                    self.close_dialog();
                    Ok(vec![])
                }
                other => Err(format!("unknown analysis command {other}")),
            },
            Dialog::AddSignals {
                mut chosen,
                name,
                added,
            } => match cmd {
                "signal" => {
                    if !self.offered_signals().iter().any(|s| s == arg) {
                        return Err(format!("{arg} is not a signal of this simulation"));
                    }
                    if let Some(i) = chosen.iter().position(|s| s == arg) {
                        chosen.remove(i);
                    } else {
                        chosen.push(arg.to_owned());
                    }
                    self.ui.dialog = Some(Dialog::AddSignals {
                        chosen,
                        name,
                        added,
                    });
                    Ok(vec![])
                }
                // Return or a double click: the highlighted signals go on the plot and the
                // dialog stays, its Cancel now Done.
                "add" => {
                    let mut list = chosen.clone();
                    if !arg.is_empty() && !list.iter().any(|s| s == arg) {
                        list.push(arg.to_owned());
                    }
                    list.sort();
                    if list.is_empty() && !name.trim().is_empty() {
                        list.push(name.trim().to_owned());
                    }
                    for s in &list {
                        self.add_signal(s)?;
                    }
                    self.ui.dialog = Some(Dialog::AddSignals {
                        chosen: list,
                        name,
                        added: true,
                    });
                    Ok(vec![])
                }
                "ok" => {
                    let mut list = chosen;
                    list.sort();
                    if !name.trim().is_empty() {
                        list.push(name.trim().to_owned());
                    }
                    for s in &list {
                        self.add_signal(s)?;
                    }
                    self.close_dialog();
                    Ok(vec![])
                }
                other => Err(format!("unknown signals command {other}")),
            },
            Dialog::SimNetlist { .. } => match cmd {
                "ok" => {
                    self.close_dialog();
                    Ok(vec![])
                }
                other => Err(format!("unknown netlist command {other}")),
            },
            Dialog::SimFile { purpose, name, .. } => match cmd {
                "save" | "ok" => self.file_dialog_done(window, &purpose, name.trim()),
                other => Err(format!("unknown file dialog command {other}")),
            },
            _ => Err("not a simulator dialog".into()),
        }
    }
    /// OK in Simulation Command: the command goes on the sheet as its directive, and on a
    /// plot tab (a new one for another analysis).
    fn apply_sim_command(&mut self, command: &str) {
        let before = self.session.schematic.clone();
        self.session.sch_history.record(&before);
        self.session.schematic.set_sim_command(command);
        self.session.sch_dirty = true;
        self.session.sim.command = command.to_owned();
        self.session.sim.dirty = true;
        let kind = kind_of(command);
        match self.session.sim.tab_mut() {
            Some(t) if t.kind() == kind => t.command = command.to_owned(),
            _ => self.new_tab(command),
        }
        self.ui.status = format!("Simulation command: {}", command.trim());
    }
    fn file_dialog_done(
        &mut self,
        window: u64,
        purpose: &str,
        name: &str,
    ) -> Result<Vec<AppEffect>, String> {
        if name.is_empty() {
            return Err("type a file name first".into());
        }
        let dir = self
            .session
            .project
            .as_ref()
            .map(|p| p.dir.clone())
            .ok_or("No project is open")?;
        let ext = match purpose {
            "csv" => ".csv",
            _ => ".wbk",
        };
        let file = if name.contains('.') {
            name.to_owned()
        } else {
            format!("{name}{ext}")
        };
        // GTK's chooser takes a path in its name field: absolute, from home (`~/`), or
        // from its folder. Home is above the project's Documents/KiCad folder.
        let path = if file.starts_with('/') {
            file
        } else if let Some(rest) = file.strip_prefix("~/") {
            let home = dir.split("/Documents/").next().unwrap_or(&dir);
            format!("{home}/{rest}")
        } else {
            format!("{dir}/{file}")
        };
        self.close_dialog();
        match purpose {
            "csv" => {
                let content = self.plot_csv()?;
                self.ui.status = format!("Saved {path}");
                Ok(vec![
                    AppEffect::WriteFile {
                        window,
                        path,
                        content,
                    },
                    AppEffect::ListDirectory {
                        window,
                        tab: 0,
                        path: dir,
                    },
                ])
            }
            "open" => Ok(vec![AppEffect::ReadFiles {
                window,
                tag: "wbk".into(),
                paths: vec![path],
            }]),
            _ => self.write_workbook(window, &path),
        }
    }

    // ---- files ---------------------------------------------------------------------------
    /// The current plot as KiCad writes it: `;` after every field, CRLF, the x column then
    /// the rows in the list's order, every point the engine accepted (the deck simulated
    /// again: the stored traces are thinned for drawing).
    pub fn plot_csv(&self) -> Result<String, String> {
        let tab = self.session.sim.tab().ok_or("there is no plot")?;
        if tab.deck.is_empty() {
            return Err("run the simulation first".into());
        }
        let r = spice::parse(&tab.deck).and_then(|c| {
            let a = c.analyses.first().cloned().unwrap_or(Analysis::Op);
            c.simulate(&a)
        })?;
        let ac = matches!(r.analysis, Analysis::Ac { .. });
        let x_name = match r.analysis {
            Analysis::Ac { .. } => "frequency".to_owned(),
            Analysis::Tran { .. } => "time".to_owned(),
            _ => r.x_name.clone(),
        };
        let mut columns: Vec<Vec<f64>> = vec![];
        for row in &tab.signals {
            let (base, part) = split_row(row);
            let s = r.signal(base).ok_or_else(|| format!("{base} is gone"))?;
            let n = s.re.len();
            columns.push(match part {
                Part::Mag if ac => (0..n).map(|i| s.db(i)).collect(),
                Part::Phase if ac => (0..n).map(|i| s.phase_deg(i)).collect(),
                _ => s.re.clone(),
            });
        }
        let mut out = format!("{x_name};");
        for row in &tab.signals {
            out.push_str(row);
            out.push(';');
        }
        out.push_str("\r\n");
        for (i, x) in r.x.iter().enumerate() {
            out.push_str(&fmt_g(*x, 6));
            out.push(';');
            for c in &columns {
                out.push_str(&fmt_g(c.get(i).copied().unwrap_or(0.0), 6));
                out.push(';');
            }
            out.push_str("\r\n");
        }
        Ok(out)
    }
    /// The workbook as KiCad 7 writes it (`version 2`).
    pub fn workbook_text(&self) -> String {
        let tabs = &self.session.sim.tabs;
        let mut s = format!("version 2\n{}\n", tabs.len());
        for t in tabs {
            let kind = t.kind();
            let command: Vec<&str> = t.command.trim().lines().map(str::trim_end).collect();
            s.push_str(&format!(
                "{}\n{}{{return}}.kicad adjustpaths{{return}}.save all{{return}}.probe alli\n{}\n",
                sim_type(kind),
                command.join("{return}"),
                t.signals.len()
            ));
            for row in &t.signals {
                let (base, part) = split_row(row);
                let current = base.starts_with("I(") || base.starts_with("i(");
                let code = match part {
                    Part::Mag => 8,
                    Part::Phase => 4,
                    Part::Value => 0,
                } + if current { 2 } else { 1 };
                s.push_str(&format!("{code}\n{base}\n \n"));
            }
        }
        s
    }
    fn write_workbook(&mut self, window: u64, path: &str) -> Result<Vec<AppEffect>, String> {
        let content = self.workbook_text();
        let sim = &mut self.session.sim;
        sim.workbook = Some(path.to_owned());
        sim.dirty = false;
        self.ui.status = format!("Saved {path}");
        let dir = path
            .rsplit_once('/')
            .map(|(d, _)| d.to_owned())
            .unwrap_or_default();
        Ok(vec![
            AppEffect::WriteFile {
                window,
                path: path.to_owned(),
                content,
            },
            AppEffect::ListDirectory {
                window,
                tab: 0,
                path: dir,
            },
        ])
    }
    /// A workbook's plots and their signals back as tabs; their data comes with the next
    /// run.
    pub fn read_workbook(&mut self, path: &str, text: &str) -> Result<(), String> {
        let mut lines = text.lines().map(|l| l.trim_end_matches('\r'));
        let mut next = || lines.next().ok_or("the workbook ends early");
        let first = next()?;
        let count: usize = if first.starts_with("version") {
            next()?.trim().parse().map_err(|_| "bad plot count")?
        } else {
            first.trim().parse().map_err(|_| "bad plot count")?
        };
        let mut tabs = vec![];
        for n in 0..count {
            let code: u32 = next()?.trim().parse().map_err(|_| "bad plot type")?;
            let command: Vec<String> = next()?
                .split("{return}")
                .map(str::trim)
                .filter(|l| {
                    !l.is_empty()
                        && !l.eq_ignore_ascii_case(".kicad adjustpaths")
                        && !l.eq_ignore_ascii_case(".save all")
                        && !l.eq_ignore_ascii_case(".probe alli")
                })
                .map(str::to_owned)
                .collect();
            let mut tab = PlotTab::new(n as u32 + 1, &command.join("\n"));
            let _ = code;
            let traces: usize = next()?.trim().parse().map_err(|_| "bad trace count")?;
            for _ in 0..traces {
                let t: u32 = next()?.trim().parse().map_err(|_| "bad trace type")?;
                let name = next()?.trim().to_owned();
                let _param = next()?;
                let row = if t & 8 != 0 {
                    format!("{name}{MAG}")
                } else if t & 4 != 0 {
                    format!("{name}{PHASE}")
                } else {
                    name
                };
                if !tab.signals.contains(&row) {
                    tab.signals.push(row.clone());
                    tab.assign_color(&row);
                }
            }
            tab.signals.sort();
            tabs.push(tab);
        }
        let sim = &mut self.session.sim;
        sim.next_plot = tabs.len() as u32;
        sim.tabs = tabs;
        sim.current = 0;
        sim.workbook = Some(path.to_owned());
        sim.dirty = false;
        if let Some(t) = sim.tabs.first() {
            sim.command = t.command.clone();
        }
        Ok(())
    }
    pub(super) fn sim_files_read(
        &mut self,
        files: Vec<(String, Result<String, String>)>,
    ) -> Vec<AppEffect> {
        for (path, result) in files {
            match result.and_then(|t| self.read_workbook(&path, &t)) {
                Ok(()) => self.ui.status = format!("Opened {path}"),
                Err(e) => self.ui.status = format!("{path}: {e}"),
            }
        }
        self.touch();
        vec![]
    }

    // ---- painting ------------------------------------------------------------------------
    pub(super) fn render_sim(&self, p: &mut Painter, env: &crate::AppEnv<'_>) {
        let (w, h) = (env.width, env.height);
        let c = chrome(env.theme);
        p.scene.background = GROUND;
        let l = layout(w, h);
        let sim = &self.session.sim;
        let tab = sim.tab();
        // Toolbar: KiCad 7's big buttons, icon above label, announced as push buttons.
        p.box_(Rect::new(0, 0, w, TOP as u32), GROUND, 0);
        for (i, (label, _desc, x, bw, target)) in TOOLS.iter().enumerate() {
            let on = !(1..=3).contains(&i) || sim.ran;
            let r = Rect::new(*x, 30, *bw, 57);
            let active = (i == 2 && sim.probing) || (i == 3 && sim.tuning);
            p.button(
                r,
                if active {
                    c.selection
                } else {
                    Color::TRANSPARENT
                },
                c.radius,
                target,
                label,
            );
            if !on {
                if let Some(s) = p.scene.nodes.last_mut().and_then(|n| n.semantic.as_mut()) {
                    s.disabled = true;
                }
            }
            let ix = x + *bw as i32 / 2 - 12;
            match i {
                0 => icons::run(p, ix, 35, on),
                1 => icons::add_signals(p, ix, 35, on),
                2 => icons::probe(p, ix, 35, on),
                3 => icons::tune(p, ix, 35, on),
                _ => icons::gear(p, ix, 35, on),
            }
            p.label(
                *x,
                63,
                *bw,
                label,
                w::TEXT,
                if on { w::INK } else { OFF_INK },
                false,
                Align::Center,
            );
        }
        // The panes, on the sashes' grey.
        p.box_(Rect::new(0, TOP, w, h.saturating_sub(TOP as u32)), SASH, 0);
        self.paint_notebook(p, &l);
        self.paint_console(p, &l);
        self.paint_right(p, &c, &l, w, h);
        let mark = p.scene.nodes.len();
        let menus = sim_menus(self);
        w::menus(p, &c, w, &menus, self.ui.menu.as_deref());
        // GTK names an insensitive item by its label alone, and View's toggles are check
        // items.
        let checks = [
            ("kicad:sim:view:grid", tab.is_some_and(|t| t.grid)),
            ("kicad:sim:view:legend", tab.is_some_and(|t| t.legend)),
            ("kicad:sim:view:dotted", tab.is_some_and(|t| t.dotted)),
            ("kicad:sim:view:white", tab.is_some_and(|t| t.white)),
        ];
        let mut ticks = vec![];
        for n in &mut p.scene.nodes[mark..] {
            if let Some(s) = &mut n.semantic {
                if s.role == "menuitem" && s.disabled {
                    if let Some((label, _)) = s.label.split_once(" — ") {
                        s.label = label.to_owned();
                    }
                }
            }
            if let Some((_, on)) = checks
                .iter()
                .find(|(id, _)| n.interaction.as_deref() == Some(*id))
            {
                n.state = Some(cw_scene::NodeState {
                    checked: Some(*on),
                    ..Default::default()
                });
                if *on {
                    ticks.push((n.bounds, n.z));
                }
            }
        }
        for (b, z) in ticks {
            let keep = p.z;
            p.z = z + 1;
            p.line(
                vec![
                    (b.x + 8, b.y + 13),
                    (b.x + 11, b.y + 16),
                    (b.x + 16, b.y + 9),
                ],
                w::INK,
                1,
            );
            p.z = keep;
        }
    }

    fn paint_notebook(&self, p: &mut Painter, l: &Layout) {
        let sim = &self.session.sim;
        let nb = l.notebook;
        let mark = p.scene.nodes.len();
        p.box_(nb, EMPTY, 0);
        if sim.tabs.is_empty() {
            quiet(p, mark);
            return;
        }
        // The tab strip: wxAuiNotebook's slanted tabs, the current one bold.
        p.box_(Rect::new(1, TOP + 1, l.lw - 2, 25), w::WHITE, 0);
        p.hline(1, TOP + 25, l.lw - 2, Color::rgb(128, 128, 128));
        let mut x = 3;
        let edge = Color::rgb(160, 160, 160);
        for (i, t) in sim.tabs.iter().enumerate() {
            let on = i == sim.current;
            let title = t.title();
            let tw = p.measure(&title, w::TEXT, on);
            let tab_w = 26 + tw + 6 + 11 + 8;
            let (y0, y1) = (TOP + 2, TOP + 25);
            p.path(
                vec![
                    (x, y1),
                    (x + 18, y0),
                    (x + tab_w as i32 - 3, y0),
                    (x + tab_w as i32, y0 + 3),
                    (x + tab_w as i32, y1),
                ],
                w::WHITE,
            );
            p.line(
                vec![
                    (x, y1),
                    (x + 18, y0),
                    (x + tab_w as i32 - 3, y0),
                    (x + tab_w as i32, y0 + 3),
                    (x + tab_w as i32, y1),
                ],
                edge,
                1,
            );
            if on {
                p.box_(Rect::new(x + 1, y1, tab_w - 1, 1), w::WHITE, 0);
                p.border(
                    Rect::new(x + 22, TOP + 3, tw + 8, 21),
                    Color::TRANSPARENT,
                    4,
                    Color::rgb(243, 170, 144),
                );
            }
            hidden_region(
                p,
                Rect::new(x + 10, TOP + 2, tab_w - 24, 23),
                &format!("kicad:sim:tab:{}", t.number),
                &title,
            );
            p.label(
                x + 26,
                TOP + 4,
                tw + 2,
                &title,
                w::TEXT,
                if on {
                    w::INK
                } else {
                    Color::rgb(130, 130, 130)
                },
                on,
                Align::Left,
            );
            let bx = x + 26 + tw as i32 + 6;
            hidden_region(
                p,
                Rect::new(bx - 2, TOP + 6, 15, 15),
                &format!("kicad:sim:tabclose:{}", t.number),
                "Close",
            );
            icons::tab_close(p, bx, TOP + 8, on);
            x += tab_w as i32 - 4;
        }
        let canvas = l.canvas;
        p.box_(canvas, EMPTY, 0);
        if let Some(t) = sim.tab() {
            self.paint_plot(p, canvas, t);
        }
        quiet(p, mark);
    }

    fn paint_plot(&self, p: &mut Painter, cv: Rect, tab: &PlotTab) {
        let (bg, fg, axis, grid_c, cursor_c) = if tab.white {
            (
                w::WHITE,
                Color::rgb(0, 0, 0),
                Color::rgb(130, 130, 130),
                Color::rgb(205, 205, 205),
                Color::rgb(0, 0, 0),
            )
        } else {
            (
                Color::rgb(0, 0, 0),
                w::WHITE,
                Color::rgb(128, 128, 128),
                Color::rgb(40, 40, 40),
                w::WHITE,
            )
        };
        p.box_(
            Rect::new(
                cv.x + 1,
                cv.y + 1,
                cv.width.saturating_sub(2),
                cv.height.saturating_sub(2),
            ),
            bg,
            0,
        );
        let kind = tab.kind();
        let fx = cv.x + FRAME_X;
        let fy = cv.y + FRAME_Y;
        let fw = cv.width.saturating_sub(2 * FRAME_X as u32).max(10);
        let fh = cv
            .height
            .saturating_sub((FRAME_Y + FRAME_BOTTOM) as u32)
            .max(10);
        let frame = Rect::new(fx, fy, fw + 1, fh + 1);
        let text = 13;
        // Axis captions.
        let (left, right) = y_captions(kind);
        p.label(fx + 4, cv.y + 32, 200, left, text, fg, false, Align::Left);
        p.label(
            fx + fw as i32 - 204,
            cv.y + 32,
            200,
            right,
            text,
            fg,
            false,
            Align::Right,
        );
        let range = tab.x_range();
        let log = kind == "ac" && range.is_some_and(|(a, _)| a > 0.0);
        let (xa, xb) = range.unwrap_or((0.0, 1.0));
        let lx = |v: f64| if log { log10(v.max(1e-300)) } else { v };
        let (la, lb) = (lx(xa), lx(xb));
        let span = if lb > la { lb - la } else { 1.0 };
        let px = |v: f64| fx + (((lx(v) - la) / span) * fw as f64) as i32;
        let plot = tab.plot.as_ref().filter(|p| p.kind != "op");
        // Y axes over the rows each carries.
        let mut left_rows = vec![];
        let mut right_rows = vec![];
        if let Some(pl) = plot {
            for row in &tab.signals {
                if let Some(v) = pl.row(row) {
                    if on_right(kind, row) {
                        right_rows.push(v);
                    } else {
                        left_rows.push(v);
                    }
                }
            }
        }
        let (lu, ru) = if kind == "ac" {
            ("dBV", "°")
        } else {
            ("V", "A")
        };
        let lrange = data_range(&left_rows);
        let rrange = data_range(&right_rows);
        let (lax, rax) = match (lrange, rrange) {
            (Some(a), Some(b)) => {
                let m = master_axis(a, lu);
                let s = slave_axis(b, &m, ru);
                (Some(m), Some(s))
            }
            (Some(a), None) => (Some(master_axis(a, lu)), None),
            (None, Some(b)) => (None, Some(master_axis(b, ru))),
            (None, None) => (None, None),
        };
        let py = |pc: f64| fy + (((1.0 + Y_EXTRA - pc) / (1.0 + 2.0 * Y_EXTRA)) * fh as f64) as i32;
        let inside_y = |y: i32| y >= fy && y <= fy + fh as i32;
        let inside_x = |x: i32| x >= fx && x <= fx + fw as i32;
        // Grid and ticks.
        // An empty plot is a bare frame: the x axis gets its ticks with the first signal.
        if plot.is_some() && range.is_some() && !tab.signals.is_empty() {
            if log {
                let mut d = ceil(log10(xa) - 1e-9);
                while pow10(d) <= xb * (1.0 + 1e-9) {
                    let v = pow10(d);
                    let x = px(v);
                    if tab.grid && inside_x(x) {
                        p.vline(x, fy, fh, grid_c);
                    }
                    if inside_x(x) {
                        p.label(
                            x - 40,
                            fy + fh as i32 + 4,
                            80,
                            &log_label(v, "Hz"),
                            text,
                            fg,
                            false,
                            Align::Center,
                        );
                    }
                    if tab.grid {
                        for k in 2..10 {
                            let mx = px(v * k as f64);
                            if inside_x(mx) && v * (k as f64) <= xb {
                                p.vline(mx, fy, fh, grid_c);
                            }
                        }
                    }
                    d += 1.0;
                }
                if tab.grid {
                    // The minor lines of the decade below the first label.
                    let first = pow10(floor(log10(xa)));
                    for k in 2..10 {
                        let v = first * k as f64;
                        if v > xa && v < pow10(ceil(log10(xa) - 1e-9)) {
                            p.vline(px(v), fy, fh, grid_c);
                        }
                    }
                }
            } else {
                let ticks = compute_ticks(xa, xb);
                let unit = if kind == "dc" { "V" } else { "s" };
                let labels = lin_labels(&ticks, xa.abs().max(xb.abs()), unit);
                for (t, label) in ticks.iter().zip(&labels) {
                    let x = px(*t);
                    if !inside_x(x) {
                        continue;
                    }
                    if tab.grid {
                        p.vline(x, fy, fh, grid_c);
                    }
                    p.label(
                        x - 40,
                        fy + fh as i32 + 4,
                        80,
                        label,
                        text,
                        fg,
                        false,
                        Align::Center,
                    );
                }
            }
        }
        for (ax, right_side) in [(&lax, false), (&rax, true)] {
            let Some(ax) = ax else { continue };
            for (t, label) in ax.ticks.iter().zip(&ax.labels) {
                let y = py(ax.pc(*t));
                if !inside_y(y) {
                    continue;
                }
                let primary = if lax.is_some() { !right_side } else { true };
                if tab.grid && primary {
                    p.hline(fx, y, fw, grid_c);
                }
                if right_side {
                    p.label(
                        fx + fw as i32 + 4,
                        y - 8,
                        76,
                        label,
                        text,
                        fg,
                        false,
                        Align::Left,
                    );
                } else {
                    p.label(
                        cv.x,
                        y - 8,
                        FRAME_X as u32 - 3,
                        label,
                        text,
                        fg,
                        false,
                        Align::Right,
                    );
                }
            }
        }
        p.border(frame, Color::TRANSPARENT, 0, axis);
        p.label(
            fx,
            fy + fh as i32 + 21,
            fw,
            x_caption(kind),
            text,
            fg,
            false,
            Align::Center,
        );
        // Traces, clipped to the frame.
        if let (Some(pl), Some(_)) = (plot, range) {
            let xs = pl.xs();
            let mark = p.scene.nodes.len();
            for row in &tab.signals {
                let Some(ys) = pl.row(row) else { continue };
                let right_side = on_right(kind, row);
                let Some(ax) = (if right_side {
                    rax.as_ref()
                } else {
                    lax.as_ref()
                }) else {
                    continue;
                };
                let color = tab.color(row);
                let pts: Vec<(i32, i32)> = xs
                    .iter()
                    .zip(&ys)
                    .filter(|(_, y)| y.is_finite())
                    .map(|(x, y)| (px(*x), py(ax.pc(*y))))
                    .collect();
                if tab.dotted && right_side {
                    for (k, pair) in pts.windows(2).enumerate() {
                        if k % 2 == 0 {
                            p.line(pair.to_vec(), color, 2);
                        }
                    }
                } else if pts.len() > 1 {
                    p.line(pts, color, 2);
                }
                // The cursor: a dashed cross-hair at its x and the row's value there.
                if let Some(cx) = tab.cursor(row) {
                    if let Some(v) = pl.value_at(row, cx) {
                        let x = px(cx);
                        let y = py(ax.pc(v));
                        dashed(p, (x, fy), (x, fy + fh as i32), cursor_c);
                        dashed(p, (fx, y), (fx + fw as i32, y), cursor_c);
                    }
                }
            }
            for n in &mut p.scene.nodes[mark..] {
                n.clip = Some(frame);
            }
        }
        // Legend: a box at the canvas's top left, a line and a name per row.
        if tab.legend && !tab.signals.is_empty() {
            let wmax = tab
                .signals
                .iter()
                .map(|s| p.measure(s, text, false))
                .max()
                .unwrap_or(0);
            let r = Rect::new(
                cv.x,
                cv.y + 40,
                wmax + 26,
                18 * tab.signals.len() as u32 + 8,
            );
            p.border(r, bg, 0, fg);
            for (i, row) in tab.signals.iter().enumerate() {
                let y = r.y + 4 + i as i32 * 18;
                p.hline(r.x + 5, y + 9, 12, tab.color(row));
                p.label(r.x + 20, y + 1, wmax + 4, row, text, fg, false, Align::Left);
            }
        }
        // The drag surface carries the axis it maps onto (see the module's notes).
        hidden_region(
            p,
            cv,
            &format!(
                "kicad:sim:plot:{}:{xa}:{xb}:{}:{}",
                tab.number,
                cv.width,
                if log { "log" } else { "lin" }
            ),
            "Plot",
        );
    }

    fn paint_console(&self, p: &mut Painter, l: &Layout) {
        let r = l.console;
        p.box_(r, w::WHITE, 0);
        let mut text: String = self.session.sim.log.join("\n");
        if !text.is_empty() {
            text.push('\n');
        }
        // The console's text control, announced with its contents as GTK reads it.
        p.container(r, "text", "");
        if let Some(s) = p.scene.nodes.last_mut().and_then(|n| n.semantic.as_mut()) {
            s.value = Some(text);
            s.focusable = true;
        }
        let mark = p.scene.nodes.len();
        let mut lines: Vec<&str> = self.session.sim.log.iter().map(String::as_str).collect();
        if lines.is_empty() {
            p.vline(r.x + 1, r.y + 2, 18, w::INK);
        } else {
            lines.push("");
        }
        let visible = (r.height / 18) as usize;
        let skip = lines.len().saturating_sub(visible);
        for (i, line) in lines.iter().skip(skip).enumerate() {
            let line = line.trim_end_matches('\r');
            if line.is_empty() {
                continue;
            }
            p.node(
                Rect::new(r.x, r.y + 2 + i as i32 * 18, r.width, 21),
                Primitive::Text {
                    text: line.into(),
                    size: 15,
                    color: Color::rgb(0, 0, 0),
                },
                None,
            );
            if let Some(n) = p.scene.nodes.last_mut() {
                n.clip = Some(r);
            }
        }
        quiet(p, mark);
    }

    fn paint_right(&self, p: &mut Painter, c: &w::Chrome, l: &Layout, w_: u32, h: u32) {
        let sim = &self.session.sim;
        let tab = sim.tab();
        let rx = l.rx;
        // The three panes on the dialog ground, between the sashes.
        p.box_(
            Rect::new(
                rx,
                TOP,
                l.rw,
                (l.list.y + l.list.height as i32 - TOP) as u32,
            ),
            GROUND,
            0,
        );
        p.box_(Rect::new(rx, l.cursors_label - 5, l.rw, 205), GROUND, 0);
        p.box_(
            Rect::new(
                rx,
                l.tune_label - 5,
                l.rw,
                h.saturating_sub((l.tune_label - 5) as u32),
            ),
            GROUND,
            0,
        );
        let _ = w_;
        p.label(
            rx,
            TOP + 5,
            200,
            "Signals",
            w::TEXT,
            w::INK,
            false,
            Align::Left,
        );
        p.label(
            rx,
            l.cursors_label,
            200,
            "Cursors",
            w::TEXT,
            w::INK,
            false,
            Align::Left,
        );
        p.label(
            rx,
            l.tune_label,
            200,
            "Tune",
            w::TEXT,
            w::INK,
            false,
            Align::Left,
        );
        // Signals: a wxListView GTK does not expose; rows of a swatch and a name.
        let list = l.list;
        let mark = p.scene.nodes.len();
        p.border(list, w::WHITE, 4, SASH);
        let mut popup_at = None;
        if let Some(t) = tab {
            for (i, row) in t.signals.iter().enumerate() {
                let r = Rect::new(list.x + 1, list.y + 1 + i as i32 * 24, list.width - 2, 24);
                if r.y + 24 > list.y + list.height as i32 {
                    break;
                }
                let selected = self.ui.sim.selected.as_deref() == Some(row);
                if selected {
                    p.box_(r, c.accent, 0);
                }
                hidden_region(p, r, &format!("kicad:sim:signal:{row}"), row);
                let sw = Rect::new(r.x + 1, r.y + 8, 18, 8);
                p.box_(sw, t.color(row), 0);
                if selected {
                    p.border(sw, Color::TRANSPARENT, 0, w::WHITE);
                }
                p.label(
                    r.x + 24,
                    r.y + 2,
                    r.width - 30,
                    row,
                    w::TEXT,
                    if selected { w::WHITE } else { w::INK },
                    false,
                    Align::Left,
                );
                if self.ui.sim.popup.as_deref() == Some(row) {
                    popup_at = Some((row.clone(), r));
                }
            }
        }
        quiet(p, mark);
        // Cursors: a wxGrid GTK does not expose.
        let g = l.grid;
        let mark = p.scene.nodes.len();
        p.border(g, w::WHITE, 4, SASH);
        let (c2, c3) = (287, 430);
        if let Some(t) = tab {
            let (xh, yh) = if t.kind() == "ac" {
                ("Frequency", "Gain / Phase")
            } else if t.kind() == "dc" {
                ("Voltage", "Voltage / Current")
            } else {
                ("Time", "Voltage / Current")
            };
            for (x, s) in [(6, "Signal"), (c2 + 6, xh), (c3 + 6, yh)] {
                p.label(
                    g.x + x,
                    g.y + 3,
                    200,
                    s,
                    w::TEXT,
                    w::INK,
                    false,
                    Align::Left,
                );
            }
            p.hline(g.x + 1, g.y + 24, g.width - 2, Color::rgb(240, 240, 240));
            let mut y = g.y + 25;
            if let Some(pl) = &t.plot {
                for row in &t.signals {
                    let Some(cx) = t.cursor(row) else { continue };
                    let v = pl.value_at(row, cx).unwrap_or(0.0);
                    p.box_(Rect::new(g.x + 2, y + 8, 18, 8), t.color(row), 0);
                    p.label(
                        g.x + 25,
                        y + 2,
                        c2 as u32 - 30,
                        row,
                        w::TEXT,
                        w::INK,
                        false,
                        Align::Left,
                    );
                    p.label(
                        g.x + c2 + 2,
                        y + 2,
                        140,
                        &spice_string(cx),
                        w::TEXT,
                        w::INK,
                        false,
                        Align::Left,
                    );
                    p.label(
                        g.x + c3 + 2,
                        y + 2,
                        140,
                        &spice_string(v),
                        w::TEXT,
                        w::INK,
                        false,
                        Align::Left,
                    );
                    p.hline(g.x + 1, y + 24, g.width - 2, Color::rgb(211, 211, 211));
                    y += 24;
                }
            }
        }
        quiet(p, mark);
        // Tuners.
        for (k, t) in sim.tuners.iter().enumerate() {
            self.paint_tuner(p, c, rx + k as i32 * 130, l.tune, t);
        }
        // The Signals row's popup menu, over everything.
        if let Some((row, r)) = popup_at {
            p.z += 40;
            let m = Rect::new(r.x + 48, r.y + 11, 159, 61);
            p.drop_shadow(m, 2, 6, 40, 2);
            p.border(m, w::WHITE, 0, w::EDGE);
            p.container(m, "menu", "");
            let cursor_on = tab.is_some_and(|t| t.cursor(&row).is_some());
            for (i, (label, target, y)) in [
                ("Remove Signal", format!("kicad:sim:remove:{row}"), 4),
                (
                    if cursor_on {
                        "Hide Cursor"
                    } else {
                        "Show Cursor"
                    },
                    format!("kicad:sim:cursor:{row}"),
                    31,
                ),
            ]
            .into_iter()
            .enumerate()
            {
                let ir = Rect::new(m.x, m.y + y, m.width, 26);
                let hot = self.ui.sim.popup_item as usize == i + 1;
                p.button(
                    ir,
                    if hot { c.selection } else { Color::TRANSPARENT },
                    0,
                    &target,
                    label,
                );
                w::announce(p, "menuitem", None);
                p.label(
                    ir.x + 31,
                    ir.y + 4,
                    ir.width - 35,
                    label,
                    w::TEXT,
                    w::INK,
                    false,
                    Align::Left,
                );
            }
            p.hline(m.x + 1, m.y + 30, m.width - 2, w::EDGE);
            p.z -= 40;
        }
    }

    fn paint_tuner(&self, p: &mut Painter, c: &w::Chrome, x: i32, y: i32, t: &Tuner) {
        let r = Rect::new(x, y, 128, 177);
        p.border(r, GROUND, 6, Color::rgb(210, 210, 210));
        p.label(
            x + 11,
            y + 5,
            106,
            &t.reference,
            w::TEXT,
            w::INK,
            true,
            Align::Left,
        );
        w::label_box(p, Rect::new(x + 11, y + 6, 106, 18), &t.reference);
        p.hline(x + 1, y + 27, 126, Color::rgb(220, 220, 220));
        // The slider: a vertical track, filled in the accent below the knob.
        let s = Rect::new(x + 6, y + 42, 34, 84);
        let pos = t.slider();
        p.region(s, &format!("kicad:sim:tuner:{}:slider", t.reference), "");
        if let Some(n) = p.scene.nodes.last_mut() {
            if let Some(sem) = &mut n.semantic {
                sem.role = "slider".into();
                sem.value = Some(pos.to_string());
            }
        }
        let ky = s.y + 76 - pos * 68 / 100;
        p.box_(
            Rect::new(s.x + 15, s.y + 4, 4, 76),
            Color::rgb(205, 205, 205),
            2,
        );
        p.box_(
            Rect::new(s.x + 15, ky, 4, (s.y + 80 - ky).max(0) as u32),
            c.accent,
            2,
        );
        p.circle(s.x + 17, ky, 9, w::WHITE);
        p.ring(s.x + 17, ky, 9, 1, Color::rgb(190, 190, 190));
        // Max, value and min: three text fields stacked over each other.
        let focus = self.ui.sim.focus.as_deref();
        for (i, (part, v)) in [("max", &t.max), ("value", &t.value), ("min", &t.min)]
            .into_iter()
            .enumerate()
        {
            let id = format!("{}:{part}", t.reference);
            let fr = Rect::new(x + 50, y + 42 + [0, 25, 49][i], 70, 34);
            let on = focus == Some(id.as_str());
            p.button(fr, w::WHITE, 3, &format!("kicad:sim:tuner:{id}"), "");
            if let Some(sem) = p.scene.nodes.last_mut().and_then(|n| n.semantic.as_mut()) {
                sem.role = "textbox".into();
                sem.value = Some(v.clone());
            }
            p.border(
                fr,
                Color::TRANSPARENT,
                3,
                if on { c.accent } else { w::EDGE },
            );
            let shown = p.label(
                fr.x + 8,
                fr.y + 7,
                56,
                v,
                w::TEXT,
                w::INK,
                false,
                Align::Left,
            );
            w::presentational(p);
            if on {
                p.vline(fr.x + 9 + shown as i32, fr.y + 6, 22, w::INK);
            }
        }
        w::button(
            p,
            c,
            Rect::new(x + 7, y + 139, 85, 34),
            "Save",
            &format!("kicad:sim:tuner:{}:save", t.reference),
            false,
        );
        let tr = Rect::new(x + 100, y + 144, 24, 24);
        p.border(tr, w::WHITE, 4, w::EDGE);
        p.button(
            tr,
            Color::TRANSPARENT,
            4,
            &format!("kicad:sim:tuner:{}:remove", t.reference),
            "",
        );
        icons::trash(p, tr.x, tr.y);
    }

    pub(super) fn render_sim_dialog(
        &self,
        p: &mut Painter,
        env: &crate::AppEnv<'_>,
        dialog: &Dialog,
    ) {
        let c = chrome(env.theme);
        let (w, h) = (env.width, env.height);
        let focus = self.ui.focus.as_deref();
        match dialog {
            Dialog::SimSettings {
                tab,
                fields,
                error,
                off,
            } => {
                let body = w::dialog(p, &c, env.theme, w, h, 484, 549, dialog.title());
                let (ox, oy) = w::dialog_origin(body);
                let at = |x: i32, y: i32, w: u32, h: u32| Rect::new(ox + x, oy + y, w, h);
                let get = |k: &str| {
                    fields
                        .iter()
                        .find(|(n, _)| n == k)
                        .map(|(_, v)| v.as_str())
                        .unwrap_or("")
                };
                p.region(at(11, 30, 462, 330), "kicad:dlg:tabs", "");
                w::announce(p, "tablist", None);
                // GTK scrolls its tabs: Custom shows only when chosen, AC and DC then
                // scrolled off.
                let tabs: Vec<(usize, &str, i32, u32)> = if *tab == 4 {
                    vec![
                        (2, "Operating Point", 82, 107),
                        (3, "Transient", 256, 62),
                        (4, "Custom", 385, 51),
                    ]
                } else {
                    vec![
                        (0, "AC", 63, 18),
                        (1, "DC Transfer", 117, 78),
                        (2, "Operating Point", 231, 107),
                        (3, "Transient", 374, 62),
                    ]
                };
                for (i, label, x, tw) in &tabs {
                    let r = at(*x, 34, *tw, 30);
                    if *i == *tab as usize {
                        w::gtk_notebook(p, &c, at(11, 30, 462, 330), 37, r);
                    }
                    p.button(
                        r,
                        Color::TRANSPARENT,
                        3,
                        &format!("kicad:dlg:tab:{i}"),
                        label,
                    );
                    w::announce(p, "tab", Some(*i == *tab as usize));
                    p.label(
                        r.x - 10,
                        r.y + 6 - w::gtk_lift(p),
                        r.width + 20,
                        label,
                        w::TEXT,
                        w::INK,
                        false,
                        Align::Center,
                    );
                }
                // The notebook's scroll arrows.
                let prev = (*tab as usize).saturating_sub(1);
                let next = (*tab as usize + 1).min(4);
                hidden_region(p, at(12, 40, 20, 24), &format!("kicad:dlg:tab:{prev}"), "");
                p.label(
                    ox + 16,
                    oy + 41,
                    12,
                    "‹",
                    w::TEXT,
                    w::INK,
                    false,
                    Align::Left,
                );
                w::presentational(p);
                hidden_region(p, at(452, 40, 20, 24), &format!("kicad:dlg:tab:{next}"), "");
                p.label(
                    ox + 457,
                    oy + 41,
                    12,
                    "›",
                    w::TEXT,
                    w::INK,
                    false,
                    Align::Left,
                );
                w::presentational(p);
                let field = |p: &mut Painter, name: &str, r: Rect| {
                    w::field_named(p, &c, r, get(name), name, "", focus == Some(name));
                };
                let text = |p: &mut Painter, x: i32, y: i32, s: &str| {
                    p.label(ox + x, oy + y, 300, s, w::TEXT, w::INK, false, Align::Left);
                };
                match tab {
                    0 => {
                        text(p, 17, 81, "Number of points per decade:");
                        field(p, "points", at(222, 73, 100, 34));
                        text(p, 17, 120, "Start frequency:");
                        field(p, "fstart", at(222, 112, 100, 34));
                        text(p, 327, 120, "Hertz");
                        text(p, 17, 159, "Stop frequency:");
                        field(p, "fstop", at(222, 151, 100, 34));
                        text(p, 327, 159, "Hertz");
                    }
                    1 => {
                        let tw = p.label(
                            ox + 132,
                            oy + 72,
                            100,
                            "Source",
                            w::TEXT,
                            w::INK,
                            false,
                            Align::Left,
                        );
                        w::label_box(p, at(132, 73, tw, 18), "Source 1");
                        w::checkbox(
                            p,
                            &c,
                            ox + 327,
                            oy + 73,
                            "Source 2",
                            false,
                            "kicad:dlg:check:3",
                        );
                        text(p, 17, 105, "Sweep type:");
                        w::choice(
                            p,
                            &c,
                            at(132, 105, 100, 34),
                            "V",
                            "V",
                            "kicad:dlg:combo:sweep",
                            true,
                        );
                        w::choice(
                            p,
                            &c,
                            at(327, 105, 100, 34),
                            "V",
                            "V",
                            "kicad:dlg:combo:sweep2",
                            false,
                        );
                        text(p, 17, 152, "Source:");
                        let src = get("dcsource");
                        let r = at(132, 144, 100, 34);
                        w::choice(p, &c, r, src, src, "kicad:field:dcsource", true);
                        if focus == Some("dcsource") {
                            p.border(r, Color::TRANSPARENT, 3, c.accent);
                        }
                        w::choice(
                            p,
                            &c,
                            at(327, 144, 100, 34),
                            "",
                            "",
                            "kicad:dlg:combo:source2",
                            false,
                        );
                        for (i, (label, name)) in [
                            ("Starting value:", "dcstart"),
                            ("Final value:", "dcstop"),
                            ("Increment step:", "dcstep"),
                        ]
                        .into_iter()
                        .enumerate()
                        {
                            let y = 183 + 39 * i as i32;
                            text(p, 17, y + 8, label);
                            field(p, name, at(132, y, 100, 34));
                            text(p, 237, y + 8, "Volts");
                            let mark = p.scene.nodes.len();
                            w::field_named(
                                p,
                                &c,
                                at(327, y, 100, 34),
                                "",
                                &format!("{name}2"),
                                "",
                                false,
                            );
                            w::insensitive_since(p, mark);
                            text(p, 432, y + 8, "Volts");
                        }
                        w::button(
                            p,
                            &c,
                            at(17, 320, 132, 34),
                            "Swap sources",
                            "kicad:dlg:swap",
                            false,
                        );
                    }
                    2 => text(p, 165, 204, "This tab has no settings"),
                    3 => {
                        for (i, (label, name)) in [
                            ("Time step:", "tstep"),
                            ("Final time:", "tstop"),
                            ("Initial time:", "tstart"),
                        ]
                        .into_iter()
                        .enumerate()
                        {
                            let y = 73 + 39 * i as i32;
                            text(p, 22, y + 8, label);
                            field(p, name, at(104, y, 100, 34));
                            text(p, 209, y + 8, "seconds");
                        }
                        text(p, 273, 159, "(optional; default 0)");
                    }
                    _ => {
                        text(p, 17, 73, "Spice directives:");
                        let r = at(18, 102, 448, 207);
                        let on = focus == Some("directives");
                        p.button(r, w::WHITE, 0, "kicad:field:directives", "");
                        if let Some(s) = p.scene.nodes.last_mut().and_then(|n| n.semantic.as_mut())
                        {
                            s.role = "textbox".into();
                            s.value = Some(format!("{}\r\n", get("directives")));
                        }
                        p.border(
                            r,
                            Color::TRANSPARENT,
                            0,
                            if on { c.accent } else { w::EDGE },
                        );
                        for (i, line) in get("directives").lines().enumerate() {
                            p.label(
                                r.x + 4,
                                r.y + 3 + i as i32 * 18,
                                r.width - 8,
                                line,
                                w::TEXT,
                                w::INK,
                                false,
                                Align::Left,
                            );
                            w::presentational(p);
                        }
                        w::button(
                            p,
                            &c,
                            at(17, 320, 450, 34),
                            "Load directives from schematic",
                            "kicad:dlg:load",
                            false,
                        );
                    }
                }
                for (i, label) in [
                    "Add full path for .include library directives",
                    "Save all voltages",
                    "Save all currents",
                ]
                .iter()
                .enumerate()
                {
                    w::checkbox(
                        p,
                        &c,
                        ox + 16,
                        oy + 380 + 27 * i as i32,
                        label,
                        off & (1 << i) == 0,
                        &format!("kicad:dlg:check:{i}"),
                    );
                }
                text(p, 19, 469, "Compatibility mode:");
                w::choice(
                    p,
                    &c,
                    at(166, 461, 167, 34),
                    "User configuration",
                    "User configuration",
                    "kicad:dlg:combo:compat",
                    true,
                );
                if !error.is_empty() {
                    p.label(
                        ox + 17,
                        oy + 512,
                        260,
                        error,
                        12,
                        Color::rgb(190, 30, 30),
                        false,
                        Align::Left,
                    );
                    w::presentational(p);
                }
                w::button(
                    p,
                    &c,
                    at(290, 505, 85, 34),
                    "Cancel",
                    "kicad:dlg:cancel",
                    false,
                );
                w::button(p, &c, at(381, 505, 85, 34), "OK", "kicad:dlg:ok", true);
            }
            Dialog::AddSignals {
                chosen,
                name,
                added,
            } => {
                let body = w::dialog(p, &c, env.theme, w, h, 472, 551, dialog.title());
                let (ox, oy) = w::dialog_origin(body);
                let at = |x: i32, y: i32, w: u32, h: u32| Rect::new(ox + x, oy + y, w, h);
                let list = at(12, 31, 448, 398);
                p.border(list, w::WHITE, 0, w::EDGE);
                p.container(list, "table", "");
                for (i, s) in self.offered_signals().iter().enumerate() {
                    let r = Rect::new(list.x + 1, list.y + 1 + i as i32 * 24, list.width - 2, 24);
                    if r.y + 24 > list.y + list.height as i32 {
                        break;
                    }
                    let on = chosen.contains(s);
                    let (fill, ink) = c.row(on);
                    p.button(r, fill, 0, &format!("kicad:dlg:signal:{s}"), s);
                    w::announce(p, "cell", Some(on));
                    p.label(
                        r.x + 4,
                        r.y + 3,
                        r.width - 8,
                        s,
                        w::TEXT,
                        ink,
                        false,
                        Align::Left,
                    );
                    w::presentational(p);
                }
                p.label(
                    ox + 11,
                    oy + 440,
                    300,
                    "Add signal by name:",
                    w::TEXT,
                    w::INK,
                    false,
                    Align::Left,
                );
                w::field_named(
                    p,
                    &c,
                    at(11, 463, 450, 34),
                    name,
                    "signalname",
                    "",
                    focus == Some("signalname"),
                );
                w::button(
                    p,
                    &c,
                    at(278, 507, 85, 34),
                    if *added { "Done" } else { "Cancel" },
                    "kicad:dlg:cancel",
                    false,
                );
                w::button(p, &c, at(369, 507, 85, 34), "OK", "kicad:dlg:ok", true);
            }
            Dialog::SimNetlist { text } => {
                let body = w::dialog(p, &c, env.theme, w, h, 612, 435, dialog.title());
                let (ox, oy) = w::dialog_origin(body);
                let r = Rect::new(ox + 6, oy + 25, 600, 400);
                let mark = p.scene.nodes.len();
                p.border(r, w::WHITE, 4, w::EDGE);
                let mut lines: Vec<&str> = text.lines().collect();
                lines.push("");
                for (i, line) in lines.iter().enumerate() {
                    let y = r.y + 3 + i as i32 * 18;
                    if y + 18 > r.y + r.height as i32 {
                        break;
                    }
                    let n = (i + 1).to_string();
                    p.node(
                        Rect::new(r.x + 47 - 9 * n.len() as i32, y, 9 * n.len() as u32 + 2, 21),
                        Primitive::Text {
                            text: n,
                            size: 15,
                            color: Color::rgb(0, 0, 0),
                        },
                        None,
                    );
                    if !line.is_empty() {
                        p.node(
                            Rect::new(r.x + 67, y, r.width - 70, 21),
                            Primitive::Text {
                                text: (*line).into(),
                                size: 15,
                                color: Color::rgb(0, 0, 0),
                            },
                            None,
                        );
                    }
                }
                quiet(p, mark);
            }
            Dialog::SimFile {
                purpose,
                name,
                error,
            } => self.render_sim_chooser(p, &c, env, dialog, purpose, name, error),
            _ => {}
        }
    }

    /// GTK's file chooser as KiCad opens it for the plot data and the workbook: the name
    /// field, the places, the project folder's listing, the filter, Cancel and Save.
    #[allow(clippy::too_many_arguments)]
    fn render_sim_chooser(
        &self,
        p: &mut Painter,
        c: &w::Chrome,
        env: &crate::AppEnv<'_>,
        dialog: &Dialog,
        purpose: &str,
        name: &str,
        error: &str,
    ) {
        let (w, h) = (env.width, env.height);
        let body = w::surface_dialog(p, c, env.theme, w, h, 1205, 800, dialog.title());
        if let Some(s) = p
            .scene
            .nodes
            .iter_mut()
            .rev()
            .filter_map(|n| n.semantic.as_mut())
            .find(|s| s.role == "frame")
        {
            s.role = "file chooser".into();
        }
        let (ox, oy) = w::dialog_origin(body);
        let at = |x: i32, y: i32, w: u32, h: u32| Rect::new(ox + x, oy + y, w, h);
        let open = purpose == "open";
        let focus = self.ui.focus.as_deref() == Some("filename");
        let tw = p.label(
            ox + 11,
            oy + 39,
            50,
            "Name:",
            w::TEXT,
            w::INK,
            false,
            Align::Left,
        );
        w::label_box(p, at(11, 40, tw, 18), "Name:");
        w::field_named(p, c, at(67, 31, 1126, 32), name, "filename", "", focus);
        // Places.
        p.vline(ox + 161, oy + 74, 628, w::EDGE);
        let folder = self
            .session
            .project
            .as_ref()
            .map(|p| p.dir.rsplit('/').next().unwrap_or("").to_owned())
            .unwrap_or_default();
        for (i, label) in ["Home", "Desktop", folder.as_str(), "Other Locations"]
            .iter()
            .enumerate()
        {
            let y = 77 + 38 * i as i32 + if i == 3 { 9 } else { 0 };
            hidden_region(p, at(1, y, 160, 36), "kicad:dlg:chooser", label);
            p.label(
                ox + 39,
                oy + y + 8,
                118,
                label,
                w::TEXT,
                w::INK,
                false,
                Align::Left,
            );
            w::presentational(p);
        }
        p.hline(ox + 1, oy + 190, 160, Color::rgb(225, 225, 225));
        // The listing: the project folder's files of the filter's kind.
        let ext = if purpose == "csv" { ".csv" } else { ".wbk" };
        for (x, s) in [
            (168, "Name"),
            (1067, "Size"),
            (1124, "Type"),
            (1154, "Modified"),
        ] {
            p.label(
                ox + x,
                oy + 125,
                120,
                s,
                w::TEXT,
                w::FAINT,
                true,
                Align::Left,
            );
            w::presentational(p);
        }
        let files: Vec<&String> = self
            .session
            .listing
            .iter()
            .filter(|f| f.ends_with(ext))
            .collect();
        for (i, f) in files.iter().enumerate().take(20) {
            let r = at(163, 148 + i as i32 * 28, 1040, 28);
            let target = if open {
                "kicad:field:filename"
            } else {
                "kicad:dlg:chooser"
            };
            hidden_region(p, r, target, f);
            p.label(
                r.x + 8,
                r.y + 5,
                600,
                f,
                w::TEXT,
                w::INK,
                false,
                Align::Left,
            );
            w::presentational(p);
        }
        let filter = match purpose {
            "csv" => "CSV Files (*.csv)",
            _ => "Workbook file (*.wbk)",
        };
        w::choice(
            p,
            c,
            at(1055, 709, 142, 34),
            filter,
            filter,
            "kicad:dlg:chooser",
            true,
        );
        if !error.is_empty() {
            p.label(
                ox + 12,
                oy + 762,
                600,
                error,
                12,
                Color::rgb(190, 30, 30),
                false,
                Align::Left,
            );
            w::presentational(p);
        }
        w::button(
            p,
            c,
            at(1022, 755, 85, 34),
            "Cancel",
            "kicad:dlg:cancel",
            false,
        );
        let action = if open { "Open" } else { "Save" };
        if name.trim().is_empty() {
            w::button(p, c, at(1112, 755, 85, 34), action, "kicad:dlg:save", false);
            if let Some(n) = p
                .scene
                .nodes
                .iter_mut()
                .rev()
                .find(|n| n.interaction.is_some())
            {
                if let Some(s) = &mut n.semantic {
                    s.disabled = true;
                }
            }
        } else {
            w::button(p, c, at(1112, 755, 85, 34), action, "kicad:dlg:save", true);
        }
    }

    pub(super) fn sim_page(&self, page: &mut cw_protocol::Page) {
        use cw_protocol::PageElement as E;
        let sim = &self.session.sim;
        for (label, _, _, _, id) in TOOLS {
            page.elements.push(E::Button {
                id: id.into(),
                text: label.into(),
                action: act(id),
                style: None,
            });
        }
        for t in &sim.tabs {
            let id = format!("kicad:sim:tab:{}", t.number);
            page.elements.push(E::Button {
                id: id.clone(),
                text: t.title(),
                action: act(&id),
                style: None,
            });
        }
        page.elements.push(E::Text {
            id: "kicad-sim-command".into(),
            text: self.current_command(),
        });
        for (i, line) in sim.log.iter().enumerate() {
            page.elements.push(E::Text {
                id: format!("kicad-sim-log-{i}"),
                text: line.trim_end_matches('\r').to_owned(),
            });
        }
        if let Some(t) = sim.tab() {
            for row in &t.signals {
                let id = format!("kicad:sim:signal:{row}");
                page.elements.push(E::Button {
                    id: id.clone(),
                    text: row.clone(),
                    action: act(&id),
                    style: None,
                });
            }
            if let Some(pl) = &t.plot {
                for (row, x) in &t.cursors {
                    if let Some(v) = pl.value_at(row, val(*x)) {
                        page.elements.push(E::Text {
                            id: format!("kicad-cursor-{row}"),
                            text: format!(
                                "{row} | {} | {}",
                                spice_string(val(*x)),
                                spice_string(v)
                            ),
                        });
                    }
                }
            }
        }
        for t in &sim.tuners {
            page.elements.push(E::Input {
                id: format!("kicad:sim:tuner:{}:value", t.reference),
                label: t.reference.clone(),
                value: t.value.clone(),
                placeholder: String::new(),
            });
        }
        if let Some(Dialog::AddSignals { .. }) = &self.ui.dialog {
            for name in self.offered_signals() {
                let id = format!("kicad:dlg:signal:{name}");
                page.elements.push(E::Button {
                    id: id.clone(),
                    text: name,
                    action: act(&id),
                    style: None,
                });
            }
        }
    }
}
