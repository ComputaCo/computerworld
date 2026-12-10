//! FreeCAD 1.0.2's task panels for datum planes, primitives, holes, fillets and patterns,
//! laid out and announced as a real capture shows them (AT-SPI on Ubuntu, FreeCAD Light).
//! A row backed by one of the simulator's task parameters edits it under the usual
//! interaction ids (`field:task:…`, `choice:…task/…`, `task:toggle:…`); a row FreeCAD has
//! and this simulator does not carry out is listed, enabled or not as FreeCAD has it, and
//! takes a click without effect.
use super::render::{
    announce, announce_as, checkbox, insensitive, section, spin_field, unexposed, DIM, EDGE, INK,
    WHITE,
};
use super::tasks::Param;
use super::*;
use cw_scene::{Color, Rect};

/// Where a control's state comes from: a simulated task parameter, or a fixed state for a
/// control this simulator lists but does not carry out.
#[derive(Clone, Copy)]
enum Src {
    Param(&'static str),
    Off {
        text: &'static str,
        on: bool,
        enabled: bool,
    },
}
const fn off(text: &'static str) -> Src {
    Src::Off {
        text,
        on: false,
        enabled: true,
    }
}
const fn off_on(text: &'static str) -> Src {
    Src::Off {
        text,
        on: true,
        enabled: true,
    }
}
const fn dis(text: &'static str) -> Src {
    Src::Off {
        text,
        on: false,
        enabled: false,
    }
}
const fn dis_on(text: &'static str) -> Src {
    Src::Off {
        text,
        on: true,
        enabled: false,
    }
}

/// One cell of a row: its kind and the share of the panel's width it takes (percent).
#[derive(Clone)]
enum Cell {
    Label(String),
    Spin(Src),
    Combo(Src),
    Check(&'static str, Src),
    Radio(&'static str, Src),
    /// A read-only text box and the text it shows.
    TextBox(String),
    /// A label centred in its cell.
    Centred(String),
}

/// A row of the panel.
#[derive(Clone)]
enum Row {
    /// A box header (FreeCAD's task box title, a button).
    Header(String),
    Cells(Vec<(Cell, u32)>),
    /// A list with its rows' names and height.
    List(Vec<String>, u32),
    /// A Qt group box opens (true) or closes (false): the rows between sit in its frame,
    /// 12 px in from each side.
    Group(bool),
}

fn cells(v: Vec<(Cell, u32)>) -> Row {
    Row::Cells(v)
}
fn lab(s: &str) -> Cell {
    Cell::Label(s.to_owned())
}

/// The value Qt reports for a FreeCAD spin box through AT-SPI: a quantity spin box reads
/// 0 whatever it shows, an integer one (Occurrences) its minimum.
fn spin_value(name: &str) -> &'static str {
    if name == "Occurrences" {
        "-2.14748e+09"
    } else {
        "0"
    }
}

/// The panel FreeCAD shows for the feature being edited, when it is one of these.
fn spec(cad: &Cad, f: &FeatureEdit, kind: &Feature) -> Option<Vec<Row>> {
    let unattached = f.unattached;
    // What the attachment's first reference holds, as its box shows it.
    let support = match kind {
        Feature::DatumPlane {
            support: cw_cad::document::Support::Plane { plane },
            ..
        } => plane.name().to_owned(),
        Feature::DatumPlane {
            support: cw_cad::document::Support::Datum { datum },
            ..
        } => cad.label_of(datum),
        _ => String::new(),
    };
    let attach = |mode: &str, modes: &[&str]| -> Vec<Row> {
        let mut v = vec![cells(vec![(
            Cell::Centred(if unattached {
                "Not attached".to_owned()
            } else {
                format!("Attached with mode {mode}")
            }),
            100,
        )])];
        for i in 0..4 {
            let (name, src) = match i {
                0 if unattached => ("Selecting...", off_on("")),
                0 => ("Plane", off("")),
                1 if !unattached => ("Reference2", off("")),
                1 => ("Reference2", dis("")),
                2 => ("Reference3", dis("")),
                _ => ("Reference4", dis("")),
            };
            // Each reference's button, and the box naming what it holds.
            let text = match i {
                0 if !unattached && !support.is_empty() => support.clone(),
                _ => "No reference selected".to_owned(),
            };
            v.push(cells(vec![
                (Cell::Check(name, src), 26),
                (Cell::TextBox(text), 72),
            ]));
        }
        v.push(cells(vec![(lab("Attachment mode:"), 100)]));
        v.push(Row::List(
            modes.iter().map(|m| (*m).to_owned()).collect(),
            192,
        ));
        v
    };
    // The attachment offset group: x and y not simulated, z the simulated offset.
    // The "Attachment Offset (in local coordinates)" group box, then Flip sides.
    let offsets = |z: Src| -> Vec<Row> {
        let o = |s: Src| if unattached { dis("0.00 mm") } else { s };
        vec![
            Row::Group(true),
            cells(vec![
                (lab("In x-direction:"), 32),
                (Cell::Spin(o(off("0.00 mm"))), 66),
            ]),
            cells(vec![
                (lab("In y-direction:"), 32),
                (Cell::Spin(o(off("0.00 mm"))), 66),
            ]),
            cells(vec![(lab("In z-direction:"), 32), (Cell::Spin(o(z)), 66)]),
            cells(vec![
                (lab("Around x-axis:"), 32),
                (Cell::Spin(o(off("0.00 °"))), 66),
            ]),
            cells(vec![
                (lab("Around y-axis:"), 32),
                (Cell::Spin(o(off("0.00 °"))), 66),
            ]),
            cells(vec![
                (lab("Around z-axis:"), 32),
                (Cell::Spin(o(off("0.00 °"))), 66),
            ]),
            Row::Group(false),
            cells(vec![(Cell::Check("Flip sides", o(off(""))), 100)]),
        ]
    };
    let transformed = |what: &str, originals: &[String], rows: Vec<Row>| -> Vec<Row> {
        let mut v = vec![
            Row::Header("Transformed feature messages".into()),
            cells(vec![(lab("Transformation succeeded\n"), 100)]),
            Row::Header(format!("{what} parameters")),
            cells(vec![(Cell::Radio("Transform body", off("")), 100)]),
            cells(vec![(
                Cell::Radio("Transform tool shapes", off_on("")),
                100,
            )]),
            cells(vec![
                (Cell::Check("Add feature", off("")), 50),
                (Cell::Check("Remove feature", off("")), 50),
            ]),
            Row::List(originals.iter().map(|o| cad.label_of(o)).collect(), 120),
        ];
        v.extend(rows);
        v
    };
    Some(match kind {
        Feature::DatumPlane { .. } => {
            let mut v = vec![Row::Header("Datum Plane parameters".into())];
            v.extend(attach(
                "Plane face",
                if unattached {
                    &[
                        "Deactivated",
                        "Translate origin",
                        "Object's XY",
                        "Object's XZ",
                        "Object's YZ",
                        "Plane face",
                        "Tangent to surface",
                        "Normal to edge",
                        "Frenet NB",
                        "Frenet TN",
                        "Frenet TB",
                    ]
                } else {
                    &[
                        "Deactivated",
                        "Object's XY",
                        "Object's XZ",
                        "Object's YZ",
                        "Plane face",
                        "Inertia 2-3",
                        "Tangent to surface (add Vertex)",
                        "Inertia 2-3 (add more references)",
                        "XY parallel to plane (add more references)",
                    ]
                },
            ));
            v.extend(offsets(Src::Param("AttachmentOffset")));
            v
        }
        Feature::Primitive { shape, .. } => {
            let dims: Vec<Row> = match shape {
                cw_cad::document::Primitive::Box { .. } => ["Length", "Width", "Height"]
                    .iter()
                    .map(|d| {
                        cells(vec![
                            (lab(&format!("{d}:")), 35),
                            (Cell::Spin(Src::Param(d)), 65),
                        ])
                    })
                    .collect(),
                _ => vec![
                    cells(vec![
                        (lab("Radius:"), 40),
                        (Cell::Spin(Src::Param("Radius")), 60),
                    ]),
                    cells(vec![
                        (lab("Height:"), 40),
                        (Cell::Spin(Src::Param("Height")), 60),
                    ]),
                    cells(vec![
                        (lab("Angle in first direction:"), 40),
                        (Cell::Spin(off("0.00 °")), 60),
                    ]),
                    cells(vec![
                        (lab("Angle in second direction:"), 40),
                        (Cell::Spin(off("0.00 °")), 60),
                    ]),
                    cells(vec![
                        (lab("Rotation angle:"), 42),
                        (Cell::Spin(Src::Param("Angle")), 58),
                    ]),
                ],
            };
            let mut v = vec![Row::Header("Primitive parameters".into())];
            v.extend(dims);
            v.push(Row::Header("Attachment".into()));
            v.extend(attach(
                "XY on plane",
                &[
                    "Deactivated",
                    "Translate origin",
                    "Object's X Y Z",
                    "Object's X Z Y",
                    "Object's Y Z X",
                    "XY on plane",
                    "XY tangent to surface",
                    "Z tangent to edge",
                    "Frenet NBT",
                ],
            ));
            v.extend(offsets(Src::Param("AttachmentOffset")));
            v
        }
        Feature::Hole { .. } => vec![
            Row::Header("Hole parameters".into()),
            cells(vec![(lab("Profile"), 12), (Cell::Combo(off("None")), 88)]),
            cells(vec![
                (lab("Size"), 25),
                (Cell::Combo(dis("None")), 25),
                (lab("Clearance"), 26),
                (Cell::Combo(dis("Standard")), 24),
            ]),
            cells(vec![
                (lab("Diameter"), 50),
                (Cell::Spin(Src::Param("Diameter")), 50),
            ]),
            cells(vec![
                (lab("Depth"), 23),
                (Cell::Combo(Src::Param("DepthType")), 27),
                (Cell::Spin(Src::Param("Depth")), 50),
            ]),
            cells(vec![
                (Cell::Check("Reversed", off("")), 30),
                (Cell::Check("Tapered", off("")), 20),
                (Cell::Spin(dis("90.00 °")), 50),
            ]),
            Row::Group(true),
            cells(vec![
                (Cell::Check("Threaded", dis("")), 38),
                (lab("Class"), 11),
                (Cell::Combo(dis("None")), 51),
            ]),
            cells(vec![
                (lab("Depth"), 12),
                (Cell::Combo(dis("Hole depth")), 37),
                (Cell::Spin(dis("0.00 mm")), 51),
            ]),
            cells(vec![
                (lab("Direction"), 25),
                (Cell::Radio("Left hand", dis("")), 24),
                (Cell::Radio("Right hand", dis_on("")), 51),
            ]),
            cells(vec![
                (Cell::Check("Model Thread", dis("")), 49),
                (Cell::Check("Update thread view", dis("")), 51),
            ]),
            cells(vec![
                (Cell::Check("Custom Clearance", dis("")), 49),
                (Cell::Spin(dis("0.00 mm")), 51),
            ]),
            Row::Group(false),
            Row::Group(true),
            cells(vec![
                (lab("Hole Cut Type"), 49),
                (Cell::Combo(Src::Param("CutType")), 51),
            ]),
            cells(vec![
                (lab("Diameter"), 49),
                (Cell::Spin(Src::Param("CutDiameter")), 51),
            ]),
            cells(vec![
                (lab("Depth"), 49),
                (Cell::Spin(Src::Param("CutDepth")), 51),
            ]),
            cells(vec![
                (lab("Countersink angle"), 49),
                (Cell::Spin(Src::Param("CutAngle")), 51),
            ]),
            cells(vec![(Cell::Check("Custom values", dis("")), 100)]),
            Row::Group(false),
            Row::Group(true),
            cells(vec![
                (lab("Drill Point"), 37),
                (Cell::Radio("Flat", Src::Param("DrillPoint")), 63),
            ]),
            cells(vec![
                (lab(""), 37),
                (Cell::Radio("Angled", Src::Param("DrillPoint")), 18),
                (Cell::Spin(Src::Param("DrillAngle")), 45),
            ]),
            cells(vec![(
                Cell::Check("Take into account for depth", off("")),
                100,
            )]),
            Row::Group(false),
        ],
        Feature::Fillet { edges, .. } => vec![
            Row::Header("Fillet parameters".into()),
            cells(vec![(Cell::Check("Select", Src::Param("select")), 22)]),
            Row::List(edges.iter().map(|e| e.name.clone()).collect(), 192),
            cells(vec![
                (lab("Radius:"), 25),
                (Cell::Spin(Src::Param("Radius")), 75),
            ]),
            cells(vec![(
                Cell::Check("Use All Edges", Src::Param("UseAllEdges")),
                100,
            )]),
        ],
        Feature::LinearPattern { originals, .. } => transformed(
            "LinearPattern",
            originals,
            vec![
                cells(vec![
                    (lab("Direction"), 31),
                    (Cell::Combo(Src::Param("Direction")), 69),
                ]),
                cells(vec![(
                    Cell::Check("Reverse direction", Src::Param("Reversed")),
                    100,
                )]),
                cells(vec![
                    (lab("Mode"), 50),
                    (Cell::Combo(off("Overall Length")), 50),
                ]),
                cells(vec![
                    (lab("Length"), 25),
                    (Cell::Spin(Src::Param("Length")), 75),
                ]),
                cells(vec![
                    (lab("Occurrences"), 50),
                    (Cell::Spin(Src::Param("Occurrences")), 50),
                ]),
                cells(vec![(Cell::Check("Update view", off_on("")), 100)]),
            ],
        ),
        Feature::PolarPattern { originals, .. } => transformed(
            "PolarPattern",
            originals,
            vec![
                cells(vec![
                    (lab("Axis"), 31),
                    (Cell::Combo(Src::Param("Axis")), 69),
                ]),
                cells(vec![(
                    Cell::Check("Reverse direction", Src::Param("Reversed")),
                    100,
                )]),
                cells(vec![
                    (lab("Mode"), 50),
                    (Cell::Combo(off("Overall Angle")), 50),
                ]),
                cells(vec![
                    (lab("Angle"), 50),
                    (Cell::Spin(Src::Param("Angle")), 50),
                ]),
                cells(vec![
                    (lab("Occurrences"), 50),
                    (Cell::Spin(Src::Param("Occurrences")), 50),
                ]),
                cells(vec![(Cell::Check("Update view", off_on("")), 100)]),
            ],
        ),
        _ => return None,
    })
}

/// How far a row moves the next one down, as Qt's form layouts space FreeCAD's panels:
/// a row with an input 31 px, a check box 28, a radio button 24, a label 23 (a two-line
/// message 50); a list its height and 6; a box header 35 to its first row, and 25 more
/// after the box before it (its frame and the gap between boxes).
fn advance(row: &Row, first: bool) -> i32 {
    match row {
        Row::Header(_) if first => 35,
        Row::Header(_) => 60,
        // A group box's frame starts 2 px below the row before it and its first row 23 px
        // under that; it ends 5 px below its last row.
        Row::Group(true) => 25,
        Row::Group(false) => 5,
        Row::List(_, h) => *h as i32 + 6,
        Row::Cells(cs) => {
            let any = |f: &dyn Fn(&Cell) -> bool| cs.iter().any(|(c, _)| f(c));
            if any(&|c| matches!(c, Cell::Label(t) if t.ends_with('\n'))) {
                50
            } else if any(&|c| matches!(c, Cell::Spin(_) | Cell::Combo(_) | Cell::TextBox(_))) {
                31
            } else if any(&|c| matches!(c, Cell::Check(..))) {
                28
            } else if any(&|c| matches!(c, Cell::Radio(..))) {
                24
            } else {
                23
            }
        }
    }
}

/// How tall the known panel's boxes are, drawn by `draw`.
pub(super) fn height(cad: &Cad, f: &FeatureEdit, kind: &Feature) -> Option<i32> {
    let rows = spec(cad, f, kind)?;
    Some(
        rows.iter()
            .enumerate()
            .map(|(i, row)| advance(row, i == 0))
            .sum(),
    )
}

/// Draw the panel for the feature being edited from `y`, when FreeCAD's layout for it is
/// known; false when it is not (the generic panel draws it then).
pub(super) fn draw(
    cad: &Cad,
    p: &mut Painter,
    r: Rect,
    mut y: i32,
    f: &FeatureEdit,
    kind: &Feature,
) -> bool {
    let Some(rows) = spec(cad, f, kind) else {
        return false;
    };
    let params = cad.task_params();
    let param = |name: &str| {
        params.iter().find(|p| match p {
            Param::Number { name: n, .. }
            | Param::Toggle { name: n, .. }
            | Param::Choice { name: n, .. } => *n == name,
        })
    };
    let mut x0 = r.x + 20;
    let mut width = r.width.saturating_sub(42);
    let bottom = r.y + r.height as i32;
    let mut serial = 0;
    let all = rows.clone();
    for (i, row) in rows.into_iter().enumerate() {
        if y > bottom {
            break;
        }
        let step = advance(&row, i == 0);
        match row {
            Row::Group(true) => {
                // The frame's height: its rows, down to the row that closes it.
                let inner: i32 = all[i + 1..]
                    .iter()
                    .take_while(|r| !matches!(r, Row::Group(false)))
                    .map(|r| advance(r, false))
                    .sum();
                let frame = Rect::new(x0, y + 2, width, (23 + inner + 3).max(4) as u32);
                p.border(frame, Color::TRANSPARENT, 3, Color::rgb(120, 120, 120));
                x0 += 12;
                width = width.saturating_sub(24);
                y += step;
            }
            Row::Group(false) => {
                x0 -= 12;
                width += 24;
                y += step;
            }
            Row::Header(title) => {
                // A box after another starts below that box's frame and the gap.
                y += step - 35;
                let hr = Rect::new(r.x + 9, y, r.width.saturating_sub(43), 20);
                y = section(p, r, y, &title, None);
                p.region(hr, &format!("freecad:taskbox:{title}"), &title);
            }
            Row::List(names, h) => {
                let area = Rect::new(x0, y, width, h);
                p.border(area, WHITE, 0, EDGE);
                p.region(area, &format!("freecad:panel-list:{serial}"), "");
                announce(p, "list", None);
                let mut ry = y;
                for name in names {
                    if ry + 17 > y + h as i32 {
                        break;
                    }
                    let row = Rect::new(x0, ry, width, 17);
                    p.left(row.x + 4, row.y + 1, row.width - 8, &name, 12, INK);
                    unexposed(p);
                    p.region(row, &format!("freecad:panel-list:{serial}/{name}"), &name);
                    announce(p, "option", Some(super::render::selected_state(false)));
                    ry += 17;
                }
                y += step;
            }
            Row::Cells(cs) => {
                let mut x = x0;
                for (cell, pct) in cs {
                    serial += 1;
                    let w = width * pct / 100;
                    let cell_r = Rect::new(x, y, w.saturating_sub(6).max(10), 26);
                    match cell {
                        Cell::Label(text) => {
                            if !text.trim().is_empty() {
                                p.left(x, y + 4, w, text.trim_end(), 12, INK);
                            }
                        }
                        Cell::Centred(text) => {
                            p.label(
                                x,
                                y + 4,
                                w,
                                &text,
                                13,
                                INK,
                                false,
                                crate::desktop_scene::shared::Align::Center,
                            );
                        }
                        Cell::TextBox(text) => {
                            p.border(cell_r, WHITE, 2, EDGE);
                            if !text.is_empty() {
                                p.left(
                                    cell_r.x + 6,
                                    cell_r.y + 5,
                                    cell_r.width.saturating_sub(10),
                                    &text,
                                    12,
                                    INK,
                                );
                                unexposed(p);
                            }
                            p.region(cell_r, &format!("freecad:off:panel/text{serial}"), "");
                            announce(p, "textbox", None);
                        }
                        Cell::Spin(src) => spin(cad, p, cell_r, src, &param, serial),
                        Cell::Combo(src) => combo(p, cell_r, src, &param, serial),
                        Cell::Check(label, src) => {
                            check(f, p, cell_r, label, src, &param, serial);
                        }
                        Cell::Radio(label, src) => radio(p, cell_r, label, src, &param, serial),
                    }
                    x += w as i32;
                }
                y += step;
            }
        }
    }
    true
}

type Lookup<'a> = dyn Fn(&str) -> Option<&'a Param> + 'a;

fn spin(cad: &Cad, p: &mut Painter, r: Rect, src: Src, param: &Lookup<'_>, serial: usize) {
    let (text, id, enabled, name) = match src {
        Src::Param(name) => match param(name) {
            Some(Param::Number { value, .. }) => {
                let focused = matches!(&cad.field, Some(Field { target: FieldTarget::Task { name: n }, .. }) if n == name);
                let text = if focused {
                    cad.field
                        .as_ref()
                        .map(|f| f.text.clone())
                        .unwrap_or_default()
                } else {
                    value.clone()
                };
                spin_field(p, r, &text, focused, &format!("freecad:field:task:{name}"));
                if let Some(s) = p.scene.nodes.last_mut().and_then(|n| n.semantic.as_mut()) {
                    s.value = Some(spin_value(name).to_owned());
                }
                return;
            }
            // A parameter the feature does not have in its present state (a depth when
            // through all): FreeCAD keeps the box, insensitive.
            _ => (
                "0.00 mm".to_owned(),
                format!("freecad:off:panel/{name}"),
                false,
                name,
            ),
        },
        Src::Off { text, enabled, .. } => (
            text.to_owned(),
            format!("freecad:off:panel/spin{serial}"),
            enabled,
            "",
        ),
    };
    p.border(
        r,
        if enabled {
            WHITE
        } else {
            Color::rgb(245, 245, 245)
        },
        2,
        EDGE,
    );
    p.left(
        r.x + 4,
        r.y + 4,
        r.width.saturating_sub(8),
        &text,
        12,
        if enabled { INK } else { DIM },
    );
    unexposed(p);
    if enabled {
        p.region(r, &id, "");
    } else {
        insensitive(p, r, &id, "");
    }
    announce_as(p, "spinbutton", "", Some(spin_value(name).to_owned()));
}

fn combo(p: &mut Painter, r: Rect, src: Src, param: &Lookup<'_>, serial: usize) {
    let (value, id, enabled) = match src {
        Src::Param(name) => match param(name) {
            Some(Param::Choice { value, .. }) => (
                value.clone(),
                format!("freecad:choice:open:task/{name}"),
                true,
            ),
            _ => (String::new(), format!("freecad:off:panel/{name}"), false),
        },
        Src::Off { text, enabled, .. } => (
            text.to_owned(),
            format!("freecad:off:panel/combo{serial}"),
            enabled,
        ),
    };
    p.border(r, WHITE, 2, EDGE);
    p.left(
        r.x + 4,
        r.y + 4,
        r.width.saturating_sub(20),
        &value,
        12,
        if enabled { INK } else { DIM },
    );
    unexposed(p);
    p.symbol("chevron-down", r.x + r.width as i32 - 14, r.y + 8, 9, DIM);
    if enabled {
        p.region(r, &id, &value);
    } else {
        insensitive(p, r, &id, &value);
    }
    announce_as(p, "combobox", &value, None);
}

#[allow(clippy::too_many_arguments)]
fn check(
    f: &FeatureEdit,
    p: &mut Painter,
    r: Rect,
    label: &str,
    src: Src,
    param: &Lookup<'_>,
    serial: usize,
) {
    let (on, id, enabled) = match src {
        // The Fillet's Select button toggles picking edges to add.
        Src::Param("select") => (
            f.select_mode == Some(true),
            "freecad:task:select:add".to_owned(),
            true,
        ),
        Src::Param(name) => match param(name) {
            Some(Param::Toggle { on, .. }) => (*on, format!("freecad:task:toggle:{name}"), true),
            _ => (false, format!("freecad:off:panel/{name}"), false),
        },
        Src::Off { on, enabled, .. } => (on, format!("freecad:off:panel/check{serial}"), enabled),
    };
    // An attachment's reference is a checkable push button, its name on it.
    if matches!(
        label,
        "Plane" | "Selecting..." | "Reference2" | "Reference3" | "Reference4"
    ) {
        let b = Rect::new(r.x, r.y, r.width, r.height.saturating_sub(2));
        p.border(
            b,
            if enabled {
                Color::rgb(246, 246, 246)
            } else {
                Color::rgb(232, 232, 232)
            },
            3,
            if on { Color::rgb(48, 140, 198) } else { EDGE },
        );
        p.label(
            b.x,
            b.y + 4,
            b.width,
            label,
            13,
            if enabled { INK } else { DIM },
            false,
            crate::desktop_scene::shared::Align::Center,
        );
    } else {
        checkbox(p, r.x, r.y + 5, on);
        p.left(
            r.x + 18,
            r.y + 4,
            r.width.saturating_sub(20),
            label,
            12,
            if enabled { INK } else { DIM },
        );
    }
    unexposed(p);
    if enabled {
        p.region(r, &id, label);
    } else {
        insensitive(p, r, &id, label);
    }
    announce(
        p,
        "checkbox",
        Some(cw_scene::NodeState {
            checked: Some(on),
            ..Default::default()
        }),
    );
}

fn radio(p: &mut Painter, r: Rect, label: &str, src: Src, param: &Lookup<'_>, serial: usize) {
    let (on, id, enabled) = match src {
        Src::Param(name) => match param(name) {
            Some(Param::Choice { value, .. }) => (
                value == label,
                format!("freecad:choice:task/{name}:{label}"),
                true,
            ),
            _ => (false, format!("freecad:off:panel/{name}/{label}"), false),
        },
        Src::Off { on, enabled, .. } => (on, format!("freecad:off:panel/radio{serial}"), enabled),
    };
    p.border(
        Rect::new(r.x, r.y + 5, 13, 13),
        WHITE,
        7,
        Color::rgb(90, 90, 90),
    );
    if on {
        p.box_(Rect::new(r.x + 4, r.y + 9, 5, 5), Color::rgb(33, 37, 41), 3);
    }
    p.left(
        r.x + 18,
        r.y + 4,
        r.width.saturating_sub(20),
        label,
        12,
        if enabled { INK } else { DIM },
    );
    unexposed(p);
    if enabled {
        p.region(r, &id, label);
    } else {
        insensitive(p, r, &id, label);
    }
    announce(
        p,
        "radio",
        Some(cw_scene::NodeState {
            checked: Some(on),
            ..Default::default()
        }),
    );
}
