//! FreeCAD 1.0.2's menu bar and toolbars as it shows them, and as AT-SPI exposes them: the
//! menu titles are menu items of a menu bar, each toolbar is a named toolbar holding its
//! buttons, in three rows (Part Design) or four (the Sketcher's edit mode), as a real
//! capture on Ubuntu lays them out (FreeCAD Light, 1212 px wide). Every entry FreeCAD has
//! is listed; one this simulator does not carry out is shown disabled.

/// A menu entry: a command, an entry not simulated, a submenu, or a separator.
pub enum It {
    Cmd(&'static str, &'static str),
    Off(&'static str),
    Sub(&'static str, &'static [It]),
    Sep,
}
use It::{Cmd, Off, Sep, Sub};

const FILE: &[It] = &[
    Cmd("New", "Std_New"),
    Cmd("Open...", "Std_Open"),
    Off("Open Recent"),
    Sep,
    Off("Close"),
    Off("Close All"),
    Sep,
    Cmd("Save", "Std_Save"),
    Cmd("Save As...", "Std_SaveAs"),
    Off("Save a Copy..."),
    Off("Save All"),
    Off("Revert"),
    Sep,
    Cmd("Import...", "Std_Import"),
    Cmd("Export...", "Std_Export"),
    Off("Merge document..."),
    Off("Document information..."),
    Sep,
    Off("Print..."),
    Off("Print preview..."),
    Off("Export PDF..."),
    Sep,
    Off("Exit"),
];
const EDIT: &[It] = &[
    Cmd("Undo", "Std_Undo"),
    Cmd("Redo", "Std_Redo"),
    Sep,
    Off("Cut"),
    Off("Copy"),
    Off("Paste"),
    Off("Duplicate selected object"),
    Sep,
    Cmd("Refresh", "Std_Refresh"),
    Off("Box selection"),
    Off("Box element selection"),
    Cmd("Select All", "Std_SelectAll"),
    Cmd("Delete", "Std_Delete"),
    Off("Send to Python Console"),
    Sep,
    Off("Placement..."),
    Off("Transform"),
    Off("Alignment..."),
    Off("Toggle Edit mode"),
    Off("Properties"),
    Sep,
    Off("Edit mode"),
    Sep,
    Off("Preferences ..."),
];
const STANDARD_VIEWS: &[It] = &[
    Cmd("Fit all", "Std_ViewFitAll"),
    Cmd("Fit selection", "Std_ViewFitSelection"),
    Off("Align to selection"),
    Sub(
        "Axonometric",
        &[
            Cmd("Isometric", "Std_ViewIsometric"),
            Off("Dimetric"),
            Off("Trimetric"),
        ],
    ),
    Sep,
    Off("Home"),
    Cmd("Front", "Std_ViewFront"),
    Cmd("Top", "Std_ViewTop"),
    Cmd("Right", "Std_ViewRight"),
    Cmd("Rear", "Std_ViewRear"),
    Cmd("Bottom", "Std_ViewBottom"),
    Cmd("Left", "Std_ViewLeft"),
    Sep,
    Off("Rotate Left"),
    Off("Rotate Right"),
    Sep,
    Off("Store working view"),
    Off("Recall working view"),
];
const VIEW: &[It] = &[
    Off("Create new view"),
    Cmd("Orthographic view", "Std_OrthographicCamera"),
    Cmd("Perspective view", "Std_PerspectiveCamera"),
    Off("Fullscreen"),
    Sep,
    Sub("Standard views", STANDARD_VIEWS),
    Off("Freeze display"),
    Off("Draw style"),
    Cmd("Bounding box", "Std_SelBoundingBox"),
    Sep,
    Off("Stereo"),
    Off("Zoom"),
    Off("Document window"),
    Cmd("Toggle axis cross", "Std_AxisCross"),
    Off("Clipping plane"),
    Off("Persistent section cut"),
    Off("Texture mapping..."),
    Sep,
    Sub(
        "Visibility",
        &[
            Cmd("Toggle visibility", "Std_ToggleVisibility"),
            Off("Show selection"),
            Off("Hide selection"),
            Off("Select visible objects"),
            Off("Toggle all objects"),
            Off("Show all objects"),
            Off("Hide all objects"),
            Off("Toggle selectability"),
        ],
    ),
    Off("Toggle navigation/Edit mode"),
    Off("Material..."),
    Off("Appearance..."),
    Off("Random color"),
    Off("Toggle transparency"),
    Sep,
    Off("Workbench"),
    Off("Toolbars"),
    Cmd("Panels", "Std_ReportView"),
    Off("Dock window overlay"),
    Sep,
    Off("Link navigation"),
    Off("TreeView actions"),
    Off("Status bar"),
];
const TOOLS: &[It] = &[
    Off("Edit parameters ..."),
    Sep,
    Off("Save image..."),
    Off("Load image..."),
    Off("Scene inspector..."),
    Off("Dependency graph..."),
    Off("Export dependency graph..."),
    Off("Document utility..."),
    Sep,
    Off("Add text document"),
    Sep,
    Off("View turntable..."),
    Off("Units converter..."),
    Sep,
    Off("Customize..."),
    Off("Addon manager"),
    Cmd("Measure", "Std_Measure"),
];
const MACRO: &[It] = &[
    Off("Macro recording ..."),
    Off("Macros ..."),
    Off("Recent macros"),
    Sep,
    Off("Execute macro"),
    Off("Attach to remote debugger..."),
    Off("Debug macro"),
    Off("Stop debugging"),
    Off("Step over"),
    Off("Step into"),
    Off("Toggle breakpoint"),
];
const SKETCH: &[It] = &[
    Cmd("Create sketch", "PartDesign_NewSketch"),
    Cmd("Edit sketch", "Sketcher_EditSketch"),
    Off("Attach sketch..."),
    Off("Reorient sketch..."),
    Off("Validate sketch..."),
    Off("Merge sketches"),
    Off("Mirror sketch"),
];
const SKETCH_EDIT: &[It] = &[
    Cmd("Create sketch", "PartDesign_NewSketch"),
    Cmd("Edit sketch", "Sketcher_EditSketch"),
    Off("Attach sketch..."),
    Off("Reorient sketch..."),
    Off("Validate sketch..."),
    Off("Merge sketches"),
    Off("Mirror sketch"),
    Cmd("Leave sketch", "Sketcher_LeaveSketch"),
    Cmd("View sketch", "Sketcher_ViewSketch"),
    Off("View section"),
    Off("Stop operation"),
    Sub(
        "Sketcher geometries",
        &[
            Cmd("Create point", "Sketcher_CreatePoint"),
            Cmd("Create polyline", "Sketcher_CreatePolyline"),
            Cmd("Create line", "Sketcher_CreateLine"),
            Cmd("Create arc by center", "Sketcher_CreateArc"),
            Cmd("Create arc by 3 points", "Sketcher_Create3PointArc"),
            Off("Create arc of ellipse"),
            Off("Create arc of hyperbola"),
            Off("Create arc of parabola"),
            Cmd("Create circle by center", "Sketcher_CreateCircle"),
            Cmd("Create circle by 3 points", "Sketcher_Create3PointCircle"),
            Off("Create ellipse by center"),
            Off("Create ellipse by 3 points"),
            Cmd("Create rectangle", "Sketcher_CreateRectangle"),
            Off("Create centered rectangle"),
            Off("Create rounded rectangle"),
            Off("Create equilateral triangle"),
            Off("Create square"),
            Off("Create pentagon"),
            Off("Create hexagon"),
            Off("Create heptagon"),
            Off("Create octagon"),
            Off("Create regular polygon"),
            Cmd("Create slot", "Sketcher_CreateSlot"),
            Off("Create arc slot"),
            Off("Create B-spline"),
            Off("Create periodic B-spline"),
            Off("Create B-spline by knots"),
            Off("Create periodic B-spline by knots"),
            Sep,
            Cmd(
                "Toggle construction geometry",
                "Sketcher_ToggleConstruction",
            ),
        ],
    ),
    Sub(
        "Sketcher constraints",
        &[
            Cmd("Constrain coincident", "Sketcher_ConstrainCoincident"),
            Off("Constrain horizontal/vertical"),
            Cmd("Constrain horizontal", "Sketcher_ConstrainHorizontal"),
            Cmd("Constrain vertical", "Sketcher_ConstrainVertical"),
            Cmd("Constrain parallel", "Sketcher_ConstrainParallel"),
            Cmd("Constrain perpendicular", "Sketcher_ConstrainPerpendicular"),
            Cmd(
                "Constrain tangent or collinear",
                "Sketcher_ConstrainTangent",
            ),
            Cmd("Constrain equal", "Sketcher_ConstrainEqual"),
            Cmd("Constrain symmetric", "Sketcher_ConstrainSymmetric"),
            Cmd("Constrain block", "Sketcher_ConstrainBlock"),
            Sep,
            Off("Dimension"),
            Cmd(
                "Constrain horizontal distance",
                "Sketcher_ConstrainDistanceX",
            ),
            Cmd("Constrain vertical distance", "Sketcher_ConstrainDistanceY"),
            Cmd("Constrain distance", "Sketcher_ConstrainDistance"),
            Off("Constrain auto radius/diameter"),
            Cmd("Constrain radius", "Sketcher_ConstrainRadius"),
            Cmd("Constrain diameter", "Sketcher_ConstrainDiameter"),
            Cmd("Constrain angle", "Sketcher_ConstrainAngle"),
            Cmd("Constrain lock", "Sketcher_ConstrainLock"),
            Off("Constrain refraction (Snell's law)"),
            Sep,
            Cmd(
                "Toggle driving/reference constraint",
                "Sketcher_ToggleDrivingConstraint",
            ),
            Off("Activate/deactivate constraint"),
        ],
    ),
    Sub(
        "Sketcher tools",
        &[
            Cmd("Create fillet", "Sketcher_CreateFillet"),
            Off("Create chamfer"),
            Cmd("Trim edge", "Sketcher_Trimming"),
            Cmd("Extend edge", "Sketcher_Extend"),
            Off("Split edge"),
            Off("Create external geometry"),
            Off("Create carbon copy"),
            Sep,
            Off("Select origin"),
            Off("Select horizontal axis"),
            Off("Select vertical axis"),
            Sep,
            Off("Move / Array transform"),
            Off("Rotate / Polar transform"),
            Off("Scale transform"),
            Off("Offset geometry"),
            Off("Symmetry"),
            Off("Remove axes alignment"),
            Sep,
            Off("Delete all geometry"),
            Off("Delete all constraints"),
            Sep,
            Off("Copy in sketcher"),
            Off("Cut in sketcher"),
            Off("Paste in sketcher"),
        ],
    ),
    Off("Sketcher B-spline tools"),
    Sub(
        "Sketcher visual",
        &[
            Off("Select under-constrained elements"),
            Off("Select associated constraints"),
            Off("Select associated geometry"),
            Off("Select redundant constraints"),
            Cmd(
                "Select conflicting constraints",
                "Sketcher_SelectConflictingConstraints",
            ),
            Sep,
            Off("Show/hide circular helper for arcs"),
            Off("Show/hide internal geometry"),
            Off("Switch virtual space"),
            Off("Show/hide B-spline information layer"),
        ],
    ),
];
const PART_DESIGN: &[It] = &[
    Cmd("Create body", "PartDesign_Body"),
    Sep,
    Sub(
        "Create a datum",
        &[
            Cmd("Create a datum point", "PartDesign_Point"),
            Cmd("Create a datum line", "PartDesign_Line"),
            Cmd("Create a datum plane", "PartDesign_Plane"),
        ],
    ),
    Off("Create a local coordinate system"),
    Off("Create a shape binder"),
    Off("Create a sub-object(s) shape binder"),
    Off("Create a clone"),
    Sep,
    Sub(
        "Create an additive feature",
        &[
            Cmd("Pad", "PartDesign_Pad"),
            Cmd("Revolution", "PartDesign_Revolution"),
            Off("Additive loft"),
            Off("Additive pipe"),
            Off("Additive helix"),
        ],
    ),
    Sub(
        "Create an additive primitive",
        &[
            Cmd("Additive Box", "PartDesign_AdditiveBox"),
            Cmd("Additive Cylinder", "PartDesign_AdditiveCylinder"),
            Cmd("Additive Sphere", "PartDesign_AdditiveSphere"),
            Cmd("Additive Cone", "PartDesign_AdditiveCone"),
            Off("Additive Ellipsoid"),
            Cmd("Additive Torus", "PartDesign_AdditiveTorus"),
            Off("Additive Prism"),
            Off("Additive Wedge"),
        ],
    ),
    Sep,
    Sub(
        "Create a subtractive feature",
        &[
            Cmd("Pocket", "PartDesign_Pocket"),
            Cmd("Hole", "PartDesign_Hole"),
            Cmd("Groove", "PartDesign_Groove"),
            Off("Subtractive loft"),
            Off("Subtractive pipe"),
            Off("Subtractive helix"),
        ],
    ),
    Sub(
        "Create a subtractive primitive",
        &[
            Cmd("Subtractive Box", "PartDesign_SubtractiveBox"),
            Cmd("Subtractive Cylinder", "PartDesign_SubtractiveCylinder"),
            Cmd("Subtractive Sphere", "PartDesign_SubtractiveSphere"),
            Cmd("Subtractive Cone", "PartDesign_SubtractiveCone"),
            Off("Subtractive Ellipsoid"),
            Cmd("Subtractive Torus", "PartDesign_SubtractiveTorus"),
            Off("Subtractive Prism"),
            Off("Subtractive Wedge"),
        ],
    ),
    Sep,
    Sub(
        "Apply a pattern",
        &[
            Cmd("Mirrored", "PartDesign_Mirrored"),
            Cmd("LinearPattern", "PartDesign_LinearPattern"),
            Cmd("PolarPattern", "PartDesign_PolarPattern"),
            Off("Create MultiTransform"),
        ],
    ),
    Sep,
    Sub(
        "Apply a dress-up feature",
        &[
            Cmd("Fillet", "PartDesign_Fillet"),
            Cmd("Chamfer", "PartDesign_Chamfer"),
            Off("Draft"),
            Off("Thickness"),
        ],
    ),
    Sep,
    Off("Inspect Appearance..."),
    Off("Inspect Material..."),
    Sep,
    Cmd("Boolean operation", "PartDesign_Boolean"),
    Sep,
    Off("Check Geometry"),
    Sep,
    Off("Sprocket..."),
    Off("Involute gear..."),
    Sep,
    Off("Shaft design wizard..."),
];
const WINDOWS: &[It] = &[
    Off("Next"),
    Off("Previous"),
    Sep,
    Off("Tile"),
    Off("Cascade"),
    Sep,
    Off("Windows..."),
];
const HELP: &[It] = &[
    Off("Help"),
    Off("FreeCAD Website"),
    Off("Donate"),
    Off("Users documentation"),
    Off("Python scripting documentation"),
    Off("Automatic Python modules documentation"),
    Off("FreeCAD Forum"),
    Off("FreeCAD FAQ"),
    Off("Report a bug"),
    Cmd("About FreeCAD", "Std_About"),
    Off("What's This?"),
    Off("Restart in safe mode"),
    Off("Start"),
];

/// The menu bar's menus: Part Design's workbench has a Part Design menu; the Sketcher's edit
/// mode has none, and its Sketch menu carries the Sketcher's tools.
pub fn menus(sketching: bool) -> Vec<(&'static str, &'static [It])> {
    let mut v = vec![
        ("File", FILE),
        ("Edit", EDIT),
        ("View", VIEW),
        ("Tools", TOOLS),
        ("Macro", MACRO),
        ("Sketch", if sketching { SKETCH_EDIT } else { SKETCH }),
    ];
    if !sketching {
        v.push(("Part Design", PART_DESIGN));
    }
    v.push(("Windows", WINDOWS));
    v.push(("Help", HELP));
    v
}

/// The entries of the menu `path` names (`Part Design`, `Part Design/Create a datum`).
pub fn menu_items(sketching: bool, path: &str) -> Option<&'static [It]> {
    let mut parts = path.split('/');
    let root = parts.next()?;
    let mut items = menus(sketching).into_iter().find(|(n, _)| *n == root)?.1;
    for part in parts {
        items = items.iter().find_map(|it| match it {
            Sub(name, sub) if *name == part => Some(*sub),
            _ => None,
        })?;
    }
    Some(items)
}

/// A toolbar entry.
pub enum Tool {
    /// A button: its accessible name, the command it runs (None: not simulated), and
    /// whether it is a drop-down button (44 px wide, with an arrow).
    Button(&'static str, Option<&'static str>, bool),
    /// A button FreeCAD keeps enabled whose command this simulator does not carry out: its
    /// name, and whether it is a drop-down.
    Idle(&'static str, bool),
    /// The workbench selector.
    Workbench,
    /// A separator between groups.
    Sep,
}
use Tool::{Button, Idle, Sep as TSep, Workbench};

const fn b(name: &'static str, cmd: &'static str) -> Tool {
    Button(name, Some(cmd), false)
}
const fn drop(name: &'static str, cmd: &'static str) -> Tool {
    Button(name, Some(cmd), true)
}
const fn off(name: &'static str) -> Tool {
    Button(name, None, false)
}
const fn off_drop(name: &'static str) -> Tool {
    Button(name, None, true)
}
const fn idle(name: &'static str) -> Tool {
    Idle(name, false)
}
const fn idle_drop(name: &'static str) -> Tool {
    Idle(name, true)
}

/// One row of toolbars: (name, entries). The last toolbar of a row stretches to its end.
pub type Row = &'static [(&'static str, &'static [Tool])];

const ROW_1: Row = &[
    (
        "File",
        &[
            b("New", "Std_New"),
            b("Open", "Std_Open"),
            b("Save", "Std_Save"),
        ],
    ),
    (
        "Edit",
        &[
            b("Undo", "Std_Undo"),
            b("Redo", "Std_Redo"),
            TSep,
            b("Refresh", "Std_Refresh"),
        ],
    ),
    ("Workbench", &[Workbench]),
    (
        "View",
        &[
            b("Fit all", "Std_ViewFitAll"),
            b("Fit selection", "Std_ViewFitSelection"),
            drop("Standard views", "Std_ViewIsometric"),
            idle("Align to selection"),
            TSep,
            idle_drop("Draw style"),
            idle_drop("Selection filter"),
            idle_drop("TreeView actions"),
            b("Measure", "Std_Measure"),
        ],
    ),
];
const ROW_2_PART: Row = &[
    STRUCTURE,
    HELP_BAR,
    (
        "Part Design Helper",
        &[
            b("Create body", "PartDesign_Body"),
            // FreeCAD 1.0.2 names the sketch group's action as it names the datum group's.
            drop("Create datum", "PartDesign_NewSketch"),
            off("Validate sketch"),
            off("Check Geometry"),
            off("Create a sub-object(s) shape binder"),
            off("Create a clone"),
            drop("Create datum", "PartDesign_Plane"),
        ],
    ),
];
const ROW_3_PART: Row = &[
    (
        "Part Design Modeling",
        &[
            b("Pad", "PartDesign_Pad"),
            b("Revolution", "PartDesign_Revolution"),
            off("Additive loft"),
            off("Additive pipe"),
            off("Additive helix"),
            drop("Create an additive primitive", "PartDesign_AdditiveBox"),
            TSep,
            b("Pocket", "PartDesign_Pocket"),
            b("Hole", "PartDesign_Hole"),
            b("Groove", "PartDesign_Groove"),
            off("Subtractive loft"),
            off("Subtractive pipe"),
            off("Subtractive helix"),
            drop(
                "Create a subtractive primitive",
                "PartDesign_SubtractiveBox",
            ),
            TSep,
            b("Boolean operation", "PartDesign_Boolean"),
        ],
    ),
    (
        "Part Design Dressup",
        &[
            b("Fillet", "PartDesign_Fillet"),
            b("Chamfer", "PartDesign_Chamfer"),
            off("Draft"),
            off("Thickness"),
        ],
    ),
    (
        "Part Design Patterns",
        &[
            b("Mirrored", "PartDesign_Mirrored"),
            b("LinearPattern", "PartDesign_LinearPattern"),
            b("PolarPattern", "PartDesign_PolarPattern"),
            off("Create MultiTransform"),
        ],
    ),
];
// Sketch edit mode hides the Structure, Sketcher and Part Design toolbars, as FreeCAD
// 1.0.2 does: the Help bar is alone on the second row.
/// A toolbar: its name and its entries.
type Bar = (&'static str, &'static [Tool]);
const STRUCTURE: Bar = (
    "Structure",
    &[
        off("Create part"),
        off("Create group"),
        off_drop("Link actions"),
        off("Create a variable set"),
    ],
);
const HELP_BAR: Bar = ("Help", &[idle("What's This?")]);
const SKETCHER: Bar = (
    "Sketcher",
    &[
        b("Create sketch", "PartDesign_NewSketch"),
        b("Edit sketch", "Sketcher_EditSketch"),
        off("Attach sketch"),
        off("Reorient sketch"),
        off("Validate sketch"),
        off("Merge sketches"),
        off("Mirror sketch"),
    ],
);
const EDIT_MODE: Bar = (
    "Sketcher edit mode",
    &[
        b("Leave sketch", "Sketcher_LeaveSketch"),
        b("View sketch", "Sketcher_ViewSketch"),
        idle("View section"),
    ],
);
const GEOMETRIES: Bar = (
    "Sketcher geometries",
    &[
        b("Create point", "Sketcher_CreatePoint"),
        b("Create polyline", "Sketcher_CreatePolyline"),
        b("Create line", "Sketcher_CreateLine"),
        drop("Create arc", "Sketcher_CreateArc"),
        // The conic group's default is the circle by its centre.
        drop("Create conic", "Sketcher_CreateCircle"),
        drop("Create rectangle", "Sketcher_CreateRectangle"),
        idle_drop("Create regular polygon"),
        drop("Slots", "Sketcher_CreateSlot"),
        idle_drop("Create B-spline"),
        TSep,
        b(
            "Toggle construction geometry",
            "Sketcher_ToggleConstruction",
        ),
    ],
);
const CONSTRAINTS: Bar = (
    "Sketcher constraints",
    &[
        idle_drop("Dimension"),
        TSep,
        b("Constrain coincident", "Sketcher_ConstrainCoincident"),
        idle_drop("Constrain horizontal/vertical"),
        b("Constrain parallel", "Sketcher_ConstrainParallel"),
        b("Constrain perpendicular", "Sketcher_ConstrainPerpendicular"),
        b(
            "Constrain tangent or collinear",
            "Sketcher_ConstrainTangent",
        ),
        b("Constrain equal", "Sketcher_ConstrainEqual"),
        b("Constrain symmetric", "Sketcher_ConstrainSymmetric"),
        b("Constrain block", "Sketcher_ConstrainBlock"),
        TSep,
        idle_drop("Toggle constraints"),
    ],
);
const TOOLS_BAR: Bar = (
    "Sketcher tools",
    &[
        drop("Create fillet or chamfer", "Sketcher_CreateFillet"),
        // The curve edition group's default is trimming.
        drop("Curve Edition", "Sketcher_Trimming"),
        idle("Create external geometry"),
        idle("Create carbon copy"),
        TSep,
        idle("Move / Array transform"),
        idle("Rotate / Polar transform"),
        idle("Scale transform"),
    ],
);
// The first sketch edit of a session keeps the Structure and Sketcher bars, and Qt
// shortens the constraint and tool bars to fit: their last entries are behind the
// extension button.
const ROW_2_FIRST_SKETCH: Row = &[STRUCTURE, HELP_BAR];
const ROW_3_FIRST_SKETCH: Row = &[
    SKETCHER,
    EDIT_MODE,
    GEOMETRIES,
    (
        "Sketcher constraints",
        CONSTRAINTS.1.split_at(CONSTRAINTS.1.len() - 1).0,
    ),
    ("Sketcher tools", TOOLS_BAR.1.split_at(1).0),
];
// Later sketch edits hide the Structure, Sketcher and Part Design toolbars, as FreeCAD
// 1.0.2 does: the Help bar is alone on the second row.
const ROW_2_SKETCH: Row = &[HELP_BAR];
const ROW_3_SKETCH: Row = &[EDIT_MODE, GEOMETRIES, CONSTRAINTS, TOOLS_BAR];
// FreeCAD 1.0.2 keeps the B-spline, visual and transform tools enabled through most of a
// sketch edit (whatever is selected); this simulator takes their clicks and says so.
const ROW_4_SKETCH: Row = &[
    (
        "Sketcher B-spline tools",
        &[
            idle("Convert geometry to B-spline"),
            idle("Increase B-spline degree"),
            idle("Decrease B-spline degree"),
            idle_drop("Modify knot multiplicity"),
            idle("Insert knot"),
            idle("Join curves"),
        ],
    ),
    (
        "Sketcher visual",
        &[
            idle("Select associated constraints"),
            idle("Select associated geometry"),
            TSep,
            idle("Show/hide circular helper for arcs"),
            idle_drop("Show/hide B-spline information layer"),
            idle("Show/hide internal geometry"),
            idle("Switch virtual space"),
        ],
    ),
    (
        "Sketcher edit tools",
        &[
            idle_drop("Toggle grid"),
            idle_drop("Toggle snap"),
            idle_drop("Configure rendering order"),
        ],
    ),
];

/// Which toolbars FreeCAD 1.0.2 shows: Part Design's, or the Sketcher's edit mode's (the
/// first edit of a session differs from the later ones).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bars {
    Part,
    FirstSketch,
    Sketch,
}

impl Bars {
    pub fn of(cad: &super::Cad) -> Bars {
        match cad.sketch_edit() {
            None => Bars::Part,
            Some(e) if e.first => Bars::FirstSketch,
            Some(_) => Bars::Sketch,
        }
    }
}

/// The toolbar rows, top to bottom.
pub fn rows(bars: Bars) -> &'static [Row] {
    match bars {
        Bars::Part => &[ROW_1, ROW_2_PART, ROW_3_PART],
        Bars::FirstSketch => &[ROW_1, ROW_2_FIRST_SKETCH, ROW_3_FIRST_SKETCH, ROW_4_SKETCH],
        Bars::Sketch => &[ROW_1, ROW_2_SKETCH, ROW_3_SKETCH, ROW_4_SKETCH],
    }
}

/// A toolbar row's height, and its buttons' size.
pub const ROW_H: u32 = 37;
pub const BUTTON: u32 = 31;
pub const DROP_BUTTON: u32 = 44;
pub const SEPARATOR: u32 = 8;
/// The handle before a toolbar's first button.
pub const HANDLE: u32 = 11;

/// The workbench selector's width.
pub const WORKBENCH_W: u32 = 199;

/// Tools FreeCAD reports enabled but paints greyed while nothing they act on is
/// selected: the Sketcher's B-spline, visual and transform tools.
pub fn greyed(label: &str) -> bool {
    matches!(
        label,
        "Convert geometry to B-spline"
            | "Increase B-spline degree"
            | "Decrease B-spline degree"
            | "Modify knot multiplicity"
            | "Insert knot"
            | "Join curves"
            | "Select associated constraints"
            | "Select associated geometry"
            | "Show/hide B-spline information layer"
            | "Show/hide internal geometry"
            | "Switch virtual space"
            | "Move / Array transform"
            | "Rotate / Polar transform"
            | "Scale transform"
    )
}

/// A toolbar laid out: its name, its rectangle, and each entry's.
pub type Placed = (
    &'static str,
    cw_scene::Rect,
    Vec<(&'static Tool, cw_scene::Rect)>,
);

/// Each toolbar's rectangle and each entry's, laid out as FreeCAD does: toolbars left to
/// right in their row, buttons one pixel apart after the handle, the row's last toolbar
/// stretched to the window's edge. `top` is the first row's y.
pub fn layout(bars: Bars, w: u32, top: i32) -> Vec<Placed> {
    use cw_scene::Rect;
    let mut out = Vec::new();
    for (ri, row) in rows(bars).iter().enumerate() {
        let y = top + ri as i32 * ROW_H as i32;
        let mut x = 0i32;
        for (ti, (name, tools)) in row.iter().enumerate() {
            let mut bx = x + HANDLE as i32;
            let mut placed = Vec::new();
            for t in tools.iter() {
                let width = match t {
                    Button(_, _, false) | Idle(_, false) => BUTTON,
                    Button(_, _, true) | Idle(_, true) => DROP_BUTTON,
                    Workbench => WORKBENCH_W,
                    TSep => SEPARATOR,
                };
                let r = match t {
                    Workbench => Rect::new(bx, y + 6, width, 25),
                    _ => Rect::new(bx, y + 3, width, BUTTON),
                };
                placed.push((t, r));
                bx += width as i32 + 1;
            }
            let natural = (bx - x + 2).max(HANDLE as i32 + 4) as u32;
            let width = if ti + 1 == row.len() {
                (w as i32 - x).max(natural as i32) as u32
            } else {
                natural
            };
            out.push((*name, Rect::new(x, y, width, ROW_H), placed));
            x += width as i32;
        }
    }
    out
}

/// Whether Qt has had to shorten the toolbar, at FreeCAD 1.0.2's width (the Sketcher's
/// geometry and tool bars end in an extension button, and in the first sketch edit the
/// constraint bar too).
pub fn extended(bars: Bars, name: &str) -> bool {
    match name {
        "Sketcher geometries" | "Sketcher tools" => true,
        "Sketcher constraints" => bars == Bars::FirstSketch,
        _ => false,
    }
}

/// How tall the toolbar rows are.
pub fn height(sketching: bool) -> u32 {
    rows(if sketching { Bars::Sketch } else { Bars::Part }).len() as u32 * ROW_H
}
