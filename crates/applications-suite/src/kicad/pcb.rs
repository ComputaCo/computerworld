//! The PCB Editor: footprints from the schematic, a board outline, tracks on two copper
//! layers with 45° routing and vias, copper zones, the Appearance panel, DRC and the
//! fabrication outputs.
use super::draw::Cv;
use super::widgets::{self as w, chrome, MenuItem};
use super::{act, live_board_items, Dialog, Drag, DrcReport, Kicad, View};
use crate::desktop_scene::{shared::Align, DesktopTheme, Painter};
use crate::{AppEffect, PointerPhase};
use cw_eda::drc;
use cw_eda::footprints::{PadKind, PadShape, MM};
use cw_eda::geom::{mm, parse_mm, Pt, Rect as WRect};
use cw_eda::gerber;
use cw_eda::pcb::{
    angle_text, parse_angle, posture45, BoardItem, DrawShape, Drawing, Layer, Shape, Track, Via,
    Zone,
};
use cw_eda::router::{via_collision, Router};
use cw_eda::zones;
use cw_scene::{Color, Rect};
use serde::{Deserialize, Serialize};

pub const PCB_BG: Color = Color::rgb(0, 16, 35);
/// The board view's zoom counts pixels per metre (see [`View::per`]).
pub const PCB_PER: i64 = 1_000_000;
/// Pixels per metre at KiCad's Z 1 (measured on KiCad 7: the A4 page 787 px wide at
/// Z 0.74, 373 px at Z 0.35).
const Z_UNIT: f64 = 3590.0;
/// KiCad 7's zoom presets for the PCB Editor (Z), as its Zoom drop-down lists them.
const ZOOMS: [f64; 18] = [
    0.13, 0.22, 0.35, 0.6, 1.0, 1.5, 2.2, 3.5, 5.0, 8.0, 13.0, 20.0, 35.0, 50.0, 80.0, 130.0,
    220.0, 300.0,
];
pub(super) const MIN_ZOOM: i64 = (0.13 * Z_UNIT) as i64;
pub(super) const MAX_ZOOM: i64 = (300.0 * Z_UNIT) as i64;
/// KiCad 7's grids (nm), in its Grid drop-down's order; the fifth, 2.54 mm, is the default.
const GRIDS: [i64; 22] = [
    25_400_000, 12_700_000, 6_350_000, 5_080_000, 2_540_000, 1_270_000, 635_000, 508_000, 254_000,
    127_000, 50_800, 25_400, 5_000_000, 2_500_000, 1_000_000, 500_000, 250_000, 200_000, 100_000,
    50_000, 25_000, 10_000,
];
/// The A4 page the board is drawn on (µm).
const PAGE: (i64, i64) = (297_000, 210_000);

/// The next preset zoom in (or out) from `zoom`, as KiCad steps: the first preset more
/// than 1.3 times larger (or smaller), so from a fitted 0.74 the next out is 0.35.
fn zoom_step(zoom: i64, inward: bool) -> i64 {
    let z = zoom as f64 / Z_UNIT;
    let pick = if inward {
        ZOOMS.iter().copied().find(|p| *p > z * 1.3)
    } else {
        ZOOMS.iter().rev().copied().find(|p| *p < z / 1.3)
    };
    pick.map_or(zoom, |p| (p * Z_UNIT).round() as i64)
}
/// The preset the Zoom drop-down shows for a zoom: the nearest.
fn zoom_preset(zoom: i64) -> usize {
    let z = zoom as f64 / Z_UNIT;
    (0..ZOOMS.len())
        .min_by(|a, b| {
            (ZOOMS[*a] - z)
                .abs()
                .partial_cmp(&(ZOOMS[*b] - z).abs())
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .unwrap_or(0)
}
/// An open toolbar drop-down: its x, width, and rows (text, target).
type DropList = (i32, u32, Vec<(String, String)>);
fn grid_text(g: i64) -> String {
    format!(
        "{:.4} mm ({:.4} in)",
        g as f64 / 1e6,
        g as f64 / 25_400_000.0
    )
}
const WIDTHS: [i64; 6] = [250_000, 400_000, 500_000, 800_000, 1_000_000, 1_500_000];

/// A track being routed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Route {
    pub net: usize,
    pub layer: Layer,
    pub width: i64,
    /// Committed corners, first is where routing started.
    pub points: Vec<Pt>,
    /// Layer of the segment ending at each point after the first.
    pub layers: Vec<Layer>,
    pub vias: Vec<Pt>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PcbUi {
    /// `select`, `route`, `via`, `zone`, `rect`, `line`.
    pub tool: String,
    pub selection: Vec<BoardItem>,
    /// The active layer: routing goes on it, graphics are drawn on it.
    pub layer: Layer,
    pub hidden: Vec<Layer>,
    pub hide_ratsnest: bool,
    pub route: Option<Route>,
    /// Points of a zone, rectangle or line being drawn.
    pub poly: Vec<Pt>,
    pub track_width: i64,
    pub diagonal_first: bool,
    pub grid: i64,
    /// Router mode: highlight collisions instead of walking around obstacles.
    #[serde(default)]
    pub highlight_collisions: bool,
    /// The walkaround path from the route's last corner to the pointer.
    #[serde(default)]
    pub preview: Vec<Pt>,
    /// What the track being drawn would violate (highlight-collisions mode).
    #[serde(default)]
    pub collisions: Vec<(Pt, String)>,
    /// Footprints moving with the pointer: those Update PCB from Schematic just added,
    /// which KiCad hands to the move tool so the next click drops them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attached: Vec<u64>,
    /// The zone being drawn's properties, chosen in the dialog KiCad opens at its first
    /// corner.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zone: Option<ZoneSettings>,
    /// Selection filter boxes toggled from KiCad's defaults (all on but Locked items), by
    /// their index in [`SELECTION_FILTER`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub filter_toggled: Vec<usize>,
    /// KiCad's cursor (nm): where the last click left it, or where Find put it. Zooming
    /// from the keyboard or the wheel centres the view on it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<Pt>,
    /// The canvas has the keyboard focus. A dialog takes it; a click or a wheel turn on
    /// the canvas gives it back. Until then KiCad's cursor ignores the pointer.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub focused: bool,
    /// The toolbar drop-down that is open (`grid` or `zoom`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub popup: Option<String>,
}

/// KiCad 7's selection filter, in its order, with each box's default.
pub const SELECTION_FILTER: [(&str, bool); 12] = [
    ("All items", true),
    ("Locked items", false),
    ("Footprints", true),
    ("Text", true),
    ("Tracks", true),
    ("Vias", true),
    ("Pads", true),
    ("Graphics", true),
    ("Zones", true),
    ("Rule Areas", true),
    ("Dimensions", true),
    ("Other items", true),
];

impl PcbUi {
    /// Whether the selection filter's box `i` is checked.
    pub fn filter_on(&self, i: usize) -> bool {
        SELECTION_FILTER[i].1 != self.filter_toggled.contains(&i)
    }
    fn set_filter(&mut self, i: usize, on: bool) {
        if self.filter_on(i) != on {
            match self.filter_toggled.iter().position(|t| *t == i) {
                Some(p) => {
                    self.filter_toggled.remove(p);
                }
                None => self.filter_toggled.push(i),
            }
        }
    }
}

/// What the Copper Zone (or Rule Area) Properties dialog chose for the zone being drawn.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ZoneSettings {
    pub net: usize,
    pub layer: Layer,
    pub clearance: i64,
    pub keepout: bool,
}
impl PcbUi {
    pub fn new() -> Self {
        Self {
            tool: "select".into(),
            selection: vec![],
            layer: Layer::FCu,
            // KiCad 7 shows every layer of a board it opens with no saved view (every eye
            // open in the reference's frames).
            hidden: vec![],
            hide_ratsnest: false,
            route: None,
            poly: vec![],
            track_width: 250_000,
            diagonal_first: false,
            grid: 2_540_000,
            highlight_collisions: false,
            preview: vec![],
            collisions: vec![],
            attached: vec![],
            zone: None,
            filter_toggled: vec![],
            cursor: None,
            focused: false,
            popup: None,
        }
    }
}
impl Default for PcbUi {
    fn default() -> Self {
        Self::new()
    }
}

/// The PCB Editor's two toolbar rows, each as tall as KiCad 7's.
const PCB_ROW_H: u32 = 38;
/// What lies right of the canvas: the right toolbar, a gap and the Appearance panel.
const PCB_RIGHT_W: u32 = 218;

/// The board canvas, where KiCad 7 has it at 1280x800: under the menu bar and two toolbar
/// rows, right of the left toolbar, left of the right toolbar and Appearance panel, and
/// above the status bar (957x586 at (35, 103) in the maximised editor; KiCad's message
/// panel under it is not drawn).
fn canvas(width: u32, height: u32) -> Rect {
    let top = (w::MENU_H + 2 * PCB_ROW_H) as i32 + 1;
    Rect::new(
        w::SIDE_W as i32 + 1,
        top,
        width.saturating_sub(w::SIDE_W + 1 + PCB_RIGHT_W),
        height.saturating_sub(top as u32 + w::STATUS_H + 8),
    )
}
fn um(p: Pt) -> Pt {
    Pt::new(p.x / 1000, p.y / 1000)
}
fn mm_text(v: i64) -> String {
    mm(v, 1_000_000)
}
/// Draw order, back to front, with the active layer lifted to the top of the copper.
fn paint_order(active: Layer) -> Vec<Layer> {
    let mut v = vec![
        Layer::BFab,
        Layer::BCrtYd,
        Layer::BSilkS,
        Layer::BPaste,
        Layer::BMask,
        Layer::BCu,
        Layer::FCu,
        Layer::FMask,
        Layer::FPaste,
        Layer::FSilkS,
        Layer::FCrtYd,
        Layer::FFab,
        Layer::EdgeCuts,
    ];
    if active == Layer::BCu {
        v.retain(|l| *l != Layer::BCu);
        let i = v.iter().position(|l| *l == Layer::FCu).unwrap_or(0) + 1;
        v.insert(i, Layer::BCu);
    }
    v
}

/// The top row and left column of a translucent layer's swatch: its colour over white, as
/// KiCad 7's frames show it; `None` for the opaque layers, whose swatch is one colour.
fn translucent_swatch_edge(l: Layer) -> Option<Color> {
    Some(match l {
        Layer::FPaste => Color::rgb(178, 158, 153),
        Layer::BPaste => Color::rgb(0, 192, 192),
        Layer::FMask => Color::rgb(138, 70, 176),
        Layer::BMask => Color::rgb(0, 169, 165),
        _ => return None,
    })
}

fn appearance_swatch(l: Layer) -> Color {
    match l {
        Layer::FCu => Color::rgb(200, 52, 52),
        Layer::BCu => Color::rgb(77, 127, 196),
        Layer::FPaste => Color::rgb(162, 146, 142),
        Layer::BPaste => Color::rgb(0, 177, 178),
        Layer::FSilkS => Color::rgb(242, 237, 161),
        Layer::BSilkS => Color::rgb(232, 178, 167),
        Layer::FMask => Color::rgb(86, 50, 123),
        Layer::BMask => Color::rgb(0, 112, 116),
        Layer::EdgeCuts => Color::rgb(208, 210, 205),
        Layer::FCrtYd => Color::rgb(255, 38, 226),
        Layer::BCrtYd => Color::rgb(38, 233, 255),
        _ => layer_color(l),
    }
}

fn layer_color(l: Layer) -> Color {
    let (r, g, b) = cw_eda::svg::color(l);
    match l {
        Layer::FMask | Layer::BMask => Color(r, g, b, 90),
        Layer::FPaste | Layer::BPaste => Color(r, g, b, 200),
        _ => Color::rgb(r, g, b),
    }
}

impl Kicad {
    fn pcb_tool(&self) -> &str {
        if self.ui.pcb.tool.is_empty() {
            "select"
        } else {
            &self.ui.pcb.tool
        }
    }
    pub(super) fn pcb_snap(&self, p: Pt, _hover: bool) -> Pt {
        // Pads and track ends of the active layer attract the cursor, as KiCad's magnetic
        // pads do; everything else snaps to the grid.
        if let Some((_, at)) = self.session.board.net_at(p, self.ui.pcb.layer) {
            return at;
        }
        p.snap(self.ui.pcb.grid.max(1))
    }
    pub(super) fn pcb_view(&self, cw: u32, ch: u32) -> View {
        if !self.ui.view.fit && self.ui.view.zoom != 0 && self.ui.view.per == PCB_PER {
            return self.ui.view;
        }
        let b = &self.session.board;
        if b.footprints.is_empty() && b.outline_bounds().is_none() {
            // An empty board opens on its page, fitted as KiCad fits it.
            return super::sch::page_fit(PAGE.0, PAGE.1, cw, ch, PCB_PER);
        }
        let r = b.outline_bounds().or_else(|| {
            let mut r: Option<WRect> = None;
            for f in &b.footprints {
                let fb = f.bounds();
                r = Some(r.map_or(fb, |x| x.union(&fb)));
            }
            r
        });
        let r = r.unwrap_or(WRect::new(Pt::new(0, 0), Pt::new(100 * MM, 70 * MM)));
        View::fitted_per(um(r.min), um(r.max), cw, ch, PCB_PER)
    }
    /// A wheel notch over the board, as KiCad 7 turns it with its default settings: the
    /// view centres on KiCad's cursor (which the pointer moves only while the canvas has
    /// the focus) and zooms by 1.2, and the pointer is warped to the centre.
    pub(super) fn pcb_wheel(&mut self, view: View, x: i32, y: i32, delta: i32, w: u32, h: u32) {
        self.ui.canvas = (w, h);
        self.ui.pcb.popup = None;
        if self.ui.pcb.focused {
            let at = view.world(x, y);
            self.ui.pcb.cursor =
                Some(Pt::new(at.x * 1000, at.y * 1000).snap(self.ui.pcb.grid.max(1)));
        }
        let c = self.ui.pcb.cursor.unwrap_or_default();
        let zoom = if delta < 0 {
            (view.zoom as f64 * 1.2).round() as i64
        } else {
            (view.zoom as f64 / 1.2).round() as i64
        };
        self.ui.view = View {
            zoom: zoom.clamp(MIN_ZOOM, MAX_ZOOM),
            ..view
        }
        .centred(um(c), w, h);
        self.ui.hover = Some(c);
        self.ui.pcb.focused = true;
    }
    fn pcb_edit(&mut self) {
        let before = self.session.board.clone();
        self.session.pcb_history.record(&before);
        self.session.pcb_dirty = true;
        self.session.drc = None;
    }
    /// Whether the selection filter lets `item` be selected.
    fn selectable(&self, item: &BoardItem) -> bool {
        let f = &self.ui.pcb;
        let b = &self.session.board;
        match item {
            BoardItem::Footprint(id) => {
                f.filter_on(2) && (f.filter_on(1) || !b.footprint(*id).is_some_and(|fp| fp.locked))
            }
            BoardItem::Track(_) => f.filter_on(4),
            BoardItem::Via(_) => f.filter_on(5),
            BoardItem::Drawing(_) => f.filter_on(7),
            BoardItem::Zone(id) => {
                let keepout = b.zones.iter().any(|z| z.id == *id && z.keepout);
                f.filter_on(if keepout { 9 } else { 8 })
            }
        }
    }
    fn board_selected(&self) -> Vec<BoardItem> {
        live_board_items(&self.session.board, &self.ui.pcb.selection)
    }
    fn visible(&self, l: Layer) -> bool {
        !self.ui.pcb.hidden.contains(&l)
    }
    fn tol(&self) -> i64 {
        (self.ui.view.span(4) * 1000).max(100_000)
    }
    fn finish_route(&mut self) {
        let Some(route) = self.ui.pcb.route.take() else {
            return;
        };
        if route.points.len() < 2 {
            return;
        }
        self.pcb_edit();
        let b = &mut self.session.board;
        for (i, pair) in route.points.windows(2).enumerate() {
            if pair[0] == pair[1] {
                continue;
            }
            let id = b.take_id();
            b.tracks.push(Track {
                id,
                a: pair[0],
                b: pair[1],
                width: route.width,
                layer: route.layers.get(i).copied().unwrap_or(route.layer),
                net: route.net,
            });
        }
        for v in &route.vias {
            let id = b.take_id();
            let (diameter, drill) = (b.rules.via_diameter, b.rules.via_drill);
            b.vias.push(Via {
                id,
                pos: *v,
                diameter,
                drill,
                net: route.net,
            });
        }
        let net = b.net_name(route.net).to_owned();
        self.ui.status = format!(
            "Routed {} segment(s) on {}",
            route.points.len() - 1,
            if net.is_empty() {
                "<no net>".into()
            } else {
                net
            }
        );
    }
    /// The router for the route in progress, on its current layer.
    fn router(&self) -> Option<Router> {
        let route = self.ui.pcb.route.as_ref()?;
        Some(Router::new(
            &self.session.board,
            route.net,
            route.layer,
            route.width,
        ))
    }
    /// Recompute what the route in progress would add to reach the pointer: the
    /// walkaround path, or in highlight mode the straight posture and its collisions.
    pub(super) fn update_route_preview(&mut self) {
        self.ui.pcb.preview.clear();
        self.ui.pcb.collisions.clear();
        let (Some(route), Some(hover)) = (self.ui.pcb.route.as_ref(), self.ui.hover) else {
            return;
        };
        let last = *route.points.last().expect("a route has a start");
        let Some(router) = self.router() else { return };
        if self.ui.pcb.highlight_collisions {
            let path = posture45(last, hover, self.ui.pcb.diagonal_first);
            let mut all = route.points.clone();
            all.extend(path.iter().skip(1));
            self.ui.pcb.collisions = router
                .collisions(&all)
                .into_iter()
                .map(|c| (c.at, c.item))
                .collect();
            self.ui.pcb.preview = path;
        } else if let Some(path) = router.walkaround(last, hover, self.ui.pcb.diagonal_first) {
            self.ui.pcb.preview = path;
        }
    }
    fn close_zone(&mut self) {
        let outline = std::mem::take(&mut self.ui.pcb.poly);
        if outline.len() < 3 {
            self.ui.status = "A zone needs at least three corners".into();
            self.ui.pcb.poly = outline;
            return;
        }
        match self.ui.pcb.zone.take() {
            Some(z) => self.add_zone(outline, &z),
            // Drawn without the dialog (its settings were never chosen): ask now.
            None => self.zone_dialog(outline),
        }
    }
    /// The Copper Zone (or Rule Area) Properties dialog for a zone whose outline starts
    /// (or, drawn whole, is) `outline`. As in KiCad, the zone goes on the active copper
    /// layer and on no net until one is chosen.
    fn zone_dialog(&mut self, outline: Vec<Pt>) {
        let keepout = self.pcb_tool() == "keepout";
        self.ui.dialog = Some(Dialog::ZoneProperties {
            outline,
            net: 0,
            layer: if self.ui.pcb.layer.is_copper() {
                self.ui.pcb.layer
            } else {
                Layer::FCu
            },
            clearance: if keepout { "0" } else { "0.5" }.into(),
            keepout,
            error: String::new(),
        });
        self.ui.focus = Some("clearance".into());
    }
    fn add_zone(&mut self, outline: Vec<Pt>, z: &ZoneSettings) {
        self.pcb_edit();
        let b = &mut self.session.board;
        let id = b.take_id();
        b.zones.push(Zone {
            id,
            net: if z.keepout { 0 } else { z.net },
            layer: z.layer,
            outline,
            clearance: z.clearance,
            min_width: 250_000,
            thermal_gap: 500_000,
            spoke_width: 500_000,
            fill: vec![],
            filled: false,
            keepout: z.keepout,
        });
        zones::fill_all(b);
        self.ui.status = if z.keepout {
            format!("Rule area (keepout) added on {}", z.layer.name())
        } else {
            format!("Zone added on {} and filled", z.layer.name())
        };
    }
    fn drawing_width(layer: Layer) -> i64 {
        match layer {
            Layer::EdgeCuts => 50_000,
            Layer::FSilkS | Layer::BSilkS => 120_000,
            Layer::FCrtYd | Layer::BCrtYd => 50_000,
            _ => 100_000,
        }
    }

    pub(super) fn pcb_pointer(
        &mut self,
        _window: u64,
        phase: PointerPhase,
        at: Pt,
    ) -> Result<Vec<AppEffect>, String> {
        let snapped = self.pcb_snap(at, false);
        self.ui.hover = Some(snapped);
        self.ui.pcb.popup = None;
        if phase != PointerPhase::Move || self.ui.pcb.focused {
            self.ui.pcb.cursor = Some(snapped);
        }
        if phase != PointerPhase::Move {
            self.ui.pcb.focused = true;
        }
        if !self.ui.pcb.attached.is_empty() {
            // The footprints Update PCB added ride on the pointer; a click drops every
            // one of them at its point (stacked, as KiCad 7 drops them), still selected.
            if phase == PointerPhase::Up {
                let ids = std::mem::take(&mut self.ui.pcb.attached);
                let g = at.snap(self.ui.pcb.grid.max(1));
                self.pcb_edit();
                for id in &ids {
                    if let Some(pos) = self
                        .session
                        .board
                        .footprints
                        .iter()
                        .find(|f| f.id == *id)
                        .map(|f| f.pos)
                    {
                        self.session
                            .board
                            .move_items(&[BoardItem::Footprint(*id)], g.sub(pos));
                    }
                }
                self.ui.pcb.selection = ids.iter().map(|id| BoardItem::Footprint(*id)).collect();
                self.ui.status = format!(
                    "Placed {} footprint(s) at {} mm, {} mm",
                    ids.len(),
                    mm_text(g.x),
                    mm_text(g.y)
                );
            }
            return Ok(vec![]);
        }
        let layer = self.ui.pcb.layer;
        match self.pcb_tool().to_owned().as_str() {
            "select" => match phase {
                PointerPhase::Down => {
                    let visible = |l: Layer| !self.ui.pcb.hidden.contains(&l);
                    let hits = self.session.board.hit(at, self.tol(), &visible);
                    match hits.iter().find(|h| self.selectable(h)) {
                        Some(item) => {
                            if !self.ui.pcb.selection.contains(item) {
                                self.ui.pcb.selection = vec![*item];
                            }
                            let start = at.snap(self.ui.pcb.grid.max(1));
                            self.ui.drag = Some(Drag::Move { start, at: start });
                        }
                        None => {
                            self.ui.pcb.selection.clear();
                            self.ui.drag = Some(Drag::Box { start: at, at });
                        }
                    }
                    Ok(vec![])
                }
                PointerPhase::Move => {
                    let g = at.snap(self.ui.pcb.grid.max(1));
                    match &mut self.ui.drag {
                        Some(Drag::Move { at: a, .. }) => *a = g,
                        Some(Drag::Box { at: a, .. }) => *a = at,
                        _ => {}
                    }
                    Ok(vec![])
                }
                PointerPhase::Up => {
                    let g = at.snap(self.ui.pcb.grid.max(1));
                    match self.ui.drag.take() {
                        Some(Drag::Move { start, .. }) => {
                            let d = g.sub(start);
                            let items = self.board_selected();
                            if d != Pt::default() && !items.is_empty() {
                                self.pcb_edit();
                                self.session.board.move_items(&items, d);
                                self.ui.status = format!(
                                    "Moved {} item(s) by {} mm, {} mm",
                                    items.len(),
                                    mm_text(d.x),
                                    mm_text(d.y)
                                );
                            } else {
                                self.ui.status = self.describe_board_selection();
                            }
                        }
                        Some(Drag::Box { start, .. }) => {
                            let r = WRect::new(start, at);
                            if r.width() > self.tol() || r.height() > self.tol() {
                                let b = &self.session.board;
                                let mut sel = vec![];
                                for f in &b.footprints {
                                    let fb = f.bounds();
                                    if r.contains(fb.min) && r.contains(fb.max) {
                                        sel.push(BoardItem::Footprint(f.id));
                                    }
                                }
                                for t in &b.tracks {
                                    if r.contains(t.a) && r.contains(t.b) && self.visible(t.layer) {
                                        sel.push(BoardItem::Track(t.id));
                                    }
                                }
                                for v in &b.vias {
                                    if r.contains(v.pos) {
                                        sel.push(BoardItem::Via(v.id));
                                    }
                                }
                                sel.retain(|i| self.selectable(i));
                                self.ui.pcb.selection = sel;
                            }
                            self.ui.status = self.describe_board_selection();
                        }
                        _ => {}
                    }
                    Ok(vec![])
                }
                PointerPhase::Cancel => {
                    self.ui.drag = None;
                    Ok(vec![])
                }
            },
            "route" => {
                if phase != PointerPhase::Up {
                    return Ok(vec![]);
                }
                if !layer.is_copper() {
                    return Err("select a copper layer (F.Cu or B.Cu) to route on".into());
                }
                let target = self.session.board.net_at(at, layer);
                match &mut self.ui.pcb.route {
                    None => {
                        let (net, start) = target.unwrap_or((0, snapped));
                        self.ui.pcb.route = Some(Route {
                            net,
                            layer,
                            width: self.ui.pcb.track_width,
                            points: vec![start],
                            layers: vec![],
                            vias: vec![],
                        });
                        let name = self.session.board.net_name(net).to_owned();
                        self.ui.status = format!(
                            "Routing {}: click to add corners, click the destination to finish",
                            if name.is_empty() {
                                "<no net>".into()
                            } else {
                                name
                            }
                        );
                    }
                    Some(route) => {
                        let last = *route.points.last().expect("a route has a start");
                        let end = match target {
                            Some((_, pad)) => pad,
                            None => snapped,
                        };
                        if end == last {
                            return Ok(vec![]);
                        }
                        let (net, rlayer, width) = (route.net, route.layer, route.width);
                        let router = Router::new(&self.session.board, net, rlayer, width);
                        let path = if self.ui.pcb.highlight_collisions {
                            posture45(last, end, self.ui.pcb.diagonal_first)
                        } else {
                            // Walk around: the shortest clear 45° path, or refuse.
                            router
                                .walkaround(last, end, self.ui.pcb.diagonal_first)
                                .ok_or(
                                    "Walkaround: no clear path to that point (an obstacle's clearance is in the way)",
                                )?
                        };
                        let route = self.ui.pcb.route.as_mut().expect("routing");
                        for q in &path[1..] {
                            route.points.push(*q);
                            route.layers.push(route.layer);
                        }
                        let hits = router.collisions(&route.points);
                        self.ui.pcb.collisions =
                            hits.iter().map(|c| (c.at, c.item.clone())).collect();
                        if !hits.is_empty() {
                            self.ui.status = format!(
                                "Collides with {}",
                                hits.iter()
                                    .map(|c| c.item.as_str())
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            );
                        }
                        let route = self.ui.pcb.route.as_ref().expect("routing");
                        let arrived = target
                            .is_some_and(|(net, _)| net == route.net && route.net != 0)
                            && end != route.points[0];
                        if arrived {
                            self.finish_route();
                        }
                    }
                }
                self.update_route_preview();
                Ok(vec![])
            }
            "via" => {
                if phase != PointerPhase::Up {
                    return Ok(vec![]);
                }
                let net = self
                    .session
                    .board
                    .net_at(at, Layer::FCu)
                    .or_else(|| self.session.board.net_at(at, Layer::BCu))
                    .map(|(n, _)| n)
                    .unwrap_or(0);
                self.pcb_edit();
                let b = &mut self.session.board;
                let id = b.take_id();
                let (diameter, drill) = (b.rules.via_diameter, b.rules.via_drill);
                b.vias.push(Via {
                    id,
                    pos: snapped,
                    diameter,
                    drill,
                    net,
                });
                Ok(vec![])
            }
            "zone" | "keepout" => {
                if phase != PointerPhase::Up {
                    return Ok(vec![]);
                }
                let g = at.snap(self.ui.pcb.grid.max(1));
                // KiCad 7 asks for the zone's properties at its first corner, then takes
                // the rest of the outline.
                if self.ui.pcb.poly.is_empty() {
                    self.ui.pcb.poly.push(g);
                    self.zone_dialog(vec![g]);
                    return Ok(vec![]);
                }
                let first = self.ui.pcb.poly.first().copied();
                if self.ui.pcb.poly.len() >= 3
                    && first.is_some_and(|f| f.dist(g) <= self.tol() as f64)
                {
                    self.close_zone();
                } else if self.ui.pcb.poly.last() != Some(&g) {
                    self.ui.pcb.poly.push(g);
                    self.ui.status = "Click to add zone corners; click the first corner or double-click to close".into();
                }
                Ok(vec![])
            }
            "rect" | "line" => {
                if phase != PointerPhase::Up {
                    return Ok(vec![]);
                }
                let g = at.snap(self.ui.pcb.grid.max(1));
                let Some(start) = self.ui.pcb.poly.first().copied() else {
                    self.ui.pcb.poly = vec![g];
                    return Ok(vec![]);
                };
                if g == start {
                    return Ok(vec![]);
                }
                let rect = self.pcb_tool() == "rect";
                self.pcb_edit();
                let b = &mut self.session.board;
                let id = b.take_id();
                b.drawings.push(Drawing {
                    id,
                    layer,
                    shape: if rect {
                        DrawShape::Rect { a: start, b: g }
                    } else {
                        DrawShape::Line { a: start, b: g }
                    },
                    width: Self::drawing_width(layer),
                });
                // Lines chain on from where the last one ended; a rectangle is done.
                self.ui.pcb.poly = if rect { vec![] } else { vec![g] };
                self.ui.status = format!(
                    "{} added on {}",
                    if rect { "Rectangle" } else { "Line" },
                    layer.name()
                );
                Ok(vec![])
            }
            other => Err(format!("unknown PCB tool {other}")),
        }
    }
    pub(super) fn pcb_activate(&mut self, _window: u64) -> Result<Vec<AppEffect>, String> {
        match self.pcb_tool() {
            "route" => self.finish_route(),
            "zone" | "keepout" => self.close_zone(),
            "line" => self.ui.pcb.poly.clear(),
            "select" => {
                // Double-clicking a footprint opens its properties, as in KiCad.
                if let [BoardItem::Footprint(id)] = self.board_selected().as_slice() {
                    return self.open_fp_properties(*id);
                }
            }
            _ => {}
        }
        Ok(vec![])
    }
    fn open_fp_properties(&mut self, id: u64) -> Result<Vec<AppEffect>, String> {
        let f = self
            .session
            .board
            .footprint(id)
            .ok_or("footprint not found")?;
        self.ui.pcb.focused = false;
        self.ui.dialog = Some(Dialog::FootprintProperties {
            id,
            back: f.back,
            locked: f.locked,
            fields: vec![
                ("Position X".into(), mm_text(f.pos.x)),
                ("Position Y".into(), mm_text(f.pos.y)),
                ("Orientation".into(), angle_text(f.angle)),
            ],
            error: String::new(),
        });
        // KiCad focuses the X position.
        self.ui.focus = Some("Position X".into());
        Ok(vec![])
    }
    /// Turn the selected footprints by `delta` tenths of a degree counter-clockwise.
    fn rotate_selection(&mut self, delta: i32) -> Result<Vec<AppEffect>, String> {
        let ids: Vec<u64> = self
            .board_selected()
            .iter()
            .filter_map(|i| match i {
                BoardItem::Footprint(id) => Some(*id),
                _ => None,
            })
            .collect();
        if ids.is_empty() {
            return Err("select a footprint first".into());
        }
        self.pcb_edit();
        for id in &ids {
            let f = self
                .session
                .board
                .footprint_mut(*id)
                .expect("selected footprint");
            f.angle = (f.angle + delta).rem_euclid(3600);
        }
        let shown = self
            .session
            .board
            .footprint(ids[0])
            .map(|f| angle_text(f.angle))
            .unwrap_or_default();
        self.ui.status = format!("Rotated to {shown}°");
        Ok(vec![])
    }
    fn describe_board_selection(&self) -> String {
        let b = &self.session.board;
        match self.board_selected().as_slice() {
            [] => String::new(),
            [BoardItem::Footprint(id)] => b
                .footprint(*id)
                .map(|f| {
                    format!(
                        "{} {} ({}) at {} mm, {} mm",
                        f.reference,
                        f.value,
                        f.fp_id,
                        mm_text(f.pos.x),
                        mm_text(f.pos.y)
                    )
                })
                .unwrap_or_default(),
            [BoardItem::Track(id)] => b
                .tracks
                .iter()
                .find(|t| t.id == *id)
                .map(|t| {
                    format!(
                        "Track [{}] on {}, width {} mm",
                        b.net_name(t.net),
                        t.layer.name(),
                        mm_text(t.width)
                    )
                })
                .unwrap_or_default(),
            items => format!("{} items selected", items.len()),
        }
    }
    fn set_pcb_tool(&mut self, tool: &str) {
        self.ui.pcb.tool = tool.into();
        self.ui.pcb.route = None;
        self.ui.pcb.poly.clear();
        self.ui.pcb.zone = None;
        self.ui.drag = None;
        if tool != "select" {
            self.ui.pcb.selection.clear();
        }
    }
    fn run_drc(&mut self) {
        // Zones are refilled first, as KiCad's "Refill all zones before performing DRC".
        if !self.session.board.zones.is_empty() {
            zones::fill_all(&mut self.session.board);
        }
        let refs: Vec<(String, String)> = self
            .session
            .schematic
            .symbols
            .iter()
            .filter(|s| s.on_board && !s.is_power() && s.annotated())
            .map(|s| (s.reference().to_owned(), s.field("Footprint").to_owned()))
            .collect();
        let all = drc::check(&self.session.board, Some(&refs));
        let (parity, violations): (Vec<_>, Vec<_>) = all
            .into_iter()
            .partition(|v| v.rule == "missing_footprint" || v.rule == "extra_footprint");
        let unconnected = drc::unconnected(&self.session.board);
        self.ui.status = format!(
            "DRC: {} violations, {} unconnected items, {} schematic parity issues",
            violations.len(),
            unconnected.len(),
            parity.len()
        );
        self.session.drc = Some(DrcReport {
            violations,
            unconnected,
            parity,
        });
    }
    fn pcb_zoom(&mut self, dir: &str, args: &[&str]) -> Result<Vec<AppEffect>, String> {
        let (cw, ch) = match (
            args.get(3).and_then(|v| v.parse().ok()),
            args.get(4).and_then(|v| v.parse().ok()),
        ) {
            (Some(w), Some(h)) => (w, h),
            _ if self.ui.canvas.0 > 0 => self.ui.canvas,
            _ => (800, 600),
        };
        self.ui.canvas = (cw, ch);
        let v = match View::from_args(args) {
            Some(v) => View { per: PCB_PER, ..v },
            None => self.pcb_view(cw, ch),
        };
        // A toolbar or menu zoom keeps the canvas centre; a hotkey centres the view on
        // KiCad's cursor and warps the pointer there.
        let toolbar = args.len() >= 3;
        let centre = if toolbar {
            v.world(cw as i32 / 2, ch as i32 / 2)
        } else {
            um(self.ui.pcb.cursor.unwrap_or_default())
        };
        let zoom = match dir {
            "fit" => {
                self.ui.view.fit = true;
                return Ok(vec![]);
            }
            "in" | "out" => zoom_step(v.zoom, dir == "in"),
            // A preset from the Zoom drop-down, about the centre.
            other => match other.parse::<usize>().ok().and_then(|i| ZOOMS.get(i)) {
                Some(z) => (z * Z_UNIT).round() as i64,
                None => return Err(format!("unknown zoom {other}")),
            },
        };
        let centre = if dir == "in" || dir == "out" {
            centre
        } else {
            v.world(cw as i32 / 2, ch as i32 / 2)
        };
        self.ui.view = View {
            zoom: zoom.clamp(MIN_ZOOM, MAX_ZOOM),
            ..v
        }
        .centred(centre, cw, ch);
        if !toolbar && (dir == "in" || dir == "out") {
            self.ui.hover = self.ui.pcb.cursor.or(Some(Pt::new(0, 0)));
        }
        Ok(vec![])
    }
    pub(super) fn pcb_command(
        &mut self,
        window: u64,
        rest: &str,
    ) -> Result<Vec<AppEffect>, String> {
        let parts: Vec<&str> = rest.split(':').collect();
        // An open drop-down closes on any command; its own button reopens it above.
        let popup = self.ui.pcb.popup.take();
        match parts[0] {
            "save" => self.save_board(window),
            "undo" => {
                if !self.session.pcb_history.undo(&mut self.session.board) {
                    return Err("nothing to undo".into());
                }
                self.session.pcb_dirty = true;
                Ok(vec![])
            }
            "redo" => {
                if !self.session.pcb_history.redo(&mut self.session.board) {
                    return Err("nothing to redo".into());
                }
                self.session.pcb_dirty = true;
                Ok(vec![])
            }
            "zoom" => self.pcb_zoom(
                parts.get(1).copied().unwrap_or(""),
                &parts[2.min(parts.len())..],
            ),
            "rotate" => self.rotate_selection(900),
            "rotate-cw" => self.rotate_selection(-900),
            "rotate45" => self.rotate_selection(450),
            "properties" => match self.board_selected().as_slice() {
                [BoardItem::Footprint(id)] => self.open_fp_properties(*id),
                _ => Err("select one footprint to edit its properties".into()),
            },
            "flip" => {
                let ids: Vec<u64> = self
                    .board_selected()
                    .iter()
                    .filter_map(|i| match i {
                        BoardItem::Footprint(id) => Some(*id),
                        _ => None,
                    })
                    .collect();
                if ids.is_empty() {
                    return Err("select a footprint first".into());
                }
                self.pcb_edit();
                for id in ids {
                    let f = self
                        .session
                        .board
                        .footprint_mut(id)
                        .expect("selected footprint");
                    f.back = !f.back;
                }
                Ok(vec![])
            }
            "router" => {
                self.ui.dialog = Some(Dialog::RouterSettings {
                    walkaround: !self.ui.pcb.highlight_collisions,
                });
                Ok(vec![])
            }
            "3d" => self.launch_frame(window, "3d"),
            "fped" => self.launch_frame(window, "fped"),
            "delete" => {
                let sel = self.board_selected();
                if sel.is_empty() {
                    return Err("nothing is selected".into());
                }
                self.pcb_edit();
                let n = self.session.board.delete(&sel);
                self.ui.pcb.selection.clear();
                self.ui.status = format!("Deleted {n} item(s)");
                Ok(vec![])
            }
            "tool" => {
                let tool = parts.get(1).copied().unwrap_or("select");
                if !matches!(
                    tool,
                    "select" | "route" | "via" | "zone" | "keepout" | "rect" | "line"
                ) {
                    return Err(format!("unknown tool {tool}"));
                }
                self.set_pcb_tool(tool);
                Ok(vec![])
            }
            "layer" => {
                let layer =
                    Layer::parse(parts.get(1).copied().unwrap_or("")).ok_or("unknown layer")?;
                self.ui.pcb.layer = layer;
                self.ui.pcb.hidden.retain(|l| *l != layer);
                if let Some(route) = &self.ui.pcb.route {
                    if layer.is_copper() && layer != route.layer {
                        // Changing layer mid-route drops a via where the route stands;
                        // the walkaround router will not put one into a clearance.
                        let at = *route.points.last().expect("a route has a start");
                        if !self.ui.pcb.highlight_collisions {
                            let d = self.session.board.rules.via_diameter;
                            if let Some(hit) = via_collision(&self.session.board, route.net, at, d)
                            {
                                return Err(format!("A via here would collide with {hit}"));
                            }
                        }
                        let route = self.ui.pcb.route.as_mut().expect("routing");
                        route.vias.push(at);
                        route.layer = layer;
                    }
                }
                self.update_route_preview();
                Ok(vec![])
            }
            "eye" => {
                let layer =
                    Layer::parse(parts.get(1).copied().unwrap_or("")).ok_or("unknown layer")?;
                if let Some(i) = self.ui.pcb.hidden.iter().position(|l| *l == layer) {
                    self.ui.pcb.hidden.remove(i);
                } else {
                    self.ui.pcb.hidden.push(layer);
                }
                Ok(vec![])
            }
            "ratsnest" => {
                self.ui.pcb.hide_ratsnest = !self.ui.pcb.hide_ratsnest;
                Ok(vec![])
            }
            "width" => {
                let i = WIDTHS
                    .iter()
                    .position(|w| *w == self.ui.pcb.track_width)
                    .map(|i| (i + 1) % WIDTHS.len())
                    .unwrap_or(0);
                self.ui.pcb.track_width = WIDTHS[i];
                if let Some(r) = &mut self.ui.pcb.route {
                    r.width = WIDTHS[i];
                }
                Ok(vec![])
            }
            // The toolbar's drop-downs open their lists; a second click closes them.
            "grid" | "dropdown" if parts.get(1) == Some(&"toolbar") || parts[0] == "dropdown" => {
                let which = if parts[0] == "grid" {
                    "grid"
                } else {
                    parts.get(1).copied().unwrap_or("")
                };
                self.ui.pcb.popup = if popup.as_deref() == Some(which) {
                    None
                } else {
                    Some(which.to_owned())
                };
                Ok(vec![])
            }
            // N: the next grid in KiCad's list.
            "grid" => {
                let i = GRIDS.iter().position(|g| *g == self.ui.pcb.grid);
                self.ui.pcb.grid = GRIDS[i.map_or(4, |i| (i + 1) % GRIDS.len())];
                Ok(vec![])
            }
            "choice" => match (
                parts.get(1).copied(),
                parts.get(2).and_then(|i| i.parse::<usize>().ok()),
            ) {
                (Some("grid"), Some(i)) => {
                    self.ui.pcb.grid = *GRIDS.get(i).ok_or("no such grid")?;
                    Ok(vec![])
                }
                (Some("zoom"), Some(i)) => {
                    self.pcb_zoom(&i.to_string(), &parts[3.min(parts.len())..])
                }
                // The Track and Via lists' first rows: the netclass's sizes, as there are no
                // pre-defined ones.
                (Some("track"), Some(0)) => {
                    self.ui.pcb.track_width = self.session.board.rules.track_width;
                    if let Some(r) = &mut self.ui.pcb.route {
                        r.width = self.ui.pcb.track_width;
                    }
                    Ok(vec![])
                }
                (Some("via"), Some(0)) => Ok(vec![]),
                _ => Err(w::NOT_SIMULATED.into()),
            },
            "posture" => {
                self.ui.pcb.diagonal_first = !self.ui.pcb.diagonal_first;
                Ok(vec![])
            }
            "find" => {
                self.ui.dialog = Some(Dialog::Find {
                    text: String::new(),
                    found: None,
                    status: String::new(),
                });
                self.ui.focus = Some("search".into());
                Ok(vec![])
            }
            "update" => {
                self.open_update_dialog();
                // KiCad reads the schematic through the Schematic Editor, which it opens
                // (and leaves open) to update the board; the board editor, whose dialog
                // this is, stays in front.
                if self.session.project.is_none() {
                    return Ok(vec![]);
                }
                let mut effects = self.launch_frame(window, "sch")?;
                effects.extend(self.launch_frame(window, "pcb")?);
                Ok(effects)
            }
            "drc" => {
                self.ui.dialog = Some(Dialog::Drc {
                    tab: 0,
                    selected: None,
                });
                Ok(vec![])
            }
            "fill" => {
                if self.session.board.zones.is_empty() {
                    return Err("the board has no zones to fill".into());
                }
                self.pcb_edit();
                zones::fill_all(&mut self.session.board);
                self.ui.status = format!("Filled {} zone(s)", self.session.board.zones.len());
                Ok(vec![])
            }
            "unfill" => {
                if self.session.board.zones.is_empty() {
                    return Err("the board has no zones".into());
                }
                self.pcb_edit();
                for z in &mut self.session.board.zones {
                    z.fill.clear();
                    z.filled = false;
                }
                Ok(vec![])
            }
            "plot" => {
                self.ui.dialog = Some(Dialog::Plot {
                    svg: false,
                    dir: "gerbers/".into(),
                    layers: gerber::DEFAULT_LAYERS.to_vec(),
                    log: vec![],
                });
                Ok(vec![])
            }
            "drill" => {
                self.ui.dialog = Some(Dialog::Drill {
                    log: vec![],
                    under: None,
                });
                Ok(vec![])
            }
            "setup" => {
                let r = &self.session.board.rules;
                self.ui.dialog = Some(Dialog::BoardSetup {
                    fields: vec![
                        ("Minimum clearance".into(), mm_text(r.clearance)),
                        ("Default track width".into(), mm_text(r.track_width)),
                        ("Minimum track width".into(), mm_text(r.min_track_width)),
                        ("Via diameter".into(), mm_text(r.via_diameter)),
                        ("Via hole".into(), mm_text(r.via_drill)),
                        ("Minimum annular width".into(), mm_text(r.min_annular_ring)),
                        (
                            "Copper to edge clearance".into(),
                            mm_text(r.copper_edge_clearance),
                        ),
                        ("Minimum hole to hole".into(), mm_text(r.hole_to_hole)),
                    ],
                    error: String::new(),
                });
                Ok(vec![])
            }
            "schematic" => self.launch_frame(window, "sch"),
            // The Appearance panel's one tab, already showing.
            "appearance" => Ok(vec![]),
            // A selection filter box: All items sets every kind (Locked items aside) as
            // it is turned on or off; the board is selected through the boxes.
            "filter" => {
                let i: usize = parts
                    .get(1)
                    .and_then(|s| s.parse().ok())
                    .filter(|i| *i < SELECTION_FILTER.len())
                    .ok_or("unknown filter")?;
                let on = !self.ui.pcb.filter_on(i);
                if i == 0 {
                    for k in (0..SELECTION_FILTER.len()).filter(|k| *k != 1) {
                        self.ui.pcb.set_filter(k, on);
                    }
                } else {
                    self.ui.pcb.set_filter(i, on);
                    let all = (2..SELECTION_FILTER.len()).all(|k| self.ui.pcb.filter_on(k));
                    self.ui.pcb.set_filter(0, all);
                }
                Ok(vec![])
            }
            other => Err(format!("unknown PCB command {other}")),
        }
    }
    pub(super) fn pcb_key(&mut self, window: u64, key: &str) -> Result<Vec<AppEffect>, String> {
        let command = match key {
            "r" | "R" => "rotate",
            "Shift+R" | "Shift+r" => "rotate-cw",
            "Ctrl+r" | "Meta+r" => "rotate45",
            "e" | "E" => "properties",
            "Alt+3" => "3d",
            "f" | "F" => "flip",
            "Delete" | "Backspace" => "delete",
            "x" | "X" => "tool:route",
            "Ctrl+z" | "Meta+z" => "undo",
            "Ctrl+y" | "Ctrl+Shift+z" | "Meta+Shift+z" => "redo",
            "b" | "B" => "fill",
            "Ctrl+b" | "Meta+b" => "unfill",
            "w" | "W" => "width",
            "n" | "N" => "grid",
            "/" => "posture",
            "Home" => "zoom:fit",
            "F1" | "+" | "=" => "zoom:in",
            "F2" | "-" => "zoom:out",
            "F8" => "update",
            "Ctrl+f" | "Ctrl+F" | "Meta+f" => "find",
            "PageUp" => "layer:F.Cu",
            "PageDown" => "layer:B.Cu",
            "v" | "V" => {
                let route = self
                    .ui
                    .pcb
                    .route
                    .as_ref()
                    .ok_or("V places a via while routing")?;
                let other = if route.layer == Layer::FCu {
                    "layer:B.Cu"
                } else {
                    "layer:F.Cu"
                };
                return self.pcb_command(window, other);
            }
            "End" | "Enter" if self.ui.pcb.route.is_some() => {
                self.finish_route();
                return Ok(vec![]);
            }
            "Escape" => {
                if !self.ui.pcb.attached.is_empty() {
                    // Cancelling the move leaves the footprints where the update put them.
                    self.ui.pcb.attached.clear();
                } else if self.ui.pcb.route.is_some() || !self.ui.pcb.poly.is_empty() {
                    self.ui.pcb.route = None;
                    self.ui.pcb.poly.clear();
                    self.ui.pcb.zone = None;
                    self.ui.pcb.preview.clear();
                    self.ui.pcb.collisions.clear();
                } else if self.pcb_tool() != "select" {
                    self.set_pcb_tool("select");
                } else {
                    self.ui.pcb.selection.clear();
                }
                return Ok(vec![]);
            }
            other => return Err(format!("unsupported PCB key {other}")),
        };
        self.pcb_command(window, command)
    }

    /// Bring a footprint into view when it is outside the canvas, keeping the zoom.
    fn reveal_footprint(&mut self, id: u64) {
        let Some(pos) = self
            .session
            .board
            .footprints
            .iter()
            .find(|f| f.id == id)
            .map(|f| um(f.pos))
        else {
            return;
        };
        let (cw, ch) = if self.ui.canvas.0 > 0 {
            self.ui.canvas
        } else {
            (800, 600)
        };
        let mut view = self.pcb_view(cw, ch);
        let span_x = view.span(cw as i64);
        let span_y = view.span(ch as i64);
        let inside = pos.x >= view.x0
            && pos.x <= view.x0 + span_x
            && pos.y >= view.y0
            && pos.y <= view.y0 + span_y;
        if !inside {
            view.x0 = pos.x - span_x / 2;
            view.y0 = pos.y - span_y / 2;
            view.fit = false;
            self.ui.view = view;
        }
    }
    pub(super) fn pcb_dialog(&mut self, window: u64, rest: &str) -> Result<Vec<AppEffect>, String> {
        let dialog = self.ui.dialog.clone().ok_or("no dialog is open")?;
        let (cmd, arg) = rest.split_once(':').unwrap_or((rest, ""));
        match dialog {
            Dialog::Find { text, found, .. } => match cmd {
                // Find Next / Find Previous: footprints whose reference or value holds the
                // text, in board order, wrapping; the match is selected (and the view moves
                // to it only when it is off the screen, as KiCad's does).
                "find" | "findprev" => {
                    let needle = text.trim().to_ascii_lowercase();
                    if needle.is_empty() {
                        return Err("type what to search for".into());
                    }
                    let hits: Vec<u64> = self
                        .session
                        .board
                        .footprints
                        .iter()
                        .filter(|f| {
                            f.reference.to_ascii_lowercase().contains(&needle)
                                || f.value.to_ascii_lowercase().contains(&needle)
                        })
                        .map(|f| f.id)
                        .collect();
                    let status;
                    let next = if hits.is_empty() {
                        status = "No hits".to_owned();
                        None
                    } else {
                        let at = found.and_then(|id| hits.iter().position(|h| *h == id));
                        let i = match (at, cmd) {
                            (None, _) => 0,
                            (Some(i), "find") => (i + 1) % hits.len(),
                            (Some(i), _) => (i + hits.len() - 1) % hits.len(),
                        };
                        status = String::new();
                        Some(hits[i])
                    };
                    if let Some(id) = next {
                        self.ui.pcb.selection = vec![BoardItem::Footprint(id)];
                        self.reveal_footprint(id);
                        if let Some(f) = self.session.board.footprint(id) {
                            self.ui.pcb.cursor = Some(f.pos.snap(self.ui.pcb.grid.max(1)));
                        }
                        self.ui.pcb.focused = false;
                        self.ui.status = self.describe_board_selection();
                    }
                    self.ui.dialog = Some(Dialog::Find {
                        text,
                        found: next,
                        status,
                    });
                    Ok(vec![])
                }
                // Restart Search: the next Find Next starts from the first hit again.
                "restart" => {
                    self.ui.dialog = Some(Dialog::Find {
                        text,
                        found: None,
                        status: String::new(),
                    });
                    Ok(vec![])
                }
                "option" => Err(format!("this is {}", w::NOT_SIMULATED)),
                other => Err(format!("unknown find command {other}")),
            },
            Dialog::UpdatePcb { changes, applied } => match cmd {
                "ok" | "apply" if !applied => {
                    self.pcb_edit();
                    let libs = self.session.project_footprints();
                    let before: Vec<u64> =
                        self.session.board.footprints.iter().map(|f| f.id).collect();
                    // KiCad leaves the view where it is.
                    let (cw, ch) = if self.ui.canvas.0 > 0 {
                        self.ui.canvas
                    } else {
                        (800, 600)
                    };
                    self.ui.view = self.pcb_view(cw, ch);
                    let done = self.session.board.update_from_schematic_with(
                        &self.session.schematic,
                        true,
                        &libs,
                    );
                    self.ui.status = format!("Update PCB: {} change(s) applied", done.len());
                    // KiCad 7 hands the footprints it adds to the move tool: they follow
                    // the pointer, selected, until a click on the board drops them there.
                    let added: Vec<u64> = self
                        .session
                        .board
                        .footprints
                        .iter()
                        .map(|f| f.id)
                        .filter(|id| !before.contains(id))
                        .collect();
                    if !added.is_empty() {
                        self.set_pcb_tool("select");
                        self.ui.pcb.selection =
                            added.iter().map(|id| BoardItem::Footprint(*id)).collect();
                        self.ui.pcb.attached = added;
                    }
                    self.ui.dialog = Some(Dialog::UpdatePcb {
                        changes: done,
                        applied: true,
                    });
                    Ok(vec![])
                }
                "ok" | "apply" => {
                    let _ = changes;
                    self.close_dialog();
                    Ok(vec![])
                }
                // KiCad's options and report filters, which this simulation fixes.
                "option" | "show" | "save" => Err(format!("this is {}", w::NOT_SIMULATED)),
                other => Err(format!("unknown update command {other}")),
            },
            Dialog::Drc { tab, .. } => match cmd {
                "run" => {
                    self.run_drc();
                    self.ui.dialog = Some(Dialog::Drc {
                        tab,
                        selected: None,
                    });
                    Ok(vec![])
                }
                "tab" => {
                    let t: u8 = arg.parse().map_err(|_| "bad tab")?;
                    self.ui.dialog = Some(Dialog::Drc {
                        tab: t.min(3),
                        selected: None,
                    });
                    Ok(vec![])
                }
                // A violation's row, or one of the item rows under it (`i:j`).
                "select" => {
                    let i: usize = arg
                        .split(':')
                        .next()
                        .unwrap_or("")
                        .parse()
                        .map_err(|_| "bad row")?;
                    let report = self.session.drc.as_ref().ok_or("DRC has not been run")?;
                    let list = match tab {
                        0 => &report.violations,
                        1 => &report.unconnected,
                        _ => &report.parity,
                    };
                    let pos = list.get(i).ok_or("row not found")?.pos;
                    let (cw, ch) = if self.ui.canvas.0 > 0 {
                        self.ui.canvas
                    } else {
                        (800, 600)
                    };
                    self.ui.view = self.pcb_view(cw, ch).centred(um(pos), cw, ch);
                    self.ui.dialog = Some(Dialog::Drc {
                        tab,
                        selected: Some(i),
                    });
                    Ok(vec![])
                }
                "ok" => {
                    self.close_dialog();
                    Ok(vec![])
                }
                "clear" => {
                    self.session.drc = None;
                    self.ui.dialog = Some(Dialog::Drc {
                        tab,
                        selected: None,
                    });
                    Ok(vec![])
                }
                "option" | "show" | "save" | "delete" => {
                    Err(format!("this is {}", w::NOT_SIMULATED))
                }
                other => Err(format!("unknown DRC command {other}")),
            },
            Dialog::Plot {
                svg,
                dir,
                mut layers,
                mut log,
            } => match cmd {
                "fmt" => {
                    self.ui.dialog = Some(Dialog::Plot {
                        svg: arg == "svg",
                        dir,
                        layers,
                        log,
                    });
                    Ok(vec![])
                }
                "layer" => {
                    let l = Layer::parse(arg.trim_end_matches(":tick")).ok_or("unknown layer")?;
                    if let Some(i) = layers.iter().position(|x| *x == l) {
                        layers.remove(i);
                    } else {
                        layers.push(l);
                    }
                    self.ui.dialog = Some(Dialog::Plot {
                        svg,
                        dir,
                        layers,
                        log,
                    });
                    Ok(vec![])
                }
                "drill" => {
                    self.ui.dialog = Some(Dialog::Drill {
                        log: vec![],
                        under: Some(Box::new(Dialog::Plot {
                            svg,
                            dir,
                            layers,
                            log,
                        })),
                    });
                    Ok(vec![])
                }
                "ok" | "plot" => {
                    let project = self.session.project.clone().ok_or("No project is open")?;
                    if layers.is_empty() {
                        return Err("choose at least one layer to plot".into());
                    }
                    let rel = dir.trim().trim_matches('/');
                    if rel.contains("..") {
                        return Err("the output directory must stay inside the project".into());
                    }
                    let out = if rel.is_empty() {
                        project.dir.clone()
                    } else {
                        format!("{}/{rel}", project.dir)
                    };
                    let mut effects = vec![AppEffect::CreateDirectory {
                        window,
                        path: out.clone(),
                    }];
                    let mut ordered = layers.clone();
                    ordered.sort();
                    for l in ordered {
                        let (path, content) = if svg {
                            (
                                format!(
                                    "{out}/{}-{}.svg",
                                    project.name,
                                    l.name().replace('.', "_")
                                ),
                                cw_eda::svg::plot(&self.session.board, &[l], &project.name),
                            )
                        } else {
                            (
                                format!("{out}/{}", gerber::file_name(&project.name, l)),
                                gerber::layer(&self.session.board, &project.name, l),
                            )
                        };
                        log.push(format!("Plot: '{path}'."));
                        effects.push(AppEffect::WriteFile {
                            window,
                            path,
                            content,
                        });
                    }
                    log.push("Done.".into());
                    self.ui.status = format!("Plotted {} layer(s) to {out}", layers.len());
                    self.ui.dialog = Some(Dialog::Plot {
                        svg,
                        dir,
                        layers,
                        log,
                    });
                    effects.push(AppEffect::ListDirectory {
                        window,
                        tab: 0,
                        path: project.dir,
                    });
                    Ok(effects)
                }
                "alllayers" | "option" => Err(w::NOT_SIMULATED.into()),
                other => Err(format!("unknown plot command {other}")),
            },
            Dialog::Drill { mut log, under } => match cmd {
                "ok" | "generate" => {
                    let project = self.session.project.clone().ok_or("No project is open")?;
                    let out = format!("{}/gerbers", project.dir);
                    let path = format!("{out}/{}.drl", project.name);
                    log.push(format!("Creating drill file '{path}'."));
                    log.push("Done.".into());
                    self.ui.status = format!("Drill file written to {path}");
                    self.ui.dialog = Some(Dialog::Drill { log, under });
                    Ok(vec![
                        AppEffect::CreateDirectory { window, path: out },
                        AppEffect::WriteFile {
                            window,
                            path,
                            content: gerber::drill(&self.session.board, &project.name),
                        },
                        AppEffect::ListDirectory {
                            window,
                            tab: 0,
                            path: project.dir,
                        },
                    ])
                }
                "option" => Err(w::NOT_SIMULATED.into()),
                other => Err(format!("unknown drill command {other}")),
            },
            Dialog::BoardSetup { fields, .. } => match cmd {
                "ok" => {
                    let mut values = vec![];
                    for (k, v) in &fields {
                        match parse_mm(v.trim(), 1_000_000).filter(|x| *x > 0) {
                            Some(x) => values.push(x),
                            None => {
                                self.ui.dialog = Some(Dialog::BoardSetup {
                                    error: format!("{k}: '{v}' is not a positive length in mm"),
                                    fields,
                                });
                                return Ok(vec![]);
                            }
                        }
                    }
                    if values[3] <= values[4] {
                        self.ui.dialog = Some(Dialog::BoardSetup {
                            error: "The via diameter must be larger than its hole.".into(),
                            fields,
                        });
                        return Ok(vec![]);
                    }
                    self.pcb_edit();
                    let r = &mut self.session.board.rules;
                    r.clearance = values[0];
                    r.track_width = values[1];
                    r.min_track_width = values[2];
                    r.via_diameter = values[3];
                    r.via_drill = values[4];
                    r.min_annular_ring = values[5];
                    r.copper_edge_clearance = values[6];
                    r.hole_to_hole = values[7];
                    self.ui.pcb.track_width = values[1];
                    self.close_dialog();
                    Ok(vec![])
                }
                other => Err(format!("unknown board setup command {other}")),
            },
            Dialog::ZoneProperties {
                outline,
                net,
                layer,
                clearance,
                keepout,
                ..
            } => match cmd {
                "net" => {
                    // `net:<index>:<name>`, the name there for reading.
                    let n: usize = arg
                        .split(':')
                        .next()
                        .unwrap_or("")
                        .parse()
                        .map_err(|_| "bad net")?;
                    if n >= self.session.board.nets.len() {
                        return Err("net not found".into());
                    }
                    self.ui.dialog = Some(Dialog::ZoneProperties {
                        outline,
                        net: n,
                        layer,
                        clearance,
                        keepout,
                        error: String::new(),
                    });
                    Ok(vec![])
                }
                "layer" => {
                    let l = Layer::parse(arg)
                        .filter(|l| l.is_copper())
                        .ok_or("zones go on a copper layer")?;
                    self.ui.dialog = Some(Dialog::ZoneProperties {
                        outline,
                        net,
                        layer: l,
                        clearance,
                        keepout,
                        error: String::new(),
                    });
                    Ok(vec![])
                }
                "keepout" => {
                    self.ui.dialog = Some(Dialog::ZoneProperties {
                        outline,
                        net,
                        layer,
                        clearance,
                        keepout: !keepout,
                        error: String::new(),
                    });
                    Ok(vec![])
                }
                "ok" => {
                    let Some(c) = parse_mm(clearance.trim(), 1_000_000).filter(|c| *c >= 0) else {
                        self.ui.dialog = Some(Dialog::ZoneProperties {
                            error: format!("'{clearance}' is not a clearance in mm"),
                            outline,
                            net,
                            layer,
                            clearance,
                            keepout,
                        });
                        return Ok(vec![]);
                    };
                    let z = ZoneSettings {
                        net,
                        layer,
                        clearance: c,
                        keepout,
                    };
                    self.close_dialog();
                    if outline.len() < 3 {
                        // Opened at the first corner: the outline is drawn next.
                        self.ui.pcb.zone = Some(z);
                        self.ui.status = "Click to add zone corners; click the first corner or double-click to close".into();
                    } else {
                        self.add_zone(outline, &z);
                    }
                    Ok(vec![])
                }
                "netfilter" | "option" | "warning" | "export" => Err(w::NOT_SIMULATED.into()),
                other => Err(format!("unknown zone command {other}")),
            },
            Dialog::FootprintProperties {
                id,
                mut back,
                mut locked,
                fields,
                ..
            } => match cmd {
                // The orientation drop-down's presets, in KiCad's order.
                "angles" => {
                    let mut fields = fields;
                    if let Some((_, v)) = fields.iter_mut().find(|(n, _)| n == "Orientation") {
                        let presets = ["0.0", "90.0", "-90.0", "180.0"];
                        let next = presets
                            .iter()
                            .position(|p| parse_angle(p) == parse_angle(v.trim_end_matches('°')))
                            .map(|i| (i + 1) % presets.len())
                            .unwrap_or(0);
                        *v = presets[next].to_owned();
                    }
                    self.ui.dialog = Some(Dialog::FootprintProperties {
                        id,
                        back,
                        locked,
                        fields,
                        error: String::new(),
                    });
                    Ok(vec![])
                }
                "attr" | "tab" => Err(w::NOT_SIMULATED.into()),
                "side" | "lock" => {
                    if cmd == "side" {
                        back = !back;
                    } else {
                        locked = !locked;
                    }
                    self.ui.dialog = Some(Dialog::FootprintProperties {
                        id,
                        back,
                        locked,
                        fields,
                        error: String::new(),
                    });
                    Ok(vec![])
                }
                "ok" => {
                    let d = self.ui.dialog.clone().expect("open");
                    let x = parse_mm(&d.value("Position X"), 1_000_000);
                    let y = parse_mm(&d.value("Position Y"), 1_000_000);
                    let angle = parse_angle(d.value("Orientation").trim_end_matches('°'));
                    let (Some(x), Some(y), Some(angle)) = (x, y, angle) else {
                        self.ui.dialog = Some(Dialog::FootprintProperties {
                            id,
                            back,
                            locked,
                            fields,
                            error: "Position is in mm and orientation in degrees (any angle, e.g. 45 or 22.5)."
                                .into(),
                        });
                        return Ok(vec![]);
                    };
                    self.pcb_edit();
                    let f = self
                        .session
                        .board
                        .footprint_mut(id)
                        .ok_or("footprint not found")?;
                    f.pos = Pt::new(x, y);
                    f.angle = angle;
                    f.back = back;
                    f.locked = locked;
                    self.ui.status = format!(
                        "{} at {} mm, {} mm, {}°",
                        f.reference,
                        mm_text(x),
                        mm_text(y),
                        angle_text(angle)
                    );
                    self.close_dialog();
                    Ok(vec![])
                }
                other => Err(format!("unknown footprint command {other}")),
            },
            Dialog::RouterSettings { walkaround } => match cmd {
                "mode" => {
                    self.ui.dialog = Some(Dialog::RouterSettings {
                        walkaround: arg == "walkaround",
                    });
                    Ok(vec![])
                }
                "ok" => {
                    self.ui.pcb.highlight_collisions = !walkaround;
                    self.ui.status = format!(
                        "Router mode: {}",
                        if walkaround {
                            "walk around"
                        } else {
                            "highlight collisions"
                        }
                    );
                    self.close_dialog();
                    self.update_route_preview();
                    Ok(vec![])
                }
                other => Err(format!("unknown router settings command {other}")),
            },
            _ => Err("not a PCB dialog".into()),
        }
    }

    // ---- painting ---------------------------------------------------------------------
    pub(super) fn render_pcb(&self, p: &mut Painter, env: &crate::AppEnv<'_>) {
        let (w, h) = (env.width, env.height);
        let c = chrome(env.theme);
        p.scene.background = c.bar;
        let area = canvas(w, h);
        let view = self.pcb_view(area.width, area.height);
        let cv = Cv {
            ox: area.x,
            oy: area.y,
            w: area.width,
            h: area.height,
            view,
        };
        self.paint_board(p, &cv);
        p.region(
            area,
            &format!(
                "kicad:canvas:pcb:{}:{}:{}",
                view.args(),
                area.width,
                area.height
            ),
            "Board canvas",
        );
        let menus = pcb_menus(self);
        let top = w::MENU_H as i32;
        p.box_(Rect::new(0, top, w, 2 * PCB_ROW_H + 1), c.toolbar, 0);
        p.hline(0, top + PCB_ROW_H as i32 - 1, w, w::EDGE);
        p.hline(0, top + 2 * PCB_ROW_H as i32, w, w::EDGE);
        let zoom_args = format!("{}:{}:{}", view.args(), area.width, area.height);
        let fp_sel = self
            .board_selected()
            .iter()
            .any(|i| matches!(i, BoardItem::Footprint(_)));
        let need_fp = |t: &str| -> Result<String, &'static str> {
            if fp_sel {
                Ok(t.to_owned())
            } else {
                Err("select a footprint first")
            }
        };
        let proj = |t: &str| -> Result<String, &'static str> {
            if self.session.project.is_some() {
                Ok(t.to_owned())
            } else {
                Err("no project is open")
            }
        };
        let undo = if self.session.pcb_history.past.is_empty() {
            Err("nothing to undo")
        } else {
            Ok("kicad:pcb:undo".to_owned())
        };
        let redo = if self.session.pcb_history.future.is_empty() {
            Err("nothing to redo")
        } else {
            Ok("kicad:pcb:redo".to_owned())
        };
        // KiCad 7's top tool bar, tool for tool with its bitmaps, up to the active layer's
        // drop-down, and the three tools after it.
        let zoom = |kind: &str| Ok(format!("kicad:pcb:zoom:{kind}:{zoom_args}"));
        w::bitmap_toolbar(
            p,
            &c,
            8,
            top + 7,
            true,
            918,
            vec![
                w::tb("save_24", proj("kicad:pcb:save"), "Save (Ctrl+S)", false),
                w::Tb::Sep,
                w::tb(
                    "options_board_24",
                    Ok("kicad:pcb:setup".into()),
                    "Board setup",
                    false,
                ),
                w::Tb::Sep,
                w::tb_shown("sheetset_24", true),
                w::tb_shown("print_button_24", true),
                w::tb(
                    "plot_24",
                    proj("kicad:pcb:plot"),
                    "Plot (Gerber, SVG)",
                    false,
                ),
                w::Tb::Sep,
                w::tb("undo_24", undo, "Undo (Ctrl+Z)", false),
                w::tb("redo_24", redo, "Redo (Ctrl+Y)", false),
                w::Tb::Sep,
                w::tb_shown("find_24", true),
                w::Tb::Sep,
                w::tb_shown("refresh_24", true),
                w::tb("zoom_in_24", zoom("in"), "Zoom in (F1)", false),
                w::tb("zoom_out_24", zoom("out"), "Zoom out (F2)", false),
                w::tb(
                    "zoom_fit_in_page_24",
                    zoom("fit"),
                    "Zoom to fit (Home)",
                    false,
                ),
                w::tb_shown("zoom_fit_to_objects_24", true),
                w::tb_shown("zoom_area_24", true),
                w::Tb::Sep,
                w::tb_lit(
                    "rotate_ccw_24",
                    need_fp("kicad:pcb:rotate"),
                    "Rotate counterclockwise (R)",
                ),
                w::tb_lit(
                    "rotate_cw_24",
                    need_fp("kicad:pcb:rotate45"),
                    "Rotate 45° counterclockwise (Ctrl+R)",
                ),
                w::tb_lit(
                    "mirror_v_24",
                    need_fp("kicad:pcb:flip"),
                    "Change side / flip (F)",
                ),
                w::tb_shown("mirror_h_24", true),
                w::tb_shown("group_24", false),
                w::tb_shown("group_ungroup_24", false),
                w::tb_shown("locked_24", true),
                w::tb_shown("unlocked_24", false),
                w::Tb::Sep,
                w::tb(
                    "module_editor_24",
                    proj("kicad:pcb:fped"),
                    "Footprint Editor",
                    false,
                ),
                w::tb_shown("library_browser_24", true),
                w::Tb::Sep,
                w::tb(
                    "update_pcb_from_sch_24",
                    Ok("kicad:pcb:update".into()),
                    "Update PCB with changes made to schematic (F8)",
                    false,
                ),
                w::tb(
                    "erc_24",
                    Ok("kicad:pcb:drc".into()),
                    "Design Rules Checker",
                    false,
                ),
                w::Tb::Sep,
            ],
        );
        w::bitmap_toolbar(
            p,
            &c,
            1068,
            top + 7,
            true,
            w as i32,
            vec![
                w::tb_shown("select_layer_pair_24", true),
                w::Tb::Sep,
                w::tb(
                    "icon_eeschema_24_24",
                    proj("kicad:pcb:schematic"),
                    "Switch to Schematic Editor",
                    false,
                ),
                w::Tb::Sep,
                w::tb_shown("py_script_24", true),
            ],
        );
        // The toolbars' drop-downs, as KiCad 7 announces them (comboboxes named by their
        // value). The active layer's sits where KiCad's top toolbar has it; the second
        // toolbar row's (track width, via size, zoom) go where the one row drawn here has
        // room, and the grid's has none: the left toolbar's grid button changes the grid.
        let layer_text = match self.ui.pcb.layer {
            Layer::FCu => "F.Cu (PgUp)".to_owned(),
            Layer::BCu => "B.Cu (PgDn)".to_owned(),
            l => l.user_name().to_owned(),
        };
        let other = if self.ui.pcb.layer == Layer::FCu {
            "B.Cu"
        } else {
            "F.Cu"
        };
        let track_text = if self.ui.pcb.track_width == self.session.board.rules.track_width {
            "Track: use netclass width".to_owned()
        } else {
            format!("Track: {} mm", mm_text(self.ui.pcb.track_width))
        };
        // Under Ubuntu's theme GTK sets these as it sets a dialog's combo box: the interface
        // font 12 px in (27 px past the layer's swatch) and a pixel above centre, the arrow
        // 9 px wide, 23 px from the right (KiCad 7's toolbars on Ubuntu).
        let gtk = env.theme == DesktopTheme::Ubuntu;
        let combo = |p: &mut Painter,
                     r: Rect,
                     text: &str,
                     target: &str,
                     enabled: bool,
                     swatch: Option<Color>| {
            let mark = p.scene.nodes.len();
            p.button(r, w::WHITE, c.radius.min(3), target, text);
            w::announce(p, "combobox", None);
            p.border(r, Color::TRANSPARENT, c.radius.min(3), w::EDGE);
            let ink = if enabled { w::INK } else { w::FAINT };
            let ay = r.y + r.height as i32 / 2 - 2;
            if gtk {
                let tx = match swatch {
                    Some(fill) => {
                        p.border(
                            Rect::new(r.x + 10, r.y + 10, 14, 14),
                            fill,
                            0,
                            Color::rgb(0, 0, 0),
                        );
                        27
                    }
                    None => 12,
                };
                p.label(
                    r.x + tx,
                    r.y + (r.height as i32 - 18) / 2 - 1,
                    r.width.saturating_sub(28 + tx as u32),
                    text,
                    w::TEXT,
                    ink,
                    false,
                    Align::Left,
                );
                w::presentational(p);
                let ax = r.x + r.width as i32 - 23;
                p.line(vec![(ax, ay), (ax + 4, ay + 4), (ax + 8, ay)], ink, 1);
            } else {
                p.label(
                    r.x + 8,
                    r.y + 8,
                    r.width.saturating_sub(30),
                    text,
                    13,
                    ink,
                    false,
                    Align::Left,
                );
                w::presentational(p);
                let ax = r.x + r.width as i32 - 20;
                p.line(vec![(ax, ay), (ax + 5, ay + 5), (ax + 10, ay)], ink, 1);
            }
            if !enabled {
                w::insensitive_since(p, mark);
            }
        };
        combo(
            p,
            Rect::new(918, top + 2, 145, 34),
            &layer_text,
            // Its own id: the layer list's row of the same layer is another control.
            &format!("kicad:pcb:layer:{other}:toolbar"),
            true,
            Some(appearance_swatch(self.ui.pcb.layer)),
        );
        // The second row, at KiCad's places.
        let row2 = top + PCB_ROW_H as i32 + 2;
        let grid_label = format!("Grid: {}", grid_text(self.ui.pcb.grid));
        let zoom_text = format!("Zoom {:.2}", ZOOMS[zoom_preset(view.zoom)]);
        for (x, wd, text, target, enabled) in [
            (
                5,
                203,
                track_text.as_str(),
                "kicad:pcb:dropdown:track",
                true,
            ),
            (
                251,
                197,
                "Via: use netclass sizes",
                "kicad:pcb:dropdown:via",
                true,
            ),
            (
                459,
                253,
                grid_label.as_str(),
                "kicad:pcb:grid:toolbar",
                true,
            ),
            (
                723,
                127,
                zoom_text.as_str(),
                "kicad:pcb:dropdown:zoom",
                true,
            ),
        ] {
            combo(p, Rect::new(x, row2, wd, 34), text, target, enabled, None);
        }
        // Between the Track and Via boxes, the automatic track width, toggled on as KiCad
        // starts; and the row's separators (KiCad 7's frames).
        w::bitmap_toolbar(
            p,
            &c,
            213,
            row2 + 5,
            true,
            i32::MAX,
            vec![w::Tb::Tool {
                bitmap: "auto_track_width_24",
                target: None,
                tip: "",
                active: true,
                enabled: true,
            }],
        );
        for x in [245, 453, 717] {
            p.vline(x, row2 + 5, 25, Color::rgb(187, 187, 187));
        }
        // An open drop-down: its list under the box, as a GTK menu.
        // KiCad's Track and Via lists: the netclass row, a separator and the editor of
        // pre-defined sizes (none are defined).
        let sizes = |x: i32, wd: u32, kind: &str, first: &str| {
            Some((
                x,
                wd,
                vec![
                    (first.to_owned(), format!("kicad:pcb:choice:{kind}:0")),
                    ("---".to_owned(), "kicad:noop".to_owned()),
                    (
                        "Edit Pre-defined Sizes".to_owned(),
                        format!("kicad:pcb:choice:{kind}:edit"),
                    ),
                ],
            ))
        };
        let list: Option<DropList> = match self.ui.pcb.popup.as_deref() {
            Some("track") => sizes(5, 203, "track", "Track: use netclass width"),
            Some("via") => sizes(251, 197, "via", "Via: use netclass sizes"),
            Some("grid") => Some((
                459,
                253,
                GRIDS
                    .iter()
                    .enumerate()
                    .map(|(i, g)| {
                        (
                            format!("Grid: {}", grid_text(*g)),
                            format!("kicad:pcb:choice:grid:{i}"),
                        )
                    })
                    .collect(),
            )),
            Some("zoom") => Some((
                723,
                127,
                std::iter::once((
                    "Zoom Auto".to_owned(),
                    format!("kicad:pcb:zoom:fit:{zoom_args}"),
                ))
                .chain(ZOOMS.iter().enumerate().map(|(i, z)| {
                    (
                        format!("Zoom {z:.2}"),
                        format!("kicad:pcb:choice:zoom:{i}:{zoom_args}"),
                    )
                }))
                .collect(),
            )),
            _ => None,
        };
        if let Some((x, wd, rows)) = list {
            p.z += 40;
            let r = Rect::new(x, row2 + 34, wd, 26 * rows.len() as u32 + 8);
            p.box_(r, w::WHITE, 0);
            p.border(r, Color::TRANSPARENT, 0, w::EDGE);
            for (i, (text, target)) in rows.iter().enumerate() {
                let row = Rect::new(x + 1, r.y + 4 + 26 * i as i32, wd - 2, 26);
                p.button(row, Color::TRANSPARENT, 0, target, text);
                w::announce(p, "menuitem", None);
                p.label(
                    row.x + 8,
                    row.y + 4,
                    wd - 16,
                    text,
                    13,
                    w::INK,
                    false,
                    Align::Left,
                );
                w::presentational(p);
            }
            p.z -= 40;
        }
        // Left toolbar.
        p.box_(Rect::new(0, area.y, w::SIDE_W, area.height), c.toolbar, 0);
        p.vline(w::SIDE_W as i32, area.y, area.height, w::EDGE);
        // KiCad 7's left tool bar: grid, coordinates, units, cursor, track posture,
        // ratsnest, contrast and net colours, zone, pad, via and track display.
        w::bitmap_toolbar(
            p,
            &c,
            5,
            area.y + 7,
            false,
            area.y + area.height as i32,
            vec![
                w::tb("grid_24", Ok("kicad:pcb:grid".into()), "Change grid", true),
                w::tb_shown("polar_coord_24", true),
                w::tb_shown("unit_inch_24", true),
                w::tb_shown("unit_mil_24", true),
                w::Tb::Tool {
                    bitmap: "unit_mm_24",
                    target: None,
                    tip: "",
                    active: true,
                    enabled: true,
                },
                w::tb_shown("cursor_shape_24", true),
                w::Tb::Sep,
                w::tb(
                    "hv45mode_24",
                    Ok("kicad:pcb:posture".into()),
                    "Route posture: 45° first",
                    self.ui.pcb.diagonal_first,
                ),
                w::Tb::Sep,
                w::tb(
                    "general_ratsnest_24",
                    Ok("kicad:pcb:ratsnest".into()),
                    "Show ratsnest",
                    !self.ui.pcb.hide_ratsnest,
                ),
                w::tb_shown("curved_ratsnest_24", true),
                w::Tb::Sep,
                w::tb_shown("contrast_mode_24", true),
                w::tb_shown("net_highlight_24", true),
                w::Tb::Sep,
                w::Tb::Tool {
                    bitmap: "show_zone_24",
                    target: None,
                    tip: "",
                    active: true,
                    enabled: true,
                },
                w::tb_shown("show_zone_disable_24", true),
                w::Tb::Sep,
                w::tb_shown("pad_sketch_24", true),
                w::tb_shown("via_sketch_24", true),
                w::tb_shown("showtrack_24", true),
            ],
        );
        // Right toolbar and the Appearance panel, where KiCad 7 has them: the toolbar a
        // pixel right of the canvas, the panel 5 px right of the toolbar.
        let edge = area.x + area.width as i32;
        let rx = edge + 1;
        let px = rx + w::SIDE_W as i32 + 5;
        if rx > edge {
            p.box_(
                Rect::new(edge, area.y, (rx - edge) as u32, area.height),
                PCB_BG,
                0,
            );
        }
        p.box_(Rect::new(rx, area.y, w::SIDE_W, area.height), c.toolbar, 0);
        p.vline(rx, area.y, area.height, w::EDGE);
        // KiCad 7's right tool bar, its drawing tools.
        let tool = |name: &str, bitmap: &'static str, tip: &'static str| {
            w::tb(
                bitmap,
                Ok(format!("kicad:pcb:tool:{name}")),
                tip,
                self.pcb_tool() == name,
            )
        };
        w::bitmap_toolbar(
            p,
            &c,
            rx + 7,
            area.y + 7,
            false,
            area.y + area.height as i32,
            vec![
                tool("select", "cursor_24", "Select item(s)"),
                w::tb_shown("tool_ratsnest_24", true),
                w::Tb::Sep,
                w::tb_shown("module_24", true),
                tool("route", "add_tracks_24", "Route tracks (X)"),
                w::tb_shown("ps_tune_length_24", true),
                tool("via", "add_via_24", "Add a free-standing via"),
                tool("zone", "add_zone_24", "Add a filled zone"),
                tool(
                    "keepout",
                    "add_keepout_area_24",
                    "Add a rule area (keepout)",
                ),
                w::Tb::Sep,
                tool("line", "add_graphical_segments_24", "Draw a line"),
                w::tb_shown("add_arc_24", true),
                tool("rect", "add_rectangle_24", "Draw a rectangle"),
                w::tb_shown("add_circle_24", true),
                w::tb_shown("add_graphical_polygon_24", true),
                w::tb_shown("image_24", true),
                w::tb_shown("text_24", true),
                w::tb_shown("add_textbox_24", true),
                w::tb_shown("add_aligned_dimension_24", true),
            ],
        );
        // Appearance panel: KiCad 7's Layers tab, a row per layer (its current-layer mark,
        // swatch and eye are images to AT-SPI, its name a label), the layer presets and
        // viewports, and the selection filter below.
        // KiCad lays the panel out from the window's top: its caption at 119, the
        // notebook at 124, the selection filter at 554.
        const APPEARANCE_W: u32 = 180;
        let panel_x = rx + w::SIDE_W as i32;
        // Under Ubuntu's theme GTK paints the panel grey (234), its wxAUI caption a
        // darker bar (198) 17 px tall, and the notebook's tab on the panel's grey
        // (KiCad 7's frames).
        let ubuntu = env.theme == crate::desktop_scene::DesktopTheme::Ubuntu;
        let panel_fill = if ubuntu {
            Color::rgb(234, 234, 234)
        } else {
            c.panel
        };
        p.box_(
            Rect::new(
                panel_x,
                area.y,
                (w as i32 - panel_x).max(0) as u32,
                area.height,
            ),
            panel_fill,
            0,
        );
        p.vline(px - 1, area.y, area.height, w::EDGE);
        if ubuntu {
            p.box_(
                Rect::new(px + 2, 102, APPEARANCE_W - 2, 17),
                Color::rgb(198, 198, 198),
                0,
            );
        }
        p.label(
            px + 6,
            101,
            APPEARANCE_W - 12,
            "Appearance",
            13,
            if ubuntu { w::INK } else { w::MUTED },
            true,
            Align::Left,
        );
        w::presentational(p);
        p.region(
            Rect::new(px, 124, APPEARANCE_W, 282),
            "kicad:pcb:appearance:frame",
            "",
        );
        w::announce(p, "tablist", None);
        let tab = Rect::new(px + 101, 128, 42, 30);
        // Under Ubuntu's theme the notebook's header is a grey line across the panel 5 px
        // under the caption, the tab unboxed on the panel's grey, and the page's top a
        // 3 px band (233) inside its border (KiCad 7's frames); elsewhere a boxed tab
        // over a rule.
        if ubuntu {
            p.hline(px, 124, APPEARANCE_W, Color::rgb(199, 199, 199));
        } else {
            p.border(tab, w::WHITE, 3, w::EDGE);
        }
        p.button(
            tab,
            Color::TRANSPARENT,
            3,
            "kicad:pcb:appearance:0",
            "Layers",
        );
        w::announce(p, "tab", Some(true));
        // GTK sets the tab's caption in the interface font, a pixel above centre, as it
        // sets a dialog's tabs.
        p.label(
            tab.x - 10,
            tab.y + 6 - w::gtk_lift(p),
            tab.width + 20,
            "Layers",
            if ubuntu { w::TEXT } else { 13 },
            w::INK,
            false,
            Align::Center,
        );
        w::presentational(p);
        if ubuntu {
            p.box_(
                Rect::new(px + 2, 159, APPEARANCE_W - 4, 3),
                Color::rgb(233, 233, 233),
                0,
            );
            p.vline(px + 1, 161, 1, Color::rgb(199, 199, 199));
            p.vline(
                px + APPEARANCE_W as i32 - 1,
                161,
                1,
                Color::rgb(199, 199, 199),
            );
        } else {
            p.hline(px, 158, APPEARANCE_W, w::EDGE);
        }
        let image = |p: &mut Painter, r: Rect| {
            p.node(r, cw_scene::Primitive::Region, None);
            if let Some(n) = p.scene.nodes.last_mut() {
                n.semantic = Some(cw_scene::Semantic {
                    role: "img".into(),
                    label: String::new(),
                    value: None,
                    disabled: false,
                    focusable: false,
                });
            }
        };
        // KiCad draws the layer list on white: the active row light grey with a blue mark,
        // each layer's swatch in its colour as shown, and an eye.
        // The notebook page is white down to its edge 243 px below the list's top; the
        // list is a scrolled window 218 px tall, the collapsed Layer Display Options pane
        // under it (KiCad 7's frames).
        p.box_(Rect::new(px + 1, 162, APPEARANCE_W - 2, 243), w::WHITE, 0);
        p.hline(px, 405, APPEARANCE_W, Color::rgb(199, 199, 199));
        let rows_mark = p.scene.nodes.len();
        let mut y = 162;
        for l in Layer::ALL {
            let row = Rect::new(px + 1, y, APPEARANCE_W - 2, 19);
            let active = self.ui.pcb.layer == l;
            if active {
                p.box_(row, Color::rgb(240, 240, 240), 0);
            }
            // The current-layer mark: KiCad 7's bitmap, a hard-edged triangle pointing
            // right, 11 rows tall and 6 wide, 6 px into the row and 4 down.
            let mark_r = Rect::new(row.x + 1, y + 4, 12, 12);
            if active {
                for k in 0..11 {
                    let wide = k.min(10 - k) + 1;
                    p.box_(
                        Rect::new(row.x + 6, y + 4 + k, wide as u32, 1),
                        Color::rgb(64, 72, 255),
                        0,
                    );
                }
            }
            image(p, mark_r);
            let swatch = Rect::new(row.x + 18, y + 3, 16, 14);
            let colour = appearance_swatch(l);
            p.box_(swatch, colour, 0);
            // KiCad's swatch bitmap shades three of its corners (not the top left): the
            // colour blended 19/256 toward a dark grey (24).
            let blend = |v: u8| ((u16::from(v) * 237 + 24 * 19 + 128) / 256) as u8;
            let shade = Color::rgb(blend(colour.0), blend(colour.1), blend(colour.2));
            // A translucent layer's swatch (paste, mask) shows its colour over white along
            // its top row and left column, where the rest is over the board's ground.
            if let Some(edge) = translucent_swatch_edge(l) {
                p.box_(Rect::new(swatch.x, swatch.y, 15, 1), edge, 0);
                p.box_(Rect::new(swatch.x, swatch.y, 1, 13), edge, 0);
            }
            for (cx, cy) in [(15, 0), (0, 13), (15, 13)] {
                p.box_(Rect::new(swatch.x + cx, swatch.y + cy, 1, 1), shade, 0);
            }
            image(p, swatch);
            let eye = Rect::new(row.x + 40, y + 2, 16, 16);
            let shown = self.visible(l);
            p.button(
                eye,
                Color::TRANSPARENT,
                3,
                &format!("kicad:pcb:eye:{}", l.name()),
                "",
            );
            // GTK exposes the eye as a nameless image, its state unannounced, after the
            // row's mark and swatch: the button stays clickable but is announced as that
            // image, in the row's order, rather than among the controls.
            w::announce(p, "presentation", None);
            image(p, eye);
            p.z += 1;
            // KiCad's own eye, slashed and greyed when the layer is hidden.
            let eye_bitmap = if shown {
                "visibility_16"
            } else {
                "visibility_off_16"
            };
            w::bitmap(p, eye.x, y + 2, eye_bitmap, 16, true);
            p.z -= 1;
            let name = Rect::new(row.x + 61, y + 2, 117, 17);
            // GTK sets the name's glyphs one row lower in its 17 px label than a line
            // painted from the label's top puts them (KiCad 7's frames).
            p.label(
                name.x,
                y + 2,
                APPEARANCE_W - 66,
                l.user_name(),
                13,
                w::INK,
                false,
                Align::Left,
            );
            w::presentational(p);
            p.button(
                name,
                Color::TRANSPARENT,
                0,
                &format!("kicad:pcb:layer:{}", l.name()),
                l.user_name(),
            );
            w::announce(p, "label", None);
            y += 19;
        }
        // The rows the list's window shows: what it paints past its bottom (F.Fab's lower
        // half, B.Fab) is clipped, though GTK still lists those rows; its bottom edge is
        // a light and a darker line.
        let viewport = Rect::new(px + 1, 162, APPEARANCE_W - 2, 218);
        for n in &mut p.scene.nodes[rows_mark..] {
            let drawn = n.semantic.as_ref().is_none_or(|s| s.role == "presentation");
            if drawn {
                n.clip = Some(match n.clip {
                    Some(c) => c.intersection(viewport).unwrap_or(Rect::new(0, 0, 0, 0)),
                    None => viewport,
                });
            }
        }
        // GTK's shading along the window's bottom edge is translucent over the rows it
        // crosses: grey 200 at a fifth, then grey 172 at 36% (solved from the reference's
        // pixels over white and over F.Fab's swatch and eye).
        p.box_(
            Rect::new(px + 1, 378, APPEARANCE_W - 2, 1),
            Color(200, 200, 200, 51),
            0,
        );
        p.box_(
            Rect::new(px + 1, 379, APPEARANCE_W - 2, 1),
            Color(172, 172, 172, 92),
            0,
        );
        // The collapsed pane's header: a right-pointing triangle, 5 px wide and 9 tall,
        // and its title in black in KiCad's info font (13.33 px on the reference),
        // neither of which GTK exposes.
        for k in 0..9 {
            let wide = k.min(8 - k) + 1;
            p.box_(
                Rect::new(px + 14, 389 + k, wide as u32, 1),
                Color::rgb(0, 0, 0),
                0,
            );
        }
        p.label(
            px + 21,
            385,
            APPEARANCE_W - 30,
            "Layer Display Options",
            13,
            Color::rgb(0, 0, 0),
            false,
            Align::Left,
        );
        w::presentational(p);
        let y = 413;
        let presets = [
            (
                "Presets (Ctrl+Tab):",
                "All Layers",
                "kicad:pcb:choice:presets",
            ),
            (
                "Viewports (Shift+Tab):",
                "---",
                "kicad:pcb:choice:viewports",
            ),
        ];
        for (i, (caption, value, target)) in presets.into_iter().enumerate() {
            let cy = y + 57 * i as i32;
            p.label(
                px + 7,
                cy,
                APPEARANCE_W - 14,
                caption,
                13,
                w::INK,
                false,
                Align::Left,
            );
            w::choice(
                p,
                &c,
                Rect::new(px + 7, cy + 19, APPEARANCE_W - 14, 34),
                value,
                value,
                target,
                false,
            );
        }
        // The selection filter: which kinds of item the select tool picks.
        let fy = 554;
        p.hline(px, fy - 4, APPEARANCE_W, w::EDGE);
        // GTK's check buttons, as wide as KiCad 7 announces them (the right column runs
        // past the panel's edge, where the panel clips it).
        const FILTER_W: [u32; 12] = [79, 107, 91, 54, 66, 53, 57, 80, 64, 91, 98, 99];
        // KiCad sets the filter's labels in its info font (13.2 px on the reference), as
        // it does the layer names above them.
        for (i, (label, _)) in SELECTION_FILTER.into_iter().enumerate() {
            let mark = p.scene.nodes.len();
            w::checkbox_sized(
                p,
                &c,
                px + 5 + 108 * (i % 2) as i32,
                fy + 5 + 21 * (i / 2) as i32,
                label,
                self.ui.pcb.filter_on(i),
                &format!("kicad:pcb:filter:{i}"),
                13,
            );
            if let Some(n) = p.scene.nodes.get_mut(mark) {
                n.bounds.width = FILTER_W[i];
                n.bounds.height = 21;
            }
            w::presentational(p);
        }
        // Status bar.
        let hv = self.ui.hover.unwrap_or_default();
        w::status_bar(
            p,
            &c,
            w,
            h,
            &[
                format!("Z {:.2}", view.zoom as f64 / Z_UNIT),
                format!("X {} Y {}", mm_text(hv.x), mm_text(hv.y)),
                format!("grid {} mm", mm_text(self.ui.pcb.grid)),
                "mm".into(),
                self.ui.pcb.layer.name().into(),
                self.ui.status.clone(),
            ],
        );
        w::menus(p, &c, w, &menus, self.ui.menu.as_deref());
    }

    fn paint_board(&self, p: &mut Painter, cv: &Cv) {
        let b = &self.session.board;
        p.box_(Rect::new(cv.ox, cv.oy, cv.w, cv.h), PCB_BG, 0);
        let q = |pt: Pt| um(pt);
        // Grid dots at a spacing that stays readable.
        let mut step = self.ui.pcb.grid.max(1) / 1000;
        while cv.len(step) < 10 {
            step *= 2;
        }
        let tl = cv.view.world(0, 0);
        let br = cv.view.world(cv.w as i32, cv.h as i32);
        if (br.x - tl.x) / step * (br.y - tl.y) / step < 4000 {
            let mut gy = tl.y.div_euclid(step) * step;
            while gy <= br.y {
                let mut gx = tl.x.div_euclid(step) * step;
                while gx <= br.x {
                    let (x, y) = cv.pt(Pt::new(gx, gy));
                    p.box_(Rect::new(x, y, 1, 1), Color::rgb(90, 90, 110), 0);
                    gx += step;
                }
                gy += step;
            }
        }
        let sel = self.board_selected();
        let offset = match &self.ui.drag {
            Some(Drag::Move { start, at }) => at.sub(*start),
            _ => Pt::default(),
        };
        let moved = |item: BoardItem| {
            if sel.contains(&item) {
                offset
            } else {
                Pt::default()
            }
        };
        let active = self.ui.pcb.layer;
        for layer in paint_order(active) {
            if !self.visible(layer) {
                continue;
            }
            let col = layer_color(layer);
            let dim = |c: Color| {
                if layer.is_copper() && layer != active {
                    Color(c.0, c.1, c.2, 150)
                } else {
                    c
                }
            };
            if layer.is_copper() {
                // Rule areas: a hatched outline, as KiCad draws keepouts.
                for z in b.zones.iter().filter(|z| z.layer == layer && z.keepout) {
                    let d = moved(BoardItem::Zone(z.id));
                    let mut outline: Vec<Pt> = z.outline.iter().map(|x| q(x.add(d))).collect();
                    if outline.is_empty() {
                        continue;
                    }
                    outline.push(outline[0]);
                    let red = Color(200, 60, 60, 220);
                    cv.stroke(p, &outline, red, 0, 2);
                    let r = cw_eda::pcb::bbox_of(&outline);
                    let mut k = r.min.x - r.height();
                    let step = 1000.max(r.width().max(r.height()) / 12);
                    while k < r.max.x {
                        // Diagonal hatch clipped to the bounding box of the outline.
                        let a = Pt::new(k.max(r.min.x), r.max.y - (k.max(r.min.x) - k));
                        let e = k + r.height();
                        let bpt = Pt::new(e.min(r.max.x), r.min.y + (e - e.min(r.max.x)));
                        if a.x < bpt.x {
                            cv.stroke(p, &[a, bpt], Color(200, 60, 60, 90), 0, 1);
                        }
                        k += step;
                    }
                }
                for z in b.zones.iter().filter(|z| z.layer == layer && !z.keepout) {
                    let d = moved(BoardItem::Zone(z.id));
                    for r in &z.fill {
                        let (x0, y0) = cv.pt(q(r.min.add(d)));
                        let (x1, y1) = cv.pt(q(r.max.add(d)));
                        p.box_(
                            Rect::new(x0, y0, (x1 - x0).max(1) as u32, (y1 - y0).max(1) as u32),
                            dim(Color(col.0, col.1, col.2, 110)),
                            0,
                        );
                    }
                    let mut outline: Vec<Pt> = z.outline.iter().map(|x| q(x.add(d))).collect();
                    outline.push(outline[0]);
                    cv.stroke(p, &outline, dim(col), 0, 1);
                }
                for t in b.tracks.iter().filter(|t| t.layer == layer) {
                    let d = moved(BoardItem::Track(t.id));
                    cv.stroke(
                        p,
                        &[q(t.a.add(d)), q(t.b.add(d))],
                        dim(col),
                        t.width / 1000,
                        1,
                    );
                }
            }
            for f in &b.footprints {
                let d = moved(BoardItem::Footprint(f.id));
                for l in f.lines.iter().filter(|l| f.layer(l.layer) == layer) {
                    cv.stroke(
                        p,
                        &[q(f.to_board(l.a).add(d)), q(f.to_board(l.b).add(d))],
                        col,
                        l.width / 1000,
                        1,
                    );
                }
                if f.layer(Layer::FSilkS) == layer {
                    let bb = f.bounds();
                    let at = Pt::new(bb.center().x, bb.min.y - 1_000_000).add(d);
                    cv.text(p, q(at), &f.reference, 1000, col, Align::Center);
                }
                if f.layer(Layer::FFab) == layer {
                    cv.text(
                        p,
                        q(f.bounds().center().add(d)),
                        &f.value,
                        800,
                        col,
                        Align::Center,
                    );
                }
                let pad_layer = layer.is_copper()
                    || matches!(
                        layer,
                        Layer::FMask | Layer::BMask | Layer::FPaste | Layer::BPaste
                    );
                if !pad_layer {
                    continue;
                }
                for pad in &f.pads {
                    let on = match layer {
                        Layer::FCu | Layer::BCu => f.pad_layers(pad).contains(&layer),
                        Layer::FMask | Layer::BMask => {
                            pad.kind == PadKind::ThroughHole || f.layer(Layer::FMask) == layer
                        }
                        _ => pad.kind == PadKind::Smd && f.layer(Layer::FPaste) == layer,
                    };
                    if !on {
                        continue;
                    }
                    let pad_color = if layer.is_copper() && pad.kind == PadKind::ThroughHole {
                        Color::rgb(227, 183, 46)
                    } else {
                        col
                    };
                    let c = q(f.pad_pos(pad).add(d));
                    let (pw, ph) = f.pad_size(pad);
                    let (px, py) = cv.pt(c);
                    let (sw, sh) = (cv.len(pw / 1000).max(2), cv.len(ph / 1000).max(2));
                    if !f.orthogonal() {
                        // A pad turned to an arbitrary angle: its true outline.
                        match f.pad_shape(pad) {
                            Shape::Seg { a, b: e, r } => cv.stroke(
                                p,
                                &[q(a.add(d)), q(e.add(d))],
                                pad_color,
                                2 * r / 1000,
                                2,
                            ),
                            shape => {
                                if let Some(corners) = shape.corners() {
                                    let pts: Vec<Pt> =
                                        corners.iter().map(|x| q(x.add(d))).collect();
                                    cv.fill(p, &pts, pad_color);
                                }
                            }
                        }
                        if pad.drill > 0 && layer.is_copper() {
                            p.circle(
                                px,
                                py,
                                (cv.len(pad.drill / 1000) / 2).max(1) as u32,
                                Color::rgb(20, 20, 20),
                            );
                        }
                        continue;
                    }
                    match pad.shape {
                        PadShape::Circle => p.circle(px, py, (sw / 2).max(1) as u32, pad_color),
                        PadShape::Oval => p.box_(
                            Rect::new(px - sw / 2, py - sh / 2, sw as u32, sh as u32),
                            pad_color,
                            (sw.min(sh) / 2) as u32,
                        ),
                        PadShape::Rect => p.box_(
                            Rect::new(px - sw / 2, py - sh / 2, sw as u32, sh as u32),
                            pad_color,
                            0,
                        ),
                        PadShape::RoundRect => p.box_(
                            Rect::new(px - sw / 2, py - sh / 2, sw as u32, sh as u32),
                            pad_color,
                            (sw.min(sh) / 4) as u32,
                        ),
                    }
                    if pad.drill > 0 && layer.is_copper() {
                        p.circle(
                            px,
                            py,
                            (cv.len(pad.drill / 1000) / 2).max(1) as u32,
                            Color::rgb(20, 20, 20),
                        );
                    }
                }
            }
            for g in b.drawings.iter().filter(|g| g.layer == layer) {
                let d = moved(BoardItem::Drawing(g.id));
                match g.shape {
                    DrawShape::Line { a, b: e } => {
                        cv.stroke(p, &[q(a.add(d)), q(e.add(d))], col, g.width / 1000, 1)
                    }
                    DrawShape::Rect { a, b: e } => {
                        let pts = [a, Pt::new(e.x, a.y), e, Pt::new(a.x, e.y), a];
                        let pts: Vec<Pt> = pts.iter().map(|x| q(x.add(d))).collect();
                        cv.stroke(p, &pts, col, g.width / 1000, 1);
                    }
                }
            }
        }
        // Vias go over both copper layers.
        if self.visible(Layer::FCu) || self.visible(Layer::BCu) {
            for v in &b.vias {
                let (x, y) = cv.pt(q(v.pos.add(moved(BoardItem::Via(v.id)))));
                p.circle(
                    x,
                    y,
                    (cv.len(v.diameter / 1000) / 2).max(2) as u32,
                    Color::rgb(236, 236, 236),
                );
                p.circle(
                    x,
                    y,
                    (cv.len(v.drill / 1000) / 2).max(1) as u32,
                    Color::rgb(60, 60, 60),
                );
            }
        }
        if !self.ui.pcb.hide_ratsnest {
            for r in drc::ratsnest(b) {
                cv.stroke(p, &[q(r.a), q(r.b)], Color(245, 255, 213, 200), 0, 1);
            }
        }
        // Selection outlines.
        for item in &sel {
            let r = match item {
                BoardItem::Footprint(id) => b.footprint(*id).map(|f| f.bounds()),
                BoardItem::Track(id) => b
                    .tracks
                    .iter()
                    .find(|t| t.id == *id)
                    .map(|t| WRect::new(t.a, t.b).inflate(t.width / 2)),
                BoardItem::Via(id) => b
                    .vias
                    .iter()
                    .find(|v| v.id == *id)
                    .map(|v| WRect::around(v.pos, v.diameter / 2, v.diameter / 2)),
                BoardItem::Drawing(id) => b.drawings.iter().find(|g| g.id == *id).map(|g| match g
                    .shape
                {
                    DrawShape::Line { a, b } | DrawShape::Rect { a, b } => WRect::new(a, b),
                }),
                BoardItem::Zone(id) => b.zones.iter().find(|z| z.id == *id).map(|z| {
                    let mut r = WRect::new(z.outline[0], z.outline[0]);
                    for p in &z.outline {
                        r = r.union(&WRect::new(*p, *p));
                    }
                    r
                }),
            };
            if let Some(r) = r {
                let r = WRect::new(r.min.add(offset), r.max.add(offset));
                let (x0, y0) = cv.pt(q(r.min));
                let (x1, y1) = cv.pt(q(r.max));
                p.border(
                    Rect::new(
                        x0 - 2,
                        y0 - 2,
                        (x1 - x0 + 4).max(2) as u32,
                        (y1 - y0 + 4).max(2) as u32,
                    ),
                    Color(255, 255, 255, 30),
                    2,
                    Color::rgb(255, 255, 255),
                );
            }
        }
        // DRC markers.
        if let Some(report) = &self.session.drc {
            for v in report.violations.iter().chain(&report.unconnected) {
                let (x, y) = cv.pt(q(v.pos));
                let color = if v.severity == drc::Severity::Error {
                    Color::rgb(255, 40, 40)
                } else {
                    Color::rgb(255, 200, 0)
                };
                p.path(vec![(x, y), (x + 14, y - 5), (x + 5, y - 14)], color);
            }
        }
        // In-progress tools.
        if let Some(hover) = self.ui.hover {
            if let Some(route) = &self.ui.pcb.route {
                let last = *route.points.last().expect("a route has a start");
                let col = layer_color(route.layer);
                let mut pts: Vec<Pt> = route.points.clone();
                // The router's own path to the pointer when it has one (walkaround), the
                // plain posture otherwise.
                let ahead = if self.ui.pcb.preview.first() == Some(&last) {
                    self.ui.pcb.preview.clone()
                } else {
                    posture45(last, hover, self.ui.pcb.diagonal_first)
                };
                for x in &ahead[1..] {
                    pts.push(*x);
                }
                let pts: Vec<Pt> = pts.iter().map(|x| q(*x)).collect();
                cv.stroke(p, &pts, col, route.width / 1000, 1);
                // Collisions the track would make, ringed in red.
                for (at, _) in &self.ui.pcb.collisions {
                    let (x, y) = cv.pt(q(*at));
                    p.ring(x, y, 10, 2, Color::rgb(255, 40, 40));
                }
                for v in &route.vias {
                    let (x, y) = cv.pt(q(*v));
                    p.circle(
                        x,
                        y,
                        (cv.len(b.rules.via_diameter / 1000) / 2).max(2) as u32,
                        Color::rgb(236, 236, 236),
                    );
                }
            }
            if !self.ui.pcb.poly.is_empty() {
                let col = layer_color(self.ui.pcb.layer);
                let mut pts: Vec<Pt> = self.ui.pcb.poly.iter().map(|x| q(*x)).collect();
                let h = q(hover.snap(self.ui.pcb.grid.max(1)));
                if self.pcb_tool() == "rect" {
                    let a = pts[0];
                    pts = vec![a, Pt::new(h.x, a.y), h, Pt::new(a.x, h.y), a];
                } else {
                    pts.push(h);
                }
                cv.stroke(p, &pts, col, 0, 1);
            }
            if let Some(Drag::Box { start, at }) = &self.ui.drag {
                let (x0, y0) = cv.pt(q(Pt::new(start.x.min(at.x), start.y.min(at.y))));
                let (x1, y1) = cv.pt(q(Pt::new(start.x.max(at.x), start.y.max(at.y))));
                p.border(
                    Rect::new(x0, y0, (x1 - x0).max(1) as u32, (y1 - y0).max(1) as u32),
                    Color(255, 255, 255, 20),
                    0,
                    Color::rgb(200, 200, 200),
                );
            }
        }
    }

    /// KiCad 7's Footprint Properties at 1280x800, as its recorded tree lays it out: the
    /// General tab with the fields grid (painted, as wxGrid is), the Position group, the
    /// fabrication attributes and the footprint buttons, the library link, OK and Cancel.
    /// The position, orientation, side and lock take effect; the rest is listed as KiCad
    /// shows it and insensitive.
    pub(super) fn render_fp_properties(
        &self,
        p: &mut Painter,
        env: &crate::AppEnv<'_>,
        dialog: &Dialog,
    ) {
        let Dialog::FootprintProperties {
            id,
            back,
            locked,
            error,
            ..
        } = dialog
        else {
            return;
        };
        let c = chrome(env.theme);
        let focus = self.ui.focus.as_deref();
        let body = w::dialog(
            p,
            &c,
            env.theme,
            env.width,
            env.height,
            900,
            765,
            dialog.title(),
        );
        // GTK sets this dialog's text in the interface font (14.67 px on the reference),
        // its group titles in regular weight.
        let (ox, oy) = w::dialog_origin(body);
        // A frame shorter than KiCad's screen takes the difference out of the fields grid.
        let short = (765 - (body.height as i32 + 52)).max(0);
        let at = |x: i32, y: i32, w: u32, h: u32| {
            Rect::new(ox + x, oy + if y > 460 { y - short } else { y }, w, h)
        };
        let fp = self.session.board.footprint(*id);
        let gtk = env.theme == DesktopTheme::Ubuntu;
        // The notebook and its tabs; only General is simulated.
        p.region(at(11, 30, 878, 681), "kicad:dlg:tabs", "");
        w::announce(p, "tablist", None);
        for (i, (label, x, tw)) in [
            ("General", 32, 52),
            ("Clearance Overrides and Settings", 116, 219),
            ("3D Models", 367, 70),
        ]
        .into_iter()
        .enumerate()
        {
            let r = at(x, 34, tw, 30);
            if i == 0 {
                if gtk {
                    // GTK's notebook, and the page's groups in its static boxes (the
                    // text items' box has no title).
                    let short = short as u32;
                    w::gtk_notebook(p, &c, at(11, 30, 878, 681 - short), 37, r);
                    w::static_box(p, at(17, 77, 866, 414 - short), "");
                    w::static_box(p, at(17, 510, 282, 195), "Position");
                    w::static_box(p, at(309, 510, 282, 195), "Fabrication Attributes");
                } else {
                    p.border(at(x - 10, 34, tw + 20, 30), w::WHITE, 3, w::EDGE);
                }
            }
            let mark = p.scene.nodes.len();
            p.button(
                r,
                Color::TRANSPARENT,
                3,
                &format!("kicad:dlg:tab:{i}"),
                label,
            );
            w::announce(p, "tab", Some(i == 0));
            p.label(
                r.x,
                r.y + 6 - w::gtk_lift(p),
                r.width,
                label,
                w::TEXT,
                w::INK,
                false,
                Align::Center,
            );
            w::presentational(p);
            if i > 0 {
                w::insensitive_since(p, mark);
            }
        }
        // The fields grid: Reference, Value and Footprint, as wxGrid paints them.
        let grid = at(23, 92, 856, 366 - short as u32);
        w::grid(
            p,
            grid,
            &[
                ("", 160),
                ("Value", 300),
                ("Show", 50),
                ("Width", 80),
                ("Height", 80),
                ("Thickness", 80),
                ("Italic", 50),
            ],
            24,
        );
        if let Some(f) = fp {
            for (i, (name, value)) in [
                ("Reference", f.reference.as_str()),
                ("Value", f.value.as_str()),
                ("Footprint", f.fp_id.as_str()),
            ]
            .into_iter()
            .enumerate()
            {
                let y = grid.y + 23 + 24 * i as i32 + 3;
                p.label(
                    grid.x + 6,
                    y,
                    150,
                    name,
                    w::TEXT,
                    w::INK,
                    false,
                    Align::Left,
                );
                w::presentational(p);
                p.label(
                    grid.x + 166,
                    y,
                    290,
                    value,
                    w::TEXT,
                    w::INK,
                    false,
                    Align::Left,
                );
                w::presentational(p);
            }
        }
        // Position.
        if !gtk {
            p.label(
                ox + 17,
                at(17, 501, 55, 18).y,
                260,
                "Position",
                w::TEXT,
                w::INK,
                false,
                Align::Left,
            );
        }
        if !gtk {
            p.border(at(17, 510, 282, 195), Color::TRANSPARENT, 3, w::EDGE);
        }
        let value = |n: &str| {
            let mut d = dialog.clone();
            d.field_mut(n).cloned().unwrap_or_default()
        };
        for (label, name, y) in [("X:", "Position X", 520), ("Y:", "Position Y", 557)] {
            let r = at(111, y, 152, 34);
            p.label(
                ox + 23,
                r.y + 8,
                80,
                label,
                w::TEXT,
                w::INK,
                false,
                Align::Left,
            );
            w::field_named(p, &c, r, &value(name), name, "", focus == Some(name));
            p.label(
                ox + 268,
                r.y + 8,
                27,
                "mm",
                w::TEXT,
                w::INK,
                false,
                Align::Left,
            );
        }
        let orient = at(111, 595, 150, 34);
        p.label(
            ox + 23,
            orient.y + 8,
            85,
            "Orientation:",
            w::TEXT,
            w::INK,
            false,
            Align::Left,
        );
        w::choice(p, &c, orient, "", "", "kicad:dlg:angles", true);
        w::field_named(
            p,
            &c,
            at(111, 595, 114, 34),
            &value("Orientation"),
            "Orientation",
            "",
            focus == Some("Orientation"),
        );
        let side = at(111, 635, 152, 34);
        p.label(
            ox + 23,
            side.y + 8,
            85,
            "Side:",
            w::TEXT,
            w::INK,
            false,
            Align::Left,
        );
        let side_text = if *back { "Back" } else { "Front" };
        w::choice(p, &c, side, side_text, side_text, "kicad:dlg:side", true);
        let lock = at(23, 679, 75, 22);
        w::checkbox(p, &c, lock.x, lock.y, "Locked", *locked, "kicad:dlg:lock");
        // Fabrication attributes, which the simulation does not model.
        if !gtk {
            p.label(
                ox + 309,
                at(309, 501, 148, 18).y,
                270,
                "Fabrication Attributes",
                w::TEXT,
                w::INK,
                false,
                Align::Left,
            );
        }
        if !gtk {
            p.border(at(309, 510, 282, 195), Color::TRANSPARENT, 3, w::EDGE);
        }
        let kind = match fp {
            Some(f) if !f.pads.is_empty() && f.pads.iter().all(|p| p.kind == PadKind::Smd) => "SMD",
            _ => "Through hole",
        };
        let mark = p.scene.nodes.len();
        let ft = at(428, 520, 159, 34);
        p.label(
            ox + 315,
            ft.y + 8,
            110,
            "Footprint type:",
            w::TEXT,
            w::INK,
            false,
            Align::Left,
        );
        w::choice(p, &c, ft, kind, kind, "kicad:dlg:attr:type", true);
        for (i, (label, y)) in [
            ("Not in schematic", 598),
            ("Exclude from position files", 625),
            ("Exclude from bill of materials", 652),
            ("Exempt from courtyard requirement", 679),
        ]
        .into_iter()
        .enumerate()
        {
            let r = at(315, y, 200, 22);
            w::checkbox(
                p,
                &c,
                r.x,
                r.y,
                label,
                false,
                &format!("kicad:dlg:attr:{i}"),
            );
        }
        w::insensitive_since(p, mark);
        for (label, y) in [
            ("Update Footprint from Library...", 511),
            ("Change Footprint...", 555),
            ("Edit Footprint...", 599),
            ("Edit Library Footprint...", 658),
        ] {
            w::button_disabled(p, &c, at(606, y, 272, 34), label, w::NOT_SIMULATED);
        }
        if !error.is_empty() {
            p.label(
                ox + 17,
                at(17, 745, 600, 18).y - 24,
                860,
                error,
                13,
                Color::rgb(200, 40, 40),
                false,
                Align::Left,
            );
        }
        // The library link: a label and a read-only text, white and unedged.
        let link = at(13, 729, 69, 17);
        p.label(
            link.x,
            link.y,
            80,
            "Library link:",
            13,
            w::INK,
            false,
            Align::Left,
        );
        if let Some(f) = fp {
            let r = at(89, 722, 575, 32);
            if gtk {
                p.box_(r, w::WHITE, 0);
            }
            p.label(
                r.x,
                r.y + 7,
                r.width,
                &f.fp_id,
                13,
                w::INK,
                false,
                Align::Left,
            );
            w::presentational(p);
        }
        w::button(
            p,
            &c,
            at(706, 721, 85, 34),
            "Cancel",
            "kicad:dlg:cancel",
            false,
        );
        w::button(p, &c, at(797, 721, 85, 34), "OK", "kicad:dlg:ok", true);
    }

    pub(super) fn render_pcb_dialog(
        &self,
        p: &mut Painter,
        env: &crate::AppEnv<'_>,
        dialog: &Dialog,
    ) {
        let c = chrome(env.theme);
        let (w, h) = (env.width, env.height);
        let focus = self.ui.focus.as_deref();
        let gtk = env.theme == DesktopTheme::Ubuntu;
        match dialog {
            Dialog::Find {
                text,
                found,
                status,
            } => {
                // KiCad 7's Find at 1280x800, as its recorded tree lays it out: the search
                // entry in a combo box, the match options and what to search, Find Next,
                // Find Previous, Restart Search and Close, and the hit count. Here
                // references and values are searched, case-insensitively, wrapping; the
                // options are listed as KiCad sets them and fixed.
                let body = w::dialog(p, &c, env.theme, w, h, 515, 316, dialog.title());
                let (ox, oy) = w::dialog_origin(body);
                let at = |x: i32, y: i32, w: u32, h: u32| Rect::new(ox + x, oy + y, w, h);
                p.label(
                    ox + 6,
                    oy + 33,
                    80,
                    "Search for",
                    w::TEXT,
                    w::INK,
                    false,
                    Align::Left,
                );
                p.region(at(90, 25, 278, 34), "kicad:dlg:history", "");
                w::announce(p, "combobox", None);
                w::field_named(
                    p,
                    &c,
                    at(90, 25, 242, 34),
                    text,
                    "search",
                    "",
                    focus == Some("search"),
                );
                let mark = p.scene.nodes.len();
                for (i, option) in [
                    (6, 69, "Match case", false),
                    (118, 69, "Words", false),
                    (199, 69, "Wildcards", false),
                    (304, 69, "Wrap", true),
                    (6, 113, "Search footprint reference designators", true),
                    (6, 145, "Search footprint values", true),
                    (6, 177, "Search other text items", true),
                    (6, 209, "Search DRC markers", true),
                    (6, 241, "Search net names", true),
                ]
                .into_iter()
                .enumerate()
                {
                    let (x, y, label, on) = option;
                    w::checkbox(
                        p,
                        &c,
                        ox + x,
                        oy + y,
                        label,
                        on,
                        &format!("kicad:dlg:option:{i}"),
                    );
                }
                w::insensitive_since(p, mark);
                w::button(
                    p,
                    &c,
                    at(378, 25, 131, 34),
                    "Find Next",
                    "kicad:dlg:find",
                    true,
                );
                w::button(
                    p,
                    &c,
                    at(378, 69, 131, 34),
                    "Find Previous",
                    "kicad:dlg:findprev",
                    false,
                );
                w::button(
                    p,
                    &c,
                    at(378, 113, 131, 34),
                    "Restart Search",
                    "kicad:dlg:restart",
                    false,
                );
                w::button(
                    p,
                    &c,
                    at(378, 157, 131, 34),
                    "Close",
                    "kicad:dlg:cancel",
                    false,
                );
                // KiCad counts the hits as it steps through them.
                let hits: Vec<u64> = {
                    let needle = text.trim().to_ascii_lowercase();
                    self.session
                        .board
                        .footprints
                        .iter()
                        .filter(|f| {
                            !needle.is_empty()
                                && (f.reference.to_ascii_lowercase().contains(&needle)
                                    || f.value.to_ascii_lowercase().contains(&needle))
                        })
                        .map(|f| f.id)
                        .collect()
                };
                let line = if !status.is_empty() {
                    status.clone()
                } else if let Some(i) = found.and_then(|id| hits.iter().position(|h| *h == id)) {
                    format!("Hit(s): {} / {}", i + 1, hits.len())
                } else {
                    String::new()
                };
                if !line.is_empty() {
                    p.label(
                        ox + 6,
                        oy + 280,
                        300,
                        &line,
                        w::TEXT,
                        w::INK,
                        false,
                        Align::Left,
                    );
                }
            }
            Dialog::UpdatePcb { changes, applied } => {
                // KiCad 7's dialog at 1280x800: its options (fixed here: footprints are
                // matched by reference and replaced as the schematic says), the report,
                // its filter, and Update PCB.
                let body = w::dialog(p, &c, env.theme, w, h, 679, 496, dialog.title());
                let (ox, oy) = w::dialog_origin(body);
                let at = |x: i32, y: i32, w: u32, h: u32| Rect::new(ox + x, oy + y, w, h);
                p.label(
                    ox + 11,
                    oy + 30,
                    120,
                    "Options",
                    13,
                    w::INK,
                    false,
                    Align::Left,
                );
                let mark = p.scene.nodes.len();
                for (y, label, on) in [
                    (48, "Re-link footprints to schematic symbols based on their reference designators", false),
                    (74, "Delete footprints with no symbols", false),
                    (100, "Replace footprints with those specified in the schematic", true),
                ] {
                    w::checkbox(p, &c, ox + 17, oy + y, label, on, "kicad:dlg:option");
                }
                w::insensitive_since(p, mark);
                p.label(
                    ox + 11,
                    oy + 140,
                    300,
                    if *applied {
                        "Changes Applied to PCB"
                    } else {
                        "Changes To Be Applied"
                    },
                    13,
                    w::INK,
                    false,
                    Align::Left,
                );
                let list = at(11, 160, 657, 224);
                p.border(list, w::WHITE, 2, w::EDGE);
                if changes.is_empty() {
                    p.label(
                        list.x + 8,
                        list.y + 8,
                        list.width - 16,
                        "The board is up to date with the schematic.",
                        13,
                        w::MUTED,
                        false,
                        Align::Left,
                    );
                }
                for (i, ch) in changes.iter().enumerate() {
                    let y = list.y + 4 + i as i32 * 19;
                    if y + 19 > list.y + list.height as i32 {
                        p.label(
                            list.x + 8,
                            y,
                            list.width - 16,
                            &format!("… and {} more", changes.len() - i),
                            12,
                            w::MUTED,
                            false,
                            Align::Left,
                        );
                        break;
                    }
                    let (tag, col) = if ch.warning {
                        ("Warning: ", Color::rgb(190, 120, 0))
                    } else {
                        ("", w::INK)
                    };
                    p.label(
                        list.x + 8,
                        y,
                        list.width - 16,
                        &format!("{tag}{}", ch.message),
                        12,
                        col,
                        false,
                        Align::Left,
                    );
                }
                p.label(
                    ox + 14,
                    oy + 399,
                    44,
                    "Show",
                    13,
                    w::INK,
                    false,
                    Align::Left,
                );
                let mark = p.scene.nodes.len();
                for (x, label) in [
                    (60, "All"),
                    (135, "Errors"),
                    (248, "Warnings"),
                    (383, "Actions"),
                    (489, "Infos"),
                ] {
                    w::checkbox(p, &c, ox + x, oy + 398, label, true, "kicad:dlg:show");
                }
                w::button(p, &c, at(579, 392, 85, 34), "Save", "kicad:dlg:save", false);
                w::insensitive_since(p, mark);
                let mark = p.scene.nodes.len();
                w::button(
                    p,
                    &c,
                    at(550, 440, 111, 34),
                    "Update PCB",
                    "kicad:dlg:apply",
                    true,
                );
                if *applied {
                    w::insensitive_since(p, mark);
                }
                w::button(
                    p,
                    &c,
                    at(454, 440, 85, 34),
                    "Close",
                    if *applied {
                        "kicad:dlg:ok"
                    } else {
                        "kicad:dlg:cancel"
                    },
                    false,
                );
            }
            Dialog::Drc { tab, selected } => {
                // KiCad 7's checker at 1280x800: its options, a notebook of violations,
                // unconnected items, schematic parity and ignored tests (each violation a
                // row with its items under it), the severity filter and its buttons.
                let body = w::dialog(p, &c, env.theme, w, h, 704, 562, dialog.title());
                let (ox, oy) = w::dialog_origin(body);
                let at = |x: i32, y: i32, w: u32, h: u32| Rect::new(ox + x, oy + y, w, h);
                let report = self.session.drc.clone().unwrap_or_default();
                let mark = p.scene.nodes.len();
                w::checkbox(
                    p,
                    &c,
                    ox + 14,
                    oy + 33,
                    "Refill all zones before performing DRC",
                    true,
                    "kicad:dlg:option",
                );
                w::checkbox(
                    p,
                    &c,
                    ox + 363,
                    oy + 33,
                    "Test for parity between PCB and schematic",
                    true,
                    "kicad:dlg:option",
                );
                w::checkbox(
                    p,
                    &c,
                    ox + 14,
                    oy + 59,
                    "Report all errors for each track",
                    false,
                    "kicad:dlg:option",
                );
                w::insensitive_since(p, mark);
                p.region(at(11, 98, 682, 359), "kicad:dlg:tabs", "");
                w::announce(p, "tablist", None);
                let parity = if self.session.drc.is_some() {
                    format!("Schematic Parity ({})", report.parity.len())
                } else {
                    "Schematic Parity (not run)".to_owned()
                };
                let labels = [
                    (format!("Violations ({})", report.violations.len()), 32, 87),
                    (
                        format!("Unconnected Items ({})", report.unconnected.len()),
                        151,
                        148,
                    ),
                    (parity, 331, 169),
                    ("Ignored Tests (0)".to_owned(), 532, 108),
                ];
                for (i, (label, x, tw)) in labels.iter().enumerate() {
                    let on = *tab as usize == i;
                    let r = at(x - 10, 102, tw + 20, 30);
                    if on {
                        p.border(r, w::WHITE, 3, w::EDGE);
                    }
                    p.button(
                        r,
                        Color::TRANSPARENT,
                        3,
                        &format!("kicad:dlg:tab:{i}"),
                        label,
                    );
                    w::announce(p, "tab", Some(on));
                    p.label(
                        r.x,
                        r.y + 6,
                        r.width,
                        label,
                        13,
                        w::INK,
                        false,
                        Align::Center,
                    );
                }
                let list = at(17, 138, 670, 315);
                p.border(list, w::WHITE, 2, w::EDGE);
                let empty = Vec::new();
                let rows = match tab {
                    0 => &report.violations,
                    1 => &report.unconnected,
                    2 => &report.parity,
                    _ => &empty,
                };
                if self.session.drc.is_none() {
                    p.label(
                        list.x + 8,
                        list.y + 8,
                        list.width - 16,
                        "Run DRC to check the board.",
                        13,
                        w::MUTED,
                        false,
                        Align::Left,
                    );
                }
                let mut y = oy + 143;
                for (i, v) in rows.iter().enumerate() {
                    if y + 23 > list.y + list.height as i32 {
                        break;
                    }
                    let sev = match v.severity {
                        drc::Severity::Error => "Error",
                        drc::Severity::Warning => "Warning",
                    };
                    let head = format!("{sev}: {}", v.message);
                    let on = *selected == Some(i);
                    let r = Rect::new(ox + 58, y, 626, 21);
                    p.button(
                        r,
                        if on { c.selection } else { Color::TRANSPARENT },
                        2,
                        &format!("kicad:dlg:select:{i}"),
                        &head,
                    );
                    if let Some(n) = p.scene.nodes.last_mut() {
                        if let Some(s) = &mut n.semantic {
                            s.role = "cell".into();
                        }
                        n.state = Some(cw_scene::NodeState {
                            expanded: Some(true),
                            selected: Some(on),
                            ..Default::default()
                        });
                    }
                    p.label(ox + 43, y + 2, 14, "▾", 12, w::MUTED, false, Align::Left);
                    w::presentational(p);
                    p.label(
                        r.x + 2,
                        y + 2,
                        r.width - 4,
                        &head,
                        13,
                        w::INK,
                        false,
                        Align::Left,
                    );
                    y += 23;
                    for (j, item) in v.items.iter().enumerate() {
                        if y + 23 > list.y + list.height as i32 {
                            break;
                        }
                        let r = Rect::new(ox + 76, y, 608, 21);
                        p.button(
                            r,
                            Color::TRANSPARENT,
                            2,
                            &format!("kicad:dlg:select:{i}:{j}"),
                            item,
                        );
                        w::announce(p, "cell", None);
                        p.label(
                            r.x + 2,
                            y + 2,
                            r.width - 4,
                            item,
                            13,
                            w::INK,
                            false,
                            Align::Left,
                        );
                        y += 23;
                    }
                }
                p.label(
                    ox + 16,
                    oy + 470,
                    44,
                    "Show",
                    13,
                    w::INK,
                    false,
                    Align::Left,
                );
                let mark = p.scene.nodes.len();
                for (x, label, on) in [
                    (65, "All", false),
                    (155, "Errors", true),
                    (288, "Warnings", true),
                    (443, "Exclusions", false),
                ] {
                    w::checkbox(p, &c, ox + x, oy + 468, label, on, "kicad:dlg:show");
                }
                w::button(p, &c, at(603, 462, 85, 34), "Save", "kicad:dlg:save", false);
                w::button(
                    p,
                    &c,
                    at(16, 506, 126, 34),
                    "Delete Marker",
                    "kicad:dlg:delete",
                    false,
                );
                w::insensitive_since(p, mark);
                w::button(
                    p,
                    &c,
                    at(152, 506, 154, 34),
                    "Delete All Markers",
                    "kicad:dlg:clear",
                    false,
                );
                w::button(p, &c, at(499, 506, 85, 34), "Close", "kicad:dlg:ok", false);
                w::button(
                    p,
                    &c,
                    at(595, 506, 91, 34),
                    "Run DRC",
                    "kicad:dlg:run",
                    true,
                );
            }
            Dialog::Plot {
                svg,
                dir,
                layers,
                log,
            } => {
                // KiCad 7's Plot at 1280x800, as its recorded tree lays it out: the format and
                // output directory, the Include Layers and Plot on All Layers check lists, the
                // General and Gerber options, the output messages and the buttons. The format,
                // directory and included layers take effect; the other options are shown as
                // KiCad sets them for a board and insensitive (the simulation plots filled,
                // 1:1, in 4.6 mm, with a job file).
                let body = w::dialog(p, &c, env.theme, w, h, 989, 747, dialog.title());
                let (ox, oy) = w::dialog_origin(body);
                let short = (747 - (body.height as i32 + 52)).max(0);
                let at = |x: i32, y: i32, w: u32, h: u32| {
                    Rect::new(ox + x, oy + if y > 560 { y - short } else { y }, w, h)
                };
                // GTK sets the dialog's text in the interface font, its group titles
                // (static boxes') in regular weight, as on Footprint Properties.
                let text = |p: &mut Painter, x: i32, y: i32, s: &str, title: bool| {
                    dialog_text(p, gtk, at(x, y, 400, 18), s, title);
                };
                let check = |p: &mut Painter, x: i32, y: i32, label: &str, on: bool, id: &str| {
                    let r = at(x, y, 300, 22);
                    w::checkbox(p, &c, r.x, r.y + 1, label, on, id);
                    w::presentational(p);
                };
                let other = if *svg { "gerber" } else { "svg" };
                let fmt = if *svg { "SVG" } else { "Gerber" };
                text(p, 11, 39, "Plot format", false);
                w::choice(
                    p,
                    &c,
                    at(101, 31, 109, 34),
                    fmt,
                    fmt,
                    &format!("kicad:dlg:fmt:{other}"),
                    true,
                );
                text(p, 241, 39, "Output directory", false);
                w::field_named(
                    p,
                    &c,
                    at(364, 30, 590, 36),
                    dir,
                    "dir",
                    "",
                    focus == Some("dir"),
                );
                // The two layer check lists: a tick cell and a name cell per layer.
                for (list, title, x) in [(0, "Include Layers", 9), (1, "Plot on All Layers", 170)] {
                    text(p, x, 79, title, true);
                    p.border(at(x + 7, 104, 143, 431), w::WHITE, 0, w::EDGE);
                    for (i, l) in Layer::ALL.iter().enumerate() {
                        let y = 105 + 24 * i as i32;
                        let on = list == 0 && layers.contains(l);
                        let tick = at(x + 9, y, 18, 22);
                        // Under Ubuntu's theme GTK's check, as a dialog's: 2 px in, edged in
                        // light grey over a 1 px shadow.
                        let (bx, edge) = if gtk {
                            p.box_(
                                Rect::new(tick.x + 3, tick.y + 19, 14, 1),
                                Color(0, 0, 0, 12),
                                0,
                            );
                            (tick.x + 2, Color::rgb(189, 189, 189))
                        } else {
                            (tick.x + 1, w::MUTED)
                        };
                        p.border(
                            Rect::new(bx, tick.y + 3, 16, 16),
                            if on { c.accent } else { w::WHITE },
                            3,
                            if on { c.accent } else { edge },
                        );
                        if on {
                            p.line(
                                vec![
                                    (bx + 4, tick.y + 11),
                                    (bx + 7, tick.y + 14),
                                    (bx + 12, tick.y + 7),
                                ],
                                w::WHITE,
                                2,
                            );
                        }
                        let id = if list == 0 {
                            format!("kicad:dlg:layer:{}", l.name())
                        } else {
                            format!("kicad:dlg:alllayers:{}", l.name())
                        };
                        // GTK's grid announces each cell unselected, and sets the
                        // layer names in the interface font (14.67 px on the reference).
                        p.region(tick, &format!("{id}:tick"), "");
                        w::announce(p, "cell", Some(false));
                        let cell = at(x + 31, y, 117, 22);
                        p.button(cell, Color::TRANSPARENT, 0, &id, l.user_name());
                        w::announce(p, "cell", Some(false));
                        p.label(
                            cell.x + 2,
                            cell.y + 2 - w::gtk_lift(p),
                            113,
                            l.user_name(),
                            w::TEXT,
                            w::INK,
                            false,
                            Align::Left,
                        );
                        w::presentational(p);
                    }
                    // GTK shows both lists sensitive (KiCad 7's frames); the second's
                    // toggles are not simulated, and say so when clicked, as the
                    // general options do.
                }
                let mark = p.scene.nodes.len();
                text(p, 333, 81, "General Options", true);
                for (label, x, y, on) in [
                    ("Plot drawing sheet", 339, 106, false),
                    ("Plot footprint values", 339, 143, true),
                    ("Plot reference designators", 339, 180, true),
                    ("Force plotting of invisible values / refs", 339, 217, false),
                    ("Use drill/place file origin", 649, 217, false),
                    ("Mirrored plot", 339, 254, false),
                    ("Negative plot", 649, 254, false),
                    ("Sketch pads on fabrication layers", 339, 291, false),
                    ("Do not tent vias", 649, 291, false),
                    ("Check zone fills before plotting", 339, 328, true),
                ] {
                    check(p, x, y, label, on, &format!("kicad:dlg:option:{label}"));
                }
                for (label, y, value) in [
                    ("Drill marks", 108, "None"),
                    ("Scaling", 145, "1:1"),
                    ("Plot mode", 182, "Filled"),
                ] {
                    text(p, 649, y, label, false);
                    w::choice(
                        p,
                        &c,
                        at(730, y - 8, 112, 34),
                        value,
                        value,
                        &format!("kicad:dlg:option:{label}"),
                        false,
                    );
                }
                text(p, 333, 370, "Gerber Options", true);
                for (label, x, y, on) in [
                    ("Use Protel filename extensions", 339, 395, false),
                    ("Generate Gerber job file", 339, 432, true),
                    ("Subtract soldermask from silkscreen", 339, 469, false),
                    ("Use extended X2 format (recommended)", 649, 432, true),
                    ("Include netlist attributes", 649, 469, true),
                    ("Disable aperture macros (not recommended)", 649, 506, false),
                ] {
                    check(p, x, y, label, on, &format!("kicad:dlg:option:{label}"));
                }
                text(p, 649, 397, "Coordinate format", false);
                w::choice(
                    p,
                    &c,
                    at(786, 389, 183, 34),
                    "4.6, unit mm",
                    "4.6, unit mm",
                    "kicad:dlg:option:format",
                    false,
                );
                w::insensitive_since(p, mark);
                // Output messages: the report KiCad draws in an HTML window (not exposed),
                // and its filters.
                text(p, 11, 548, "Output Messages", true);
                let lr = at(14, 567, 963, 92);
                p.border(lr, w::WHITE, 2, w::EDGE);
                let lines = (lr.height as usize / 17).max(1);
                for (i, line) in log.iter().rev().take(lines).rev().enumerate() {
                    p.label(
                        lr.x + 6,
                        lr.y + 4 + i as i32 * 17,
                        lr.width - 12,
                        line,
                        11,
                        w::INK,
                        false,
                        Align::Left,
                    );
                    w::presentational(p);
                }
                let mark = p.scene.nodes.len();
                text(p, 14, 667, "Show", false);
                for (label, x, on) in [
                    ("All", 62, false),
                    ("Errors", 138, true),
                    ("Warnings", 254, true),
                    ("Actions", 390, true),
                    ("Infos", 498, true),
                ] {
                    check(
                        p,
                        x,
                        666,
                        label,
                        on,
                        &format!("kicad:dlg:option:show {label}"),
                    );
                }
                w::button_disabled(p, &c, at(889, 660, 85, 34), "Save", w::NOT_SIMULATED);
                w::button_disabled(
                    p,
                    &c,
                    at(16, 703, 105, 34),
                    "Run DRC",
                    "run it from Inspect ▸ Design Rules Checker",
                );
                w::insensitive_since(p, mark);
                let known = self
                    .session
                    .drc
                    .as_ref()
                    .map(|r| r.violations.len() + r.unconnected.len())
                    .unwrap_or(0);
                text(
                    p,
                    131,
                    711,
                    &format!("({known} known DRC violations; 0 exclusions)"),
                    false,
                );
                w::button(
                    p,
                    &c,
                    at(614, 703, 175, 34),
                    "Generate Drill Files...",
                    "kicad:dlg:drill",
                    false,
                );
                w::button(
                    p,
                    &c,
                    at(795, 703, 85, 34),
                    "Close",
                    "kicad:dlg:cancel",
                    false,
                );
                w::button(p, &c, at(886, 703, 85, 34), "Plot", "kicad:dlg:plot", true);
            }
            Dialog::Drill { log, .. } => {
                // KiCad 7's Generate Drill Files at 1280x800, as its recorded tree lays it
                // out. The simulation writes one Excellon file in millimetres, decimal
                // format, absolute origin, oval holes as route commands; the choices are
                // shown that way and insensitive.
                let body = w::dialog(p, &c, env.theme, w, h, 719, 616, dialog.title());
                let (ox, oy) = w::dialog_origin(body);
                let at = |x: i32, y: i32, w: u32, h: u32| Rect::new(ox + x, oy + y, w, h);
                // The interface font, group titles in regular weight, as GTK sets them.
                let text = |p: &mut Painter, x: i32, y: i32, s: &str, title: bool| {
                    dialog_text(p, gtk, at(x, y, 300, 18), s, title);
                };
                let out = self
                    .session
                    .project
                    .as_ref()
                    .map(|p| format!("{}/gerbers/", p.dir))
                    .unwrap_or_default();
                let mark = p.scene.nodes.len();
                text(p, 11, 38, "Output folder", false);
                let r = at(119, 30, 565, 34);
                p.border(r, w::WHITE, 3, w::EDGE);
                p.region(r, "kicad:dlg:option:folder", "");
                if let Some(n) = p.scene.nodes.last_mut() {
                    if let Some(s) = &mut n.semantic {
                        s.role = "textbox".into();
                        s.value = Some(out.clone());
                    }
                }
                p.label(
                    r.x + 6,
                    r.y + 8,
                    r.width - 12,
                    &out,
                    13,
                    w::FAINT,
                    false,
                    Align::Left,
                );
                w::presentational(p);
                let radio = |p: &mut Painter, x: i32, y: i32, label: &str, on: bool| {
                    let r = at(x, y, 280, 22);
                    w::radio(
                        p,
                        &c,
                        r.x,
                        r.y + 1,
                        label,
                        on,
                        &format!("kicad:dlg:option:{label}:{y}"),
                    );
                    w::presentational(p);
                };
                let check = |p: &mut Painter, x: i32, y: i32, label: &str| {
                    let r = at(x, y, 280, 22);
                    w::checkbox(
                        p,
                        &c,
                        r.x,
                        r.y + 1,
                        label,
                        false,
                        &format!("kicad:dlg:option:{label}"),
                    );
                    w::presentational(p);
                };
                text(p, 6, 77, "Drill File Format", true);
                radio(p, 7, 96, "Excellon", true);
                check(p, 24, 123, "Mirror Y axis");
                check(p, 24, 145, "Minimal header");
                check(p, 24, 167, "PTH and NPTH in single file");
                text(p, 24, 194, "Oval Holes Drill Mode", true);
                radio(p, 25, 213, "Use route command (recommended)", true);
                radio(p, 25, 235, "Use alternate drill mode", false);
                radio(p, 7, 268, "Gerber X2", false);
                text(p, 6, 304, "Map File Format", true);
                for (i, (label, on)) in [
                    ("PostScript", false),
                    ("Gerber X2", true),
                    ("DXF", false),
                    ("SVG", false),
                    ("PDF", false),
                ]
                .into_iter()
                .enumerate()
                {
                    radio(p, 7, 323 + 22 * i as i32, label, on);
                }
                text(p, 313, 77, "Drill Origin", true);
                radio(p, 314, 96, "Absolute", true);
                radio(p, 314, 118, "Drill/place file origin", false);
                text(p, 313, 151, "Drill Units", true);
                radio(p, 314, 170, "Millimeters", true);
                radio(p, 314, 192, "Inches", false);
                text(p, 313, 225, "Zeros Format", true);
                for (i, (label, on)) in [
                    ("Decimal format (recommended)", true),
                    ("Suppress leading zeros", false),
                    ("Suppress trailing zeros", false),
                    ("Keep zeros", false),
                ]
                .into_iter()
                .enumerate()
                {
                    radio(p, 314, 244 + 22 * i as i32, label, on);
                }
                text(p, 318, 348, "Precision", false);
                let r = at(404, 348, 40, 18);
                p.label(r.x, r.y, 40, "3:3", 13, w::FAINT, false, Align::Left);
                w::insensitive_since(p, mark);
                // Hole counts, from the board.
                let b = &self.session.board;
                let plated = b
                    .footprints
                    .iter()
                    .flat_map(|f| &f.pads)
                    .filter(|p| p.drill > 0)
                    .count();
                text(p, 569, 77, "Hole Counts", true);
                for (i, (label, n)) in [
                    ("Plated pads", plated),
                    ("Non-plated pads", 0),
                    ("Through vias", b.vias.len()),
                    ("Micro vias", 0),
                    ("Buried vias", 0),
                ]
                .into_iter()
                .enumerate()
                {
                    let y = 96 + 23 * i as i32;
                    text(p, 575, y, label, false);
                    text(p, 700, y, &n.to_string(), false);
                }
                text(p, 6, 444, "Messages", true);
                let lr = at(13, 469, 695, 88);
                p.border(lr, w::WHITE, 2, w::EDGE);
                for (i, line) in log.iter().rev().take(5).rev().enumerate() {
                    p.label(
                        lr.x + 6,
                        lr.y + 4 + i as i32 * 17,
                        lr.width - 12,
                        line,
                        12,
                        w::INK,
                        false,
                        Align::Left,
                    );
                    w::presentational(p);
                }
                w::button_disabled(
                    p,
                    &c,
                    at(16, 572, 185, 34),
                    "Generate Report File",
                    w::NOT_SIMULATED,
                );
                w::button_disabled(
                    p,
                    &c,
                    at(294, 572, 156, 34),
                    "Generate Map File",
                    w::NOT_SIMULATED,
                );
                w::button(
                    p,
                    &c,
                    at(456, 572, 85, 34),
                    "Close",
                    "kicad:dlg:cancel",
                    false,
                );
                w::button(
                    p,
                    &c,
                    at(547, 572, 154, 34),
                    "Generate Drill File",
                    "kicad:dlg:generate",
                    true,
                );
            }
            Dialog::BoardSetup { fields, error } => {
                let body = w::dialog(p, &c, env.theme, w, h, 520, 400, dialog.title());
                p.label(
                    body.x,
                    body.y,
                    body.width,
                    "Design Rules ▸ Constraints and Net Classes (mm)",
                    12,
                    w::MUTED,
                    true,
                    Align::Left,
                );
                for (i, (k, v)) in fields.iter().enumerate() {
                    w::label_field(
                        p,
                        &c,
                        body.x,
                        body.y + 22 + i as i32 * 32,
                        220,
                        140,
                        k,
                        v,
                        k,
                        focus == Some(k.as_str()),
                    );
                }
                if !error.is_empty() {
                    p.label(
                        body.x,
                        body.y + body.height as i32 - 58,
                        body.width,
                        error,
                        12,
                        Color::rgb(190, 30, 30),
                        false,
                        Align::Left,
                    );
                }
                let by = body.y + body.height as i32 - 30;
                w::button(
                    p,
                    &c,
                    Rect::new(body.x + body.width as i32 - 180, by, 84, 28),
                    "Cancel",
                    "kicad:dlg:cancel",
                    false,
                );
                w::button(
                    p,
                    &c,
                    Rect::new(body.x + body.width as i32 - 88, by, 88, 28),
                    "OK",
                    "kicad:dlg:ok",
                    true,
                );
            }
            Dialog::ZoneProperties {
                net,
                layer,
                clearance,
                keepout,
                error,
                ..
            } => {
                // KiCad 7's Copper Zone Properties at 1280x800, as its recorded tree lays it
                // out: the layer and net lists, the general, shape, electrical and fill
                // groups, Export Settings, OK and Cancel. The net, layer, clearance and
                // rule-area choice take effect; the rest is shown as KiCad sets it and
                // insensitive. A frame shorter than KiCad's screen takes the difference out
                // of the two lists.
                let body = w::dialog(p, &c, env.theme, w, h, 1050, 857, dialog.title());
                let (ox, oy) = w::dialog_origin(body);
                let short = (857 - (body.height as i32 + 52)).max(0);
                let at = |x: i32, y: i32, w: u32, h: u32| {
                    Rect::new(ox + x, oy + if y > 450 { y - short } else { y }, w, h)
                };
                // The interface font, headings in regular weight, as GTK sets them.
                let text = |p: &mut Painter, x: i32, y: i32, s: &str| {
                    dialog_text(p, gtk, at(x, y, 300, 18), s, false);
                };
                let heading = |p: &mut Painter, x: i32, y: i32, s: &str| {
                    dialog_text(p, gtk, at(x, y, 300, 18), s, true);
                };
                if *net == 0 && !*keepout {
                    let bar = at(1, 20, 1048, 47);
                    p.box_(bar, Color::rgb(252, 240, 200), 0);
                    text(
                        p,
                        9,
                        34,
                        "<no net> will result in an isolated copper island.",
                    );
                    let mark = p.scene.nodes.len();
                    w::button(
                        p,
                        &c,
                        at(958, 26, 85, 34),
                        "Close",
                        "kicad:dlg:warning",
                        false,
                    );
                    w::insensitive_since(p, mark);
                }
                let rows = (344 - short).max(48) as u32;
                // Layers: a check list, the zone's layer checked.
                heading(p, 11, 77, "Layer");
                let list = at(18, 97, 168, rows);
                p.border(list, w::WHITE, 0, w::EDGE);
                for (i, l) in [Layer::FCu, Layer::BCu].into_iter().enumerate() {
                    let y = 98 + 24 * i as i32;
                    let on = *layer == l;
                    let tick = at(20, y, 18, 22);
                    p.border(
                        Rect::new(tick.x + 1, tick.y + 3, 16, 16),
                        if on { c.accent } else { w::WHITE },
                        3,
                        if on { c.accent } else { w::MUTED },
                    );
                    let cell = at(66, y, 122, 22);
                    p.box_(Rect::new(cell.x - 24, cell.y, 20, 20), layer_color(l), 2);
                    p.button(
                        cell,
                        Color::TRANSPARENT,
                        0,
                        &format!("kicad:dlg:layer:{}", l.name()),
                        l.name(),
                    );
                    w::announce(p, "cell", Some(on));
                    p.label(
                        cell.x + 2,
                        cell.y + 2,
                        118,
                        l.name(),
                        13,
                        w::INK,
                        false,
                        Align::Left,
                    );
                    w::presentational(p);
                }
                // Nets: the filter, its options and the list.
                heading(p, 201, 77, "Net");
                let mark = p.scene.nodes.len();
                let filter = at(207, 96, 283, 34);
                p.border(filter, w::WHITE, 3, w::EDGE);
                p.region(filter, "kicad:dlg:netfilter", "");
                w::announce(p, "textbox", None);
                w::checkbox(
                    p,
                    &c,
                    ox + 553,
                    at(553, 104, 237, 22).y,
                    "Hide auto-generated net names",
                    true,
                    "kicad:dlg:option:0",
                );
                w::checkbox(
                    p,
                    &c,
                    ox + 858,
                    at(858, 104, 177, 22).y,
                    "Sort nets by pad count",
                    false,
                    "kicad:dlg:option:1",
                );
                w::insensitive_since(p, mark);
                let list = at(208, 136, 826, rows.saturating_sub(39));
                p.border(list, w::WHITE, 0, w::EDGE);
                for (i, name) in self.session.board.nets.iter().enumerate() {
                    let r = at(210, 137 + 24 * i as i32, 822, 22);
                    if r.y + 22 > list.y + list.height as i32 {
                        break;
                    }
                    let shown = if name.is_empty() { "<no net>" } else { name };
                    w::row(
                        p,
                        &c,
                        r,
                        shown,
                        &format!("kicad:dlg:net:{i}:{shown}"),
                        *net == i,
                        w::INK,
                    );
                    w::presentational(p);
                    if let Some(n) = p.scene.nodes.iter_mut().rev().nth(1) {
                        if let Some(s) = &mut n.semantic {
                            s.role = "cell".into();
                        }
                        n.state = Some(cw_scene::NodeState {
                            selected: Some(*net == i),
                            ..Default::default()
                        });
                    }
                }
                // The groups below: a label and its control at KiCad's places.
                let value_box =
                    |p: &mut Painter, x: i32, y: i32, wd: u32, v: &str, id: &str, role: &str| {
                        let r = at(x, y, wd, 34);
                        p.border(r, w::WHITE, 3, w::EDGE);
                        p.region(r, id, "");
                        if let Some(n) = p.scene.nodes.last_mut() {
                            if let Some(s) = &mut n.semantic {
                                s.role = role.into();
                                s.value = Some(v.to_owned());
                            }
                        }
                        p.label(
                            r.x + 6,
                            r.y + 8,
                            wd - 12,
                            v,
                            13,
                            w::FAINT,
                            false,
                            Align::Left,
                        );
                        w::presentational(p);
                    };
                let mark = p.scene.nodes.len();
                heading(p, 11, 456, "General");
                text(p, 17, 485, "Zone name");
                value_box(p, 148, 475, 187, "", "kicad:dlg:option:2", "textbox");
                text(p, 17, 522, "Zone priority level");
                value_box(p, 148, 514, 187, "0", "kicad:dlg:option:3", "spinbutton");
                heading(p, 11, 562, "Shape");
                let r = at(12, 581, 75, 22);
                w::checkbox(p, &c, r.x, r.y, "Locked", false, "kicad:dlg:option:4");
                text(p, 17, 621, "Outline display");
                w::choice(
                    p,
                    &c,
                    at(153, 613, 150, 34),
                    "Hatched",
                    "Hatched",
                    "kicad:dlg:option:5",
                    false,
                );
                text(p, 17, 660, "Outline hatch pitch");
                value_box(p, 153, 652, 150, "1.5", "kicad:dlg:option:6", "textbox");
                text(p, 308, 660, "mm");
                text(p, 17, 716, "Corner smoothing");
                w::choice(
                    p,
                    &c,
                    at(153, 708, 150, 34),
                    "None",
                    "None",
                    "kicad:dlg:option:7",
                    false,
                );
                text(p, 17, 755, "Fillet radius");
                value_box(p, 153, 747, 150, "0", "kicad:dlg:option:8", "textbox");
                text(p, 308, 755, "mm");
                w::insensitive_since(p, mark);
                heading(p, 349, 456, "Electrical Properties");
                text(p, 355, 483, "Clearance");
                w::field_named(
                    p,
                    &c,
                    at(503, 475, 150, 34),
                    clearance,
                    "clearance",
                    "",
                    focus == Some("clearance"),
                );
                text(p, 658, 483, "mm");
                let mark = p.scene.nodes.len();
                text(p, 355, 522, "Minimum width");
                value_box(p, 503, 514, 150, "0.25", "kicad:dlg:option:9", "textbox");
                text(p, 658, 522, "mm");
                text(p, 355, 578, "Pad connections");
                w::choice(
                    p,
                    &c,
                    at(503, 570, 150, 34),
                    "Thermal reliefs",
                    "Thermal reliefs",
                    "kicad:dlg:option:10",
                    false,
                );
                text(p, 355, 617, "Thermal relief gap");
                value_box(p, 503, 609, 150, "0.5", "kicad:dlg:option:11", "textbox");
                text(p, 658, 617, "mm");
                text(p, 355, 656, "Thermal spoke width");
                value_box(p, 503, 648, 150, "0.5", "kicad:dlg:option:12", "textbox");
                text(p, 658, 656, "mm");
                heading(p, 699, 456, "Fill");
                text(p, 705, 483, "Fill type");
                w::choice(
                    p,
                    &c,
                    at(848, 475, 150, 34),
                    "Solid fill",
                    "Solid fill",
                    "kicad:dlg:option:13",
                    false,
                );
                for (i, (label, y, v, unit, role)) in [
                    ("Orientation", 522, "0", "°", "textbox"),
                    ("Hatch width", 561, "1", "mm", "textbox"),
                    ("Hatch gap", 600, "1.5", "mm", "textbox"),
                    ("Smoothing effort", 639, "0", "", "spinbutton"),
                    ("Smoothing amount", 678, "0.1", "", "spinbutton"),
                ]
                .into_iter()
                .enumerate()
                {
                    text(p, 705, y, label);
                    value_box(
                        p,
                        848,
                        y - 8,
                        150,
                        v,
                        &format!("kicad:dlg:option:{}", 14 + i),
                        role,
                    );
                    if !unit.is_empty() {
                        text(p, 1003, y, unit);
                    }
                }
                text(p, 705, 734, "Remove islands");
                w::choice(
                    p,
                    &c,
                    at(848, 726, 149, 34),
                    "Never",
                    "Never",
                    "kicad:dlg:option:19",
                    false,
                );
                text(p, 705, 773, "Minimum island size");
                value_box(p, 848, 765, 150, "10", "kicad:dlg:option:20", "textbox");
                text(p, 1003, 773, "mm²");
                w::button_disabled(
                    p,
                    &c,
                    at(16, 813, 288, 34),
                    "Export Settings to Other Similar Zones",
                    w::NOT_SIMULATED,
                );
                w::insensitive_since(p, mark);
                // The simulation's own: the rule-area choice (KiCad opens Rule Area
                // Properties for the rule-area tool).
                let r = at(320, 821, 200, 22);
                w::checkbox(
                    p,
                    &c,
                    r.x,
                    r.y,
                    "Rule area (keepout)",
                    *keepout,
                    "kicad:dlg:keepout",
                );
                if !error.is_empty() {
                    let r = at(540, 821, 300, 18);
                    p.label(
                        r.x,
                        r.y,
                        300,
                        error,
                        13,
                        Color::rgb(190, 30, 30),
                        false,
                        Align::Left,
                    );
                }
                w::button(
                    p,
                    &c,
                    at(856, 813, 85, 34),
                    "Cancel",
                    "kicad:dlg:cancel",
                    false,
                );
                w::button(p, &c, at(947, 813, 85, 34), "OK", "kicad:dlg:ok", true);
            }
            _ => {}
        }
    }

    pub(super) fn pcb_page(&self, page: &mut cw_protocol::Page) {
        use cw_protocol::PageElement as E;
        for (id, label) in [
            ("kicad:pcb:save", "Save"),
            ("kicad:pcb:update", "Update PCB from Schematic"),
            ("kicad:pcb:tool:select", "Select"),
            ("kicad:pcb:tool:route", "Route Tracks"),
            ("kicad:pcb:tool:via", "Add Via"),
            ("kicad:pcb:tool:zone", "Add Filled Zone"),
            ("kicad:pcb:tool:keepout", "Add Rule Area"),
            ("kicad:pcb:tool:rect", "Draw Rectangle"),
            ("kicad:pcb:tool:line", "Draw Line"),
            ("kicad:pcb:drc", "Design Rules Checker"),
            ("kicad:pcb:fill", "Fill All Zones"),
            ("kicad:pcb:plot", "Plot"),
            ("kicad:pcb:setup", "Board Setup"),
            ("kicad:pcb:router", "Interactive Router Settings"),
            ("kicad:pcb:3d", "3D Viewer"),
            ("kicad:pcb:fped", "Footprint Editor"),
        ] {
            page.elements.push(E::Button {
                id: id.into(),
                text: label.into(),
                action: act(id),
                style: None,
            });
        }
        for l in Layer::ALL {
            let id = format!("kicad:pcb:layer:{}", l.name());
            page.elements.push(E::Button {
                id: id.clone(),
                text: format!("Layer {}", l.user_name()),
                action: act(&id),
                style: None,
            });
        }
        let b = &self.session.board;
        for f in &b.footprints {
            page.elements.push(E::Text {
                id: format!("kicad-footprint-{}", f.id),
                text: format!(
                    "{} {} at {} mm, {} mm, {}°{}",
                    f.reference,
                    f.fp_id,
                    mm_text(f.pos.x),
                    mm_text(f.pos.y),
                    angle_text(f.angle),
                    if f.back { " (back)" } else { "" }
                ),
            });
        }
        page.elements.push(E::Text {
            id: "kicad-board".into(),
            text: format!(
                "{} tracks, {} vias, {} zones, {} unrouted connections, active layer {}",
                b.tracks.len(),
                b.vias.len(),
                b.zones.len(),
                drc::ratsnest(b).len(),
                self.ui.pcb.layer.name()
            ),
        });
        if let Some(r) = &self.session.drc {
            for (i, v) in r
                .violations
                .iter()
                .chain(&r.unconnected)
                .chain(&r.parity)
                .enumerate()
            {
                page.elements.push(E::Text {
                    id: format!("kicad-drc-{i}"),
                    text: format!("{:?}: {}", v.severity, v.message),
                });
            }
        }
    }
}

/// The PCB Editor's menus, as KiCad 7 has them; what the simulation does not carry out is
/// shown and announced disabled.
fn pcb_menus(k: &Kicad) -> Vec<(&'static str, Vec<MenuItem>)> {
    let proj = |t: &str| -> Result<String, &'static str> {
        if k.session.project.is_some() {
            Ok(t.to_owned())
        } else {
            Err("no project is open")
        }
    };
    let has_sel = !k.board_selected().is_empty();
    let sel = |t: &str| -> Result<String, &'static str> {
        if has_sel {
            Ok(t.to_owned())
        } else {
            Err("nothing is selected")
        }
    };
    let zones = |t: &str| -> Result<String, &'static str> {
        if k.session.board.zones.is_empty() {
            Err("the board has no zones")
        } else {
            Ok(t.to_owned())
        }
    };
    let a = MenuItem::absent;
    let ok = |label: &str, key: &'static str, t: &str| MenuItem::new(label, key, Ok(t.into()));
    vec![
        (
            "File",
            vec![
                a("Append Board...", ""),
                MenuItem::new("Save", "Ctrl+S", proj("kicad:pcb:save")).sep(),
                a("Save a Copy...", ""),
                a("Revert", ""),
                a("Rescue", ""),
                MenuItem::submenu(
                    "Import",
                    vec![
                        a("Netlist...", ""),
                        a("Specctra Session...", ""),
                        a("Graphics...", "Ctrl+Shift+F"),
                        a("Non-KiCad Board File...", ""),
                    ],
                ),
                MenuItem::submenu(
                    "Export",
                    vec![
                        a("Specctra DSN...", ""),
                        a("GenCAD...", ""),
                        a("VRML...", ""),
                        a("IDFv3...", ""),
                        a("STEP...", ""),
                        a("SVG...", ""),
                        a("Footprint Association (.cmp) File...", ""),
                        a("Hyperlynx...", ""),
                        a("Footprints to Library...", "").sep(),
                        a("Footprints to New Library...", ""),
                    ],
                ),
                MenuItem::submenu(
                    "Fabrication Outputs",
                    vec![
                        MenuItem::new("Gerbers (.gbr)...", "", proj("kicad:pcb:plot")),
                        MenuItem::new("Drill Files (.drl)...", "", proj("kicad:pcb:drill")),
                        a("Component Placement (.pos)...", ""),
                        a("Footprint Report (.rpt)...", ""),
                        a("IPC-D-356 Netlist File...", ""),
                        a("BOM...", ""),
                    ],
                ),
                ok("Board Setup...", "", "kicad:pcb:setup"),
                a("Page Settings...", ""),
                a("Print...", "Ctrl+P"),
                MenuItem::new("Plot...", "", proj("kicad:pcb:plot")),
                a("Close", "Ctrl+W"),
            ],
        ),
        (
            "Edit",
            vec![
                MenuItem::new(
                    "Undo",
                    "Ctrl+Z",
                    if k.session.pcb_history.past.is_empty() {
                        Err("nothing to undo")
                    } else {
                        Ok("kicad:pcb:undo".into())
                    },
                ),
                MenuItem::new(
                    "Redo",
                    "Ctrl+Y",
                    if k.session.pcb_history.future.is_empty() {
                        Err("nothing to redo")
                    } else {
                        Ok("kicad:pcb:redo".into())
                    },
                ),
                a("Cut", "Ctrl+X").sep(),
                a("Copy", "Ctrl+C"),
                a("Paste", "Ctrl+V"),
                a("Paste Special...", "Ctrl+Shift+V"),
                MenuItem::new("Delete", "Del", sel("kicad:pcb:delete")),
                a("Select All", "Ctrl+A"),
                ok("Find", "Ctrl+F", "kicad:pcb:find"),
                a("Edit Track & Via Properties...", ""),
                a("Edit Text & Graphics Properties...", ""),
                a("Change Footprints...", ""),
                a("Swap Layers...", ""),
                MenuItem::new("Fill All Zones", "B", zones("kicad:pcb:fill")),
                MenuItem::new("Unfill All Zones", "Ctrl+B", zones("kicad:pcb:unfill")),
                a("Interactive Delete Tool", ""),
                a("Global Deletions...", ""),
            ],
        ),
        (
            "View",
            vec![
                a("Footprint Library Browser", ""),
                a("Show Properties Manager", ""),
                a("Show Search Panel", "Ctrl+G"),
                MenuItem::new("3D Viewer", "Alt+3", proj("kicad:pcb:3d")),
                ok("Zoom In", "F1", "kicad:pcb:zoom:in").sep(),
                ok("Zoom Out", "F2", "kicad:pcb:zoom:out"),
                ok("Zoom to Fit", "Home", "kicad:pcb:zoom:fit"),
                a("Zoom to Objects", "Ctrl+Home"),
                a("Zoom to Selection", "Ctrl+F5"),
                a("Refresh", "F5"),
                ok("Show Grid", "", "kicad:pcb:grid"),
                a("Grid Properties...", ""),
                a("Polar Coordinates", ""),
                MenuItem::submenu(
                    "Units",
                    vec![
                        a("Inches", ""),
                        a("Mils", ""),
                        MenuItem::new(
                            "Millimeters",
                            "",
                            Err("the board editor works in millimetres"),
                        ),
                    ],
                ),
                a("Full-Window Crosshairs", ""),
                ok("Show Ratsnest", "", "kicad:pcb:ratsnest"),
                a("Curved Ratsnest Lines", ""),
                MenuItem::submenu(
                    "Drawing Mode",
                    vec![
                        a("Draw Zone Fills", ""),
                        a("Draw Zone Outlines", ""),
                        a("Sketch Pads", "").sep(),
                        a("Sketch Vias", ""),
                        a("Sketch Tracks", ""),
                        a("Sketch Graphic Items", ""),
                        a("Sketch Text Items", ""),
                    ],
                ),
                MenuItem::submenu(
                    "Contrast Mode",
                    vec![
                        a("Inactive Layer View Mode", "H"),
                        a("Decrease Layer Opacity", ""),
                        a("Increase Layer Opacity", ""),
                    ],
                ),
                a("Flip Board View", ""),
                a("Show Appearance Manager", ""),
            ],
        ),
        (
            "Place",
            vec![
                a("Add Footprint", "A"),
                ok("Add Vias", "Ctrl+Shift+V", "kicad:pcb:tool:via"),
                ok("Add Filled Zone", "Ctrl+Shift+Z", "kicad:pcb:tool:zone"),
                ok("Add Rule Area", "Ctrl+Shift+K", "kicad:pcb:tool:keepout"),
                MenuItem::submenu(
                    "Add Microwave Shape",
                    vec![
                        a("Add Microwave Line", ""),
                        a("Add Microwave Gap", ""),
                        a("Add Microwave Stub", ""),
                        a("Add Microwave Arc Stub", ""),
                        a("Add Microwave Polygonal Shape", ""),
                    ],
                ),
                ok("Draw Line", "Ctrl+Shift+L", "kicad:pcb:tool:line").sep(),
                a("Draw Arc", "Ctrl+Shift+A"),
                ok("Draw Rectangle", "", "kicad:pcb:tool:rect"),
                a("Draw Circle", "Ctrl+Shift+C"),
                a("Draw Graphic Polygon", "Ctrl+Shift+P"),
                a("Add Image", ""),
                a("Add Text", "Ctrl+Shift+T"),
                a("Add Text Box", ""),
                a("Add Aligned Dimension", "Ctrl+Shift+H"),
                a("Add Orthogonal Dimension", ""),
                a("Add Center Dimension", ""),
                a("Add Radial Dimension", ""),
                a("Add Leader", ""),
                a("Add Board Characteristics", ""),
                a("Add Stackup Table", ""),
                a("Drill/Place File Origin", ""),
                a("Grid Origin", ""),
                MenuItem::submenu(
                    "Auto-Place Footprints",
                    vec![
                        a("Place Off-Board Footprints", ""),
                        a("Place Selected Footprints", ""),
                    ],
                ),
            ],
        ),
        (
            "Route",
            vec![
                a("Set Layer Pair...", ""),
                ok("Route Single Track", "X", "kicad:pcb:tool:route").sep(),
                a("Route Differential Pair", "6"),
                a("Tune length of a single track", "7"),
                a("Tune length of a differential pair", "8"),
                a("Tune skew of a differential pair", "9"),
                ok(
                    "Interactive Router Settings...",
                    "Ctrl+<",
                    "kicad:pcb:router",
                ),
            ],
        ),
        (
            "Inspect",
            vec![
                a("Net Inspector", ""),
                a("Show Board Statistics", ""),
                a("Measure Tool", "Ctrl+Shift+M"),
                ok("Design Rules Checker", "", "kicad:pcb:drc").sep(),
                a("Previous Marker", ""),
                a("Next Marker", ""),
                a("Exclude Marker", ""),
                a("Clearance Resolution", ""),
                a("Constraints Resolution", ""),
            ],
        ),
        (
            "Tools",
            vec![
                ok("Update PCB from Schematic...", "F8", "kicad:pcb:update"),
                MenuItem::new(
                    "Switch to Schematic Editor",
                    "",
                    proj("kicad:pcb:schematic"),
                ),
                MenuItem::new("Footprint Editor", "", proj("kicad:pcb:fped")).sep(),
                a("Update Footprints from Library...", ""),
                a("Add Teardrops...", ""),
                a("Remove Teardrops", ""),
                a("Cleanup Tracks & Vias...", ""),
                a("Remove Unused Pads...", ""),
                a("Cleanup Graphics...", ""),
                a("Repair Board", ""),
                a("Geographical Reannotate...", ""),
                a("Update Schematic from PCB...", ""),
                a("Scripting Console", ""),
                MenuItem::submenu(
                    "External Plugins",
                    vec![a("Refresh Plugins", ""), a("Open Plugin Directory", "")],
                ),
            ],
        ),
        (
            "Preferences",
            vec![
                a("Configure Paths...", ""),
                a("Manage Footprint Libraries...", ""),
                a("Preferences...", "Ctrl+,"),
                w::languages(),
            ],
        ),
        ("Help", w::help_menu()),
    ]
}

/// The static texts of the PCB Editor's Plot, Drill and Zone dialogs that KiCad 7 ends in a
/// colon (its recorded trees name them so).
const COLON_LABELS: [&str; 33] = [
    "Plot format",
    "Output directory",
    "Drill marks",
    "Scaling",
    "Plot mode",
    "Coordinate format",
    "Show",
    "Output folder",
    "Precision",
    "Plated pads",
    "Non-plated pads",
    "Through vias",
    "Micro vias",
    "Buried vias",
    "Zone name",
    "Zone priority level",
    "Outline display",
    "Outline hatch pitch",
    "Corner smoothing",
    "Fillet radius",
    "Clearance",
    "Minimum width",
    "Pad connections",
    "Thermal relief gap",
    "Thermal spoke width",
    "Fill type",
    "Orientation",
    "Hatch width",
    "Hatch gap",
    "Smoothing effort",
    "Smoothing amount",
    "Remove islands",
    "Minimum island size",
];

/// A text of the Plot, Drill and Zone dialogs in the interface font at `r`: a static
/// text (with KiCad's colon where it has one), or a group's title, which under Ubuntu's
/// theme is a static box's, announced at its words' width with its glyphs placed as a
/// static text's (see `widgets::static_box`).
fn dialog_text(p: &mut Painter, gtk: bool, r: Rect, s: &str, title: bool) {
    if title && gtk {
        let tw = p.label(
            r.x,
            r.y - 1,
            r.width,
            s,
            w::TEXT,
            w::INK,
            false,
            Align::Left,
        );
        w::label_box(p, Rect::new(r.x, r.y, tw, w::line_height(w::TEXT)), s);
    } else if !title && COLON_LABELS.contains(&s) {
        p.label(
            r.x,
            r.y,
            r.width,
            &format!("{s}:"),
            w::TEXT,
            w::INK,
            false,
            Align::Left,
        );
    } else {
        p.label(r.x, r.y, r.width, s, w::TEXT, w::INK, false, Align::Left);
    }
}
