//! The Schematic Editor: a sheet with grid and title block, symbols from the library
//! (and the project's own libraries), wires, buses and bus entries with junctions,
//! labels (local, global, hierarchical), hierarchical sheets with their pins and the
//! navigation between them, annotation, ERC, netlists, BOM, and the way to the board
//! editor and the simulator.
use super::draw::{self, Cv};
use super::widgets::{self as w, chrome, MenuItem};
use super::{act, live_items, Dialog, Drag, Kicad, View};
use crate::desktop_scene::{shared::Align, DesktopTheme, Painter};
use crate::{AppEffect, PointerPhase};
use cw_eda::connectivity;
use cw_eda::erc;
use cw_eda::geom::{Pt, Rect as WRect, Xf};
use cw_eda::netlist;
use cw_eda::schematic::{
    global_id, ortho, Item, LabelKind, Schematic, SheetPin, GRID, SHEET_H, SHEET_W,
};
use cw_eda::symbols::{self, PinType, Spice};
use cw_scene::{Color, Rect};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SchUi {
    /// `select`, `symbol`, `power`, `wire`, `bus`, `entry`, `label`, `global`, `hlabel`,
    /// `noconnect`, `junction`, `sheet`, `sheetpin`.
    pub tool: String,
    pub selection: Vec<Item>,
    /// A library symbol attached to the cursor, waiting to be placed.
    pub placing: Option<(String, Xf)>,
    /// Corner points of the wire or bus being drawn.
    pub wire: Vec<Pt>,
    pub vertical_first: bool,
    /// 0 mm, 1 mils, 2 inches.
    pub units: u8,
    pub grid_hidden: bool,
    /// Annotation of newly placed symbols is on unless turned off.
    pub no_auto_annotate: bool,
    /// The sheet being edited, as sheet-symbol ids from the root (empty: the root).
    #[serde(default)]
    pub path: Vec<u64>,
    /// First corner of a sheet symbol being drawn.
    #[serde(default)]
    pub sheet_start: Option<Pt>,
    /// Which way a new bus entry leans, in quarter turns.
    #[serde(default)]
    pub entry_dir: u8,
    /// KiCad's cursor (the crosshair), in mils: where the last click or motion on the
    /// focused canvas left it; the origin until then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<Pt>,
    /// The canvas has had its first click, which KiCad spends focusing it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub focused: bool,
    /// A new label riding on the pointer: KiCad 7 attaches it once its dialog's OK is
    /// pressed, and the next click puts it down.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label_attached: Option<u64>,
}

/// KiCad 7's zoom presets for the Schematic Editor, as its status bar shows them (Z).
const ZOOM_PRESETS: [f64; 19] = [
    0.1, 0.15, 0.2, 0.3, 0.5, 0.7, 1.0, 1.5, 2.0, 3.0, 4.5, 6.5, 10.0, 15.0, 20.0, 30.0, 45.0,
    65.0, 100.0,
];
/// Pixels per 1000 mils at Z 1 (KiCad draws Z 3.00 at 10.83 px/mm, measured).
const ZOOM_UNIT: f64 = 91.72;

/// The next preset zoom in (or out) from `zoom`, as KiCad steps: the first preset more
/// than 1.3 times larger (or smaller), so from a fitted 0.79 the next is 1.5, not 1.0.
fn preset_step(zoom: i64, inward: bool) -> i64 {
    let z = zoom as f64 / ZOOM_UNIT;
    let pick = if inward {
        ZOOM_PRESETS.iter().copied().find(|p| *p > z * 1.3)
    } else {
        ZOOM_PRESETS.iter().rev().copied().find(|p| *p < z / 1.3)
    };
    pick.map_or(zoom, |p| (p * ZOOM_UNIT).round() as i64)
}

/// The page fitted to the canvas as KiCad fits it: centred, at 0.95 of the scale that
/// just fits it (measured on KiCad 7: the A4 sheet 597 px tall in a 628 px canvas, and
/// the board editor's A4 page 557 px tall in its 586 px canvas).
pub(super) fn page_fit(w: i64, h: i64, cw: u32, ch: u32, per: i64) -> View {
    let unit = if per > 0 { per as f64 } else { 1000.0 };
    let fit = (cw as f64 / w as f64).min(ch as f64 / h as f64);
    View {
        x0: 0,
        y0: 0,
        zoom: ((fit * 0.95 * unit).round() as i64).max(1),
        fit: false,
        per,
    }
    .centred(Pt::new(w / 2, h / 2), cw, ch)
}

pub(super) const MIN_ZOOM: i64 = 20;
pub(super) const MAX_ZOOM: i64 = 2400;
pub(super) const HIER_W: u32 = 200;
/// Where the left toolbar starts: right of the hierarchy navigator and a gap, as KiCad 7.
const LEFT_TOOLS_X: i32 = HIER_W as i32 + 7;
/// The four ways a bus entry leans, from its bus end.
const ENTRY_DIRS: [Pt; 4] = [
    Pt::new(100, 100),
    Pt::new(100, -100),
    Pt::new(-100, -100),
    Pt::new(-100, 100),
];

pub(super) fn units_label(u: u8) -> &'static str {
    match u {
        1 => "mils",
        2 => "in",
        _ => "mm",
    }
}
/// A schematic length (mils) in the chosen display units.
pub(super) fn show(v: i64, u: u8) -> String {
    match u {
        1 => format!("{v}"),
        2 => format!("{:.4}", v as f64 / 1000.0),
        _ => format!("{:.4}", v as f64 * 0.0254),
    }
}
/// The keyword a label or pin shape has in KiCad's dialogs and files.
pub(super) fn shape_name(t: PinType) -> &'static str {
    match t {
        PinType::Input => "input",
        PinType::Output => "output",
        PinType::TriState => "tri_state",
        PinType::Passive => "passive",
        _ => "bidirectional",
    }
}
pub(super) fn parse_shape(s: &str) -> Option<PinType> {
    Some(match s {
        "input" => PinType::Input,
        "output" => PinType::Output,
        "bidirectional" => PinType::Bidirectional,
        "tri_state" => PinType::TriState,
        "passive" => PinType::Passive,
        _ => return None,
    })
}
pub(super) const SHAPES: [&str; 5] = ["input", "output", "bidirectional", "tri_state", "passive"];

/// The schematic canvas, where KiCad 7 has it at 1280x800: right of the hierarchy
/// navigator and the left toolbar, left of the right toolbar, under the menu bar and
/// toolbar, above the status bar (935x628 at (242, 61) in the maximised editor; KiCad's
/// message panel under it is not drawn).
pub(super) fn canvas_for(_k: &Kicad, width: u32, height: u32) -> Rect {
    let top = (w::MENU_H + w::TOOL_H) as i32 + 1;
    let left = LEFT_TOOLS_X + w::SIDE_W as i32 + 1;
    Rect::new(
        left,
        top,
        width.saturating_sub(left as u32 + w::SIDE_W - 1),
        height.saturating_sub(top as u32 + w::STATUS_H + 8),
    )
}

impl Kicad {
    fn tool(&self) -> &str {
        if self.ui.sch.tool.is_empty() {
            "select"
        } else {
            &self.ui.sch.tool
        }
    }
    /// The sheet the editor shows (the root when the path no longer leads anywhere).
    pub(super) fn sheet(&self) -> &Schematic {
        self.session
            .schematic
            .at_path(&self.ui.sch.path)
            .unwrap_or(&self.session.schematic)
    }
    pub(super) fn sheet_mut(&mut self) -> &mut Schematic {
        if self.session.schematic.at_path(&self.ui.sch.path).is_none() {
            self.ui.sch.path.clear();
        }
        let path = self.ui.sch.path.clone();
        self.session
            .schematic
            .at_path_mut(&path)
            .expect("the path was just checked")
    }
    /// This sheet's instance identity, for looking its items up in the connectivity.
    fn sheet_uid(&self) -> u32 {
        self.session.schematic.uid_at(&self.ui.sch.path)
    }
    pub(super) fn sheet_path_name(&self) -> String {
        self.session.schematic.path_name(&self.ui.sch.path)
    }
    /// The view the canvas paints with: the stored one, or the page fitted.
    pub(super) fn sch_view(&self, cw: u32, ch: u32) -> View {
        if self.ui.view.fit || self.ui.view.zoom == 0 {
            page_fit(SHEET_W, SHEET_H, cw, ch, 0)
        } else {
            self.ui.view
        }
    }
    fn sch_edit(&mut self) {
        let before = self.session.schematic.clone();
        self.session.sch_history.record(&before);
        self.session.sch_dirty = true;
        self.session.erc = None;
    }
    fn selected(&self) -> Vec<Item> {
        live_items(self.sheet(), &self.ui.sch.selection)
    }
    fn hit_tolerance(&self) -> i64 {
        (4000 / self.ui.view.zoom.max(1)).max(15)
    }
    /// Net name under a point: a wire, pin or label there.
    fn net_at(&self, at: Pt) -> Option<String> {
        let s = self.sheet();
        let uid = self.sheet_uid();
        let conn = connectivity::analyze(&self.session.schematic);
        let tol = self.hit_tolerance();
        for item in s.hit(at, tol) {
            match item {
                Item::Wire(id) => {
                    if let Some(i) = conn.wire_net.get(&global_id(uid, id)) {
                        return Some(conn.nets[*i].name.clone());
                    }
                }
                Item::Label(id) => {
                    if let Some(i) = conn.label_net.get(&global_id(uid, id)) {
                        return Some(conn.nets[*i].name.clone());
                    }
                }
                Item::Symbol(id) => {
                    let sym = s.symbol(id)?;
                    for (pin, p) in sym.pins() {
                        if p.manhattan(at) <= tol * 2 {
                            if let Some(n) = conn.net_of_pin(global_id(uid, id), &pin.number) {
                                return Some(n.name.clone());
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        None
    }
    /// Whether a point is somewhere a wire can end: a pin, a wire, a label, a junction,
    /// a sheet pin or a bus entry.
    fn connects_at(&self, at: Pt) -> bool {
        let s = self.sheet();
        s.connection_points().contains(&at)
            || s.wires
                .iter()
                .any(|w| cw_eda::geom::on_segment(at, w.a, w.b))
            || s.labels.iter().any(|l| l.pos == at)
    }
    fn finish_wire(&mut self) {
        let pts = std::mem::take(&mut self.ui.sch.wire);
        if pts.len() < 2 {
            return;
        }
        let bus = self.tool() == "bus";
        self.sch_edit();
        let sheet = self.sheet_mut();
        for pair in pts.windows(2) {
            if bus {
                sheet.add_bus(pair[0], pair[1]);
            } else {
                sheet.add_wire(pair[0], pair[1]);
            }
        }
        sheet.cleanup_junctions();
        self.ui.status = format!(
            "{} of {} segment(s) added",
            if bus { "Bus" } else { "Wire" },
            pts.len() - 1
        );
    }
    fn set_tool(&mut self, tool: &str) {
        self.ui.sch.tool = tool.to_owned();
        self.ui.sch.wire.clear();
        self.ui.sch.placing = None;
        self.ui.sch.sheet_start = None;
        self.ui.drag = None;
        if tool != "select" {
            self.ui.sch.selection.clear();
        }
        if self.session.sim.probing && tool != "probe" {
            self.session.sim.probing = false;
        }
        self.session.sim.tuning = false;
    }
    fn place_symbol(&mut self, at: Pt) {
        let Some((lib_id, xf)) = self.ui.sch.placing.take() else {
            return;
        };
        let Some((lib, local)) = self.session.find_symbol(&lib_id) else {
            self.ui.status = format!("{lib_id} is not in any library");
            return;
        };
        self.sch_edit();
        let id = self.sheet_mut().place_symbol(&lib, local, at, xf);
        if !self.ui.sch.no_auto_annotate {
            self.session.schematic.annotate(true, false);
        }
        self.sheet_mut().cleanup_junctions();
        let r = self
            .sheet()
            .symbol(id)
            .map(|s| s.reference().to_owned())
            .unwrap_or_default();
        self.ui.status = format!("Placed {r} ({lib_id})");
        self.ui.sch.selection = vec![Item::Symbol(id)];
    }
    fn probe(&mut self, at: Pt) -> Result<Vec<AppEffect>, String> {
        let net = self
            .net_at(at)
            .ok_or("Nothing to probe here: click a wire or pin")?;
        self.probe_net(&net)?;
        Ok(vec![])
    }
    /// The simulator's tune tool: the part clicked gets a tuner in the simulator.
    fn tune(&mut self, at: Pt) -> Result<Vec<AppEffect>, String> {
        let tol = self.hit_tolerance();
        let part = self
            .sheet()
            .hit(at, tol)
            .into_iter()
            .find_map(|item| match item {
                Item::Symbol(id) => self
                    .sheet()
                    .symbol(id)
                    .filter(|s| {
                        s.lib().is_some_and(|l| {
                            matches!(
                                l.spice,
                                cw_eda::symbols::Spice::Resistor
                                    | cw_eda::symbols::Spice::Capacitor
                                    | cw_eda::symbols::Spice::Inductor
                            )
                        })
                    })
                    .map(|s| (s.reference().to_owned(), s.value().to_owned())),
                _ => None,
            });
        let (reference, value) = part.ok_or("Nothing to tune here: click a part")?;
        self.add_tuner(&reference, &value)?;
        Ok(vec![])
    }
    fn open_label(&mut self, pos: Pt, kind: LabelKind) {
        self.ui.dialog = Some(Dialog::Label {
            pos,
            kind,
            shape: if kind == LabelKind::Local {
                PinType::Passive
            } else {
                PinType::Input
            },
            text: String::new(),
            edit: None,
        });
        self.ui.focus = Some("text".into());
    }

    pub(super) fn sch_pointer(
        &mut self,
        _window: u64,
        phase: PointerPhase,
        at: Pt,
    ) -> Result<Vec<AppEffect>, String> {
        let snapped = at.snap(GRID);
        self.ui.hover = Some(snapped);
        // KiCad spends the first click into the canvas on focusing it: the cursor stays
        // where it was until then.
        if self.ui.sch.focused {
            self.ui.sch.cursor = Some(snapped);
        } else if phase == PointerPhase::Up {
            self.ui.sch.focused = true;
        }
        if let Some(id) = self.ui.sch.label_attached {
            if let Some(l) = self.sheet_mut().labels.iter_mut().find(|l| l.id == id) {
                l.pos = snapped;
            }
            if phase == PointerPhase::Up {
                self.ui.sch.label_attached = None;
                self.sheet_mut().cleanup_junctions();
                self.ui.status = "Label placed".into();
            }
            return Ok(vec![]);
        }
        if self.session.sim.probing {
            return match phase {
                PointerPhase::Up => self.probe(at),
                _ => Ok(vec![]),
            };
        }
        if self.session.sim.tuning {
            return match phase {
                PointerPhase::Up => self.tune(at),
                _ => Ok(vec![]),
            };
        }
        match self.tool().to_owned().as_str() {
            "select" => match phase {
                PointerPhase::Down => {
                    let hits = self.sheet().hit(at, self.hit_tolerance());
                    match hits.first() {
                        Some(item) => {
                            if !self.ui.sch.selection.contains(item) {
                                self.ui.sch.selection = vec![*item];
                            }
                            self.ui.drag = Some(Drag::Move {
                                start: snapped,
                                at: snapped,
                            });
                        }
                        None => {
                            self.ui.sch.selection.clear();
                            self.ui.drag = Some(Drag::Box { start: at, at });
                        }
                    }
                    Ok(vec![])
                }
                PointerPhase::Move => {
                    match &mut self.ui.drag {
                        Some(Drag::Move { at: a, .. }) => *a = snapped,
                        Some(Drag::Box { at: a, .. }) => *a = at,
                        _ => {}
                    }
                    Ok(vec![])
                }
                PointerPhase::Up => {
                    match self.ui.drag.take() {
                        Some(Drag::Move { start, .. }) => {
                            let d = snapped.sub(start);
                            let items = self.selected();
                            if d != Pt::default() && !items.is_empty() {
                                self.sch_edit();
                                self.sheet_mut().move_items(&items, d, true);
                                self.ui.status = format!("Moved {} item(s)", items.len());
                            } else {
                                self.ui.status = describe_selection(self);
                            }
                        }
                        Some(Drag::Box { start, .. }) => {
                            let r = WRect::new(start, at);
                            if r.width() > self.hit_tolerance() || r.height() > self.hit_tolerance()
                            {
                                self.ui.sch.selection = self.sheet().inside(&r);
                            }
                            self.ui.status = describe_selection(self);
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
            "wire" | "bus" => {
                if phase != PointerPhase::Up {
                    return Ok(vec![]);
                }
                let p = snapped;
                match self.ui.sch.wire.last().copied() {
                    None => {
                        self.ui.sch.wire.push(p);
                        self.ui.status = format!(
                            "Click to add {} corners; click a pin, wire or entry, or double-click, to finish",
                            if self.tool() == "bus" { "bus" } else { "wire" }
                        );
                    }
                    Some(last) if last == p => {}
                    Some(last) => {
                        for (_, q) in ortho(last, p, self.ui.sch.vertical_first) {
                            self.ui.sch.wire.push(q);
                        }
                        // Landing on something connectable ends the wire, as in KiCad.
                        if self.connects_at(p) && Some(p) != self.ui.sch.wire.first().copied() {
                            self.finish_wire();
                        }
                    }
                }
                Ok(vec![])
            }
            "entry" => {
                if phase == PointerPhase::Up {
                    let size = ENTRY_DIRS[(self.ui.sch.entry_dir % 4) as usize];
                    self.sch_edit();
                    let id = self.sheet_mut().add_bus_entry(snapped, size);
                    self.ui.sch.selection = vec![Item::BusEntry(id)];
                    self.ui.status = "Bus entry added; R turns the next one".into();
                }
                Ok(vec![])
            }
            "symbol" | "power" => {
                if phase != PointerPhase::Up {
                    return Ok(vec![]);
                }
                if self.ui.sch.placing.is_some() {
                    self.place_symbol(snapped);
                } else {
                    self.open_chooser(self.tool() == "power");
                }
                Ok(vec![])
            }
            "label" | "global" | "hlabel" => {
                if phase == PointerPhase::Up {
                    let kind = match self.tool() {
                        "global" => LabelKind::Global,
                        "hlabel" => LabelKind::Hierarchical,
                        _ => LabelKind::Local,
                    };
                    if kind == LabelKind::Hierarchical && self.ui.sch.path.is_empty() {
                        return Err(
                            "hierarchical labels belong in a sub-sheet: enter one first".into()
                        );
                    }
                    self.open_label(snapped, kind);
                }
                Ok(vec![])
            }
            "noconnect" | "junction" => {
                if phase == PointerPhase::Up {
                    self.sch_edit();
                    if self.tool() == "noconnect" {
                        self.sheet_mut().add_no_connect(snapped);
                    } else {
                        self.sheet_mut().add_junction(snapped);
                    }
                }
                Ok(vec![])
            }
            "sheet" => {
                if phase != PointerPhase::Up {
                    return Ok(vec![]);
                }
                match self.ui.sch.sheet_start {
                    None => {
                        self.ui.sch.sheet_start = Some(snapped);
                        self.ui.status = "Click the opposite corner of the sheet".into();
                    }
                    Some(a) => {
                        let r = WRect::new(a, snapped);
                        if r.width() < 500 || r.height() < 300 {
                            return Err("a sheet needs at least 500 × 300 mils".into());
                        }
                        self.ui.sch.sheet_start = None;
                        let n = self.session.schematic.sheet_files().len() + 1;
                        let project = self
                            .session
                            .project
                            .as_ref()
                            .map(|p| p.name.clone())
                            .unwrap_or_else(|| "untitled".into());
                        self.ui.dialog = Some(Dialog::SheetProperties {
                            edit: None,
                            pos: r.min,
                            size: Pt::new(r.width(), r.height()),
                            fields: vec![
                                ("Sheet name".into(), format!("Sheet{n}")),
                                ("Sheet file".into(), format!("{project}-sheet{n}.kicad_sch")),
                            ],
                            error: String::new(),
                        });
                        self.ui.focus = Some("Sheet name".into());
                    }
                }
                Ok(vec![])
            }
            "sheetpin" => {
                if phase != PointerPhase::Up {
                    return Ok(vec![]);
                }
                let tol = self.hit_tolerance();
                let sheet = self
                    .sheet()
                    .sheets
                    .iter()
                    .find(|s| s.rect().inflate(tol).contains(at))
                    .ok_or("click on the edge of a sheet to add a pin")?;
                let pos = sheet.edge_point(at);
                // KiCad offers the sheet's hierarchical labels that have no pin yet.
                let unplaced = sheet
                    .contents
                    .labels
                    .iter()
                    .filter(|l| l.kind == LabelKind::Hierarchical)
                    .find(|l| !sheet.pins.iter().any(|p| p.name == l.text));
                let (name, shape) = unplaced
                    .map(|l| (l.text.clone(), l.shape))
                    .unwrap_or((String::new(), PinType::Input));
                let id = sheet.id;
                self.ui.dialog = Some(Dialog::SheetPin {
                    sheet: id,
                    pos,
                    shape,
                    fields: vec![("Name".into(), name)],
                    error: String::new(),
                });
                self.ui.focus = Some("Name".into());
                Ok(vec![])
            }
            other => Err(format!("unknown schematic tool {other}")),
        }
    }
    pub(super) fn sch_activate(&mut self, _window: u64) -> Result<Vec<AppEffect>, String> {
        match self.tool() {
            "wire" | "bus" => {
                self.finish_wire();
                Ok(vec![])
            }
            _ => {
                let sel = self.selected();
                match sel.as_slice() {
                    [Item::Symbol(id)] => self.open_properties(*id),
                    // Double-clicking a sheet opens it, as in KiCad.
                    [Item::Sheet(id)] => self.enter_sheet(*id),
                    [Item::Label(id)] => {
                        let l = self
                            .sheet()
                            .labels
                            .iter()
                            .find(|l| l.id == *id)
                            .ok_or("label not found")?;
                        self.ui.dialog = Some(Dialog::Label {
                            pos: l.pos,
                            kind: l.kind,
                            shape: l.shape,
                            text: l.text.clone(),
                            edit: Some(l.id),
                        });
                        self.ui.focus = Some("text".into());
                        Ok(vec![])
                    }
                    _ => Ok(vec![]),
                }
            }
        }
    }
    fn enter_sheet(&mut self, id: u64) -> Result<Vec<AppEffect>, String> {
        let name = self
            .sheet()
            .sheet(id)
            .map(|s| s.name.clone())
            .ok_or("sheet not found")?;
        self.ui.sch.path.push(id);
        self.ui.sch.selection.clear();
        self.ui.sch.wire.clear();
        self.ui.view.fit = true;
        self.ui.status = format!("Sheet {}", self.sheet_path_name());
        let _ = name;
        Ok(vec![])
    }
    fn open_chooser(&mut self, power: bool) {
        self.ui.dialog = Some(Dialog::Chooser {
            power,
            filter: String::new(),
            selected: None,
            collapsed: vec![],
        });
        self.ui.focus = Some("filter".into());
    }
    fn open_properties(&mut self, id: u64) -> Result<Vec<AppEffect>, String> {
        let s = self.sheet().symbol(id).ok_or("symbol not found")?;
        self.ui.dialog = Some(Dialog::SymbolProperties {
            id,
            fields: s
                .fields
                .iter()
                .map(|f| (f.name.clone(), f.value.clone()))
                .collect(),
            exclude_sim: s.exclude_from_sim,
            on_board: s.on_board,
            in_bom: s.in_bom,
            dnp: s.dnp,
            unit: s.unit,
            error: String::new(),
            tab: 0,
            angle: s.xf.decompose().0,
            mirror: s.xf.decompose().1,
        });
        // KiCad 7 opens it with the grid's cursor on the Reference row and no cell
        // editor open: a field is edited once its cell is clicked.
        self.ui.focus = None;
        Ok(vec![])
    }
    fn open_sheet_properties(&mut self, id: u64) -> Result<Vec<AppEffect>, String> {
        let s = self.sheet().sheet(id).ok_or("sheet not found")?;
        self.ui.dialog = Some(Dialog::SheetProperties {
            edit: Some(id),
            pos: s.pos,
            size: s.size,
            fields: vec![
                ("Sheet name".into(), s.name.clone()),
                ("Sheet file".into(), s.file.clone()),
            ],
            error: String::new(),
        });
        self.ui.focus = Some("Sheet name".into());
        Ok(vec![])
    }
    fn transform_selection(&mut self, op: Xf) -> Result<Vec<AppEffect>, String> {
        if let Some((_, xf)) = &mut self.ui.sch.placing {
            *xf = xf.then(op);
            return Ok(vec![]);
        }
        if self.tool() == "entry" && op == Xf::ROT_CCW {
            self.ui.sch.entry_dir = (self.ui.sch.entry_dir + 1) % 4;
            return Ok(vec![]);
        }
        let sel = self.selected();
        if sel.is_empty() {
            return Err("select a symbol or label first".into());
        }
        self.sch_edit();
        let sheet = self.sheet_mut();
        sheet.transform(&sel, op);
        sheet.cleanup_junctions();
        Ok(vec![])
    }
    fn zoom(&mut self, dir: &str, args: &[&str]) -> Result<Vec<AppEffect>, String> {
        let (cw, ch) = match (
            args.get(3).and_then(|v| v.parse().ok()),
            args.get(4).and_then(|v| v.parse().ok()),
        ) {
            (Some(w), Some(h)) => (w, h),
            _ if self.ui.canvas.0 > 0 => self.ui.canvas,
            _ => (900, 600),
        };
        self.ui.canvas = (cw, ch);
        let mut v = View::from_args(args).unwrap_or_else(|| self.sch_view(cw, ch));
        match dir {
            "fit" => {
                self.ui.view = View { fit: true, ..v };
                return Ok(vec![]);
            }
            "objects" => {
                // Zoom to fit what is drawn, not the whole sheet.
                let s = self.sheet();
                let mut r: Option<WRect> = None;
                let mut add = |b: WRect| r = Some(r.map_or(b, |x| x.union(&b)));
                for sym in &s.symbols {
                    add(sym.bounds());
                }
                for w in &s.wires {
                    add(WRect::new(w.a, w.b));
                }
                for l in &s.labels {
                    add(WRect::around(l.pos, 100, 100));
                }
                for sh in &s.sheets {
                    add(sh.rect());
                }
                let r = r.ok_or("the sheet is empty")?.inflate(200);
                self.ui.view = View::fitted(r.min, r.max, cw, ch);
                return Ok(vec![]);
            }
            "in" | "out" => {
                // To KiCad's next preset. A toolbar button keeps the screen's centre where
                // it is; a hotkey centres the view on KiCad's cursor (and warps the
                // pointer there), as KiCad's "centre and warp cursor on zoom" does.
                let zoom = preset_step(v.zoom, dir == "in").clamp(MIN_ZOOM, MAX_ZOOM);
                let centre = if args.len() >= 3 {
                    v.world(cw as i32 / 2, ch as i32 / 2)
                } else {
                    self.ui.sch.cursor.unwrap_or_default()
                };
                v = View { zoom, ..v }.centred(centre, cw, ch);
                if args.len() < 3 {
                    self.ui.hover = Some(centre);
                }
            }
            other => return Err(format!("unknown zoom {other}")),
        }
        self.ui.view = v;
        Ok(vec![])
    }
    pub(super) fn sch_command(
        &mut self,
        window: u64,
        rest: &str,
    ) -> Result<Vec<AppEffect>, String> {
        let parts: Vec<&str> = rest.split(':').collect();
        match parts[0] {
            "save" => self.save_schematic(window),
            "undo" => {
                if !self.session.sch_history.undo(&mut self.session.schematic) {
                    return Err("nothing to undo".into());
                }
                self.session.sch_dirty = true;
                self.ui.status = "Undo".into();
                Ok(vec![])
            }
            "redo" => {
                if !self.session.sch_history.redo(&mut self.session.schematic) {
                    return Err("nothing to redo".into());
                }
                self.session.sch_dirty = true;
                self.ui.status = "Redo".into();
                Ok(vec![])
            }
            "zoom" => self.zoom(
                parts.get(1).copied().unwrap_or(""),
                &parts[2.min(parts.len())..],
            ),
            "rotate" => self.transform_selection(Xf::ROT_CCW),
            "mirror-x" => self.transform_selection(Xf::MIRROR_X),
            "mirror-y" => self.transform_selection(Xf::MIRROR_Y),
            "delete" => {
                let sel = self.selected();
                if sel.is_empty() {
                    return Err("nothing is selected".into());
                }
                self.sch_edit();
                let n = self.sheet_mut().delete(&sel);
                self.ui.sch.selection.clear();
                self.ui.status = format!("Deleted {n} item(s)");
                Ok(vec![])
            }
            "properties" => match self.selected().as_slice() {
                [Item::Symbol(id)] => self.open_properties(*id),
                [Item::Sheet(id)] => self.open_sheet_properties(*id),
                _ => Err("select one symbol or sheet to edit its properties".into()),
            },
            "tool" => {
                let tool = parts.get(1).copied().unwrap_or("select");
                if !matches!(
                    tool,
                    "select"
                        | "symbol"
                        | "power"
                        | "wire"
                        | "bus"
                        | "entry"
                        | "label"
                        | "global"
                        | "hlabel"
                        | "noconnect"
                        | "junction"
                        | "sheet"
                        | "sheetpin"
                ) {
                    return Err(format!("unknown tool {tool}"));
                }
                if tool == "hlabel" && self.ui.sch.path.is_empty() {
                    return Err("hierarchical labels belong in a sub-sheet: enter one first".into());
                }
                if tool == "sheetpin" && self.sheet().sheets.is_empty() {
                    return Err("this sheet has no sheet symbols to add pins to".into());
                }
                self.set_tool(tool);
                if matches!(tool, "symbol" | "power") {
                    self.open_chooser(tool == "power");
                }
                // KiCad 7 primes its label tools on activation (TwoClickPlace): Label
                // Properties opens at once for a label at the cursor, from the menu, the
                // tool bar or the hot key alike, and the label rides on the pointer once
                // it is accepted, until a click puts it down.
                if let Some(kind) = match tool {
                    "label" => Some(LabelKind::Local),
                    "global" => Some(LabelKind::Global),
                    "hlabel" => Some(LabelKind::Hierarchical),
                    _ => None,
                } {
                    let at = self
                        .ui
                        .sch
                        .cursor
                        .or(self.ui.hover)
                        .unwrap_or_default()
                        .snap(GRID);
                    self.open_label(at, kind);
                }
                Ok(vec![])
            }
            "enter" => {
                let id = match parts.get(1).and_then(|v| v.parse().ok()) {
                    Some(id) => id,
                    None => match self.selected().as_slice() {
                        [Item::Sheet(id)] => *id,
                        _ => return Err("select a sheet to enter it".into()),
                    },
                };
                self.enter_sheet(id)
            }
            "leave" => {
                if self.ui.sch.path.pop().is_none() {
                    return Err("this is the root sheet".into());
                }
                self.ui.sch.selection.clear();
                self.ui.sch.wire.clear();
                self.ui.view.fit = true;
                self.ui.status = format!("Sheet {}", self.sheet_path_name());
                Ok(vec![])
            }
            "goto" => {
                let i: usize = parts
                    .get(1)
                    .and_then(|v| v.parse().ok())
                    .ok_or("bad sheet")?;
                let path = self
                    .session
                    .schematic
                    .sheets_flat()
                    .get(i)
                    .map(|x| x.1.clone())
                    .ok_or("sheet not found")?;
                self.ui.sch.path = path;
                self.ui.sch.selection.clear();
                self.ui.sch.wire.clear();
                self.ui.view.fit = true;
                self.ui.status = format!("Sheet {}", self.sheet_path_name());
                Ok(vec![])
            }
            "units" => {
                self.ui.sch.units = (self.ui.sch.units + 1) % 3;
                Ok(vec![])
            }
            // View ▸ Units: 0 millimetres, 1 mils, 2 inches.
            "unit" => {
                let u: u8 = parts
                    .get(1)
                    .and_then(|u| u.parse().ok())
                    .ok_or("bad unit")?;
                if u > 2 {
                    return Err("bad unit".into());
                }
                self.ui.sch.units = u;
                Ok(vec![])
            }
            "grid" => {
                self.ui.sch.grid_hidden = !self.ui.sch.grid_hidden;
                Ok(vec![])
            }
            "posture" => {
                self.ui.sch.vertical_first = !self.ui.sch.vertical_first;
                Ok(vec![])
            }
            "auto-annotate" => {
                self.ui.sch.no_auto_annotate = !self.ui.sch.no_auto_annotate;
                Ok(vec![])
            }
            "annotate" => {
                self.ui.dialog = Some(Dialog::Annotate {
                    by_x: true,
                    reset: false,
                    log: vec![],
                });
                Ok(vec![])
            }
            "erc" => {
                self.ui.dialog = Some(Dialog::Erc {
                    selected: None,
                    tab: 0,
                    hide: 0,
                });
                Ok(vec![])
            }
            "netlist" => {
                self.ui.dialog = Some(Dialog::Netlist {
                    spice: false,
                    log: vec![],
                });
                Ok(vec![])
            }
            "bom" => {
                self.ui.dialog = Some(Dialog::Bom { log: vec![] });
                Ok(vec![])
            }
            "update-pcb" => self.launch_frame(window, "pcb-update"),
            "pcb" => self.launch_frame(window, "pcb"),
            "simulator" => self.launch_frame(window, "sim"),
            "symed" => self.launch_frame(window, "symed"),
            "fped" => self.launch_frame(window, "fped"),
            other => Err(format!("unknown schematic command {other}")),
        }
    }
    pub(super) fn sch_key(&mut self, window: u64, key: &str) -> Result<Vec<AppEffect>, String> {
        let command = match key {
            "r" | "R" => "rotate",
            "x" | "X" => "mirror-y",
            "y" | "Y" => "mirror-x",
            "Delete" | "Backspace" => "delete",
            "e" | "E" => "properties",
            "Ctrl+z" | "Meta+z" => "undo",
            "Ctrl+y" | "Ctrl+Shift+z" | "Meta+Shift+z" => "redo",
            "w" | "W" => "tool:wire",
            "b" | "B" => "tool:bus",
            "z" | "Z" => "tool:entry",
            "a" | "A" => "tool:symbol",
            "p" | "P" => "tool:power",
            "l" | "L" => "tool:label",
            "Ctrl+l" | "Meta+l" => "tool:global",
            "h" | "H" => "tool:hlabel",
            "s" | "S" => "tool:sheet",
            "q" | "Q" => "tool:noconnect",
            "j" | "J" => "tool:junction",
            "Alt+Backspace" => "leave",
            "/" => "posture",
            "Home" => "zoom:fit",
            "Ctrl+Home" | "Meta+Home" => "zoom:objects",
            "F1" | "+" | "=" => "zoom:in",
            "F2" | "-" => "zoom:out",
            "End" | "Enter" if matches!(self.tool(), "wire" | "bus") => {
                self.finish_wire();
                return Ok(vec![]);
            }
            "Escape" => {
                if self.session.sim.probing {
                    self.session.sim.probing = false;
                    self.ui.status = "Probe tool ended".into();
                } else if self.session.sim.tuning {
                    self.session.sim.tuning = false;
                    self.ui.status = "Tune tool ended".into();
                } else if let Some(id) = self.ui.sch.label_attached.take() {
                    // Escape takes back the label still riding on the pointer.
                    self.sheet_mut().labels.retain(|l| l.id != id);
                    self.ui.sch.selection.clear();
                } else if !self.ui.sch.wire.is_empty()
                    || self.ui.sch.placing.is_some()
                    || self.ui.sch.sheet_start.is_some()
                {
                    self.ui.sch.wire.clear();
                    self.ui.sch.placing = None;
                    self.ui.sch.sheet_start = None;
                } else if self.tool() != "select" {
                    self.set_tool("select");
                } else {
                    self.ui.sch.selection.clear();
                }
                return Ok(vec![]);
            }
            other => return Err(format!("unsupported schematic key {other}")),
        };
        self.sch_command(window, command)
    }

    /// The symbol chooser's list: each library with the symbols the filter keeps, the
    /// project's own libraries first, as KiCad lists them.
    fn chooser_libs(&self, power: bool, filter: &str) -> Vec<(String, Vec<&symbols::LibSymbol>)> {
        let needle = filter.to_ascii_lowercase();
        let keep = |s: &&symbols::LibSymbol| {
            s.power == power
                && (needle.is_empty()
                    || s.lib_id.to_ascii_lowercase().contains(&needle)
                    || s.description.to_ascii_lowercase().contains(&needle)
                    || s.keywords.to_ascii_lowercase().contains(&needle))
        };
        let mut libs: Vec<(String, Vec<&symbols::LibSymbol>)> = self
            .session
            .sym_libs
            .iter()
            .map(|l| (l.name.clone(), l.symbols.iter().filter(keep).collect()))
            .collect();
        for lib in symbols::libraries() {
            libs.push((
                lib.to_owned(),
                symbols::library()
                    .iter()
                    .filter(|s| s.library() == lib)
                    .filter(keep)
                    .collect(),
            ));
        }
        libs.retain(|(_, items)| !items.is_empty());
        libs
    }
    /// The chooser's selection: the symbol picked or, until one is, the first the filter
    /// keeps, which KiCad selects as the filter is typed.
    fn chooser_choice(&self, power: bool, filter: &str, selected: Option<&str>) -> Option<String> {
        selected.map(str::to_owned).or_else(|| {
            self.chooser_libs(power, filter)
                .first()
                .and_then(|(_, items)| items.first())
                .map(|s| s.lib_id.clone())
        })
    }
    /// The chooser's title, with the count of what it lists as KiCad gives it.
    fn chooser_title(&self, power: bool) -> String {
        let n: usize = self
            .chooser_libs(power, "")
            .iter()
            .map(|(_, items)| items.len())
            .sum();
        let what = if power {
            "Choose Power Symbol"
        } else {
            "Choose Symbol"
        };
        format!("{what} ({n} items loaded)")
    }

    pub(super) fn sch_dialog(
        &mut self,
        window: u64,
        rest: &str,
        clock_us: u64,
    ) -> Result<Vec<AppEffect>, String> {
        let dialog = self.ui.dialog.clone().ok_or("no dialog is open")?;
        let (cmd, arg) = rest.split_once(':').unwrap_or((rest, ""));
        match dialog {
            Dialog::Chooser {
                power,
                filter,
                selected,
                mut collapsed,
            } => match cmd {
                // A row's name cell and its description cell pick the same symbol.
                "pick" | "pickdesc" => {
                    let arg = arg.strip_suffix(":recent").unwrap_or(arg);
                    let (lib, _) = self
                        .session
                        .find_symbol(arg)
                        .ok_or("symbol not in the library")?;
                    if lib.power != power && power {
                        return Err("choose a power symbol".into());
                    }
                    self.ui.dialog = Some(Dialog::Chooser {
                        power,
                        filter,
                        selected: Some(arg.to_owned()),
                        collapsed,
                    });
                    Ok(vec![])
                }
                // The column headers sort nothing here; the options are listed as KiCad sets them.
                "sort" => Ok(vec![]),
                "option" | "browser" => Err(w::NOT_SIMULATED.into()),
                "lib" => {
                    let arg = arg.strip_suffix(":desc").unwrap_or(arg);
                    if let Some(i) = collapsed.iter().position(|c| c == arg) {
                        collapsed.remove(i);
                    } else {
                        collapsed.push(arg.to_owned());
                    }
                    self.ui.dialog = Some(Dialog::Chooser {
                        power,
                        filter,
                        selected,
                        collapsed,
                    });
                    Ok(vec![])
                }
                "ok" => {
                    let lib_id = self
                        .chooser_choice(power, &filter, selected.as_deref())
                        .ok_or("no symbol matches the filter")?;
                    self.close_dialog();
                    self.ui.sch.tool = if power {
                        "power".into()
                    } else {
                        "symbol".into()
                    };
                    self.ui.chooser_history.retain(|h| *h != lib_id);
                    self.ui.chooser_history.insert(0, lib_id.clone());
                    self.ui.sch.placing = Some((lib_id.clone(), Xf::IDENTITY));
                    self.ui.status = format!("Click to place {lib_id}; R rotates, X/Y mirror");
                    Ok(vec![])
                }
                other => Err(format!("unknown chooser command {other}")),
            },
            Dialog::SymbolProperties {
                id,
                mut fields,
                mut exclude_sim,
                mut on_board,
                mut in_bom,
                mut dnp,
                mut unit,
                mut tab,
                mut angle,
                mut mirror,
                ..
            } => match cmd {
                // What KiCad does here that this simulation does not.
                "update-lib" | "change" | "model" | "demorgan" | "pin-numbers" | "pin-names" => {
                    Err(format!("this is {}", w::NOT_SIMULATED))
                }
                // Edit Symbol and Edit Library Symbol leave the dialog for the Symbol Editor.
                "edit" | "edit-lib" => {
                    self.close_dialog();
                    self.launch_frame(window, "symed")
                }
                "toggle" | "footprint" | "unit" | "tab" | "angle" | "mirror" => {
                    match (cmd, arg) {
                        ("tab", t) => {
                            tab = t.parse().map_err(|_| "bad tab")?;
                            if tab > 1 {
                                return Err("the dialog has two tabs".into());
                            }
                        }
                        // Angle and Mirror cycle through KiCad's choices.
                        ("angle", _) => angle = (angle + 90) % 360,
                        ("mirror", _) => {
                            mirror = match mirror {
                                None => Some('x'),
                                Some('x') => Some('y'),
                                _ => None,
                            }
                        }
                        ("toggle", "exclude_sim") => exclude_sim = !exclude_sim,
                        ("toggle", "on_board") => on_board = !on_board,
                        ("toggle", "in_bom") => in_bom = !in_bom,
                        ("toggle", "dnp") => dnp = !dnp,
                        ("toggle", other) => return Err(format!("unknown option {other}")),
                        ("footprint", fp) => {
                            if !fp.is_empty() && self.session.find_footprint(fp).is_none() {
                                return Err("footprint not in any library".into());
                            }
                            if let Some(f) = fields.iter_mut().find(|(k, _)| k == "Footprint") {
                                f.1 = fp.to_owned();
                            }
                        }
                        (_, n) => {
                            let units = self
                                .sheet()
                                .symbol(id)
                                .and_then(|s| s.lib())
                                .map_or(1, |l| l.units);
                            let n: u32 = n.parse().map_err(|_| "bad unit")?;
                            if n == 0 || n > units {
                                return Err(format!("the part has {units} unit(s)"));
                            }
                            unit = n;
                        }
                    }
                    self.ui.dialog = Some(Dialog::SymbolProperties {
                        id,
                        fields,
                        exclude_sim,
                        on_board,
                        in_bom,
                        dnp,
                        unit,
                        error: String::new(),
                        tab,
                        angle,
                        mirror,
                    });
                    Ok(vec![])
                }
                "ok" => {
                    let reference = fields
                        .iter()
                        .find(|(k, _)| k == "Reference")
                        .map(|(_, v)| v.trim().to_owned())
                        .unwrap_or_default();
                    let spice = self
                        .sheet()
                        .symbol(id)
                        .and_then(|s| s.lib())
                        .map(|l| l.spice);
                    let params = fields
                        .iter()
                        .find(|(k, _)| k == "Sim.Params")
                        .map(|(_, v)| v.trim().to_owned())
                        .unwrap_or_default();
                    let error = if reference.is_empty() {
                        Some("A reference designator is required.".to_owned())
                    } else if reference.contains(char::is_whitespace) {
                        Some("Reference designators cannot contain spaces.".to_owned())
                    } else {
                        spice.and_then(|s| check_model(s, &params).err())
                    };
                    if let Some(e) = error {
                        self.ui.dialog = Some(Dialog::SymbolProperties {
                            id,
                            fields,
                            exclude_sim,
                            on_board,
                            in_bom,
                            dnp,
                            unit,
                            error: e,
                            tab,
                            angle,
                            mirror,
                        });
                        return Ok(vec![]);
                    }
                    self.sch_edit();
                    let s = self.sheet_mut().symbol_mut(id).ok_or("symbol not found")?;
                    for (k, v) in &fields {
                        s.set_field(k, v.trim());
                    }
                    s.exclude_from_sim = exclude_sim;
                    s.on_board = on_board;
                    s.in_bom = in_bom;
                    s.dnp = dnp;
                    s.unit = unit.max(1);
                    let xf = Xf::compose(angle as i64, mirror);
                    if xf != s.xf {
                        s.xf = xf;
                    }
                    self.sheet_mut().cleanup_junctions();
                    self.ui.status = format!("{reference} updated");
                    self.close_dialog();
                    Ok(vec![])
                }
                other => Err(format!("unknown properties command {other}")),
            },
            Dialog::Label {
                pos,
                kind,
                mut shape,
                text,
                edit,
            } => match cmd {
                "shape" => {
                    shape = parse_shape(arg).ok_or("unknown shape")?;
                    self.ui.dialog = Some(Dialog::Label {
                        pos,
                        kind,
                        shape,
                        text,
                        edit,
                    });
                    Ok(vec![])
                }
                "ok" => {
                    let text = text.trim().to_owned();
                    if text.is_empty() {
                        return Err("a label needs text".into());
                    }
                    if text.contains('[') && cw_eda::schematic::bus_members(&text).is_none() {
                        return Err(format!(
                            "'{text}' is not a bus name: write a vector as NAME[0..7]"
                        ));
                    }
                    self.sch_edit();
                    match edit {
                        Some(id) => {
                            if let Some(l) = self.sheet_mut().labels.iter_mut().find(|l| l.id == id)
                            {
                                l.text = text;
                                l.shape = shape;
                            }
                        }
                        None => {
                            let sheet = self.sheet_mut();
                            let id = sheet.add_label(pos, &text, kind);
                            if let Some(l) = sheet.labels.iter_mut().find(|l| l.id == id) {
                                l.shape = shape;
                            }
                            self.ui.sch.selection = vec![Item::Label(id)];
                            // KiCad 7 hands the new label to the pointer; a click puts
                            // it down.
                            self.ui.sch.label_attached = Some(id);
                            self.ui.status = "Click to place the label".into();
                        }
                    }
                    self.close_dialog();
                    Ok(vec![])
                }
                other => Err(format!("unknown label command {other}")),
            },
            Dialog::SheetProperties {
                edit,
                pos,
                size,
                fields,
                ..
            } => match cmd {
                "ok" => {
                    let d = self.ui.dialog.clone().expect("open");
                    let name = d.value("Sheet name");
                    let mut file = d.value("Sheet file");
                    if !file.is_empty() && !file.ends_with(".kicad_sch") {
                        file.push_str(".kicad_sch");
                    }
                    let taken = self
                        .session
                        .schematic
                        .sheet_files()
                        .iter()
                        .filter(|f| **f == file)
                        .count();
                    let own = edit
                        .and_then(|id| self.sheet().sheet(id))
                        .map(|s| s.file == file)
                        .unwrap_or(false);
                    let project_file = self
                        .session
                        .project
                        .as_ref()
                        .map(|p| format!("{}.kicad_sch", p.name))
                        .unwrap_or_default();
                    let error = if name.is_empty() {
                        Some("A sheet needs a name.".to_owned())
                    } else if name.contains('/') {
                        Some("A sheet name cannot contain '/'.".to_owned())
                    } else if file.is_empty() || file.contains('/') {
                        Some("A sheet file is a file name in the project folder.".to_owned())
                    } else if file == project_file || (taken > 0 && !own) {
                        Some(format!(
                            "{file} is already used by another sheet; reusing a sheet in several places is not supported here"
                        ))
                    } else if self
                        .sheet()
                        .sheets
                        .iter()
                        .any(|s| s.name == name && Some(s.id) != edit)
                    {
                        Some(format!("A sheet named '{name}' is already on this sheet."))
                    } else {
                        None
                    };
                    if let Some(e) = error {
                        self.ui.dialog = Some(Dialog::SheetProperties {
                            edit,
                            pos,
                            size,
                            fields,
                            error: e,
                        });
                        return Ok(vec![]);
                    }
                    self.sch_edit();
                    match edit {
                        Some(id) => {
                            let s = self.sheet_mut().sheet_mut(id).ok_or("sheet not found")?;
                            s.name = name.clone();
                            s.file = file;
                        }
                        None => {
                            let id = self.sheet_mut().add_sheet(pos, size, &name, &file)?;
                            self.ui.sch.selection = vec![Item::Sheet(id)];
                        }
                    }
                    self.ui.status = format!("Sheet {name} ready; double-click it to open it");
                    self.close_dialog();
                    Ok(vec![])
                }
                other => Err(format!("unknown sheet command {other}")),
            },
            Dialog::SheetPin {
                sheet,
                pos,
                mut shape,
                fields,
                ..
            } => match cmd {
                "shape" => {
                    shape = parse_shape(arg).ok_or("unknown shape")?;
                    self.ui.dialog = Some(Dialog::SheetPin {
                        sheet,
                        pos,
                        shape,
                        fields,
                        error: String::new(),
                    });
                    Ok(vec![])
                }
                "ok" => {
                    let name = self
                        .ui
                        .dialog
                        .as_ref()
                        .map(|d| d.value("Name"))
                        .unwrap_or_default();
                    let s = self.sheet().sheet(sheet).ok_or("sheet not found")?;
                    let error = if name.is_empty() {
                        Some("A sheet pin needs a name.".to_owned())
                    } else if s.pins.iter().any(|p| p.name == name) {
                        Some(format!("The sheet already has a pin {name}."))
                    } else if s.pins.iter().any(|p| p.pos == pos) {
                        Some("Another pin is already there.".to_owned())
                    } else if name.contains('[') && cw_eda::schematic::bus_members(&name).is_none()
                    {
                        Some(format!(
                            "'{name}' is not a bus name: write a vector as NAME[0..7]"
                        ))
                    } else {
                        None
                    };
                    if let Some(e) = error {
                        self.ui.dialog = Some(Dialog::SheetPin {
                            sheet,
                            pos,
                            shape,
                            fields,
                            error: e,
                        });
                        return Ok(vec![]);
                    }
                    self.sch_edit();
                    let s = self.sheet_mut().sheet_mut(sheet).ok_or("sheet not found")?;
                    s.pins.push(SheetPin {
                        name: name.clone(),
                        shape,
                        pos,
                    });
                    self.sheet_mut().cleanup_junctions();
                    self.ui.status = format!("Sheet pin {name} added");
                    self.close_dialog();
                    Ok(vec![])
                }
                other => Err(format!("unknown sheet pin command {other}")),
            },
            Dialog::Annotate {
                by_x,
                reset,
                mut log,
            } => match cmd {
                "order" => {
                    self.ui.dialog = Some(Dialog::Annotate {
                        by_x: arg == "x",
                        reset,
                        log,
                    });
                    Ok(vec![])
                }
                "scope" => {
                    self.ui.dialog = Some(Dialog::Annotate {
                        by_x,
                        reset: arg == "reset",
                        log,
                    });
                    Ok(vec![])
                }
                "run" => {
                    self.sch_edit();
                    let changes = self.session.schematic.annotate(by_x, reset);
                    log.clear();
                    if changes.is_empty() {
                        log.push("No symbols needed annotation.".into());
                    }
                    for (old, new) in &changes {
                        log.push(format!("Annotated {old} as {new}."));
                    }
                    log.push("Annotation complete.".into());
                    self.ui.dialog = Some(Dialog::Annotate { by_x, reset, log });
                    Ok(vec![])
                }
                "clear" => {
                    self.sch_edit();
                    self.session.schematic.clear_annotation();
                    self.ui.dialog = Some(Dialog::Annotate {
                        by_x,
                        reset,
                        log: vec!["Annotation cleared.".into()],
                    });
                    Ok(vec![])
                }
                "ok" => {
                    self.close_dialog();
                    Ok(vec![])
                }
                other => Err(format!("unknown annotate command {other}")),
            },
            Dialog::Erc {
                tab,
                hide,
                selected,
            } => match cmd {
                "tab" => {
                    let t: u8 = arg.parse().map_err(|_| "bad tab")?;
                    if t > 1 {
                        return Err("the checker has two tabs".into());
                    }
                    self.ui.dialog = Some(Dialog::Erc {
                        selected,
                        tab: t,
                        hide,
                    });
                    Ok(vec![])
                }
                // The Show check boxes: which severities the list shows.
                "show" => {
                    let hide = match arg {
                        "all" => 0,
                        "errors" => hide ^ 1,
                        "warnings" => hide ^ 2,
                        _ => return Err("no such severity".into()),
                    };
                    self.ui.dialog = Some(Dialog::Erc {
                        selected: None,
                        tab,
                        hide,
                    });
                    Ok(vec![])
                }
                "exclusions" => Err("this simulation records no ERC exclusions".into()),
                "save" => Err(format!("saving the report is {}", w::NOT_SIMULATED)),
                "delete" => {
                    let i = selected.ok_or("select a violation first")?;
                    if let Some(v) = self.session.erc.as_mut() {
                        if i < v.len() {
                            v.remove(i);
                        }
                    }
                    self.ui.dialog = Some(Dialog::Erc {
                        selected: None,
                        tab,
                        hide,
                    });
                    Ok(vec![])
                }
                "run" => {
                    let v = erc::check(&self.session.schematic);
                    self.ui.status = format!(
                        "ERC: {} errors, {} warnings",
                        v.iter()
                            .filter(|x| x.severity == erc::Severity::Error)
                            .count(),
                        v.iter()
                            .filter(|x| x.severity == erc::Severity::Warning)
                            .count()
                    );
                    self.session.erc = Some(v);
                    self.ui.dialog = Some(Dialog::Erc {
                        selected: None,
                        tab: 0,
                        hide,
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
                    let v = self
                        .session
                        .erc
                        .as_ref()
                        .and_then(|v| v.get(i))
                        .cloned()
                        .ok_or("violation not found")?;
                    // Go to the marker's sheet and centre the view on it.
                    if let Some((_, path, _, _)) = self
                        .session
                        .schematic
                        .sheets_flat()
                        .into_iter()
                        .find(|x| x.0 == v.sheet)
                    {
                        self.ui.sch.path = path;
                    }
                    let (cw, ch) = if self.ui.canvas.0 > 0 {
                        self.ui.canvas
                    } else {
                        (900, 600)
                    };
                    let mut view = self.sch_view(cw, ch);
                    view.x0 = v.pos.x - (cw as i64 * 1000 / 2 / view.zoom.max(1));
                    view.y0 = v.pos.y - (ch as i64 * 1000 / 2 / view.zoom.max(1));
                    view.fit = false;
                    self.ui.view = view;
                    self.ui.dialog = Some(Dialog::Erc {
                        selected: Some(i),
                        tab,
                        hide,
                    });
                    Ok(vec![])
                }
                "clear" => {
                    self.session.erc = None;
                    self.ui.dialog = Some(Dialog::Erc {
                        selected: None,
                        tab,
                        hide,
                    });
                    Ok(vec![])
                }
                "ok" => {
                    self.close_dialog();
                    Ok(vec![])
                }
                other => Err(format!("unknown ERC command {other}")),
            },
            Dialog::Netlist { spice, log } => match cmd {
                "format" => {
                    // The notebook's tabs: 0 is KiCad, 1 is Spice.
                    self.ui.dialog = Some(Dialog::Netlist {
                        spice: arg == "1" || arg == "spice",
                        log,
                    });
                    Ok(vec![])
                }
                // KiCad 7 asks where to write it: a GTK file chooser, `Save Netlist File`,
                // in the project's folder with the project's name.
                "export" | "ok" => {
                    let project = self.session.project.clone().ok_or("No project is open")?;
                    let file = project.file(if spice { "cir" } else { "net" });
                    let name = file.rsplit('/').next().unwrap_or(&file).to_owned();
                    self.ui.dialog = Some(Dialog::SaveNetlist { spice, name, log });
                    self.ui.focus = Some("name".into());
                    Ok(vec![])
                }
                other => Err(format!("unknown netlist command {other}")),
            },
            Dialog::SaveNetlist {
                spice,
                name,
                mut log,
            } => match cmd {
                // The chooser's Save writes the netlist and closes Export Netlist with it,
                // as KiCad 7 does.
                "ok" | "save" => {
                    let project = self.session.project.clone().ok_or("No project is open")?;
                    let name = name.trim();
                    if name.is_empty() {
                        return Err("type a file name".into());
                    }
                    let path = format!("{}/{name}", project.dir.trim_end_matches('/'));
                    let content = if spice {
                        let command = self.session.schematic.sim_command().map(|t| t.text.clone());
                        match netlist::spice_netlist(
                            &self.session.schematic,
                            &project.name,
                            command.as_deref(),
                        ) {
                            Ok(deck) => deck.text,
                            Err(e) => {
                                log.push(format!("Error: {e}"));
                                self.ui.dialog = Some(Dialog::Netlist { spice, log });
                                self.ui.focus = None;
                                return Ok(vec![]);
                            }
                        }
                    } else {
                        netlist::kicad_netlist(
                            &self.session.schematic,
                            &project.file("kicad_sch"),
                            &date(clock_us),
                        )
                    };
                    self.ui.status = format!("Netlist written to {path}");
                    self.close_dialog();
                    Ok(vec![
                        AppEffect::WriteFile {
                            window,
                            path,
                            content,
                        },
                        AppEffect::ListDirectory {
                            window,
                            tab: 0,
                            path: project.dir,
                        },
                    ])
                }
                other => Err(format!("unknown file chooser command {other}")),
            },
            Dialog::Bom { mut log } => match cmd {
                "export" | "ok" => {
                    let project = self.session.project.clone().ok_or("No project is open")?;
                    let path = project.file("csv");
                    log.push(format!("Bill of materials written to {path}"));
                    self.ui.status = format!("BOM written to {path}");
                    self.ui.dialog = Some(Dialog::Bom { log });
                    Ok(vec![
                        AppEffect::WriteFile {
                            window,
                            path,
                            content: netlist::bom_csv(&self.session.schematic),
                        },
                        AppEffect::ListDirectory {
                            window,
                            tab: 0,
                            path: project.dir,
                        },
                    ])
                }
                other => Err(format!("unknown BOM command {other}")),
            },
            _ => Err("not a schematic dialog".into()),
        }
    }

    // ---- painting ---------------------------------------------------------------------
    pub(super) fn render_sch(&self, p: &mut Painter, env: &crate::AppEnv<'_>) {
        let (w, h) = (env.width, env.height);
        let c = chrome(env.theme);
        p.scene.background = c.bar;
        let area = canvas_for(self, w, h);
        let view = self.sch_view(area.width, area.height);
        let cv = Cv {
            ox: area.x,
            oy: area.y,
            w: area.width,
            h: area.height,
            view,
        };
        self.paint_sheet(p, &cv);
        p.region(
            area,
            &format!(
                "kicad:canvas:sch:{}:{}:{}",
                view.args(),
                area.width,
                area.height
            ),
            "Schematic canvas",
        );
        // Chrome over the canvas.
        let menus = sch_menus(self);
        let top = w::MENU_H as i32;
        p.box_(Rect::new(0, top, w, w::TOOL_H), c.toolbar, 0);
        p.hline(0, top + w::TOOL_H as i32 - 1, w, w::EDGE);
        let zoom_args = format!("{}:{}:{}", view.args(), area.width, area.height);
        let has_sel = !self.selected().is_empty();
        let sel = |t: &str| -> Result<String, &'static str> {
            if has_sel {
                Ok(t.to_owned())
            } else {
                Err("nothing is selected")
            }
        };
        let proj = |t: &str| -> Result<String, &'static str> {
            if self.session.project.is_some() {
                Ok(t.to_owned())
            } else {
                Err("no project is open")
            }
        };
        let undo = if self.session.sch_history.past.is_empty() {
            Err("nothing to undo")
        } else {
            Ok("kicad:sch:undo".to_owned())
        };
        let redo = if self.session.sch_history.future.is_empty() {
            Err("nothing to redo")
        } else {
            Ok("kicad:sch:redo".to_owned())
        };
        // KiCad 7's top tool bar, tool for tool with its bitmaps (the tools the simulation
        // does not model drawn as KiCad shows them).
        let zoom = |kind: &str| Ok(format!("kicad:sch:zoom:{kind}:{zoom_args}"));
        let objects = if self.sheet().symbols.is_empty()
            && self.sheet().wires.is_empty()
            && self.sheet().sheets.is_empty()
        {
            Err("the sheet is empty")
        } else {
            zoom("objects")
        };
        let leave = if self.ui.sch.path.is_empty() {
            Err("this is the root sheet")
        } else {
            Ok("kicad:sch:leave".into())
        };
        w::bitmap_toolbar(
            p,
            &c,
            8,
            top + 5,
            true,
            w as i32,
            vec![
                w::tb("save_24", proj("kicad:sch:save"), "Save (Ctrl+S)", false),
                w::Tb::Sep,
                w::tb_shown("options_schematic_24", true),
                w::Tb::Sep,
                w::tb_shown("sheetset_24", true),
                w::tb_shown("print_button_24", true),
                w::tb_shown("plot_24", true),
                w::Tb::Sep,
                w::tb_shown("paste_24", false),
                w::Tb::Sep,
                w::tb("undo_24", undo, "Undo (Ctrl+Z)", false),
                w::tb("redo_24", redo, "Redo (Ctrl+Y)", false),
                w::Tb::Sep,
                w::tb_shown("find_24", true),
                w::tb_shown("find_replace_24", true),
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
                w::tb(
                    "zoom_fit_to_objects_24",
                    objects,
                    "Zoom to objects (Ctrl+Home)",
                    false,
                ),
                w::tb_shown("zoom_area_24", true),
                w::Tb::Sep,
                w::tb_shown("left_24", false),
                w::tb("up_24", leave, "Leave sheet (Alt+Backspace)", false),
                w::tb_shown("right_24", false),
                w::Tb::Sep,
                w::tb_lit(
                    "rotate_ccw_24",
                    sel("kicad:sch:rotate"),
                    "Rotate counterclockwise (R)",
                ),
                w::tb_shown("rotate_cw_24", true),
                w::tb_lit(
                    "mirror_v_24",
                    sel("kicad:sch:mirror-x"),
                    "Mirror Vertically (Y)",
                ),
                w::tb_lit(
                    "mirror_h_24",
                    sel("kicad:sch:mirror-y"),
                    "Mirror Horizontally (X)",
                ),
                w::Tb::Sep,
                w::tb(
                    "libedit_24",
                    proj("kicad:sch:symed"),
                    "Symbol Editor",
                    false,
                ),
                w::tb_shown("library_browser_24", true),
                w::tb(
                    "module_editor_24",
                    proj("kicad:sch:fped"),
                    "Footprint Editor",
                    false,
                ),
                w::Tb::Sep,
                w::tb(
                    "annotate_24",
                    Ok("kicad:sch:annotate".into()),
                    "Annotate schematic symbols",
                    false,
                ),
                w::tb(
                    "erc_24",
                    Ok("kicad:sch:erc".into()),
                    "Perform electrical rules check",
                    false,
                ),
                w::tb(
                    "simulator_24",
                    proj("kicad:sch:simulator"),
                    "Simulator",
                    false,
                ),
                w::tb_shown("icon_cvpcb_24_24", true),
                w::tb_shown("spreadsheet_24", true),
                w::tb(
                    "post_bom_24",
                    proj("kicad:sch:bom"),
                    "Generate bill of materials",
                    false,
                ),
                w::Tb::Sep,
                w::tb(
                    "icon_pcbnew_24_24",
                    proj("kicad:sch:pcb"),
                    "Switch to PCB Editor",
                    false,
                ),
                w::Tb::Sep,
                // KiCad 7's last tool is its scripting console; Export Netlist, which KiCad
                // keeps in its File menu, stands in its place for the procedures that click
                // it.
                w::tb(
                    "netlist_24",
                    proj("kicad:sch:netlist"),
                    "Export netlist",
                    false,
                ),
            ],
        );
        // Left toolbar: display options.
        p.box_(
            Rect::new(LEFT_TOOLS_X, area.y, w::SIDE_W, area.height),
            c.toolbar,
            0,
        );
        p.vline(
            LEFT_TOOLS_X + w::SIDE_W as i32,
            area.y,
            area.height,
            w::EDGE,
        );
        // KiCad 7's left tool bar: grid, units, cursor, hidden pins, line modes,
        // annotation and the hierarchy navigator.
        w::bitmap_toolbar(
            p,
            &c,
            LEFT_TOOLS_X + 5,
            area.y + 7,
            false,
            area.y + area.height as i32,
            vec![
                w::tb(
                    "grid_24",
                    Ok("kicad:sch:grid".into()),
                    "Show grid",
                    !self.ui.sch.grid_hidden,
                ),
                w::tb_shown("unit_inch_24", true),
                w::tb_shown("unit_mil_24", true),
                w::tb(
                    "unit_mm_24",
                    Ok("kicad:sch:units".into()),
                    "Change units",
                    true,
                ),
                w::tb_shown("cursor_shape_24", true),
                w::Tb::Sep,
                w::tb_shown("hidden_pin_24", true),
                w::Tb::Sep,
                w::tb_shown("lines_any_24", true),
                w::tb(
                    "lines90_24",
                    Ok("kicad:sch:posture".into()),
                    "Wire posture: vertical first",
                    true,
                ),
                w::tb_shown("hv45mode_24", true),
                w::Tb::Sep,
                w::tb(
                    "annotate_24",
                    Ok("kicad:sch:auto-annotate".into()),
                    "Automatically annotate symbols",
                    !self.ui.sch.no_auto_annotate,
                ),
                w::Tb::Sep,
                w::Tb::Tool {
                    bitmap: "hierarchy_nav_24",
                    target: None,
                    tip: "",
                    active: true,
                    enabled: true,
                },
            ],
        );
        // Right toolbar: tools.
        let rx = area.x + area.width as i32;
        p.box_(Rect::new(rx, area.y, w::SIDE_W, area.height), c.toolbar, 0);
        p.vline(rx, area.y, area.height, w::EDGE);
        // KiCad 7's right tool bar, its drawing tools.
        let probing = self.session.sim.probing;
        let tool = |name: &str, bitmap: &'static str, tip: &'static str| {
            let target = match name {
                "hlabel" if self.ui.sch.path.is_empty() => {
                    Err("hierarchical labels belong in a sub-sheet")
                }
                "sheetpin" if self.sheet().sheets.is_empty() => {
                    Err("this sheet has no sheet symbols")
                }
                _ => Ok(format!("kicad:sch:tool:{name}")),
            };
            let active = self.tool() == name && !probing;
            // KiCad shows every drawing tool enabled; one this sheet cannot use refuses
            // the click.
            w::Tb::Tool {
                bitmap,
                enabled: true,
                target: Some(target),
                tip,
                active,
            }
        };
        w::bitmap_toolbar(
            p,
            &c,
            rx + 6,
            area.y + 7,
            false,
            area.y + area.height as i32,
            vec![
                tool("select", "cursor_24", "Select item(s)"),
                w::tb_shown("net_highlight_schematic_24", true),
                w::Tb::Sep,
                tool("symbol", "add_component_24", "Add a symbol (A)"),
                tool("power", "add_power_24", "Add a power port (P)"),
                w::Tb::Sep,
                tool("wire", "add_line_24", "Add a wire (W)"),
                tool("bus", "add_bus_24", "Add a bus (B)"),
                tool("entry", "add_line2bus_24", "Add a wire to bus entry (Z)"),
                tool("noconnect", "noconn_24", "Add a no-connection flag (Q)"),
                tool("junction", "add_junction_24", "Add a junction (J)"),
                tool("label", "add_label_24", "Add a label (L)"),
                w::tb_shown("add_class_flag_24", true),
                tool("global", "add_glabel_24", "Add a global label (Ctrl+L)"),
                tool(
                    "hlabel",
                    "add_hierarchical_label_24",
                    "Add a hierarchical label (H)",
                ),
                tool(
                    "sheet",
                    "add_hierarchical_subsheet_24",
                    "Add a hierarchical sheet (S)",
                ),
                tool(
                    "sheetpin",
                    "import_hierarchical_label_24",
                    "Add a sheet pin",
                ),
                w::Tb::Sep,
                w::tb_shown("text_24", true),
                w::tb_shown("add_textbox_24", true),
                w::tb_shown("add_rectangle_24", true),
                w::tb_shown("add_circle_24", true),
                w::tb_shown("add_arc_24", true),
                w::tb_shown("image_24", true),
            ],
        );
        // Hierarchy navigator: every sheet of the design, the current one marked; KiCad 7
        // shows it on the left even for a single sheet.
        {
            let px = 1;
            let panel = Rect::new(px, area.y, HIER_W, area.height);
            p.box_(panel, c.panel, 0);
            p.vline(px + HIER_W as i32, area.y, area.height, w::EDGE);
            p.label(
                px + 4,
                area.y + 1,
                HIER_W - 8,
                "Schematic Hierarchy",
                12,
                w::INK,
                false,
                Align::Left,
            );
            w::presentational(p);
            let current = self.sheet_path_name();
            let mut y = area.y + 18;
            for (i, (path, ids, _, _)) in self.session.schematic.sheets_flat().iter().enumerate() {
                let depth = ids.len() as i32;
                let name = if ids.is_empty() {
                    "Root".to_owned()
                } else {
                    path.trim_end_matches('/')
                        .rsplit('/')
                        .next()
                        .unwrap_or("")
                        .to_owned()
                };
                let r = Rect::new(px + 4, y, HIER_W - 8, 22);
                let (fill, ink) = c.row(*path == current);
                p.button(
                    r,
                    fill,
                    2,
                    &format!("kicad:sch:goto:{i}"),
                    &format!("Sheet {path}"),
                );
                p.label(
                    r.x + 4 + depth * 12,
                    y + 2,
                    r.width.saturating_sub(8 + depth as u32 * 12),
                    &format!("{name}  {}", i + 1),
                    13,
                    ink,
                    *path == current,
                    Align::Left,
                );
                y += 23;
                if y > area.y + area.height as i32 - 24 {
                    break;
                }
            }
        }
        // Status bar.
        let u = self.ui.sch.units;
        let hv = self.ui.hover.unwrap_or_default();
        let tool_name = if self.session.sim.probing {
            "Probe".to_owned()
        } else {
            match self.tool() {
                "select" => "Select item(s)",
                "symbol" => "Add a symbol",
                "power" => "Add a power port",
                "wire" => "Add a wire",
                "bus" => "Add a bus",
                "entry" => "Add a wire to bus entry",
                "noconnect" => "Add a no-connection flag",
                "junction" => "Add a junction",
                "label" => "Add a label",
                "global" => "Add a global label",
                "hlabel" => "Add a hierarchical label",
                "sheet" => "Add a sheet",
                "sheetpin" => "Add a sheet pin",
                _ => "",
            }
            .to_owned()
        };
        w::status_bar(
            p,
            &c,
            w,
            h,
            &[
                format!("Z {:.2}", view.zoom as f64 / 100.0),
                format!("X {} Y {}", show(hv.x, u), show(hv.y, u)),
                format!("grid X {} Y {}", show(GRID, u), show(GRID, u)),
                units_label(u).into(),
                tool_name,
                self.ui.status.clone(),
            ],
        );
        w::menus(p, &c, w, &menus, self.ui.menu.as_deref());
    }

    fn paint_sheet(&self, p: &mut Painter, cv: &Cv) {
        let s = self.sheet();
        p.box_(Rect::new(cv.ox, cv.oy, cv.w, cv.h), draw::SCH_BG, 0);
        // Grid dots, coarsened until there are few enough to paint.
        if !self.ui.sch.grid_hidden {
            let mut step = GRID;
            while cv.len(step) < 8
                || (cv.w as i64 / cv.len(step).max(1) as i64)
                    * (cv.h as i64 / cv.len(step).max(1) as i64)
                    > 2500
            {
                step *= 2;
                if step > 10_000 {
                    break;
                }
            }
            let tl = cv.view.world(0, 0);
            let br = cv.view.world(cv.w as i32, cv.h as i32);
            let gx0 = (tl.x.max(0) / step) * step;
            let gy0 = (tl.y.max(0) / step) * step;
            let mut gy = gy0;
            while gy <= br.y.min(SHEET_H) {
                let mut gx = gx0;
                while gx <= br.x.min(SHEET_W) {
                    let (x, y) = cv.pt(Pt::new(gx, gy));
                    p.box_(Rect::new(x, y, 1, 1), draw::SCH_GRID, 0);
                    gx += step;
                }
                gy += step;
            }
        }
        // Drawing sheet: border with zone references and the title block.
        let m = 394;
        let inner = 79;
        let outer = [
            Pt::new(m, m),
            Pt::new(SHEET_W - m, m),
            Pt::new(SHEET_W - m, SHEET_H - m),
            Pt::new(m, SHEET_H - m),
            Pt::new(m, m),
        ];
        cv.stroke(p, &outer, draw::SHEET, 6, 1);
        let inr = [
            Pt::new(m + inner, m + inner),
            Pt::new(SHEET_W - m - inner, m + inner),
            Pt::new(SHEET_W - m - inner, SHEET_H - m - inner),
            Pt::new(m + inner, SHEET_H - m - inner),
            Pt::new(m + inner, m + inner),
        ];
        cv.stroke(p, &inr, draw::SHEET, 6, 1);
        let cols = 6;
        let span = (SHEET_W - 2 * m) / cols;
        for i in 0..cols {
            let x = m + span * i;
            if i > 0 {
                cv.stroke(
                    p,
                    &[Pt::new(x, m), Pt::new(x, m + inner)],
                    draw::SHEET,
                    6,
                    1,
                );
                cv.stroke(
                    p,
                    &[Pt::new(x, SHEET_H - m - inner), Pt::new(x, SHEET_H - m)],
                    draw::SHEET,
                    6,
                    1,
                );
            }
            let label = (i + 1).to_string();
            cv.text(
                p,
                Pt::new(x + span / 2, m + inner / 2),
                &label,
                50,
                draw::SHEET,
                Align::Center,
            );
            cv.text(
                p,
                Pt::new(x + span / 2, SHEET_H - m - inner / 2),
                &label,
                50,
                draw::SHEET,
                Align::Center,
            );
        }
        let rows = 4;
        let rspan = (SHEET_H - 2 * m) / rows;
        for i in 0..rows {
            let y = m + rspan * i;
            if i > 0 {
                cv.stroke(
                    p,
                    &[Pt::new(m, y), Pt::new(m + inner, y)],
                    draw::SHEET,
                    6,
                    1,
                );
                cv.stroke(
                    p,
                    &[Pt::new(SHEET_W - m - inner, y), Pt::new(SHEET_W - m, y)],
                    draw::SHEET,
                    6,
                    1,
                );
            }
            let label = ((b'A' + i as u8) as char).to_string();
            cv.text(
                p,
                Pt::new(m + inner / 2, y + rspan / 2),
                &label,
                50,
                draw::SHEET,
                Align::Center,
            );
            cv.text(
                p,
                Pt::new(SHEET_W - m - inner / 2, y + rspan / 2),
                &label,
                50,
                draw::SHEET,
                Align::Center,
            );
        }
        let (tx1, ty1) = (SHEET_W - m - inner, SHEET_H - m - inner);
        let tx0 = tx1 - 4331;
        let ty0 = ty1 - 1260;
        cv.stroke(
            p,
            &[Pt::new(tx0, ty1), Pt::new(tx0, ty0), Pt::new(tx1, ty0)],
            draw::SHEET,
            6,
            1,
        );
        for dy in [300, 600, 900] {
            cv.stroke(
                p,
                &[Pt::new(tx0, ty0 + dy), Pt::new(tx1, ty0 + dy)],
                draw::SHEET,
                6,
                1,
            );
        }
        let name = self
            .session
            .project
            .as_ref()
            .map(|p| p.name.clone())
            .unwrap_or_default();
        let tb = &s.title_block;
        let sheets = self.session.schematic.sheets_flat();
        let here = self.sheet_path_name();
        let page = sheets.iter().position(|x| x.0 == here).unwrap_or(0) + 1;
        // The file this sheet is saved in: the project's for the root, the sheet
        // symbol's own file below it.
        let file = match self.ui.sch.path.split_last() {
            None => format!("{name}.kicad_sch"),
            Some((last, parent)) => self
                .session
                .schematic
                .at_path(parent)
                .and_then(|s| s.sheet(*last))
                .map(|s| s.file.clone())
                .unwrap_or_default(),
        };
        cv.text(
            p,
            Pt::new(tx0 + 60, ty0 + 150),
            &format!("Sheet: {here}"),
            50,
            draw::SHEET,
            Align::Left,
        );
        cv.text(
            p,
            Pt::new(tx0 + 60, ty0 + 450),
            &format!("File: {file}"),
            50,
            draw::SHEET,
            Align::Left,
        );
        cv.text(
            p,
            Pt::new(tx0 + 60, ty0 + 750),
            &format!("Title: {}", tb.title),
            60,
            draw::SHEET,
            Align::Left,
        );
        cv.text(
            p,
            Pt::new(tx0 + 60, ty0 + 1050),
            &format!("Size: A4   Date: {}   Rev: {}", tb.date, tb.rev),
            50,
            draw::SHEET,
            Align::Left,
        );
        cv.text(
            p,
            Pt::new(tx0 + 60, ty0 + 1190),
            "KiCad E.D.A. 8.0.4",
            40,
            draw::SHEET,
            Align::Left,
        );
        cv.text(
            p,
            Pt::new(tx1 - 600, ty0 + 1190),
            &format!("Id: {page}/{}", sheets.len()),
            40,
            draw::SHEET,
            Align::Left,
        );
        // Selection highlights under the items.
        let sel = self.selected();
        for item in &sel {
            let r = match item {
                Item::Symbol(id) => s.symbol(*id).map(|x| x.bounds().inflate(20)),
                Item::Wire(id) => s
                    .wires
                    .iter()
                    .find(|w| w.id == *id)
                    .map(|w| WRect::new(w.a, w.b).inflate(15)),
                Item::Label(id) => s
                    .labels
                    .iter()
                    .find(|l| l.id == *id)
                    .map(|l| WRect::around(l.pos, 40, 40)),
                Item::Junction(id) | Item::NoConnect(id) => s
                    .junctions
                    .iter()
                    .chain(&s.no_connects)
                    .find(|j| j.id == *id)
                    .map(|j| WRect::around(j.pos, 40, 40)),
                Item::Text(id) => s
                    .texts
                    .iter()
                    .find(|t| t.id == *id)
                    .map(|t| WRect::around(t.pos, 60, 60)),
                Item::Sheet(id) => s.sheet(*id).map(|x| x.rect().inflate(20)),
                Item::BusEntry(id) => s
                    .bus_entries
                    .iter()
                    .find(|e| e.id == *id)
                    .map(|e| WRect::new(e.pos, e.end()).inflate(20)),
            };
            if let Some(r) = r {
                let (x0, y0) = cv.pt(r.min);
                let (x1, y1) = cv.pt(r.max);
                p.border(
                    Rect::new(x0, y0, (x1 - x0).max(2) as u32, (y1 - y0).max(2) as u32),
                    draw::SELECT,
                    2,
                    draw::SELECT_EDGE,
                );
            }
        }
        // Items displaced by a move in progress.
        let offset = match &self.ui.drag {
            Some(Drag::Move { start, at }) => at.sub(*start),
            _ => Pt::default(),
        };
        let moved = |item: Item| {
            if sel.contains(&item) {
                offset
            } else {
                Pt::default()
            }
        };
        for wire in &s.wires {
            let d = moved(Item::Wire(wire.id));
            if wire.bus {
                cv.stroke(p, &[wire.a.add(d), wire.b.add(d)], draw::BUS, 12, 3);
            } else {
                cv.stroke(p, &[wire.a.add(d), wire.b.add(d)], draw::WIRE, 6, 2);
            }
        }
        for e in &s.bus_entries {
            let d = moved(Item::BusEntry(e.id));
            cv.stroke(p, &[e.pos.add(d), e.end().add(d)], draw::BUS, 6, 2);
        }
        // Sheet symbols: the box, its name above and file below, and its pins.
        for sh in &s.sheets {
            let d = moved(Item::Sheet(sh.id));
            let r = sh.rect();
            let (a, b) = (r.min.add(d), r.max.add(d));
            let pts = [a, Pt::new(b.x, a.y), b, Pt::new(a.x, b.y), a];
            cv.fill(p, &pts[..4], draw::SHEET_FILL);
            cv.stroke(p, &pts, draw::SHEET_EDGE, 12, 2);
            cv.text(
                p,
                a.add(Pt::new(0, -30)),
                &format!("Sheetname: {}", sh.name),
                50,
                draw::FIELD,
                Align::Left,
            );
            cv.text(
                p,
                Pt::new(a.x, b.y + 90),
                &format!("Sheetfile: {}", sh.file),
                50,
                draw::FIELD,
                Align::Left,
            );
            for pin in &sh.pins {
                let at = pin.pos.add(d);
                let side = sh.side_of(pin.pos);
                draw::port_shape(p, cv, at, side, pin.shape, draw::SHEET_EDGE, true);
                let (off, align) = match side {
                    0 => (Pt::new(120, 0), Align::Left),
                    1 => (Pt::new(-120, 0), Align::Right),
                    2 => (Pt::new(0, 150), Align::Center),
                    _ => (Pt::new(0, -110), Align::Center),
                };
                cv.text(p, at.add(off), &pin.name, 50, draw::SHEET_EDGE, align);
            }
        }
        for t in &s.texts {
            cv.text(
                p,
                t.pos.add(moved(Item::Text(t.id))),
                &t.text,
                50,
                draw::LABEL,
                Align::Left,
            );
        }
        for sym in &s.symbols {
            if let Some(lib) = sym.lib() {
                let d = moved(Item::Symbol(sym.id));
                draw::symbol_unit(
                    p,
                    cv,
                    lib,
                    sym.unit,
                    sym.pos.add(d),
                    sym.xf,
                    Some(&sym.fields),
                    false,
                );
            }
        }
        for j in &s.junctions {
            let (x, y) = cv.pt(j.pos.add(moved(Item::Junction(j.id))));
            p.circle(x, y, cv.len(18).max(2) as u32, draw::WIRE);
        }
        for n in &s.no_connects {
            let c = n.pos.add(moved(Item::NoConnect(n.id)));
            cv.stroke(
                p,
                &[c.add(Pt::new(-25, -25)), c.add(Pt::new(25, 25))],
                draw::NO_CONNECT,
                6,
                1,
            );
            cv.stroke(
                p,
                &[c.add(Pt::new(25, -25)), c.add(Pt::new(-25, 25))],
                draw::NO_CONNECT,
                6,
                1,
            );
        }
        for l in &s.labels {
            let at = l.pos.add(moved(Item::Label(l.id)));
            let size = 50;
            let tw = (60 * l.text.chars().count()) as i64;
            let right = l.orient == 2;
            match l.kind {
                LabelKind::Local => {
                    let anchor = at.add(Pt::new(if right { -10 } else { 10 }, -45));
                    cv.text(
                        p,
                        anchor,
                        &l.text,
                        size,
                        draw::LABEL,
                        if right { Align::Right } else { Align::Left },
                    );
                }
                LabelKind::Global => {
                    let dir = if right { -1 } else { 1 };
                    let hh = 40;
                    let pts = [
                        at,
                        at.add(Pt::new(dir * hh, -hh)),
                        at.add(Pt::new(dir * (hh + tw + 40), -hh)),
                        at.add(Pt::new(dir * (hh + tw + 40), hh)),
                        at.add(Pt::new(dir * hh, hh)),
                        at,
                    ];
                    cv.stroke(p, &pts, draw::BODY, 6, 1);
                    cv.text(
                        p,
                        at.add(Pt::new(dir * (hh + 20), 0)),
                        &l.text,
                        size,
                        draw::BODY,
                        if right { Align::Right } else { Align::Left },
                    );
                }
                LabelKind::Hierarchical => {
                    // KiCad draws the shape flag at the connection point, the name
                    // beyond it.
                    let side = if right { 1 } else { 0 };
                    draw::port_shape(p, cv, at, side, l.shape, draw::HIER, false);
                    let dir = if right { -1 } else { 1 };
                    cv.text(
                        p,
                        at.add(Pt::new(dir * 120, 0)),
                        &l.text,
                        size,
                        draw::HIER,
                        if right { Align::Right } else { Align::Left },
                    );
                }
            }
        }
        // ERC markers.
        if let Some(v) = &self.session.erc {
            for (i, x) in v.iter().enumerate() {
                if x.sheet != here {
                    continue;
                }
                let color = if x.severity == erc::Severity::Error {
                    Color::rgb(255, 0, 0)
                } else {
                    Color::rgb(0, 190, 0)
                };
                let (px, py) = cv.pt(x.pos);
                let big = matches!(&self.ui.dialog, Some(Dialog::Erc { selected: Some(s), .. }) if *s == i);
                let k = if big { 2 } else { 1 };
                p.path(
                    vec![
                        (px, py),
                        (px + 14 * k, py - 5 * k),
                        (px + 5 * k, py - 14 * k),
                    ],
                    color,
                );
            }
        }
        // What the current tool is drawing under the pointer.
        if let Some(hover) = self.ui.hover {
            if let Some(last) = self.ui.sch.wire.last() {
                let mut pts = self.ui.sch.wire.clone();
                for (_, q) in ortho(*last, hover, self.ui.sch.vertical_first) {
                    pts.push(q);
                }
                if self.tool() == "bus" {
                    cv.stroke(p, &pts, draw::BUS, 12, 3);
                } else {
                    cv.stroke(p, &pts, draw::WIRE, 6, 2);
                }
            }
            if self.tool() == "entry" {
                let size = ENTRY_DIRS[(self.ui.sch.entry_dir % 4) as usize];
                cv.stroke(p, &[hover, hover.add(size)], Color(0, 0, 132, 140), 6, 2);
            }
            if let Some(a) = self.ui.sch.sheet_start {
                let pts = [a, Pt::new(hover.x, a.y), hover, Pt::new(a.x, hover.y), a];
                cv.stroke(p, &pts, draw::SHEET_EDGE, 12, 2);
            }
            if let Some((lib_id, xf)) = &self.ui.sch.placing {
                if let Some((lib, _)) = self.session.find_symbol(lib_id) {
                    draw::symbol(p, cv, &lib, hover, *xf, None, true);
                }
            }
            if let Some(Drag::Box { start, at }) = &self.ui.drag {
                let (x0, y0) = cv.pt(Pt::new(start.x.min(at.x), start.y.min(at.y)));
                let (x1, y1) = cv.pt(Pt::new(start.x.max(at.x), start.y.max(at.y)));
                p.border(
                    Rect::new(x0, y0, (x1 - x0).max(1) as u32, (y1 - y0).max(1) as u32),
                    Color(0, 120, 215, 25),
                    0,
                    draw::SELECT_EDGE,
                );
            }
        }
    }

    pub(super) fn render_sch_dialog(
        &self,
        p: &mut Painter,
        env: &crate::AppEnv<'_>,
        dialog: &Dialog,
    ) {
        let c = chrome(env.theme);
        let (w, h) = (env.width, env.height);
        let focus = self.ui.focus.as_deref();
        match dialog {
            Dialog::Chooser {
                power,
                filter,
                selected,
                collapsed,
            } => {
                // KiCad 7's chooser at 1280x800, as its recorded tree lays it out: the search
                // entry with its icons, a tree of name and description cells under Item and
                // Description headers (the recently used group first), the symbol's details
                // under it (Choose Symbol only), the previews on the right, and Select with
                // Browser, the placement options, Cancel and OK along the bottom.
                let title = self.chooser_title(*power);
                let body = w::dialog(p, &c, env.theme, w, h, 780, 679, &title);
                let (ox, oy) = w::dialog_origin(body);
                let at = |x: i32, y: i32, w: u32, h: u32| Rect::new(ox + x, oy + y, w, h);
                // Under Ubuntu's theme the entry is GTK's search entry: a magnifier 9 px in,
                // the text and caret from 31 px, and, once there is text, a clear button
                // at the right.
                let gtk = env.theme == DesktopTheme::Ubuntu;
                let entry = at(11, 30, 430, 28);
                w::field_named(
                    p,
                    &c,
                    entry,
                    if gtk { "" } else { filter },
                    "filter",
                    "Search",
                    focus == Some("filter") && !gtk,
                );
                if gtk {
                    if focus == Some("filter") {
                        w::gtk_focus_ring(p, &c, entry);
                    }
                    let shown = p.label(
                        entry.x + 30,
                        entry.y + (entry.height as i32 - 18) / 2,
                        entry.width.saturating_sub(60),
                        filter,
                        w::TEXT,
                        w::INK,
                        false,
                        Align::Left,
                    );
                    w::presentational(p);
                    if focus == Some("filter") {
                        p.vline(entry.x + 31 + shown as i32, entry.y + 5, 18, w::INK);
                    }
                    let (x, y) = (entry.x, entry.y);
                    p.ring(x + 16, y + 13, 6, 1, w::MUTED);
                    p.line(vec![(x + 20, y + 17), (x + 23, y + 20)], w::INK, 2);
                    if !filter.is_empty() {
                        let (rx, ink) = (x + entry.width as i32, w::INK);
                        p.line(
                            vec![
                                (rx - 25, y + 13),
                                (rx - 21, y + 9),
                                (rx - 10, y + 9),
                                (rx - 10, y + 18),
                                (rx - 21, y + 18),
                                (rx - 25, y + 13),
                            ],
                            ink,
                            1,
                        );
                        p.line(vec![(rx - 18, y + 11), (rx - 13, y + 16)], ink, 1);
                        p.line(vec![(rx - 13, y + 11), (rx - 18, y + 16)], ink, 1);
                    }
                }
                // A GTK search entry's text is not announced as its value.
                if let Some(s) = p
                    .scene
                    .nodes
                    .iter_mut()
                    .rev()
                    .find(|n| n.interaction.as_deref() == Some("kicad:field:filter"))
                    .and_then(|n| n.semantic.as_mut())
                {
                    s.value = None;
                }
                for (name, x) in [("edit-find-symbolic", 20), ("edit-clear-symbolic", 416)] {
                    let r = at(x, 36, 16, 16);
                    if !gtk {
                        p.ring(r.x + 7, r.y + 7, 5, 1, w::MUTED);
                    }
                    p.node(r, cw_scene::Primitive::Region, None);
                    if let Some(n) = p.scene.nodes.last_mut() {
                        n.semantic = Some(cw_scene::Semantic {
                            role: "img".into(),
                            label: name.into(),
                            value: None,
                            disabled: false,
                            focusable: false,
                        });
                    }
                }
                let tree_h: u32 = if *power { 472 } else { 374 };
                let list = at(12, 64, 427, tree_h);
                p.border(list, w::WHITE, 0, w::EDGE);
                for (label, x, cw) in [("Item", 12, 300u32), ("Description", 312, 600)] {
                    let r = at(x, 64, cw, 25);
                    p.button(r, w::WHITE, 0, &format!("kicad:dlg:sort:{label}"), label);
                    w::announce(p, "columnheader", None);
                    let shown = cw.min((list.x + list.width as i32 - r.x).max(0) as u32);
                    // Under Ubuntu's theme GTK sets a tree's headers bold in a light grey, as
                    // the file chooser's.
                    if gtk {
                        p.label(
                            r.x + 6,
                            r.y + 2,
                            shown.saturating_sub(8),
                            label,
                            w::TEXT,
                            Color::rgb(158, 158, 158),
                            true,
                            Align::Left,
                        );
                    } else {
                        p.label(
                            r.x + 6,
                            r.y + 4,
                            shown.saturating_sub(8),
                            label,
                            13,
                            w::INK,
                            false,
                            Align::Left,
                        );
                    }
                    w::presentational(p);
                }
                let chosen = self.chooser_choice(*power, filter, selected.as_deref());
                let cell = |p: &mut Painter, expanded: Option<bool>, on: bool| {
                    if let Some(n) = p.scene.nodes.last_mut() {
                        if let Some(s) = &mut n.semantic {
                            s.role = "cell".into();
                        }
                        n.state = Some(cw_scene::NodeState {
                            expanded,
                            selected: Some(on),
                            ..Default::default()
                        });
                    }
                };
                // Cells run past the tree's right edge, as KiCad's do; their text is
                // painted only inside it.
                let right = list.x + list.width as i32;
                let clip_w = |x: i32, w: u32| w.min((right - x - 2).max(0) as u32);
                let mut groups = self.chooser_libs(*power, filter);
                let recent: Vec<&symbols::LibSymbol> = self
                    .ui
                    .chooser_history
                    .iter()
                    .filter_map(|id| {
                        groups
                            .iter()
                            .flat_map(|(_, items)| items.iter())
                            .find(|s| s.lib_id == *id)
                            .copied()
                    })
                    .collect();
                if !recent.is_empty() {
                    groups.insert(0, (RECENT.to_owned(), recent));
                }
                let mut y = list.y + 26;
                let bottom = list.y + list.height as i32 - 22;
                for (lib, items) in groups {
                    if y > bottom {
                        break;
                    }
                    let shut = collapsed.contains(&lib);
                    let r = at(52, y - oy, 258, 22);
                    p.button(
                        r,
                        Color::TRANSPARENT,
                        0,
                        &format!("kicad:dlg:lib:{lib}"),
                        &lib,
                    );
                    cell(p, Some(!shut), false);
                    if gtk {
                        // GTK's tree: the expander a thin chevron 35 px left of the cell
                        // GTK announces, the name in the interface font 17 px left of it.
                        let (x, ink) = (r.x - 35, w::INK);
                        let pts = if shut {
                            vec![(x + 2, y + 7), (x + 5, y + 10), (x + 2, y + 13)]
                        } else {
                            vec![(x, y + 9), (x + 3, y + 12), (x + 6, y + 9)]
                        };
                        p.line(pts, ink, 1);
                        p.label(
                            r.x - 18,
                            y + 1,
                            r.width + 18,
                            &lib,
                            w::TEXT,
                            ink,
                            false,
                            Align::Left,
                        );
                    } else {
                        p.label(
                            r.x - 18,
                            y + 2,
                            14,
                            if shut { "▸" } else { "▾" },
                            12,
                            w::MUTED,
                            false,
                            Align::Left,
                        );
                        w::presentational(p);
                        p.label(r.x, y + 2, r.width, &lib, 13, w::INK, false, Align::Left);
                    }
                    w::presentational(p);
                    let desc = if lib == RECENT {
                        Some("")
                    } else {
                        library_description(&lib)
                    };
                    if let Some(d) = desc {
                        let dr = at(314, y - oy, 596, 22);
                        p.region(dr, &format!("kicad:dlg:lib:{lib}:desc"), d);
                        cell(p, None, false);
                        p.label(
                            dr.x + 2,
                            y + 2,
                            clip_w(dr.x, dr.width),
                            d,
                            13,
                            w::INK,
                            false,
                            Align::Left,
                        );
                        w::presentational(p);
                    }
                    y += 24;
                    if shut {
                        continue;
                    }
                    let suffix = if lib == RECENT { ":recent" } else { "" };
                    for s in items {
                        if y > bottom {
                            break;
                        }
                        let on = suffix.is_empty() && chosen.as_deref() == Some(s.lib_id.as_str());
                        let (fill, ink) = c.row(on);
                        let name = at(90, y - oy, 220, 22);
                        let desc = at(314, y - oy, 596, 22);
                        p.box_(Rect::new(list.x + 1, y, list.width - 2, 22), fill, 0);
                        p.button(
                            name,
                            Color::TRANSPARENT,
                            0,
                            &format!("kicad:dlg:pick:{}{suffix}", s.lib_id),
                            s.name(),
                        );
                        cell(p, None, on);
                        p.button(
                            desc,
                            Color::TRANSPARENT,
                            0,
                            &format!("kicad:dlg:pickdesc:{}{suffix}", s.lib_id),
                            &s.description,
                        );
                        cell(p, None, on);
                        // Under Ubuntu's theme GTK sets the name in the interface font 17 px
                        // left of the cell it announces.
                        let (nx, ny, size) = if gtk {
                            (name.x - 18, y + 1, w::TEXT)
                        } else {
                            (name.x, y + 2, 13)
                        };
                        p.label(
                            nx,
                            ny,
                            name.width + (name.x - nx) as u32,
                            s.name(),
                            size,
                            ink,
                            false,
                            Align::Left,
                        );
                        w::presentational(p);
                        p.label(
                            desc.x + 2,
                            y + 2,
                            clip_w(desc.x, desc.width),
                            &s.description,
                            13,
                            ink,
                            false,
                            Align::Left,
                        );
                        w::presentational(p);
                        y += 24;
                    }
                }
                let lib = chosen
                    .as_deref()
                    .and_then(|l| self.session.find_symbol(l))
                    .map(|(l, _)| l);
                // The symbol's details: an HTML pane under the tree, which GTK does not expose.
                if !*power {
                    let d = at(11, 445, 430, 180);
                    p.border(d, w::WHITE, 0, w::EDGE);
                    if let Some(lib) = &lib {
                        p.label(
                            d.x + 8,
                            d.y + 8,
                            d.width - 16,
                            lib.name(),
                            13,
                            w::INK,
                            true,
                            Align::Left,
                        );
                        w::presentational(p);
                        let mark = p.scene.nodes.len();
                        p.paragraph(
                            d.x + 8,
                            d.y + 28,
                            d.width - 16,
                            &lib.description,
                            13,
                            w::INK,
                        );
                        for n in &mut p.scene.nodes[mark..] {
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
                // The previews: the symbol on top, its footprint below (KiCad's own canvases).
                let prev = at(451, 30, 314, 280);
                p.border(prev, draw::SCH_BG, 0, w::EDGE);
                if let Some(lib) = &lib {
                    let (lo, hi) = lib.bounds();
                    let view = View::fitted(
                        Pt::new(lo.0 - 100, -hi.1 - 100),
                        Pt::new(hi.0 + 100, -lo.1 + 100),
                        prev.width,
                        prev.height,
                    );
                    let cv = Cv {
                        ox: prev.x,
                        oy: prev.y,
                        w: prev.width,
                        h: prev.height,
                        view,
                    };
                    draw::symbol(p, &cv, lib, Pt::new(0, 0), Xf::IDENTITY, None, false);
                }
                if !*power {
                    let fp = at(451, 361, 314, 264);
                    p.box_(fp, Color::rgb(0, 16, 35), 0);
                    let text = match &lib {
                        Some(l) if !l.footprint.is_empty() => l.footprint.clone(),
                        _ => "No footprint specified".to_owned(),
                    };
                    p.label(
                        fp.x,
                        fp.y + fp.height as i32 / 2 - 9,
                        fp.width,
                        &text,
                        13,
                        w::MUTED,
                        false,
                        Align::Center,
                    );
                    w::presentational(p);
                }
                // GTK announces Select with Browser and the placement options sensitive (KiCad
                // 7's choosers); the simulation lists them so, and a click on one says it is
                // not simulated.
                w::button(
                    p,
                    &c,
                    at(11, 635, 165, 34),
                    "Select with Browser",
                    "kicad:dlg:browser",
                    false,
                );
                let r = at(211, 641, 175, 22);
                w::checkbox(
                    p,
                    &c,
                    r.x,
                    r.y,
                    "Place repeated copies",
                    false,
                    "kicad:dlg:option:repeat",
                );
                w::presentational(p);
                let r = at(416, 641, 118, 22);
                w::checkbox(
                    p,
                    &c,
                    r.x,
                    r.y,
                    "Place all units",
                    true,
                    "kicad:dlg:option:units",
                );
                w::presentational(p);
                w::button(
                    p,
                    &c,
                    at(586, 635, 85, 34),
                    "Cancel",
                    "kicad:dlg:cancel",
                    false,
                );
                if chosen.is_some() {
                    w::button(p, &c, at(677, 635, 85, 34), "OK", "kicad:dlg:ok", true);
                } else {
                    w::button_disabled(p, &c, at(677, 635, 85, 34), "OK", "select a symbol first");
                }
            }
            Dialog::SymbolProperties {
                id,
                fields,
                exclude_sim,
                on_board,
                in_bom,
                dnp,
                unit,
                error,
                tab,
                angle,
                mirror,
            } => {
                let inst = self.sheet().symbol(*id);
                let lib = inst.and_then(|s| s.lib());
                let units = lib.map_or(1, |l| l.units);
                // KiCad 7's dialog at 1280x800, laid out as it lays it out; the painted
                // title bar is 12 px taller than the window manager's it is measured under.
                let body = w::dialog(p, &c, env.theme, w, h, 1113, 589, dialog.title());
                let (ox, oy) = w::dialog_origin(body);
                let at = |x: i32, y: i32, w: u32, h: u32| Rect::new(ox + x, oy + y, w, h);
                let gtk = env.theme == DesktopTheme::Ubuntu;
                p.region(at(11, 30, 1091, 497), "kicad:dlg:tabs", "");
                w::announce(p, "tablist", None);
                for (i, (label, x, tw)) in
                    [("General", 32, 52), ("Alternate Pin Assignments", 116, 174)]
                        .into_iter()
                        .enumerate()
                {
                    let on = *tab as usize == i;
                    let r = at(x, 34, tw, 30);
                    if gtk {
                        if on {
                            w::gtk_notebook(p, &c, at(11, 30, 1091, 497), 37, r);
                        }
                    } else if on {
                        p.border(at(x - 10, 34, tw + 20, 30), w::WHITE, 3, w::EDGE);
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
                        r.y + 6 - w::gtk_lift(p),
                        r.width,
                        label,
                        if gtk { w::TEXT } else { 13 },
                        w::INK,
                        false,
                        Align::Center,
                    );
                }
                if *tab == 0 {
                    // The page's groups are GTK's static boxes, edged in grey under their
                    // titles.
                    if gtk {
                        w::static_box(p, at(17, 77, 1079, 223), "Fields");
                        w::static_box(p, at(17, 319, 425, 202), "General");
                        w::static_box(p, at(457, 319, 307, 202), "Attributes");
                    }
                    if !gtk {
                        p.label(
                            ox + 17,
                            oy + 68,
                            200,
                            "Fields",
                            w::TEXT,
                            w::INK,
                            false,
                            Align::Left,
                        );
                    }
                    // The fields grid: a header and a row per field, the value cells
                    // editable as KiCad's are, by clicking the cell.
                    let grid = at(23, 86, 1069, 180);
                    // KiCad 7's columns and 30 px rows (measured on its dialog at
                    // 1280x800): the value column takes what the others leave.
                    let cols: [(&str, u32); 8] = [
                        ("Name", 77),
                        ("Value", 609),
                        ("Show", 50),
                        ("Show Name", 83),
                        ("H Align", 70),
                        ("V Align", 70),
                        ("Italic", 48),
                        ("Bold", 62),
                    ];
                    let row_h = 30u32.min(157 / (fields.len().max(1) as u32)).max(14);
                    w::grid(p, grid, &cols, row_h);
                    for (i, (k, v)) in fields.iter().enumerate() {
                        let y = grid.y + 23 + i as i32 * row_h as i32;
                        p.label(grid.x + 4, y + 3, 69, k, 12, w::INK, false, Align::Left);
                        w::presentational(p);
                        let cell = Rect::new(grid.x + 77, y, 609, row_h);
                        if focus == Some(k.as_str()) {
                            // The cell being edited is wxGrid's text control.
                            w::field_named(p, &c, cell, v, k, "", true);
                        } else {
                            p.region(cell, &format!("kicad:field:{k}"), k);
                            w::announce(p, "panel", None);
                            p.label(cell.x + 4, y + 3, 601, v, 12, w::INK, false, Align::Left);
                            w::presentational(p);
                        }
                    }
                    // Add, move up, move down and delete a field: KiCad's grid buttons,
                    // which GTK exposes as nameless panels.
                    for (x, bitmap) in [
                        (23, "small_plus_16"),
                        (52, "small_up_16"),
                        (81, "small_down_16"),
                        (130, "small_trash_16"),
                    ] {
                        let r = at(x, 271, 24, 24);
                        p.border(r, w::WHITE, 3, w::EDGE);
                        w::bitmap(p, r.x + 4, r.y + 4, bitmap, 16, true);
                    }
                    if !gtk {
                        p.label(
                            ox + 17,
                            oy + 310,
                            200,
                            "General",
                            w::TEXT,
                            w::INK,
                            false,
                            Align::Left,
                        );
                    }
                    // A symbol of one unit leaves the unit's label and choice insensitive.
                    p.label(
                        ox + 23,
                        oy + 337,
                        50,
                        "Unit:",
                        w::TEXT,
                        if units > 1 {
                            w::INK
                        } else {
                            w::INSENSITIVE_INK
                        },
                        false,
                        Align::Left,
                    );
                    let letter = cw_eda::symbols::LibSymbol::unit_letter((*unit).max(1));
                    w::choice(
                        p,
                        &c,
                        at(85, 329, 353, 34),
                        if units > 1 { letter.as_str() } else { "" },
                        if units > 1 { letter.as_str() } else { "" },
                        &format!("kicad:dlg:unit:{}", (*unit % units.max(1)) + 1),
                        units > 1,
                    );
                    let mark = p.scene.nodes.len();
                    w::checkbox(
                        p,
                        &c,
                        ox + 22,
                        oy + 370,
                        "Alternate symbol (De Morgan)",
                        false,
                        "kicad:dlg:demorgan",
                    );
                    // GTK's sizer stretches these check boxes' rows across their column.
                    w::stretch_row(p, "kicad:dlg:demorgan", 417);
                    w::insensitive_since(p, mark);
                    p.label(
                        ox + 23,
                        oy + 418,
                        50,
                        "Angle:",
                        w::TEXT,
                        w::INK,
                        false,
                        Align::Left,
                    );
                    // KiCad lists the orientations 0, +90, -90 and 180.
                    let shown = match *angle {
                        90 => "+90".to_owned(),
                        270 => "-90".to_owned(),
                        a => a.to_string(),
                    };
                    w::choice(
                        p,
                        &c,
                        at(85, 410, 353, 34),
                        &shown,
                        &shown,
                        "kicad:dlg:angle",
                        true,
                    );
                    p.label(
                        ox + 23,
                        oy + 455,
                        50,
                        "Mirror:",
                        w::TEXT,
                        w::INK,
                        false,
                        Align::Left,
                    );
                    let mirrored = match mirror {
                        Some('x') => "Around X axis",
                        Some(_) => "Around Y axis",
                        None => "Not mirrored",
                    };
                    w::choice(
                        p,
                        &c,
                        at(85, 447, 353, 34),
                        mirrored,
                        mirrored,
                        "kicad:dlg:mirror",
                        true,
                    );
                    // Pin visibility belongs to the library symbol here.
                    w::checkbox(
                        p,
                        &c,
                        ox + 21,
                        oy + 497,
                        "Show pin numbers",
                        lib.is_some_and(|l| !l.pin_numbers_hidden),
                        "kicad:dlg:pin-numbers",
                    );
                    w::stretch_row(p, "kicad:dlg:pin-numbers", 206);
                    w::checkbox(
                        p,
                        &c,
                        ox + 233,
                        oy + 497,
                        "Show pin names",
                        lib.is_some_and(|l| !l.pin_names_hidden),
                        "kicad:dlg:pin-names",
                    );
                    w::stretch_row(p, "kicad:dlg:pin-names", 207);
                    // GTK announces them sensitive (KiCad 7's dialog); a click says this
                    // is not simulated.
                    if !gtk {
                        p.label(
                            ox + 457,
                            oy + 310,
                            200,
                            "Attributes",
                            w::TEXT,
                            w::INK,
                            false,
                            Align::Left,
                        );
                    }
                    for (y, label, on, target) in [
                        (329, "Exclude from simulation", *exclude_sim, "exclude_sim"),
                        (366, "Exclude from bill of materials", !*in_bom, "in_bom"),
                        (393, "Exclude from board", !*on_board, "on_board"),
                        (420, "Do not populate", *dnp, "dnp"),
                    ] {
                        w::checkbox(
                            p,
                            &c,
                            ox + 463,
                            oy + y,
                            label,
                            on,
                            &format!("kicad:dlg:toggle:{target}"),
                        );
                    }
                    for (y, label, target, live) in [
                        (315, "Update Symbol from Library...", "update-lib", true),
                        (359, "Change Symbol...", "change", true),
                        (403, "Edit Symbol...", "edit", true),
                        (467, "Edit Library Symbol...", "edit-lib", true),
                    ] {
                        let mark = p.scene.nodes.len();
                        w::button(
                            p,
                            &c,
                            at(784, y, 307, 34),
                            label,
                            &format!("kicad:dlg:{target}"),
                            false,
                        );
                        if !live {
                            w::insensitive_since(p, mark);
                        }
                    }
                } else {
                    // Alternate Pin Assignments: the symbol's pins, which have no
                    // alternates in the libraries this simulation carries.
                    let grid = at(23, 70, 1069, 440);
                    w::grid(
                        p,
                        grid,
                        &[
                            ("Pin Number", 200),
                            ("Pin Name", 300),
                            ("Electrical Type", 300),
                            ("Alternate Assignment", 269),
                        ],
                        25,
                    );
                    if let Some(l) = lib {
                        for (i, pin) in l.pins.iter().take(16).enumerate() {
                            let y = grid.y + 23 + i as i32 * 25;
                            p.label(
                                grid.x + 6,
                                y + 4,
                                190,
                                &pin.number,
                                12,
                                w::INK,
                                false,
                                Align::Left,
                            );
                            p.label(
                                grid.x + 206,
                                y + 4,
                                290,
                                &pin.name,
                                12,
                                w::INK,
                                false,
                                Align::Left,
                            );
                        }
                    }
                }
                // The library link: a label and a read-only text, white and unedged.
                p.label(
                    ox + 15,
                    oy + 545,
                    80,
                    "Library link:",
                    w::TEXT,
                    w::INK,
                    false,
                    Align::Left,
                );
                p.box_(at(98, 538, 600, 32), w::WHITE, 0);
                if let Some(s) = inst {
                    p.label(
                        ox + 98,
                        oy + 546,
                        590,
                        &s.lib_id,
                        w::TEXT,
                        w::INK,
                        false,
                        Align::Left,
                    );
                    w::presentational(p);
                }
                if !error.is_empty() {
                    p.label(
                        ox + 15,
                        oy + 508,
                        700,
                        error,
                        12,
                        Color::rgb(190, 30, 30),
                        false,
                        Align::Left,
                    );
                }
                w::button(
                    p,
                    &c,
                    at(723, 537, 164, 34),
                    "Simulation Model...",
                    "kicad:dlg:model",
                    false,
                );
                w::button(
                    p,
                    &c,
                    at(919, 537, 85, 34),
                    "Cancel",
                    "kicad:dlg:cancel",
                    false,
                );
                w::button(p, &c, at(1010, 537, 85, 34), "OK", "kicad:dlg:ok", true);
            }
            Dialog::Label {
                text, kind, shape, ..
            } => {
                let local = *kind == LabelKind::Local;
                let gtk = env.theme == DesktopTheme::Ubuntu;
                // KiCad 7's Label Properties at 1280x800 (global and hierarchical labels
                // add the Shape choices to the right of the Formatting group).
                let body = w::dialog(p, &c, env.theme, w, h, 977, 421, dialog.title());
                let (ox, oy) = w::dialog_origin(body);
                let at = |x: i32, y: i32, w: u32, h: u32| Rect::new(ox + x, oy + y, w, h);
                p.label(
                    ox + 13,
                    oy + 40,
                    50,
                    "Label:",
                    w::TEXT,
                    w::INK,
                    false,
                    Align::Left,
                );
                // The text is typed into a combo box's entry (it remembers past labels).
                p.region(at(61, 32, 903, 34), "kicad:dlg:history", "");
                w::announce(p, "combobox", None);
                w::field_named(
                    p,
                    &c,
                    at(61, 32, 867, 34),
                    text,
                    "text",
                    "",
                    focus == Some("text"),
                );
                let mark = p.scene.nodes.len();
                if gtk {
                    // KiCad's syntax help is a hyperlink: GTK draws it as text in the
                    // theme's link colour, underlined 2 px deep, with no frame.
                    let r = at(882, 67, 77, 24);
                    p.button(r, Color::TRANSPARENT, 0, "kicad:dlg:syntax", "Syntax help");
                    let link = Color::rgb(172, 57, 17);
                    let tw = p.label(
                        r.x,
                        r.y + 2,
                        r.width,
                        "Syntax help",
                        w::TEXT,
                        link,
                        false,
                        Align::Left,
                    );
                    w::presentational(p);
                    p.box_(Rect::new(r.x + 1, r.y + 16, tw, 2), link, 0);
                } else {
                    w::button(
                        p,
                        &c,
                        at(882, 67, 77, 24),
                        "Syntax help",
                        "kicad:dlg:syntax",
                        false,
                    );
                }
                w::insensitive_since(p, mark);
                // A group's title: under Ubuntu's theme announced at its words' width,
                // as a static box's (see `w::static_box`).
                if gtk {
                    let tw = p.label(
                        ox + 6,
                        oy + 95,
                        200,
                        "Fields",
                        w::TEXT,
                        w::INK,
                        false,
                        Align::Left,
                    );
                    w::label_box(p, Rect::new(ox + 6, oy + 96, tw, 18), "Fields");
                } else {
                    p.label(
                        ox + 6,
                        oy + 96,
                        200,
                        "Fields",
                        w::TEXT,
                        w::INK,
                        false,
                        Align::Left,
                    );
                }
                w::grid(
                    p,
                    at(12, 119, 955, 100),
                    &[
                        ("Name", 200),
                        ("Value", 300),
                        ("Show", 80),
                        ("H Align", 120),
                        ("V Align", 120),
                        ("Italic", 135),
                    ],
                    25,
                );
                for (x, bitmap) in [
                    (12, "small_plus_16"),
                    (41, "small_up_16"),
                    (70, "small_down_16"),
                    (124, "small_trash_16"),
                ] {
                    let r = at(x, 229, 24, 24);
                    p.border(r, w::WHITE, 3, w::EDGE);
                    w::bitmap(p, r.x + 4, r.y + 4, bitmap, 16, true);
                }
                // A group's title: under Ubuntu's theme announced at its words' width,
                // as a static box's (see `w::static_box`).
                if gtk {
                    let tw = p.label(
                        ox + 6,
                        oy + 266,
                        200,
                        "Formatting",
                        w::TEXT,
                        w::INK,
                        false,
                        Align::Left,
                    );
                    w::label_box(p, Rect::new(ox + 6, oy + 267, tw, 18), "Formatting");
                } else {
                    p.label(
                        ox + 6,
                        oy + 267,
                        200,
                        "Formatting",
                        w::TEXT,
                        w::INK,
                        false,
                        Align::Left,
                    );
                }
                p.label(
                    ox + 12,
                    oy + 293,
                    60,
                    "Font:",
                    w::TEXT,
                    w::INK,
                    false,
                    Align::Left,
                );
                w::choice(
                    p,
                    &c,
                    at(79, 285, 289, 34),
                    "Default Font",
                    "Font",
                    "kicad:dlg:font",
                    false,
                );
                p.label(
                    ox + 12,
                    oy + 330,
                    70,
                    "Text size:",
                    w::TEXT,
                    w::INK,
                    false,
                    Align::Left,
                );
                let mark = p.scene.nodes.len();
                w::field_named(p, &c, at(79, 322, 150, 34), "1.27", "size", "", false);
                w::insensitive_since(p, mark);
                p.label(
                    ox + 232,
                    oy + 330,
                    30,
                    "mm",
                    w::TEXT,
                    w::INK,
                    false,
                    Align::Left,
                );
                p.label(
                    ox + 274,
                    oy + 330,
                    50,
                    "Color:",
                    w::TEXT,
                    w::INK,
                    false,
                    Align::Left,
                );
                p.border(at(319, 328, 48, 21), Color::rgb(0, 0, 0), 2, w::EDGE);
                if !local {
                    // Global and hierarchical labels have an electrical shape.
                    p.label(
                        ox + 470,
                        oy + 267,
                        200,
                        "Shape",
                        w::TEXT,
                        w::INK,
                        false,
                        Align::Left,
                    );
                    let mut y = oy + 285;
                    for s in SHAPES {
                        w::radio(
                            p,
                            &c,
                            ox + 476,
                            y,
                            s,
                            shape_name(*shape) == s,
                            &format!("kicad:dlg:shape:{s}"),
                        );
                        y += 22;
                    }
                }
                w::button(
                    p,
                    &c,
                    at(788, 365, 85, 34),
                    "Cancel",
                    "kicad:dlg:cancel",
                    false,
                );
                w::button(p, &c, at(879, 365, 85, 34), "OK", "kicad:dlg:ok", true);
            }
            Dialog::Annotate { by_x, reset, log } => {
                let body = w::dialog(p, &c, env.theme, w, h, 520, 400, dialog.title());
                p.label(body.x, body.y, 240, "Order", 13, w::INK, true, Align::Left);
                w::radio(
                    p,
                    &c,
                    body.x,
                    body.y + 22,
                    "Sort symbols by X position",
                    *by_x,
                    "kicad:dlg:order:x",
                );
                w::radio(
                    p,
                    &c,
                    body.x,
                    body.y + 46,
                    "Sort symbols by Y position",
                    !*by_x,
                    "kicad:dlg:order:y",
                );
                let ox = body.x + body.width as i32 / 2;
                p.label(ox, body.y, 240, "Options", 13, w::INK, true, Align::Left);
                w::radio(
                    p,
                    &c,
                    ox,
                    body.y + 22,
                    "Keep existing annotations",
                    !*reset,
                    "kicad:dlg:scope:keep",
                );
                w::radio(
                    p,
                    &c,
                    ox,
                    body.y + 46,
                    "Reset existing annotations",
                    *reset,
                    "kicad:dlg:scope:reset",
                );
                let list = Rect::new(body.x, body.y + 80, body.width, body.height - 122);
                p.border(list, w::WHITE, 2, w::EDGE);
                for (i, line) in log.iter().enumerate() {
                    let y = list.y + 4 + i as i32 * 18;
                    if y + 18 > list.y + list.height as i32 {
                        break;
                    }
                    p.label(
                        list.x + 6,
                        y,
                        list.width - 12,
                        line,
                        12,
                        w::INK,
                        false,
                        Align::Left,
                    );
                }
                let by = body.y + body.height as i32 - 30;
                w::button(
                    p,
                    &c,
                    Rect::new(body.x, by, 130, 28),
                    "Clear Annotation",
                    "kicad:dlg:clear",
                    false,
                );
                w::button(
                    p,
                    &c,
                    Rect::new(body.x + body.width as i32 - 186, by, 90, 28),
                    "Annotate",
                    "kicad:dlg:run",
                    true,
                );
                w::button(
                    p,
                    &c,
                    Rect::new(body.x + body.width as i32 - 88, by, 88, 28),
                    "Close",
                    "kicad:dlg:ok",
                    false,
                );
            }
            Dialog::Erc {
                selected,
                tab,
                hide,
            } => {
                // KiCad 7's checker at 1280x800: a notebook of the violations (each a row
                // with its items under it) and the tests set to be ignored, the severity
                // filter, and the marker and run buttons.
                let body = w::dialog(p, &c, env.theme, w, h, 704, 444, dialog.title());
                let (ox, oy) = w::dialog_origin(body);
                let at = |x: i32, y: i32, w: u32, h: u32| Rect::new(ox + x, oy + y, w, h);
                let v = self.session.erc.as_deref().unwrap_or(&[]);
                let shown = |x: &erc::Violation| match x.severity {
                    erc::Severity::Error => *hide & 1 == 0,
                    erc::Severity::Warning => *hide & 2 == 0,
                };
                p.region(at(6, 30, 687, 304), "kicad:dlg:tabs", "");
                w::announce(p, "tablist", None);
                let count = v.iter().filter(|x| shown(x)).count();
                for (i, (label, x, tw)) in [
                    (format!("Violations ({count})"), 27, 87),
                    ("Ignored Tests (0)".to_owned(), 146, 108),
                ]
                .into_iter()
                .enumerate()
                {
                    let on = *tab as usize == i;
                    let r = at(x - 10, 34, tw + 20, 30);
                    if on {
                        p.border(r, w::WHITE, 3, w::EDGE);
                    }
                    p.button(
                        r,
                        Color::TRANSPARENT,
                        3,
                        &format!("kicad:dlg:tab:{i}"),
                        &label,
                    );
                    w::announce(p, "tab", Some(on));
                    p.label(
                        r.x,
                        r.y + 6,
                        r.width,
                        &label,
                        13,
                        w::INK,
                        false,
                        Align::Center,
                    );
                }
                let list = at(12, 68, 675, 260);
                p.border(list, w::WHITE, 2, w::EDGE);
                if *tab == 0 {
                    let mut y = list.y + 2;
                    for (i, x) in v.iter().enumerate().filter(|(_, x)| shown(x)) {
                        if y + 23 > list.y + list.height as i32 {
                            break;
                        }
                        let on = *selected == Some(i);
                        let sev = match x.severity {
                            erc::Severity::Error => "Error",
                            erc::Severity::Warning => "Warning",
                        };
                        let head = format!("{sev}: {}", x.message);
                        let r = Rect::new(ox + 53, y, 631, 21);
                        let (fill, ink) = c.row(on);
                        p.button(r, fill, 2, &format!("kicad:dlg:select:{i}"), &head);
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
                        p.label(ox + 38, y + 2, 14, "▾", 12, w::MUTED, false, Align::Left);
                        w::presentational(p);
                        p.label(
                            r.x + 2,
                            y + 2,
                            r.width - 4,
                            &head,
                            13,
                            ink,
                            false,
                            Align::Left,
                        );
                        y += 23;
                        for (j, item) in x.items.iter().enumerate() {
                            if y + 23 > list.y + list.height as i32 {
                                break;
                            }
                            let r = Rect::new(ox + 71, y, 613, 21);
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
                    if self.session.erc.is_none() {
                        p.label(
                            list.x + 8,
                            list.y + 8,
                            list.width - 16,
                            "ERC has not been run.",
                            13,
                            w::MUTED,
                            false,
                            Align::Left,
                        );
                    }
                }
                p.label(
                    ox + 16,
                    oy + 347,
                    44,
                    "Show",
                    13,
                    w::INK,
                    false,
                    Align::Left,
                );
                w::checkbox(p, &c, ox + 65, oy + 345, "All", false, "kicad:dlg:show:all");
                w::checkbox(
                    p,
                    &c,
                    ox + 155,
                    oy + 345,
                    "Errors",
                    *hide & 1 == 0,
                    "kicad:dlg:show:errors",
                );
                w::checkbox(
                    p,
                    &c,
                    ox + 288,
                    oy + 345,
                    "Warnings",
                    *hide & 2 == 0,
                    "kicad:dlg:show:warnings",
                );
                let mark = p.scene.nodes.len();
                w::checkbox(
                    p,
                    &c,
                    ox + 443,
                    oy + 345,
                    "Exclusions",
                    false,
                    "kicad:dlg:exclusions",
                );
                w::insensitive_since(p, mark);
                let mark = p.scene.nodes.len();
                w::button(p, &c, at(598, 339, 85, 34), "Save", "kicad:dlg:save", false);
                w::insensitive_since(p, mark);
                w::button(
                    p,
                    &c,
                    at(16, 388, 126, 34),
                    "Delete Marker",
                    "kicad:dlg:delete",
                    false,
                );
                w::button(
                    p,
                    &c,
                    at(155, 388, 154, 34),
                    "Delete All Markers",
                    "kicad:dlg:clear",
                    false,
                );
                w::button(p, &c, at(506, 388, 85, 34), "Close", "kicad:dlg:ok", false);
                w::button(
                    p,
                    &c,
                    at(597, 388, 89, 34),
                    "Run ERC",
                    "kicad:dlg:run",
                    true,
                );
            }
            Dialog::Netlist { spice, log } => {
                let body = w::dialog(p, &c, env.theme, w, h, 520, 320, dialog.title());
                let y = w::tabs(
                    p,
                    &c,
                    body.x,
                    body.y,
                    &["KiCad", "Spice"],
                    usize::from(*spice),
                    "kicad:dlg:format:",
                );
                let _ = y;
                // Tab targets carry an index; map it back to the format names.
                let name = self
                    .session
                    .project
                    .as_ref()
                    .map(|p| p.file(if *spice { "cir" } else { "net" }))
                    .unwrap_or_default();
                p.label(
                    body.x,
                    body.y + 40,
                    body.width,
                    &format!("Output file: {name}"),
                    12,
                    w::MUTED,
                    false,
                    Align::Left,
                );
                for (i, line) in log.iter().enumerate() {
                    p.label(
                        body.x,
                        body.y + 68 + i as i32 * 18,
                        body.width,
                        line,
                        12,
                        w::INK,
                        false,
                        Align::Left,
                    );
                }
                let by = body.y + body.height as i32 - 30;
                w::button(
                    p,
                    &c,
                    Rect::new(body.x + body.width as i32 - 216, by, 120, 28),
                    "Export Netlist",
                    "kicad:dlg:export",
                    true,
                );
                w::button(
                    p,
                    &c,
                    Rect::new(body.x + body.width as i32 - 88, by, 88, 28),
                    "Close",
                    "kicad:dlg:cancel",
                    false,
                );
            }
            Dialog::Bom { log } => {
                let body = w::dialog(p, &c, env.theme, w, h, 822, 444, dialog.title());
                let cols = [
                    (0, "Reference"),
                    (150, "Value"),
                    (260, "Footprint"),
                    (560, "Qty"),
                ];
                for (x, t) in cols {
                    p.label(body.x + x, body.y, 120, t, 12, w::MUTED, true, Align::Left);
                }
                let rows = netlist::bom_rows(&self.session.schematic);
                for (i, (refs, value, _, fp, _)) in rows.iter().enumerate() {
                    let y = body.y + 20 + i as i32 * 20;
                    if y > body.y + body.height as i32 - 110 {
                        break;
                    }
                    p.label(
                        body.x,
                        y,
                        145,
                        &refs.join(","),
                        12,
                        w::INK,
                        false,
                        Align::Left,
                    );
                    p.label(body.x + 150, y, 105, value, 12, w::INK, false, Align::Left);
                    p.label(
                        body.x + 260,
                        y,
                        295,
                        fp.split(':').nth(1).unwrap_or(fp),
                        12,
                        w::INK,
                        false,
                        Align::Left,
                    );
                    p.label(
                        body.x + 560,
                        y,
                        40,
                        &refs.len().to_string(),
                        12,
                        w::INK,
                        false,
                        Align::Left,
                    );
                }
                let name = self
                    .session
                    .project
                    .as_ref()
                    .map(|p| p.file("csv"))
                    .unwrap_or_default();
                p.label(
                    body.x,
                    body.y + body.height as i32 - 80,
                    body.width,
                    &format!("Output file: {name}"),
                    12,
                    w::MUTED,
                    false,
                    Align::Left,
                );
                for (i, line) in log.iter().rev().take(1).enumerate() {
                    p.label(
                        body.x,
                        body.y + body.height as i32 - 60 + i as i32 * 18,
                        body.width,
                        line,
                        12,
                        w::INK,
                        false,
                        Align::Left,
                    );
                }
                let by = body.y + body.height as i32 - 30;
                w::button(
                    p,
                    &c,
                    Rect::new(body.x + body.width as i32 - 186, by, 90, 28),
                    "Export",
                    "kicad:dlg:export",
                    true,
                );
                w::button(
                    p,
                    &c,
                    Rect::new(body.x + body.width as i32 - 88, by, 88, 28),
                    "Close",
                    "kicad:dlg:cancel",
                    false,
                );
            }
            _ => {}
        }
    }

    pub(super) fn sch_page(&self, page: &mut cw_protocol::Page) {
        use cw_protocol::PageElement as E;
        for (id, label) in [
            ("kicad:sch:save", "Save"),
            ("kicad:sch:tool:select", "Select"),
            ("kicad:sch:tool:symbol", "Add Symbol"),
            ("kicad:sch:tool:power", "Add Power"),
            ("kicad:sch:tool:wire", "Add Wire"),
            ("kicad:sch:tool:label", "Add Label"),
            ("kicad:sch:tool:global", "Add Global Label"),
            ("kicad:sch:tool:noconnect", "Add No Connect"),
            ("kicad:sch:tool:junction", "Add Junction"),
            ("kicad:sch:tool:bus", "Add Bus"),
            ("kicad:sch:tool:entry", "Add Bus Entry"),
            ("kicad:sch:tool:hlabel", "Add Hierarchical Label"),
            ("kicad:sch:tool:sheet", "Add Sheet"),
            ("kicad:sch:tool:sheetpin", "Add Sheet Pin"),
            ("kicad:sch:leave", "Leave Sheet"),
            ("kicad:sch:symed", "Symbol Editor"),
            ("kicad:sch:fped", "Footprint Editor"),
            ("kicad:sch:annotate", "Annotate"),
            ("kicad:sch:erc", "ERC"),
            ("kicad:sch:netlist", "Export Netlist"),
            ("kicad:sch:bom", "Generate BOM"),
            ("kicad:sch:simulator", "Simulator"),
            ("kicad:sch:update-pcb", "Update PCB from Schematic"),
        ] {
            page.elements.push(E::Button {
                id: id.into(),
                text: label.into(),
                action: act(id),
                style: None,
            });
        }
        page.elements.push(E::Text {
            id: "kicad-sheet".into(),
            text: format!("Sheet {}", self.sheet_path_name()),
        });
        for (i, (path, _, _, _)) in self.session.schematic.sheets_flat().iter().enumerate() {
            let id = format!("kicad:sch:goto:{i}");
            page.elements.push(E::Button {
                id: id.clone(),
                text: format!("Go to sheet {path}"),
                action: act(&id),
                style: None,
            });
        }
        let s = self.sheet();
        for sym in &s.symbols {
            page.elements.push(E::Text {
                id: format!("kicad-symbol-{}", sym.id),
                text: format!(
                    "{} {} ({}) at {}, {} mils",
                    sym.unit_reference(),
                    sym.value(),
                    sym.lib_id,
                    sym.pos.x,
                    sym.pos.y
                ),
            });
        }
        for sh in &s.sheets {
            let id = format!("kicad:sch:enter:{}", sh.id);
            page.elements.push(E::Button {
                id: id.clone(),
                text: format!(
                    "Open sheet {} ({}), pins {}",
                    sh.name,
                    sh.file,
                    sh.pins
                        .iter()
                        .map(|p| p.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
                action: act(&id),
                style: None,
            });
        }
        page.elements.push(E::Text {
            id: "kicad-wires".into(),
            text: format!(
                "{} wires, {} buses, {} bus entries, {} labels, {} junctions",
                s.wires.iter().filter(|w| !w.bus).count(),
                s.wires.iter().filter(|w| w.bus).count(),
                s.bus_entries.len(),
                s.labels.len(),
                s.junctions.len()
            ),
        });
        if let Some(v) = &self.session.erc {
            for (i, x) in v.iter().enumerate() {
                page.elements.push(E::Text {
                    id: format!("kicad-erc-{i}"),
                    text: format!("{:?}: {} ({})", x.severity, x.message, x.items.join("; ")),
                });
            }
        }
        if let Some(Dialog::Chooser { power, .. }) = &self.ui.dialog {
            let project = self.session.sym_libs.iter().flat_map(|l| l.symbols.iter());
            for lib in project
                .chain(symbols::library().iter())
                .filter(|l| l.power == *power)
            {
                let id = format!("kicad:dlg:pick:{}", lib.lib_id);
                page.elements.push(E::Button {
                    id: id.clone(),
                    text: lib.lib_id.clone(),
                    action: act(&id),
                    style: None,
                });
            }
        }
    }
}

/// Whether a symbol's `Sim.Params` make a model the simulator accepts.
pub(super) fn check_model(spice: Spice, params: &str) -> Result<(), String> {
    let kind = match spice {
        Spice::Diode => "D",
        Spice::Npn => "NPN",
        Spice::Pnp => "PNP",
        Spice::Nmos => "NMOS",
        Spice::Pmos => "PMOS",
        _ => return Ok(()),
    };
    cw_eda::spice::parse(&format!(
        "check\n.model m {kind}({params})\nR1 a 0 1\n.op\n.end"
    ))
    .map(|_| ())
    .map_err(|e| format!("Sim.Params: {}", e.trim_start_matches("line 2: ")))
}

fn describe_selection(k: &Kicad) -> String {
    let sel = k.selected();
    match sel.as_slice() {
        [] => String::new(),
        [Item::Symbol(id)] => k
            .sheet()
            .symbol(*id)
            .map(|s| format!("{} {} ({})", s.unit_reference(), s.value(), s.lib_id))
            .unwrap_or_default(),
        [Item::Sheet(id)] => k
            .sheet()
            .sheet(*id)
            .map(|s| {
                format!(
                    "Sheet {} ({}); double-click to open it, E for its properties",
                    s.name, s.file
                )
            })
            .unwrap_or_default(),
        items => format!("{} items selected", items.len()),
    }
}

/// The world's date, as a netlist's `(date …)` records when it was exported.
pub(super) fn date(clock_us: u64) -> String {
    let d = crate::desktop_scene::shared::CalendarDate::from_clock(clock_us);
    format!("{:04}-{:02}-{:02}", d.year, d.month, d.day)
}

/// The Schematic Editor's menus, as KiCad has them; what the simulation does not carry out
/// is shown and announced disabled.
fn sch_menus(k: &Kicad) -> Vec<(&'static str, Vec<MenuItem>)> {
    let has_sel = !k.selected().is_empty();
    let sel = |t: &str| -> Result<String, &'static str> {
        if has_sel {
            Ok(t.to_owned())
        } else {
            Err("nothing is selected")
        }
    };
    let proj = |t: &str| -> Result<String, &'static str> {
        if k.session.project.is_some() {
            Ok(t.to_owned())
        } else {
            Err("no project is open")
        }
    };
    let a = MenuItem::absent;
    vec![
        (
            "File",
            vec![
                MenuItem::new("Save", "Ctrl+S", proj("kicad:sch:save")),
                a("Save Current Sheet Copy As...", ""),
                a("Revert", ""),
                a("Insert Schematic Sheet Content...", "").sep(),
                MenuItem::submenu("Import", vec![a("Footprint Assignments...", "")]),
                MenuItem::submenu(
                    "Export",
                    vec![
                        a("Drawing to Clipboard", ""),
                        MenuItem::new("Netlist...", "", proj("kicad:sch:netlist")),
                        a("Symbols to Library...", ""),
                        a("Symbols to New Library...", ""),
                    ],
                ),
                a("Schematic Setup...", ""),
                a("Page Settings...", ""),
                a("Print...", "Ctrl+P"),
                a("Plot...", ""),
                a("Close", "Ctrl+W"),
            ],
        ),
        (
            "Edit",
            vec![
                MenuItem::new(
                    "Undo",
                    "Ctrl+Z",
                    if k.session.sch_history.past.is_empty() {
                        Err("nothing to undo")
                    } else {
                        Ok("kicad:sch:undo".into())
                    },
                ),
                MenuItem::new(
                    "Redo",
                    "Ctrl+Y",
                    if k.session.sch_history.future.is_empty() {
                        Err("nothing to redo")
                    } else {
                        Ok("kicad:sch:redo".into())
                    },
                ),
                a("Cut", "Ctrl+X").sep(),
                a("Copy", "Ctrl+C"),
                a("Paste", "Ctrl+V"),
                a("Paste Special...", "Ctrl+Shift+V"),
                MenuItem::new("Delete", "Del", sel("kicad:sch:delete")),
                a("Select All", "Ctrl+A"),
                a("Find", "Ctrl+F"),
                a("Find and Replace", "Ctrl+Alt+F"),
                a("Interactive Delete Tool", ""),
                a("Edit Text & Graphics Properties...", ""),
                a("Change Symbols...", ""),
                a("Edit Sheet Page Number...", ""),
            ],
        ),
        (
            "View",
            vec![
                a("Symbol Library Browser", ""),
                a("Hierarchy Navigator", "Ctrl+H"),
                a("Navigate Back", "Alt+Left"),
                MenuItem::new(
                    "Navigate Up",
                    "Alt+Up",
                    if k.ui.sch.path.is_empty() {
                        Err("this is the root sheet")
                    } else {
                        Ok("kicad:sch:leave".into())
                    },
                ),
                a("Navigate Forward", "Alt+Right"),
                a("Previous Sheet", "Page Up"),
                a("Next Sheet", "Page Down"),
                MenuItem::new("Zoom In", "F1", Ok("kicad:sch:zoom:in".into())).sep(),
                MenuItem::new("Zoom Out", "F2", Ok("kicad:sch:zoom:out".into())),
                MenuItem::new("Zoom to Fit", "Home", Ok("kicad:sch:zoom:fit".into())),
                MenuItem::new(
                    "Zoom to Objects",
                    "Ctrl+Home",
                    if k.sheet().symbols.is_empty()
                        && k.sheet().wires.is_empty()
                        && k.sheet().sheets.is_empty()
                    {
                        Err("the sheet is empty")
                    } else {
                        Ok("kicad:sch:zoom:objects".into())
                    },
                ),
                a("Zoom to Selection", "Ctrl+F5"),
                a("Refresh", "F5"),
                MenuItem::new("Show Grid", "", Ok("kicad:sch:grid".into())),
                a("Grid Properties...", ""),
                MenuItem::submenu(
                    "Units",
                    vec![
                        MenuItem::new("Inches", "", Ok("kicad:sch:unit:2".into())),
                        MenuItem::new("Mils", "", Ok("kicad:sch:unit:1".into())),
                        MenuItem::new("Millimeters", "", Ok("kicad:sch:unit:0".into())),
                    ],
                ),
                a("Full-Window Crosshairs", ""),
                a("Show Hidden Pins", ""),
                a("Show Hidden Fields", ""),
                a("Show ERC Errors", ""),
                a("Show ERC Warnings", ""),
                a("Show ERC Exclusions", ""),
            ],
        ),
        (
            "Place",
            vec![
                MenuItem::new("Add Symbol", "A", Ok("kicad:sch:tool:symbol".into())),
                MenuItem::new("Add Power", "P", Ok("kicad:sch:tool:power".into())),
                MenuItem::new("Add Wire", "W", Ok("kicad:sch:tool:wire".into())),
                MenuItem::new("Add Bus", "B", Ok("kicad:sch:tool:bus".into())),
                MenuItem::new(
                    "Add Wire to Bus Entry",
                    "Z",
                    Ok("kicad:sch:tool:entry".into()),
                ),
                MenuItem::new(
                    "Add No Connect Flag",
                    "Q",
                    Ok("kicad:sch:tool:noconnect".into()),
                ),
                MenuItem::new("Add Junction", "J", Ok("kicad:sch:tool:junction".into())),
                MenuItem::new("Add Label", "L", Ok("kicad:sch:tool:label".into())),
                a("Add Net Class Directive", ""),
                MenuItem::new(
                    "Add Global Label",
                    "Ctrl+L",
                    Ok("kicad:sch:tool:global".into()),
                ),
                MenuItem::new(
                    "Add Hierarchical Label",
                    "H",
                    if k.ui.sch.path.is_empty() {
                        Err("hierarchical labels belong in a sub-sheet")
                    } else {
                        Ok("kicad:sch:tool:hlabel".into())
                    },
                )
                .sep(),
                MenuItem::new("Add Sheet", "S", Ok("kicad:sch:tool:sheet".into())),
                MenuItem::new(
                    "Import Sheet Pin",
                    "",
                    if k.sheet().sheets.is_empty() {
                        Err("this sheet has no sheet symbols")
                    } else {
                        Ok("kicad:sch:tool:sheetpin".into())
                    },
                ),
                a("Add Text", "T"),
                a("Add Text Box", ""),
                a("Add Rectangle", ""),
                a("Add Circle", ""),
                a("Add Arc", ""),
                a("Add Lines", "I"),
                a("Add Image", ""),
            ],
        ),
        (
            "Inspect",
            vec![
                MenuItem::new("Electrical Rules Checker", "", Ok("kicad:sch:erc".into())),
                a("Previous Marker", ""),
                a("Next Marker", ""),
                a("Exclude Marker", ""),
                MenuItem::new("Simulator", "", proj("kicad:sch:simulator")).sep(),
            ],
        ),
        (
            "Tools",
            vec![
                MenuItem::new(
                    "Update PCB from Schematic...",
                    "F8",
                    proj("kicad:sch:update-pcb"),
                ),
                MenuItem::new("Switch to PCB Editor", "", proj("kicad:sch:pcb")),
                MenuItem::new("Symbol Editor", "", proj("kicad:sch:symed")).sep(),
                a("Update Symbols from Library...", ""),
                a("Rescue Symbols...", ""),
                a("Remap Legacy Library Symbols...", ""),
                a("Edit Symbol Fields...", ""),
                a("Edit Symbol Library Links...", ""),
                MenuItem::new("Annotate Schematic...", "", Ok("kicad:sch:annotate".into())),
                a("Assign Footprints...", ""),
                MenuItem::new("Generate BOM...", "", proj("kicad:sch:bom")),
                a("Update Schematic from PCB...", ""),
            ],
        ),
        (
            "Preferences",
            vec![
                a("Configure Paths...", ""),
                a("Manage Symbol Libraries...", ""),
                a("Preferences...", "Ctrl+,"),
                w::languages(),
            ],
        ),
        ("Help", w::help_menu()),
    ]
}

/// The chooser's group of symbols placed before, as KiCad names it.
const RECENT: &str = "-- Recently Used --";

/// A symbol library's description, as KiCad 7's standard library table gives it (read off
/// the recorded choosers); None for a library this simulation does not know one for.
fn library_description(lib: &str) -> Option<&'static str> {
    Some(match lib {
        "4xxx" => "4xxx series symbols",
        "4xxx_IEEE" => "4xxx series IEEE symbols",
        "74xGxx" => "74xGxx symbols",
        "74xx" => "74xx symbols",
        "Amplifier_Audio" => "Amplifier for audio applications",
        "Analog_ADC" => "Analog to digital converters",
        "Analog_Switch" => "Analog switches",
        "Audio" => "Audio devices",
        "Battery_Management" => "Battery management ICs",
        "Connector" => "Connector symbols (Examples: Terminal Block, D-SUB, DIN, USB...)",
        "Connector_Generic" => "Generic connector symbols",
        "Connector_Generic_MountingPin" => "Generic connectors with mechanical mounting pin",
        "Connector_Generic_Shielded" => "Generic shielded connector symbols",
        "Device" => "Generic symbols for common devices",
        "Diode" => "Diodes",
        "Diode_Laser" => "Laser diodes",
        "Display_Character" => "Character displays. (n-Segment, dot-matrix, ...)",
        "Simulation_SPICE" => {
            "Symbols specialized for SPICE circuit simulation (including ngspice)."
        }
        "Timer" => "Assorted timer devices",
        "power" => "Power symbols, special power flags",
        _ => return None,
    })
}
