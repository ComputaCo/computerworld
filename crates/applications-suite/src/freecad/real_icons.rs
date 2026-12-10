//! FreeCAD's own icons, bundled under core/crates/graphics/render/assets/apps/freecad (FreeCAD
//! 1.0.2's artwork, LGPL-2.1-or-later; see the README there): which one stands for each
//! thing the simulator draws an icon for. Anything not listed keeps the simulator's own
//! drawing.

/// Toolbar entries: (accessible name, the command this simulator runs, FreeCAD's command
/// whose icon it is). A command picks the icon first (two "Create datum" groups share
/// their name), then the name.
const TOOLBAR: &[(&str, &str, &str)] = &[
    ("New", "Std_New", "Std_New"),
    ("Open", "Std_Open", "Std_Open"),
    ("Save", "Std_Save", "Std_Save"),
    ("Undo", "Std_Undo", "Undo"),
    ("Redo", "Std_Redo", "Redo"),
    ("Refresh", "Std_Refresh", "Std_Refresh"),
    ("Fit all", "Std_ViewFitAll", "Std_ViewFitAll"),
    (
        "Fit selection",
        "Std_ViewFitSelection",
        "Std_ViewFitSelection",
    ),
    ("Standard views", "Std_ViewIsometric", "Std_ViewGroup"),
    ("Align to selection", "", "Std_AlignToSelection"),
    ("Draw style", "", "Std_DrawStyle"),
    ("Selection filter", "", "Part_SelectFilter"),
    ("TreeView actions", "", "Std_TreeViewActions"),
    ("Measure", "Std_Measure", "Std_Measure"),
    ("Create body", "PartDesign_Body", "PartDesign_Body"),
    (
        "Create datum",
        "PartDesign_NewSketch",
        "PartDesign_CompSketches",
    ),
    ("Validate sketch", "", "Sketcher_ValidateSketch"),
    ("Check Geometry", "", "Part_CheckGeometry"),
    (
        "Create a sub-object(s) shape binder",
        "",
        "PartDesign_SubShapeBinder",
    ),
    ("Create a clone", "", "PartDesign_Clone"),
    ("Create datum", "PartDesign_Plane", "PartDesign_CompDatums"),
    ("Pad", "PartDesign_Pad", "PartDesign_Pad"),
    (
        "Revolution",
        "PartDesign_Revolution",
        "PartDesign_Revolution",
    ),
    ("Additive loft", "", "PartDesign_AdditiveLoft"),
    ("Additive pipe", "", "PartDesign_AdditivePipe"),
    ("Additive helix", "", "PartDesign_AdditiveHelix"),
    (
        "Create an additive primitive",
        "PartDesign_AdditiveBox",
        "PartDesign_CompPrimitiveAdditive",
    ),
    ("Pocket", "PartDesign_Pocket", "PartDesign_Pocket"),
    ("Hole", "PartDesign_Hole", "PartDesign_Hole"),
    ("Groove", "PartDesign_Groove", "PartDesign_Groove"),
    ("Subtractive loft", "", "PartDesign_SubtractiveLoft"),
    ("Subtractive pipe", "", "PartDesign_SubtractivePipe"),
    ("Subtractive helix", "", "PartDesign_SubtractiveHelix"),
    (
        "Create a subtractive primitive",
        "PartDesign_SubtractiveBox",
        "PartDesign_CompPrimitiveSubtractive",
    ),
    (
        "Boolean operation",
        "PartDesign_Boolean",
        "PartDesign_Boolean",
    ),
    ("Fillet", "PartDesign_Fillet", "PartDesign_Fillet"),
    ("Chamfer", "PartDesign_Chamfer", "PartDesign_Chamfer"),
    ("Draft", "", "PartDesign_Draft"),
    ("Thickness", "", "PartDesign_Thickness"),
    ("Mirrored", "PartDesign_Mirrored", "PartDesign_Mirrored"),
    (
        "LinearPattern",
        "PartDesign_LinearPattern",
        "PartDesign_LinearPattern",
    ),
    (
        "PolarPattern",
        "PartDesign_PolarPattern",
        "PartDesign_PolarPattern",
    ),
    ("Create MultiTransform", "", "PartDesign_MultiTransform"),
    ("Create part", "", "Std_Part"),
    ("Create group", "", "Std_Group"),
    ("Link actions", "", "Std_LinkActions"),
    ("Create a variable set", "", "Std_VarSet"),
    ("What's This?", "", "Std_WhatsThis"),
    (
        "Create sketch",
        "PartDesign_NewSketch",
        "Sketcher_NewSketch",
    ),
    ("Edit sketch", "Sketcher_EditSketch", "Sketcher_EditSketch"),
    ("Attach sketch", "", "Sketcher_MapSketch"),
    ("Reorient sketch", "", "Sketcher_ReorientSketch"),
    ("Merge sketches", "", "Sketcher_MergeSketches"),
    ("Mirror sketch", "", "Sketcher_MirrorSketch"),
    (
        "Leave sketch",
        "Sketcher_LeaveSketch",
        "Sketcher_LeaveSketch",
    ),
    ("View sketch", "Sketcher_ViewSketch", "Sketcher_ViewSketch"),
    ("View section", "", "Sketcher_ViewSection"),
    (
        "Create point",
        "Sketcher_CreatePoint",
        "Sketcher_CreatePoint",
    ),
    (
        "Create polyline",
        "Sketcher_CreatePolyline",
        "Sketcher_CreatePolyline",
    ),
    ("Create line", "Sketcher_CreateLine", "Sketcher_CreateLine"),
    ("Create arc", "Sketcher_CreateArc", "Sketcher_CompCreateArc"),
    (
        "Create conic",
        "Sketcher_CreateCircle",
        "Sketcher_CompCreateConic",
    ),
    (
        "Create rectangle",
        "Sketcher_CreateRectangle",
        "Sketcher_CompCreateRectangles",
    ),
    (
        "Create regular polygon",
        "",
        "Sketcher_CompCreateRegularPolygon",
    ),
    ("Slots", "Sketcher_CreateSlot", "Sketcher_CompSlot"),
    ("Create B-spline", "", "Sketcher_CompCreateBSpline"),
    (
        "Toggle construction geometry",
        "Sketcher_ToggleConstruction",
        "Sketcher_ToggleConstruction",
    ),
    ("Dimension", "", "Sketcher_CompDimensionTools"),
    (
        "Constrain coincident",
        "Sketcher_ConstrainCoincident",
        "Sketcher_ConstrainCoincidentUnified",
    ),
    ("Constrain horizontal/vertical", "", "Sketcher_CompHorVer"),
    (
        "Constrain parallel",
        "Sketcher_ConstrainParallel",
        "Sketcher_ConstrainParallel",
    ),
    (
        "Constrain perpendicular",
        "Sketcher_ConstrainPerpendicular",
        "Sketcher_ConstrainPerpendicular",
    ),
    (
        "Constrain tangent or collinear",
        "Sketcher_ConstrainTangent",
        "Sketcher_ConstrainTangent",
    ),
    (
        "Constrain equal",
        "Sketcher_ConstrainEqual",
        "Sketcher_ConstrainEqual",
    ),
    (
        "Constrain symmetric",
        "Sketcher_ConstrainSymmetric",
        "Sketcher_ConstrainSymmetric",
    ),
    (
        "Constrain block",
        "Sketcher_ConstrainBlock",
        "Sketcher_ConstrainBlock",
    ),
    ("Toggle constraints", "", "Sketcher_CompToggleConstraints"),
    (
        "Create fillet or chamfer",
        "Sketcher_CreateFillet",
        "Sketcher_CompCreateFillets",
    ),
    (
        "Curve Edition",
        "Sketcher_Trimming",
        "Sketcher_CompCurveEdition",
    ),
    ("Create external geometry", "", "Sketcher_External"),
    ("Create carbon copy", "", "Sketcher_CarbonCopy"),
    ("Move / Array transform", "", "Sketcher_Translate"),
    ("Rotate / Polar transform", "", "Sketcher_Rotate"),
    ("Scale transform", "", "Sketcher_Scale"),
    (
        "Convert geometry to B-spline",
        "",
        "Sketcher_BSplineConvertToNURBS",
    ),
    (
        "Increase B-spline degree",
        "",
        "Sketcher_BSplineIncreaseDegree",
    ),
    (
        "Decrease B-spline degree",
        "",
        "Sketcher_BSplineDecreaseDegree",
    ),
    (
        "Modify knot multiplicity",
        "",
        "Sketcher_CompModifyKnotMultiplicity",
    ),
    ("Insert knot", "", "Sketcher_BSplineInsertKnot"),
    ("Join curves", "", "Sketcher_JoinCurves"),
    (
        "Select associated constraints",
        "",
        "Sketcher_SelectConstraints",
    ),
    (
        "Select associated geometry",
        "",
        "Sketcher_SelectElementsAssociatedWithConstraints",
    ),
    (
        "Show/hide circular helper for arcs",
        "",
        "Sketcher_ArcOverlay",
    ),
    (
        "Show/hide B-spline information layer",
        "",
        "Sketcher_CompBSplineShowHideGeometryInformation",
    ),
    (
        "Show/hide internal geometry",
        "",
        "Sketcher_RestoreInternalAlignmentGeometry",
    ),
    ("Switch virtual space", "", "Sketcher_SwitchVirtualSpace"),
    ("Toggle snap", "", "Sketcher_Snap"),
    ("Configure rendering order", "", "Sketcher_RenderingOrder"),
];

/// Model tree, list and selector icons, by the simulator's id: (id, FreeCAD's icon).
const SMALL: &[(&str, &str)] = &[
    ("Document", "Document"),
    ("PartDesign::Body", "PartDesign_Body"),
    ("Sketcher::SketchObject", "Sketcher_Sketch"),
    ("PartDesign::Pad", "PartDesign_Pad"),
    ("PartDesign::Pocket", "PartDesign_Pocket"),
    ("PartDesign::Revolution", "PartDesign_Revolution"),
    ("PartDesign::Groove", "PartDesign_Groove"),
    ("PartDesign::Fillet", "PartDesign_Fillet"),
    ("PartDesign::Chamfer", "PartDesign_Chamfer"),
    ("PartDesign::Hole", "PartDesign_Hole"),
    ("PartDesign::Mirrored", "PartDesign_Mirrored"),
    ("PartDesign::LinearPattern", "PartDesign_LinearPattern"),
    ("PartDesign::PolarPattern", "PartDesign_PolarPattern"),
    ("PartDesign::Boolean", "PartDesign_Boolean"),
    ("PartDesign::Plane", "PartDesign_Plane"),
    ("PartDesign::Line", "PartDesign_Line"),
    ("PartDesign::Point", "PartDesign_Point"),
    ("PartDesign::AdditiveBox", "PartDesign_AdditiveBox"),
    (
        "PartDesign::AdditiveCylinder",
        "PartDesign_AdditiveCylinder",
    ),
    ("PartDesign::AdditiveSphere", "PartDesign_AdditiveSphere"),
    ("PartDesign::AdditiveCone", "PartDesign_AdditiveCone"),
    ("PartDesign::AdditiveTorus", "PartDesign_AdditiveTorus"),
    ("PartDesign::SubtractiveBox", "PartDesign_SubtractiveBox"),
    (
        "PartDesign::SubtractiveCylinder",
        "PartDesign_SubtractiveCylinder",
    ),
    (
        "PartDesign::SubtractiveSphere",
        "PartDesign_SubtractiveSphere",
    ),
    ("PartDesign::SubtractiveCone", "PartDesign_SubtractiveCone"),
    (
        "PartDesign::SubtractiveTorus",
        "PartDesign_SubtractiveTorus",
    ),
    ("App::Part", "Tree_Part"),
    ("App::Origin", "Std_CoordinateSystem"),
    ("App::Plane", "Std_Plane"),
    ("App::Line", "Std_Axis"),
    ("PartDesign_Workbench", "PartDesignWorkbench"),
    ("Sketcher_Workbench", "SketcherWorkbench"),
];

/// The asset FreeCAD draws for `id` at `size` px (toolbar entries at 24, the rest at 16),
/// greyed when disabled; None where none is bundled.
pub fn real(id: &str, size: u32, enabled: bool) -> Option<String> {
    if size >= 20 {
        let key = TOOLBAR
            .iter()
            .find(|(_, cmd, _)| !cmd.is_empty() && *cmd == id)
            .or_else(|| TOOLBAR.iter().find(|(label, ..)| *label == id))
            .map(|(.., key)| *key)?;
        let off = if enabled { "" } else { "-off" };
        return Some(format!("app/freecad/{key}{off}"));
    }
    let (_, name) = SMALL.iter().find(|(sim, _)| *sim == id)?;
    Some(format!("app/freecad/{name}-16"))
}

/// A Sketcher constraint's icon in the constraint list, by the simulator's kind name.
pub fn constraint(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "Coincident" => "Constraint_PointOnPoint",
        "PointOnObject" => "Constraint_PointOnObject",
        "Horizontal" => "Constraint_Horizontal",
        "Vertical" => "Constraint_Vertical",
        "Parallel" => "Constraint_Parallel",
        "Perpendicular" => "Constraint_Perpendicular",
        "Tangent" => "Constraint_Tangent",
        "Equal" => "Constraint_EqualLength",
        "Symmetric" => "Constraint_Symmetric",
        "Block" => "Constraint_Block",
        "DistanceX" => "Constraint_HorizontalDistance",
        "DistanceY" => "Constraint_VerticalDistance",
        "Distance" => "Constraint_Length",
        "Radius" => "Constraint_Radius",
        "Diameter" => "Constraint_Diameter",
        "Angle" => "Constraint_InternalAngle",
        _ => return None,
    })
}
