//! FreeCAD's main window in the "FreeCAD Light" theme.
use super::chrome::{self, It, Tool};
use super::commands::command;
use super::layout::{layout, Layout, ROW_H, TAB_H};
use super::props::Kind;
use super::tasks::Param;
use super::*;
use crate::desktop_scene::shared::Align;
use cw_cad::document::Status;
use cw_cad::math::fmt_num;
use cw_cad::sketch::{ConstraintType as T, SolveStatus};
use cw_scene::{Color, Lang, Rect, Style};

pub const BG: Color = Color::rgb(240, 240, 240);
pub const EDGE: Color = Color::rgb(171, 171, 171);
pub const INK: Color = Color::rgb(0, 0, 0);
pub const DIM: Color = Color::rgb(100, 100, 100);
pub const WHITE: Color = Color::rgb(255, 255, 255);
pub const ACCENT: Color = Color::rgb(74, 165, 255);
pub const SELECTED: Color = Color(74, 165, 255, 110);
pub const HOVER: Color = Color(74, 165, 255, 50);
pub const ERROR: Color = Color::rgb(224, 49, 49);
pub const WARN: Color = Color::rgb(230, 119, 0);
pub const OK_GREEN: Color = Color::rgb(47, 158, 68);

pub(super) fn over(pointer: Option<(i32, i32)>, r: Rect) -> bool {
    pointer.is_some_and(|(x, y)| r.contains(x, y))
}

/// The Combo View's width: Qt widens the dock to a feature task panel's minimum width,
/// as FreeCAD 1.0.2 shows them at its default fonts (the Sketcher's panels and the model
/// tree fit the default dock).
fn dock_width(cad: &Cad) -> u32 {
    use cw_cad::document::Primitive;
    let Some(super::Task::Feature(f)) = &cad.task else {
        return super::layout::COMBO_W;
    };
    match cad.doc.get(&f.name).map(|o| &o.feature) {
        Some(Feature::Pad { .. } | Feature::Pocket { .. }) => 362,
        Some(Feature::Fillet { .. } | Feature::Chamfer { .. }) => 327,
        Some(
            Feature::Mirrored { .. } | Feature::LinearPattern { .. } | Feature::PolarPattern { .. },
        ) => 338,
        Some(Feature::DatumPlane { .. }) => 400,
        Some(Feature::Primitive {
            shape: Primitive::Cylinder { .. },
            ..
        }) => 461,
        Some(Feature::Primitive { .. }) => 400,
        Some(Feature::Hole { .. }) => 493,
        _ => super::layout::COMBO_W,
    }
}

pub fn render(cad: &Cad, p: &mut Painter, env: &crate::AppEnv<'_>) {
    // Qt sets FreeCAD's text in the system's default sans, DejaVu Sans on the reference
    // desktops; measured and drawn so, whatever the shell's own typeface.
    let shell_face = p.scene.typeface;
    let first = p.scene.nodes.len();
    p.scene.typeface = cw_scene::Typeface::DejaVu;
    render_window(cad, p, env);
    for n in &mut p.scene.nodes[first..] {
        if let cw_scene::Primitive::UiText { typeface, .. }
        | cw_scene::Primitive::UiTextBold { typeface, .. } = &mut n.primitive
        {
            typeface.get_or_insert(cw_scene::Typeface::DejaVu);
        }
    }
    p.scene.typeface = shell_face;
}

fn render_window(cad: &Cad, p: &mut Painter, env: &crate::AppEnv<'_>) {
    let (w, h) = (env.width, env.height);
    let l = layout(
        env.theme,
        w,
        h,
        cad.show_report,
        cad.sketch_edit().is_some(),
        dock_width(cad),
    );
    let pointer = env.pointer;
    p.scene.background = BG;
    p.box_(Rect::new(0, 0, w, h), BG, 0);
    if let Some(m) = l.menu {
        menu_bar(cad, p, m, pointer);
    }
    toolbar_row(cad, p, &l, pointer);
    combo_view(cad, p, &l, pointer);
    // Splitter between the dock and the view.
    p.vline(
        l.combo.x + l.combo.width as i32 + 1,
        l.combo.y,
        l.combo.height,
        EDGE,
    );
    super::view3d::draw(cad, p, &l, pointer);
    document_tabs(cad, p, l.tabs, pointer);
    if let Some(r) = l.report {
        report_view(cad, p, r);
    }
    status_bar(cad, p, &l, pointer);
    dialogs(cad, p, &l, env);
    popups(cad, p, &l, pointer);
}

// ---------------------------------------------------------------------------------
// Menu bar and toolbars.

/// Give the node just painted an accessible role, and optionally a state.
/// A list row's state as Qt announces it: selected or not, always said.
pub(super) fn selected_state(selected: bool) -> cw_scene::NodeState {
    cw_scene::NodeState {
        selected: Some(selected),
        ..Default::default()
    }
}

pub(super) fn announce(p: &mut Painter, role: &str, state: Option<cw_scene::NodeState>) {
    if let Some(n) = p.scene.nodes.last_mut() {
        if let Some(s) = &mut n.semantic {
            s.role = role.into();
        }
        if state.is_some() {
            n.state = state;
        }
    }
}

/// Mark the node just painted (text inside a control) as drawn but not exposed: Qt reports a
/// spin box's or combo box's text as its value or name, not as a label beside it.
pub(super) fn unexposed(p: &mut Painter) {
    if let Some(n) = p.scene.nodes.last_mut() {
        n.semantic = Some(cw_scene::Semantic {
            role: "presentation".into(),
            label: String::new(),
            value: None,
            disabled: false,
            focusable: false,
        });
    }
}

/// Give the region just painted the role, name and value Qt announces for it.
pub(super) fn announce_as(p: &mut Painter, role: &str, name: &str, value: Option<String>) {
    if let Some(s) = p.scene.nodes.last_mut().and_then(|n| n.semantic.as_mut()) {
        s.role = role.into();
        s.label = name.into();
        s.value = value;
    }
}

/// Mark every text painted since `mark` as not exposed (a list row's glyphs and caption,
/// which Qt announces as the row's own name).
pub(super) fn hide_text_since(p: &mut Painter, mark: usize) {
    for n in &mut p.scene.nodes[mark..] {
        if n.interaction.is_none() && n.painted_text().is_some() {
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

/// The row above a Sketcher list: its show-all checkbox, the Filters drop-down, a filter
/// options button (constraints only) and the settings button, as FreeCAD 1.0 has them.
/// Returns the y below it.
/// An element row's check box, its three geometry icons and the dash before its name.
fn element_icons(p: &mut Painter, geom: &cw_cad::sketch::Geom, row: Rect) {
    checkbox(p, row.x + 2, row.y + 6, true);
    // FreeCAD's element icons: the edge, then its points (start and end, or centre).
    use cw_cad::sketch::Geom;
    let parts: &[&str] = match geom {
        Geom::Line { .. } => &["Line_Edge", "Line_StartingPoint", "Line_EndPoint"],
        Geom::Circle { .. } => &["Circle_Edge", "Circle_MidPoint"],
        Geom::Arc { .. } => &["Arc_Edge", "Arc_StartingPoint", "Arc_EndPoint"],
        Geom::Point { .. } => &["Point_StartingPoint"],
    };
    for (k, part) in parts.iter().enumerate() {
        p.asset(
            Rect::new(row.x + 22 + k as i32 * 28, row.y + 1, 24, 24),
            &format!("app/freecad/Sketcher_Element_{part}-24"),
        );
    }
    p.hline(row.x + 111, row.y + 13, 10, INK);
}

fn filter_bar(p: &mut Painter, r: Rect, y: i32, list: &str, options: bool) -> i32 {
    let check = Rect::new(r.x + 22, y + 5, 14, 14);
    checkbox(p, check.x, check.y, true);
    p.region(check, &format!("freecad:off:{list}/show"), "");
    announce(
        p,
        "checkbox",
        Some(cw_scene::NodeState {
            checked: Some(true),
            ..Default::default()
        }),
    );
    let right = r.x + r.width as i32 - 22;
    let gear = Rect::new(right - 42, y, 42, 24);
    let opts = Rect::new(gear.x - 29, y, 23, 24);
    let end = if options { opts.x } else { gear.x };
    let filters = Rect::new(r.x + 51, y, (end - r.x - 57).max(40) as u32, 24);
    p.border(filters, WHITE, 3, EDGE);
    p.label(
        filters.x,
        filters.y + 4,
        filters.width,
        "Filters",
        12,
        INK,
        false,
        Align::Center,
    );
    unexposed(p);
    p.region(filters, &format!("freecad:off:{list}/filters"), "Filters");
    if options {
        p.symbol("chevron-down", opts.x + 7, opts.y + 9, 8, DIM);
        p.region(opts, &format!("freecad:off:{list}/filter-options"), "");
    }
    p.symbol("gear", gear.x + 14, gear.y + 6, 12, DIM);
    p.region(gear, &format!("freecad:off:{list}/settings"), "");
    y + 30
}

/// The list a Sketcher box holds (its rows are painted over it).
fn list_area(p: &mut Painter, r: Rect, y: i32, list: &str) {
    let area = Rect::new(r.x + 20, y, r.width.saturating_sub(42), 192);
    // Qt's list view in FreeCAD's stylesheet: the window grey, inside the blue box.
    p.box_(area, BG, 0);
    p.region(area, &format!("freecad:sk:list:{list}"), "");
    announce(p, "list", None);
}

/// A control listed but insensitive, as Qt exposes a disabled action: in the accessibility
/// tree under its own id, announced disabled, taking no clicks.
pub(super) fn insensitive(p: &mut Painter, r: Rect, id: &str, label: &str) {
    p.region(r, id, label);
    if let Some(s) = p.scene.nodes.last_mut().and_then(|n| n.semantic.as_mut()) {
        s.disabled = true;
    }
}

/// Where each menu title sits in the menu bar: (name, rect).
pub fn menu_titles(cad: &Cad, p: &Painter, r: Rect) -> Vec<(&'static str, Rect)> {
    let mut x = r.x + 6;
    chrome::menus(cad.sketch_edit().is_some())
        .into_iter()
        .map(|(name, _)| {
            // FreeCAD 1.0.2's titles as Qt sizes them at its default font; the measured
            // text where that is not known.
            let tw = match name {
                "File" => 32,
                "Edit" => 37,
                "View" => 42,
                "Tools" => 43,
                "Macro" => 51,
                "Sketch" => 56,
                "Part Design" => 89,
                "Windows" => 71,
                "Help" => 40,
                _ => p.measure(name, 12, false) + 16,
            };
            let item = Rect::new(x, r.y, tw, r.height);
            x += tw as i32 + 6;
            (name, item)
        })
        .collect()
}

/// The menu bar, announced as Qt exposes it: a menu bar holding a menu item per menu.
fn menu_bar(cad: &Cad, p: &mut Painter, r: Rect, pointer: Option<(i32, i32)>) {
    // Qt's Fusion menu bar is white under FreeCAD 1.0.2's stylesheet.
    p.box_(r, WHITE, 0);
    p.hline(r.x, r.y + r.height as i32 - 1, r.width, Color(0, 0, 0, 30));
    // The bar itself: a click on it between titles only closes an open menu.
    p.region(r, "freecad:menubar", "");
    announce(p, "menubar", None);
    let root = cad
        .menu
        .as_deref()
        .map(|m| m.split('/').next().unwrap_or(m));
    for (name, item) in menu_titles(cad, p, r) {
        let open = root == Some(name);
        if open || over(pointer, item) {
            p.box_(item, if open { SELECTED } else { HOVER }, 0);
        }
        p.label(
            item.x,
            r.y + 2,
            item.width,
            name,
            13,
            INK,
            false,
            Align::Center,
        );
        // Qt underlines each title's mnemonic (Sketch's is its k).
        let mnemonic = if name == "Sketch" { 1 } else { 0 };
        let tw = p.measure(name, 13, false) as i32;
        let x0 = item.x + (item.width as i32 - tw) / 2;
        let before = p.measure(&name[..mnemonic], 13, false) as i32;
        let letter = p.measure(&name[mnemonic..mnemonic + 1], 13, false);
        p.hline(x0 + before, r.y + 18, letter, INK);
        p.region(item, &format!("freecad:menu:{name}"), name);
        // Qt's menu bar items carry no selected state.
        announce(p, "menuitem", None);
    }
}

fn workbench_name(cad: &Cad) -> &'static str {
    if cad.sketch_edit().is_some() {
        "Sketcher"
    } else {
        "Part Design"
    }
}

/// The workbench selector's rectangle.
pub fn workbench_rect(cad: &Cad, l: &Layout) -> Rect {
    chrome::layout(chrome::Bars::of(cad), l.w, l.toolbar.y)
        .into_iter()
        .flat_map(|(_, _, tools)| tools)
        .find(|(t, _)| matches!(t, Tool::Workbench))
        .map(|(_, r)| r)
        .unwrap_or(l.toolbar)
}

/// FreeCAD's toolbars in their rows, each a named toolbar holding its buttons; a button
/// whose command is not simulated is there, disabled.
fn toolbar_row(cad: &Cad, p: &mut Painter, l: &Layout, pointer: Option<(i32, i32)>) {
    let r = l.toolbar;
    p.box_(r, Color::rgb(242, 242, 242), 0);
    let sketching = cad.sketch_edit().is_some();
    let active_tool = cad
        .sketch_edit()
        .and_then(|e| e.tool.map(|t| t.command()).or(e.pending.as_deref()));
    let bars = chrome::Bars::of(cad);
    for (name, bar, tools) in chrome::layout(bars, l.w, r.y) {
        if bar.x >= r.x + r.width as i32 {
            continue;
        }
        p.hline(
            bar.x,
            bar.y + bar.height as i32 - 1,
            bar.width,
            Color(0, 0, 0, 20),
        );
        // The handle Qt draws at a toolbar's start.
        for dy in [12, 17, 22] {
            p.box_(
                Rect::new(bar.x + 4, bar.y + dy, 2, 2),
                Color(0, 0, 0, 60),
                0,
            );
        }
        p.region(bar, &format!("freecad:toolbar:{name}"), name);
        announce(p, "toolbar", None);
        // A toolbar Qt has had to shorten ends in its extension button, an unnamed
        // checkbox, as the Sketcher's geometry, constraint and tool bars do.
        if chrome::extended(bars, name) {
            let ext = Rect::new(bar.x + bar.width as i32 - 16, bar.y + 3, 12, 31);
            p.symbol("chevron-right", ext.x + 2, ext.y + 12, 7, DIM);
            p.region(ext, &format!("freecad:toolbar-ext:{name}"), "");
            // Qt's extension button is a checkable button, unchecked while its menu is shut.
            announce(
                p,
                "checkbox",
                Some(cw_scene::NodeState {
                    checked: Some(false),
                    ..Default::default()
                }),
            );
        }
        for (tool, b) in tools {
            if b.x + b.width as i32 > r.x + r.width as i32 {
                continue;
            }
            match tool {
                Tool::Sep => p.vline(b.x + 4, b.y + 3, b.height - 6, EDGE),
                Tool::Workbench => {
                    let open = cad.menu.as_deref() == Some("workbench");
                    p.border(b, WHITE, 3, if open { ACCENT } else { EDGE });
                    super::icons::draw(
                        p,
                        if sketching {
                            "Sketcher_Workbench"
                        } else {
                            "PartDesign_Workbench"
                        },
                        b.x + 4,
                        b.y + 4,
                        16,
                        true,
                    );
                    p.left(
                        b.x + 23,
                        b.y + 4,
                        b.width - 30,
                        workbench_name(cad),
                        12,
                        INK,
                    );
                    p.symbol("chevron-down", b.x + b.width as i32 - 13, b.y + 8, 9, DIM);
                    p.region(b, "freecad:workbench", workbench_name(cad));
                    announce(p, "combobox", None);
                }
                Tool::Idle(label, drop) => {
                    if over(pointer, b) {
                        p.border(b, Color::TRANSPARENT, 3, EDGE);
                    }
                    super::icons::draw(p, label, b.x + 4, b.y + 4, 24, !chrome::greyed(label));
                    if *drop {
                        p.symbol("chevron-down", b.x + 33, b.y + 13, 7, DIM);
                    }
                    p.region(b, &format!("freecad:off:{name}/{label}"), label);
                }
                Tool::Button(label, cmd, drop) => {
                    let available = match cmd {
                        Some(id) => cad.available(id),
                        None => Err("not simulated".to_owned()),
                    };
                    let on = cmd.is_some_and(|id| {
                        active_tool == Some(id)
                            || (id == "Sketcher_ToggleConstruction"
                                && cad.sketch_edit().is_some_and(|e| e.construction))
                            || (id == "Std_Measure" && matches!(cad.task, Some(Task::Measure)))
                    });
                    if on {
                        p.border(b, Color::rgb(216, 216, 216), 3, EDGE);
                    } else if available.is_ok() && over(pointer, b) {
                        p.border(b, Color::TRANSPARENT, 3, EDGE);
                    }
                    super::icons::draw(
                        p,
                        cmd.unwrap_or(label),
                        b.x + 4,
                        b.y + 4,
                        24,
                        available.is_ok(),
                    );
                    if *drop {
                        p.symbol("chevron-down", b.x + 33, b.y + 13, 7, DIM);
                    }
                    match (cmd, available) {
                        (Some(id), Ok(())) => p.region(b, &format!("freecad:cmd:{id}"), label),
                        (Some(id), Err(_)) => {
                            insensitive(p, b, &format!("freecad:cmd:{id}"), label)
                        }
                        (None, _) => {
                            insensitive(p, b, &format!("freecad:off:{name}/{label}"), label)
                        }
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------------
// Combo view.

fn combo_view(cad: &Cad, p: &mut Painter, l: &Layout, pointer: Option<(i32, i32)>) {
    let c = l.combo;
    p.box_(c, BG, 0);
    // FreeCAD 1.0 docks Model and Tasks as two tabbed panels: the tab bar on top, then the
    // panel in front's title with its float and close buttons.
    let tabs_y = c.y;
    let bar = Rect::new(c.x, tabs_y, c.width.saturating_sub(2), TAB_H);
    p.region(bar, "freecad:tablist", "Tasks");
    announce(p, "tablist", None);
    let title = if cad.combo == ComboTab::Model {
        "Model"
    } else {
        "Tasks"
    };
    p.label(
        c.x,
        tabs_y + TAB_H as i32 + 5,
        c.width - 40,
        title,
        12,
        INK,
        false,
        Align::Center,
    );
    // The panel's title is its dock's window title, not a label of its own.
    unexposed(p);
    for (i, action) in ["float", "close"].iter().enumerate() {
        let b = Rect::new(
            c.x + c.width as i32 - 43 + 23 * i as i32,
            tabs_y + TAB_H as i32 + 1,
            17,
            17,
        );
        p.symbol(
            if i == 0 { "restore" } else { "close" },
            b.x + 3,
            b.y + 3,
            11,
            DIM,
        );
        p.region(b, &format!("freecad:dock:{action}"), "");
    }
    // Qt's tabs as FreeCAD 1.0.2 sizes them: the Tasks tab carries its icon.
    let mut x = c.x;
    for (tab, label, tw) in [
        (ComboTab::Model, "Model", 52),
        (ComboTab::Tasks, "Tasks", 80),
    ] {
        let r = Rect::new(x, tabs_y, tw, TAB_H);
        let on = cad.combo == tab;
        // Fusion's tabs: the current one 248, the others 226.
        let fill = if on {
            Color::rgb(248, 248, 248)
        } else {
            Color::rgb(226, 226, 226)
        };
        p.border(r, fill, 2, EDGE);
        if on {
            p.hline(r.x + 1, r.y + r.height as i32 - 1, r.width - 2, fill);
        }
        // Qt's tab text is regular weight; the Tasks tab's sits after its icon's place.
        let (tx, tw_text, align) = if tab == ComboTab::Tasks {
            (r.x + 30, tw - 32, Align::Left)
        } else {
            (r.x, tw, Align::Center)
        };
        p.label(
            tx,
            r.y + 7,
            tw_text,
            label,
            13,
            if on { INK } else { DIM },
            false,
            align,
        );
        p.region(r, &format!("freecad:tab:{}", label.to_lowercase()), label);
        // Qt's tab bar announces the current tab as the one with the focus.
        announce(
            p,
            "tab",
            on.then(|| cw_scene::NodeState {
                focused: true,
                ..Default::default()
            }),
        );
        x += tw as i32;
    }
    // Below the tabs, the panel's 26 px title row.
    let body = Rect::new(
        c.x + 2,
        tabs_y + TAB_H as i32 + 26,
        c.width - 4,
        c.height.saturating_sub(TAB_H + 28),
    );
    p.border(body, WHITE, 0, EDGE);
    match cad.combo {
        ComboTab::Model => {
            let tree_h = body.height * 55 / 100;
            // FreeCAD's tree starts under a 19 px title row, 7 px above the task panel's.
            let tree = Rect::new(body.x + 1, body.y - 7, body.width - 2, tree_h + 8);
            model_tree(cad, p, tree, pointer);
            let props = Rect::new(
                body.x + 1,
                body.y + tree_h as i32 + 4,
                body.width - 2,
                body.height - tree_h - 5,
            );
            p.hline(body.x, body.y + tree_h as i32 + 2, body.width, EDGE);
            property_view(cad, p, props, pointer);
        }
        ComboTab::Tasks => task_panel(cad, p, body, pointer),
    }
}

struct TreeRow {
    depth: u32,
    name: String,
    label: String,
    icon: &'static str,
    expandable: bool,
    expanded: bool,
    eye: bool,
}

/// The tree's rows: every open document at the top level, as FreeCAD's tree lists them,
/// the one in front expanded.
fn tree_rows(cad: &Cad) -> Vec<TreeRow> {
    let docs = cad.documents();
    let other = |k: usize, label: &str| TreeRow {
        depth: 0,
        name: format!("document:{k}"),
        label: label.to_owned(),
        icon: "Document",
        expandable: true,
        expanded: false,
        eye: false,
    };
    let front = docs.iter().position(|d| d.2).unwrap_or(0);
    let mut rows: Vec<TreeRow> = docs[..front]
        .iter()
        .enumerate()
        .map(|(k, d)| other(k, &d.0))
        .collect();
    rows.extend(front_tree_rows(cad, docs.len() > 1));
    rows.extend(
        docs.iter()
            .enumerate()
            .skip(front + 1)
            .map(|(k, d)| other(k, &d.0)),
    );
    rows
}

fn front_tree_rows(cad: &Cad, several: bool) -> Vec<TreeRow> {
    let mut rows = vec![TreeRow {
        depth: 0,
        name: "document".into(),
        label: cad.doc.label.clone(),
        icon: "Document",
        expandable: several,
        expanded: true,
        eye: false,
    }];
    let icon_of = |f: &Feature| -> &'static str { f.type_id() };
    let used: BTreeSet<String> = cad
        .doc
        .objects
        .iter()
        .filter_map(|o| o.feature.profile().map(str::to_owned))
        .collect();
    let in_body: BTreeSet<String> = cad
        .doc
        .objects
        .iter()
        .flat_map(|o| match &o.feature {
            Feature::Body { group, .. } => group.clone(),
            _ => vec![],
        })
        .collect();
    for o in &cad.doc.objects {
        if in_body.contains(&o.name) {
            continue;
        }
        let expanded = cad.expanded.contains(&o.name);
        let is_body = matches!(o.feature, Feature::Body { .. });
        rows.push(TreeRow {
            depth: 1,
            name: o.name.clone(),
            label: o.label.clone(),
            icon: icon_of(&o.feature),
            expandable: is_body,
            expanded,
            eye: true,
        });
        let Feature::Body { group, .. } = &o.feature else {
            continue;
        };
        if !expanded {
            continue;
        }
        let origin = format!("{}:Origin", o.name);
        let origin_open = cad.expanded.contains(&origin);
        rows.push(TreeRow {
            depth: 2,
            name: origin.clone(),
            label: "Origin".into(),
            icon: "App::Origin",
            expandable: true,
            expanded: origin_open,
            eye: false,
        });
        if origin_open {
            for n in [
                "X_Axis", "Y_Axis", "Z_Axis", "XY_Plane", "XZ_Plane", "YZ_Plane",
            ] {
                rows.push(TreeRow {
                    depth: 3,
                    name: format!("origin:{n}"),
                    // FreeCAD 1.0 labels them X-axis … YZ-plane; their names keep the
                    // underscore (X_Axis … YZ_Plane).
                    label: n.replace("_Axis", "-axis").replace("_Plane", "-plane"),
                    icon: if n.ends_with("Plane") {
                        "App::Plane"
                    } else {
                        "App::Line"
                    },
                    expandable: false,
                    expanded: false,
                    eye: false,
                });
            }
        }
        for g in group {
            if used.contains(g) {
                continue;
            }
            let Some(child) = cad.doc.get(g) else {
                continue;
            };
            let profile = child.feature.profile().map(str::to_owned);
            let open = cad.expanded.contains(g);
            rows.push(TreeRow {
                depth: 2,
                name: g.clone(),
                label: child.label.clone(),
                icon: icon_of(&child.feature),
                expandable: profile.is_some(),
                expanded: open,
                eye: true,
            });
            if let (Some(prof), true) = (profile, open) {
                if let Some(s) = cad.doc.get(&prof) {
                    rows.push(TreeRow {
                        depth: 3,
                        name: prof.clone(),
                        label: s.label.clone(),
                        icon: "Sketcher::SketchObject",
                        expandable: false,
                        expanded: false,
                        eye: true,
                    });
                }
            }
        }
    }
    rows
}

fn model_tree(cad: &Cad, p: &mut Painter, r: Rect, pointer: Option<(i32, i32)>) {
    p.box_(r, WHITE, 0);
    let model = cad.model();
    let tip_of = |name: &str| -> bool {
        cad.doc
            .body_of(name)
            .and_then(|b| match &cad.doc.get(b)?.feature {
                Feature::Body { tip, .. } => tip.clone(),
                _ => None,
            })
            == Some(name.to_owned())
    };
    let mark = p.scene.nodes.len();
    // Qt's tree: 19 px rows, each indented 20 px a level; a row's cell runs from its
    // icon, 17 px in at the top level, to the tree's right edge.
    const TREE_ROW: u32 = 19;
    let mut y = r.y;
    for row in tree_rows(cad) {
        if y + TREE_ROW as i32 > r.y + r.height as i32 {
            break;
        }
        let rr = Rect::new(r.x, y, r.width, TREE_ROW);
        let cell_x = r.x + 17 + row.depth as i32 * 20;
        let cell = Rect::new(
            cell_x,
            y,
            (r.x + r.width as i32 - cell_x).max(8) as u32,
            TREE_ROW,
        );
        // A feature's row lights when it, or one of its faces or edges, is selected.
        let selected = cad.selection.iter().any(|s| s.object == row.name)
            || matches!(&cad.task, Some(Task::PickPlane { plane, .. }) if row.name == format!("origin:{plane}"));
        let editing = cad.sketch_edit().is_some_and(|e| e.name == row.name)
            || matches!(&cad.task, Some(Task::Feature(f)) if f.name == row.name);
        if selected {
            p.box_(rr, SELECTED, 0);
        } else if editing {
            p.box_(rr, Color(33, 151, 255, 60), 0);
        } else if over(pointer, rr) {
            p.box_(rr, HOVER, 0);
        }
        let x = cell_x + 1;
        if row.expandable {
            let t = Rect::new(x - 14, y + 3, 14, 16);
            p.symbol(
                if row.expanded {
                    "chevron-down"
                } else {
                    "chevron-right"
                },
                t.x + 2,
                t.y + 3,
                10,
                DIM,
            );
            p.region_above(
                t,
                &format!("freecad:tree-toggle:{}", row.name),
                if row.expanded { "Collapse" } else { "Expand" },
            );
            // Qt's tree draws its expanders itself and does not expose them.
            announce(p, "presentation", None);
        }
        super::icons::draw(p, row.icon, x, y + 3, 16, true);
        let status = model.status.get(&row.name);
        let failed = matches!(status, Some(Status::Error(_)));
        if failed {
            p.circle(x + 13, y + 15, 4, ERROR);
            p.label(x + 9, y + 9, 8, "!", 8, WHITE, true, Align::Center);
        }
        let visible = cad.doc.get(&row.name).is_none_or(|o| o.visible);
        let inactive = matches!(status, Some(Status::Inactive));
        // The active body is bold, and so is the document in front when several are open.
        let active_body = cad.active_body.as_deref() == Some(row.name.as_str())
            || (row.name == "document" && !cad.others.is_empty());
        let color = if failed {
            ERROR
        } else if !visible || inactive {
            Color::rgb(140, 140, 140)
        } else {
            INK
        };
        let label = if tip_of(&row.name) {
            format!("{}  (Tip)", row.label)
        } else {
            row.label.clone()
        };
        match &cad.field {
            Some(Field {
                target: FieldTarget::Label { object },
                text,
                ..
            }) if *object == row.name => {
                let fr = Rect::new(
                    x + 20,
                    y + 1,
                    r.width.saturating_sub((x - r.x) as u32 + 44),
                    TREE_ROW - 2,
                );
                text_field(p, fr, text, true, "freecad:field-cancel");
            }
            _ => {
                p.label(
                    x + 21,
                    y + 3,
                    r.width.saturating_sub((x - r.x) as u32 + 46),
                    &label,
                    12,
                    color,
                    active_body,
                    Align::Left,
                );
            }
        }
        p.region(cell, &format!("freecad:tree:{}", row.name), &row.label);
        // Qt's tree view announces each row's label as a table cell, selected or not.
        announce(p, "cell", Some(selected_state(selected)));
        if row.eye {
            let e = Rect::new(r.x + r.width as i32 - 22, y + 3, 16, 16);
            p.symbol(
                if visible { "eye" } else { "eye-off" },
                e.x + 1,
                e.y + 1,
                14,
                if visible {
                    DIM
                } else {
                    Color::rgb(180, 180, 180)
                },
            );
            p.region_above(
                e,
                &format!("freecad:tree-eye:{}", row.name),
                if visible { "Hide" } else { "Show" },
            );
            // FreeCAD's visibility eye is painted by its tree's delegate, not exposed.
            announce(p, "presentation", None);
        }
        y += TREE_ROW as i32;
    }
    for n in &mut p.scene.nodes[mark..] {
        n.clip = Some(r);
    }
}

fn property_view(cad: &Cad, p: &mut Painter, r: Rect, pointer: Option<(i32, i32)>) {
    p.box_(r, WHITE, 0);
    let col = r.width * 45 / 100;
    let header = Rect::new(r.x, r.y, r.width, 20);
    p.box_(header, Color::rgb(247, 247, 247), 0);
    p.hline(r.x, r.y + 20, r.width, EDGE);
    p.vline(r.x + col as i32, r.y, 20, EDGE);
    p.left(r.x + 6, r.y + 3, col - 8, "Property", 12, INK);
    p.left(
        r.x + col as i32 + 6,
        r.y + 3,
        r.width - col - 8,
        "Value",
        12,
        INK,
    );
    let tabs_h = 22;
    let list = Rect::new(r.x, r.y + 21, r.width, r.height.saturating_sub(21 + tabs_h));
    let mark = p.scene.nodes.len();
    if let Some(object) = cad.selected_object() {
        let mut y = list.y;
        let mut group = "";
        for row in cad.property_rows(object) {
            if y + ROW_H as i32 > list.y + list.height as i32 {
                break;
            }
            if row.group != group {
                group = row.group;
                p.box_(
                    Rect::new(list.x, y, list.width, ROW_H),
                    Color::rgb(228, 228, 228),
                    0,
                );
                p.strong(list.x + 6, y + 3, list.width - 12, group, 12, INK);
                y += ROW_H as i32;
                if y + ROW_H as i32 > list.y + list.height as i32 {
                    break;
                }
            }
            p.hline(list.x, y + ROW_H as i32 - 1, list.width, Color(0, 0, 0, 18));
            p.vline(list.x + col as i32, y, ROW_H, Color(0, 0, 0, 18));
            p.left(list.x + 16, y + 3, col - 20, &row.name, 12, INK);
            let mut vr = Rect::new(list.x + col as i32 + 1, y, list.width - col - 1, ROW_H - 1);
            let editing = matches!(&cad.field, Some(Field { target: FieldTarget::Property { name, .. }, .. }) if *name == row.name);
            let expr_editing = matches!(&cad.field, Some(Field { target: FieldTarget::Expression { name, .. }, .. }) if *name == row.name);
            if row.kind == Kind::Number && !editing {
                // FreeCAD's f(x) button: bind the property to an expression.
                let fx = Rect::new(vr.x + vr.width as i32 - 22, vr.y + 1, 20, ROW_H - 3);
                vr.width = vr.width.saturating_sub(24);
                let bound = row.expression.is_some();
                p.box_(
                    fx,
                    if bound {
                        Color(33, 151, 255, 60)
                    } else {
                        Color::rgb(236, 236, 236)
                    },
                    3,
                );
                p.label(
                    fx.x,
                    fx.y + 2,
                    fx.width,
                    "ƒx",
                    11,
                    if bound { ACCENT } else { DIM },
                    Style::new(false, true, Lang::default()),
                    Align::Center,
                );
                p.region_above(
                    fx,
                    &format!("freecad:prop-expr:{}", row.name),
                    &format!("Expression for {}", row.name),
                );
            }
            match (&row.kind, editing || expr_editing) {
                (_, true) => {
                    let text = cad
                        .field
                        .as_ref()
                        .map(|f| f.text.clone())
                        .unwrap_or_default();
                    let field_r = if expr_editing {
                        Rect::new(vr.x, vr.y, vr.width + 24, vr.height)
                    } else {
                        vr
                    };
                    text_field(p, field_r, &text, true, "freecad:field-cancel");
                }
                (Kind::Bool(on), _) => {
                    checkbox(p, vr.x + 4, vr.y + 4, *on);
                    p.left(vr.x + 22, vr.y + 3, vr.width - 24, &row.value, 12, INK);
                    p.region(
                        vr,
                        &format!("freecad:prop:{}", row.name),
                        &format!("{} = {}", row.name, row.value),
                    );
                }
                (Kind::ReadOnly, _) => {
                    p.left(vr.x + 4, vr.y + 3, vr.width - 6, &row.value, 12, DIM);
                }
                (Kind::Enum(_), _) => {
                    if over(pointer, vr) {
                        p.box_(vr, HOVER, 0);
                    }
                    p.left(vr.x + 4, vr.y + 3, vr.width - 20, &row.value, 12, INK);
                    p.symbol(
                        "chevron-down",
                        vr.x + vr.width as i32 - 14,
                        vr.y + 7,
                        9,
                        DIM,
                    );
                    p.region(
                        vr,
                        &format!("freecad:prop:{}", row.name),
                        &format!("{} = {}", row.name, row.value),
                    );
                }
                _ => {
                    if over(pointer, vr) {
                        p.box_(vr, HOVER, 0);
                    }
                    // A value an expression sets is shown in blue italics, as FreeCAD does.
                    match &row.expression {
                        Some(e) => {
                            p.label(
                                vr.x + 4,
                                vr.y + 3,
                                vr.width - 6,
                                &row.value,
                                12,
                                ACCENT,
                                Style::new(false, true, Lang::default()),
                                Align::Left,
                            );
                            p.region(
                                vr,
                                &format!("freecad:prop:{}", row.name),
                                &format!("{} = {} (bound to {e})", row.name, row.value),
                            );
                        }
                        None => {
                            p.left(vr.x + 4, vr.y + 3, vr.width - 6, &row.value, 12, INK);
                            p.region(
                                vr,
                                &format!("freecad:prop:{}", row.name),
                                &format!("{} = {}", row.name, row.value),
                            );
                        }
                    }
                }
            }
            y += ROW_H as i32;
        }
    }
    for n in &mut p.scene.nodes[mark..] {
        n.clip = Some(list);
    }
    // View / Data tabs under the table.
    let ty = r.y + r.height as i32 - tabs_h as i32;
    p.hline(r.x, ty, r.width, EDGE);
    let mut x = r.x + 4;
    for (tab, label) in [(PropTab::View, "View"), (PropTab::Data, "Data")] {
        let tw = p.measure(label, 12, false) + 22;
        let t = Rect::new(x, ty, tw, tabs_h - 2);
        let on = cad.props == tab;
        p.border(
            t,
            if on { WHITE } else { Color::rgb(221, 221, 221) },
            2,
            EDGE,
        );
        p.label(
            t.x,
            t.y + 3,
            tw,
            label,
            12,
            if on { INK } else { DIM },
            on,
            Align::Center,
        );
        p.region(
            t,
            &format!("freecad:prop-tab:{}", label.to_lowercase()),
            label,
        );
        // Qt's tab bar announces its current tab focused, as the Combo View's does.
        announce(
            p,
            "tab",
            on.then(|| cw_scene::NodeState {
                focused: true,
                ..Default::default()
            }),
        );
        x += tw as i32 + 2;
    }
}

// ---------------------------------------------------------------------------------
// Task panels.

/// The task panel's background, a task box's body, and its header's right-hand colour, as
/// FreeCAD 1.0.2's stylesheet paints them over Qt's Fusion style.
const TASK_BG: Color = Color::rgb(238, 238, 238);
const BOX_BODY: Color = Color::rgb(199, 222, 245);
const BOX_HEADER_END: Color = Color::rgb(200, 222, 245);

thread_local! {
    /// The task boxes opened while a task panel draws: where in the scene each starts, and
    /// its frame's left, top and width. The panel fills each one's frame and body under
    /// its contents once they are drawn (`close_boxes`).
    static BOXES: std::cell::RefCell<Vec<(usize, i32, i32, u32)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Fill each task box opened since `first` (its white frame and light blue body) under
/// what it holds, down to its lowest content.
fn close_boxes(p: &mut Painter, r: Rect, first: usize) {
    let boxes: Vec<(usize, i32, i32, u32)> =
        BOXES.with(|b| b.borrow_mut().drain(..).filter(|b| b.0 >= first).collect());
    let bottom_limit = r.y + r.height as i32;
    let mut end = p.scene.nodes.len();
    for &(mark, x, y, w) in boxes.iter().rev() {
        let lowest = p.scene.nodes[mark..end]
            .iter()
            .map(|n| n.bounds.y + n.bounds.height as i32)
            .max()
            .unwrap_or(y + 26);
        let bottom = (lowest + 6).min(bottom_limit);
        let frame = Rect::new(x, y, w, (bottom - y).max(2) as u32);
        let at = p.scene.nodes.len();
        p.box_(frame, WHITE, 0);
        p.box_(
            Rect::new(
                frame.x + 1,
                frame.y + 1,
                frame.width.saturating_sub(2),
                frame.height.saturating_sub(2),
            ),
            BOX_BODY,
            0,
        );
        let under: Vec<_> = p.scene.nodes.drain(at..).collect();
        p.scene.nodes.splice(mark..mark, under);
        end = mark;
    }
    // Scenes are drawn in id order: the panel's nodes take their ids in list order again,
    // so each box's body lies under what it holds.
    if !boxes.is_empty() {
        let mut ids: Vec<u64> = p.scene.nodes[first..].iter().map(|n| n.id).collect();
        ids.sort_unstable();
        for (n, id) in p.scene.nodes[first..].iter_mut().zip(ids) {
            n.id = id;
        }
    }
}

pub(super) fn section(
    p: &mut Painter,
    r: Rect,
    y: i32,
    title: &str,
    fold: Option<(&str, bool)>,
) -> i32 {
    let hr = Rect::new(r.x + 9, y, r.width.saturating_sub(43), 20);
    // The box's frame starts 3 px above its header button and spans the panel's width
    // less its margins; the header is a white-to-blue gradient across it.
    let frame = Rect::new(r.x + 6, y - 3, r.width.saturating_sub(14), 0);
    BOXES.with(|b| {
        b.borrow_mut()
            .push((p.scene.nodes.len(), frame.x, frame.y, frame.width))
    });
    let band = Rect::new(frame.x + 1, y - 2, frame.width.saturating_sub(2), 24);
    let strips = 24u32;
    for i in 0..strips {
        let x0 = band.width * i / strips;
        let x1 = band.width * (i + 1) / strips;
        let mix = |a: u8, b: u8| {
            ((u32::from(a) * (strips - 1 - i) + u32::from(b) * i) / (strips - 1)) as u8
        };
        p.box_(
            Rect::new(band.x + x0 as i32, band.y, x1 - x0, band.height),
            Color::rgb(
                mix(254, BOX_HEADER_END.0),
                mix(255, BOX_HEADER_END.1),
                mix(255, BOX_HEADER_END.2),
            ),
            0,
        );
    }
    // A box with an icon titles it after the icon; one without (a primitive's, its
    // attachment's) centres its title.
    if matches!(title, "Primitive parameters" | "Attachment") {
        p.strong_center(hr.x, y + 3, hr.width, title, 13, INK);
    } else {
        p.strong(
            hr.x + 21,
            y + 3,
            hr.width.saturating_sub(42),
            title,
            12,
            INK,
        );
    }
    if let Some((id, folded)) = fold {
        p.symbol(
            if folded { "chevron-down" } else { "chevron-up" },
            hr.x + hr.width as i32 - 16,
            y + 7,
            9,
            DIM,
        );
        // FreeCAD's task box header: a button bearing the box's title, folding it.
        p.region(hr, &format!("freecad:sk:fold:{id}"), title);
    }
    // The box's contents start below its header and frame.
    y + 35
}

fn button(
    p: &mut Painter,
    r: Rect,
    label: &str,
    target: &str,
    pointer: Option<(i32, i32)>,
    enabled: Result<(), String>,
) {
    let hover = over(pointer, r) && enabled.is_ok();
    p.border(
        r,
        if hover {
            Color::rgb(253, 253, 253)
        } else {
            Color::rgb(246, 246, 246)
        },
        3,
        EDGE,
    );
    p.label(
        r.x,
        r.y + (r.height as i32 - 17) / 2,
        r.width,
        label,
        12,
        if enabled.is_ok() {
            INK
        } else {
            Color::rgb(150, 150, 150)
        },
        false,
        Align::Center,
    );
    // Qt announces a push button by its caption, not the caption as a label of its own.
    unexposed(p);
    match enabled {
        Ok(()) => p.region(r, target, label),
        Err(why) => {
            p.box_(r, Color::TRANSPARENT, 0);
            p.disabled(&format!("{label}: {why}"));
        }
    }
}

pub(super) fn checkbox(p: &mut Painter, x: i32, y: i32, on: bool) {
    p.border(Rect::new(x, y, 13, 13), WHITE, 2, Color::rgb(90, 90, 90));
    if on {
        p.line(
            vec![(x + 3, y + 7), (x + 6, y + 10), (x + 11, y + 3)],
            Color::rgb(33, 37, 41),
            2,
        );
    }
}

/// A task panel's number field, as Qt exposes FreeCAD's quantity spin box: unnamed, its
/// text its value.
pub(super) fn spin_field(p: &mut Painter, r: Rect, text: &str, focused: bool, target: &str) {
    p.border(r, WHITE, 2, if focused { ACCENT } else { EDGE });
    let tw = p.left(
        r.x + 4,
        r.y + (r.height as i32 - 17) / 2,
        r.width.saturating_sub(8),
        text,
        12,
        INK,
    );
    unexposed(p);
    if focused {
        p.vline(
            r.x + 5 + tw as i32,
            r.y + 3,
            r.height.saturating_sub(6),
            INK,
        );
    }
    p.region(r, target, "");
    // Qt's accessible value of FreeCAD's quantity spin box reads 0, whatever it shows.
    announce_as(p, "spinbutton", "", Some("0".to_owned()));
}

fn text_field(p: &mut Painter, r: Rect, text: &str, focused: bool, target: &str) {
    p.border(r, WHITE, 2, if focused { ACCENT } else { EDGE });
    let tw = p.left(
        r.x + 4,
        r.y + (r.height as i32 - 17) / 2,
        r.width.saturating_sub(8),
        text,
        12,
        INK,
    );
    if focused {
        p.vline(
            r.x + 5 + tw as i32,
            r.y + 3,
            r.height.saturating_sub(6),
            INK,
        );
    }
    p.region(r, target, "Text field");
}

fn task_panel(cad: &Cad, p: &mut Painter, r: Rect, pointer: Option<(i32, i32)>) {
    p.box_(r, TASK_BG, 0);
    let mark = p.scene.nodes.len();
    BOXES.with(|b| b.borrow_mut().clear());
    match &cad.task {
        None => {
            p.center(r.x, r.y + 30, r.width, "No task is open", 12, DIM);
            p.paragraph(
                r.x + 12,
                r.y + 54,
                r.width - 24,
                "Create or double-click a feature to edit its parameters here.",
                12,
                DIM,
            );
        }
        Some(Task::Sketch(e)) => sketch_task(cad, p, r, e, pointer),
        Some(Task::Feature(f)) => feature_task(cad, p, r, f, pointer),
        Some(Task::PickPlane { plane, .. }) => {
            let mut y = r.y + BUTTONS_Y;
            ok_cancel(p, r, y, pointer, Ok(()));
            y = r.y + FIRST_BOX_Y;
            y = section(p, r, y, "Select feature", None);
            p.paragraph(
                r.x + 12,
                y,
                r.width - 24,
                "Select a plane to attach the sketch to:",
                12,
                INK,
            );
            y += 22;
            let mut choices: Vec<(String, String)> = super::tasks::base_planes()
                .iter()
                .map(|(bp, label)| (bp.name().to_owned(), (*label).to_owned()))
                .collect();
            if let Some(Task::PickPlane { body, .. }) = &cad.task {
                for d in cad.datum_planes(body) {
                    let label = format!("{} (Datum plane)", cad.label_of(&d));
                    choices.push((d, label));
                }
            }
            for (name, label) in choices {
                let row = Rect::new(r.x + 8, y, r.width - 16, ROW_H);
                if name == *plane {
                    p.box_(row, SELECTED, 0);
                }
                super::icons::draw(p, "App::Plane", row.x + 4, row.y + 3, 16, true);
                p.left(row.x + 26, row.y + 3, row.width - 30, &label, 12, INK);
                p.region(row, &format!("freecad:task:plane:{name}"), &label);
                y += ROW_H as i32;
            }
        }
        Some(Task::Measure) => {
            let mut y = r.y + BUTTONS_Y;
            let close = Rect::new(r.x + r.width as i32 - 98, y, 90, 27);
            button(p, close, "Close", "freecad:task:ok", pointer, Ok(()));
            let clear = Rect::new(close.x - 124, y, 118, 26);
            button(
                p,
                clear,
                "Clear selection",
                "freecad:task:measure-clear",
                pointer,
                if cad.selection.is_empty() {
                    Err("Nothing is selected".into())
                } else {
                    Ok(())
                },
            );
            y = r.y + FIRST_BOX_Y;
            y = section(p, r, y, "Measurement", None);
            let results = cad.measurements();
            if results.is_empty() {
                p.paragraph(r.x + 12, y, r.width - 24, "Select a face, an edge or a vertex in the 3D view; a second pick measures distance and angle. Select a body in the tree for its volume, area and center of mass.", 12, DIM);
            }
            for (k, v) in results {
                p.left(r.x + 12, y, r.width / 2 - 12, &k, 12, DIM);
                p.left(r.x + r.width as i32 / 2, y, r.width / 2 - 8, &v, 12, INK);
                y += 20;
            }
            y += 6;
            for s in &cad.selection {
                let text = if s.sub.is_empty() {
                    cad.label_of(&s.object)
                } else {
                    format!("{}.{}", cad.label_of(&s.object), s.sub)
                };
                p.left(r.x + 12, y, r.width - 24, &text, 11, DIM);
                y += 16;
            }
        }
    }
    close_boxes(p, r, mark);
    for n in &mut p.scene.nodes[mark..] {
        n.clip = Some(r);
    }
}

/// Where a task panel's buttons and its first box's header sit below the panel's top.
const BUTTONS_Y: i32 = 10;
const FIRST_BOX_Y: i32 = 57;

pub(super) fn ok_cancel(
    p: &mut Painter,
    r: Rect,
    y: i32,
    pointer: Option<(i32, i32)>,
    ok: Result<(), String>,
) {
    // Qt's dialog button box on Linux: Cancel, then OK, centred.
    let x0 = r.x + (r.width as i32 - 186) / 2;
    let cancel = Rect::new(x0, y, 90, 27);
    let okr = Rect::new(x0 + 96, y, 90, 27);
    button(p, okr, "OK", "freecad:task:ok", pointer, ok);
    button(p, cancel, "Cancel", "freecad:task:cancel", pointer, Ok(()));
}

/// A known panel taller than the dock scrolls, as Qt's scroll area does: the scrollbar
/// takes 14 px off the panel's right, and everything moves up by the scrolled amount.
/// Returns the panel's rectangle and how far it is scrolled.
fn task_scroll(cad: &Cad, p: &mut Painter, r: Rect, f: &FeatureEdit) -> (Rect, i32) {
    let content = cad
        .doc
        .get(&f.name)
        .and_then(|o| super::panels::height(cad, f, &o.feature))
        .map(|h| FIRST_BOX_Y + h + 8);
    let Some(content) = content.filter(|c| *c > r.height as i32) else {
        return (r, 0);
    };
    let max = content - r.height as i32;
    let scroll = f.scroll.clamp(0, max);
    let bar = Rect::new(r.x + r.width as i32 - 14, r.y, 14, r.height);
    p.box_(bar, Color::rgb(240, 240, 240), 0);
    let thumb_h = (r.height as i64 * r.height as i64 / content as i64) as u32;
    let thumb_y = bar.y + (scroll as i64 * (r.height - thumb_h) as i64 / max as i64) as i32;
    p.box_(
        Rect::new(bar.x + 3, thumb_y, 8, thumb_h),
        Color::rgb(190, 190, 190),
        4,
    );
    p.region(bar, "freecad:task-scrollbar", "");
    announce(p, "scrollbar", None);
    if let Some(sem) = p.scene.nodes.last_mut().and_then(|n| n.semantic.as_mut()) {
        sem.value = Some(scroll.to_string());
    }
    (
        Rect::new(r.x, r.y - scroll, r.width - 14, r.height + scroll as u32),
        scroll,
    )
}

fn feature_task(cad: &Cad, p: &mut Painter, r: Rect, f: &FeatureEdit, pointer: Option<(i32, i32)>) {
    let (r, _) = task_scroll(cad, p, r, f);
    let mut y = r.y + BUTTONS_Y;
    let model = cad.model();
    ok_cancel(p, r, y, pointer, Ok(()));
    y = r.y + FIRST_BOX_Y;
    let kind = cad.doc.get(&f.name).map(|o| o.feature.clone());
    // FreeCAD's own layout for the panels it is known for.
    if let Some(k) = &kind {
        if super::panels::draw(cad, p, r, y, f, k) {
            return;
        }
    }
    let title = format!(
        "{} parameters",
        kind.as_ref().map(|k| k.base_name()).unwrap_or("Feature")
    );
    let header = Rect::new(r.x + 9, y, r.width.saturating_sub(43), 20);
    y = section(p, r, y, &title, None);
    // FreeCAD's task box header is a button bearing the box's title.
    p.region(header, &format!("freecad:taskbox:{title}"), &title);
    if let Some(e) = model.error(&f.name) {
        y += p.paragraph(r.x + 20, y, r.width - 24, e, 12, ERROR) as i32 + 6;
    }
    // References: edges of a dress-up, originals of a pattern.
    match &kind {
        Some(Feature::Fillet { edges, .. } | Feature::Chamfer { edges, .. }) => {
            let add = Rect::new(r.x + 20, y, 80, 24);
            let rem = Rect::new(r.x + 106, y, 80, 24);
            for (b, label, mode) in [(add, "Add", true), (rem, "Remove", false)] {
                if f.select_mode == Some(mode) {
                    p.border(b, Color::rgb(216, 216, 216), 3, ACCENT);
                    p.label(b.x, b.y + 4, b.width, label, 12, INK, true, Align::Center);
                    p.region(
                        b,
                        &format!(
                            "freecad:task:select:{}",
                            if mode { "add" } else { "remove" }
                        ),
                        label,
                    );
                } else {
                    button(
                        p,
                        b,
                        label,
                        &format!(
                            "freecad:task:select:{}",
                            if mode { "add" } else { "remove" }
                        ),
                        pointer,
                        Ok(()),
                    );
                }
            }
            y += 30;
            for (i, e) in edges.iter().enumerate() {
                let row = Rect::new(r.x + 20, y, r.width - 24, 20);
                p.border(row, WHITE, 0, Color(0, 0, 0, 20));
                p.left(row.x + 6, row.y + 2, row.width - 40, &e.name, 12, INK);
                let x = Rect::new(row.x + row.width as i32 - 20, row.y + 2, 16, 16);
                if edges.len() > 1 {
                    p.symbol("close", x.x + 2, x.y + 2, 12, DIM);
                    p.region(
                        x,
                        &format!("freecad:task:remove-ref:{i}"),
                        &format!("Remove {}", e.name),
                    );
                }
                y += 20;
            }
            y += 8;
        }
        Some(
            Feature::Mirrored { originals, .. }
            | Feature::LinearPattern { originals, .. }
            | Feature::PolarPattern { originals, .. }
            | Feature::Boolean {
                bodies: originals, ..
            },
        ) => {
            p.paragraph(
                r.x + 20,
                y,
                r.width - 24,
                if matches!(kind, Some(Feature::Boolean { .. })) {
                    "Click bodies in the tree to add or remove them."
                } else {
                    "Click features in the tree to add or remove them."
                },
                11,
                DIM,
            );
            y += 20;
            for (i, o) in originals.iter().enumerate() {
                let row = Rect::new(r.x + 20, y, r.width - 24, 20);
                p.border(row, WHITE, 0, Color(0, 0, 0, 20));
                p.left(
                    row.x + 6,
                    row.y + 2,
                    row.width - 40,
                    &cad.label_of(o),
                    12,
                    INK,
                );
                if originals.len() > 1 {
                    let x = Rect::new(row.x + row.width as i32 - 20, row.y + 2, 16, 16);
                    p.symbol("close", x.x + 2, x.y + 2, 12, DIM);
                    p.region(
                        x,
                        &format!("freecad:task:remove-ref:{i}"),
                        &format!("Remove {o}"),
                    );
                }
                y += 20;
            }
            y += 8;
        }
        _ => {}
    }
    for param in cad.task_params() {
        let (name, label) = match &param {
            Param::Number { name, label, .. }
            | Param::Toggle { name, label, .. }
            | Param::Choice { name, label, .. } => (*name, *label),
        };
        let field = Rect::new(r.x + r.width as i32 / 2, y, r.width / 2 - 12, 22);
        match param {
            Param::Toggle { on, .. } => {
                let row = Rect::new(r.x + 20, y, r.width - 24, 22);
                checkbox(p, row.x, row.y + 4, on);
                p.left(row.x + 20, row.y + 3, row.width - 24, label, 12, INK);
                unexposed(p);
                p.region(row, &format!("freecad:task:toggle:{name}"), label);
                announce(
                    p,
                    "checkbox",
                    Some(cw_scene::NodeState {
                        checked: Some(on),
                        ..Default::default()
                    }),
                );
            }
            // A datum made with nothing picked waits "Not attached", its offset insensitive.
            Param::Number { .. }
                if name == "AttachmentOffset"
                    && matches!(&cad.task, Some(Task::Feature(f)) if f.unattached) =>
            {
                p.left(r.x + 20, y + 3, r.width - 24, "Not attached", 12, INK);
                y += 24;
                let field = Rect::new(field.x, y, field.width, field.height);
                p.left(
                    r.x + 20,
                    y + 3,
                    r.width / 2 - 16,
                    label,
                    12,
                    Color::rgb(150, 150, 150),
                );
                p.border(field, Color::rgb(245, 245, 245), 2, EDGE);
                insensitive(p, field, &format!("freecad:field:task:{name}"), label);
            }
            Param::Number { value, .. } => {
                p.left(r.x + 20, y + 3, r.width / 2 - 16, label, 12, INK);
                let focused = matches!(&cad.field, Some(Field { target: FieldTarget::Task { name: n }, .. }) if n == name);
                let text = if focused {
                    cad.field
                        .as_ref()
                        .map(|f| f.text.clone())
                        .unwrap_or_default()
                } else {
                    value
                };
                spin_field(
                    p,
                    field,
                    &text,
                    focused,
                    &format!("freecad:field:task:{name}"),
                );
            }
            // FreeCAD 1.0's Hole panel offers the drill point as a "Drill Point" pair of
            // radio buttons, Flat and Angled, not a list.
            Param::Choice { value, options, .. } if name == "DrillPoint" => {
                p.left(r.x + 20, y + 3, r.width / 2 - 16, "Drill Point", 12, INK);
                for (i, (option, text)) in options.iter().enumerate() {
                    let row = Rect::new(field.x, y + 28 * i as i32, field.width, 22);
                    let on = *option == value;
                    p.border(
                        Rect::new(row.x, row.y + 4, 13, 13),
                        WHITE,
                        7,
                        Color::rgb(90, 90, 90),
                    );
                    if on {
                        p.box_(
                            Rect::new(row.x + 4, row.y + 8, 5, 5),
                            Color::rgb(33, 37, 41),
                            3,
                        );
                    }
                    p.left(row.x + 20, row.y + 3, row.width - 24, text, 12, INK);
                    unexposed(p);
                    p.region(row, &format!("freecad:choice:task/{name}:{option}"), text);
                    if let Some(n) = p.scene.nodes.last_mut() {
                        if let Some(sem) = &mut n.semantic {
                            sem.role = "radio".into();
                        }
                        n.state = Some(cw_scene::NodeState {
                            checked: Some(on),
                            ..Default::default()
                        });
                    }
                }
                y += 28 * (options.len().max(1) as i32 - 1);
            }
            Param::Choice { value, .. } => {
                p.left(r.x + 20, y + 3, r.width / 2 - 16, label, 12, INK);
                p.border(field, WHITE, 2, EDGE);
                p.left(field.x + 4, field.y + 3, field.width - 20, &value, 12, INK);
                unexposed(p);
                p.symbol(
                    "chevron-down",
                    field.x + field.width as i32 - 14,
                    field.y + 7,
                    9,
                    DIM,
                );
                p.region(field, &format!("freecad:choice:open:task/{name}"), label);
                // Qt names a combo box by its current text.
                announce_as(p, "combobox", &value, None);
            }
        }
        y += 28;
    }
    // The rows FreeCAD's panel has beyond those simulated, listed as it lists them.
    let extras: &[Extra] = match &kind {
        Some(Feature::Pad { .. } | Feature::Pocket { .. }) => &[
            Extra::Combo("Direction/edge", "Sketch normal"),
            Extra::Check("Show direction", false),
            Extra::Check("Length along sketch normal", true),
            Extra::Spin("Taper angle", "0.00 °"),
            Extra::Check("Update view", true),
        ],
        _ => &[],
    };
    for extra in extras {
        let field = Rect::new(r.x + r.width as i32 / 2, y, r.width / 2 - 12, 22);
        match *extra {
            Extra::Check(label, on) => {
                let row = Rect::new(r.x + 20, y, r.width - 24, 22);
                checkbox(p, row.x, row.y + 4, on);
                p.left(row.x + 20, row.y + 3, row.width - 24, label, 12, INK);
                unexposed(p);
                p.region(row, &format!("freecad:off:panel/{label}"), label);
                announce(
                    p,
                    "checkbox",
                    Some(cw_scene::NodeState {
                        checked: Some(on),
                        ..Default::default()
                    }),
                );
            }
            Extra::Combo(label, value) => {
                p.left(r.x + 20, y + 3, r.width / 2 - 16, label, 12, INK);
                p.border(field, WHITE, 2, EDGE);
                p.left(field.x + 4, field.y + 3, field.width - 20, value, 12, INK);
                unexposed(p);
                p.symbol(
                    "chevron-down",
                    field.x + field.width as i32 - 14,
                    field.y + 7,
                    9,
                    DIM,
                );
                p.region(field, &format!("freecad:off:panel/{label}"), value);
                announce(p, "combobox", None);
            }
            Extra::Spin(label, value) => {
                p.left(r.x + 20, y + 3, r.width / 2 - 16, label, 12, INK);
                spin_field(
                    p,
                    field,
                    value,
                    false,
                    &format!("freecad:off:panel/{label}"),
                );
            }
        }
        y += 28;
    }
}

/// A row of a FreeCAD task panel that this simulator lists but does not carry out.
enum Extra {
    Check(&'static str, bool),
    Combo(&'static str, &'static str),
    Spin(&'static str, &'static str),
}

fn sketch_task(cad: &Cad, p: &mut Painter, r: Rect, e: &SketchEdit, pointer: Option<(i32, i32)>) {
    let mut y = r.y + BUTTONS_Y + 2;
    let close = Rect::new(r.x + 101, y, 90, 27);
    button(p, close, "Close", "freecad:sk:close", pointer, Ok(()));
    y = r.y + FIRST_BOX_Y;
    // The Sketcher's task boxes are wider than the default dock, which clips them.
    let rs = Rect::new(r.x, r.y, r.width + 36, r.height);
    let folded = |s: &str| e.folded.contains(s);
    // Tool parameters for the fillet tool.
    if e.tool == Some(super::sketcher::Tool::Fillet) {
        y = section(p, rs, y, "Tool parameters", None);
        p.left(r.x + 20, y + 3, r.width / 2 - 16, "Radius", 12, INK);
        let field = Rect::new(r.x + r.width as i32 / 2, y, r.width / 2 - 12, 22);
        let focused = matches!(&cad.field, Some(Field { target: FieldTarget::Task { name }, .. }) if name == "fillet_radius");
        let text = if focused {
            cad.field
                .as_ref()
                .map(|f| f.text.clone())
                .unwrap_or_default()
        } else {
            format!("{} mm", fmt_num(e.fillet_radius, 2))
        };
        text_field(p, field, &text, focused, "freecad:sk:fillet-radius");
        y += 30;
    }
    y = section(
        p,
        rs,
        y,
        "Solver messages",
        Some(("solver", folded("solver"))),
    );
    if !folded("solver") {
        let msg = e.report.message();
        let color = match e.report.status {
            SolveStatus::FullyConstrained => OK_GREEN,
            SolveStatus::UnderConstrained | SolveStatus::Empty => INK,
            SolveStatus::Redundant => WARN,
            _ => ERROR,
        };
        let tw = if e.report.status == SolveStatus::UnderConstrained {
            // FreeCAD writes the state, then the DoF count as an underlined link that
            // selects the free geometry: two labels.
            let lw = p.left(r.x + 20, y, r.width - 24, "Under-constrained:", 12, color);
            let dofs = format!("{} DoF(s)", e.report.dof);
            let x = r.x + 20 + lw as i32 + 6;
            let dw = p.left(x, y, r.width - 24, &dofs, 12, ACCENT);
            unexposed(p);
            p.hline(x, y + 16, dw, ACCENT);
            p.region(Rect::new(x, y, dw, 18), "freecad:sk:select-free", &dofs);
            announce(p, "label", None);
            lw
        } else {
            p.left(r.x + 20, y, r.width - 24, &msg, 12, color)
        };
        // The box's settings button, beside the message.
        let gear = Rect::new(r.x + r.width as i32 - 54, y, 42, 20);
        p.symbol("gear", gear.x + 14, gear.y + 4, 12, DIM);
        p.region(gear, "freecad:off:solver/settings", "");
        if matches!(
            e.report.status,
            SolveStatus::Conflicting | SolveStatus::Redundant
        ) && cad
            .available("Sketcher_SelectConflictingConstraints")
            .is_ok()
        {
            p.region(
                Rect::new(r.x + 20, y, tw, 18),
                "freecad:cmd:Sketcher_SelectConflictingConstraints",
                "Select the listed constraints",
            );
        }
        // The box's frame below its message, and the gap to the next box.
        y += 49;
    }
    let s = cad.sketch();
    y = section(
        p,
        rs,
        y,
        "Constraints",
        Some(("constraints", folded("constraints"))),
    );
    if !folded("constraints") {
        y = filter_bar(p, rs, y, "constraints", true);
        if let Some(s) = s {
            list_area(p, rs, y, "constraints");
            let conflict: BTreeSet<usize> =
                e.report.conflict_groups.iter().map(|i| i - 1).collect();
            for (i, c) in s.constraints.iter().enumerate() {
                if y + 20 > r.y + r.height as i32 - 60 {
                    p.left(
                        r.x + 20,
                        y,
                        r.width - 24,
                        &format!("… {} more", s.constraints.len() - i),
                        11,
                        DIM,
                    );
                    y += 20;
                    break;
                }
                let row = Rect::new(r.x + 8, y, r.width - 16, 20);
                if e.constraints.contains(&i) {
                    p.box_(row, SELECTED, 0);
                }
                let name = if c.name.is_empty() {
                    format!("Constraint{}", i + 1)
                } else {
                    c.name.clone()
                };
                let text = if c.kind.is_dimensional() {
                    format!("{name} ({})", c.display_value())
                } else {
                    name
                };
                let color = if conflict.contains(&i) {
                    ERROR
                } else if !c.driving {
                    DIM
                } else {
                    INK
                };
                let mark = p.scene.nodes.len();
                super::icons::constraint_badge(p, c.kind, row.x + 2, row.y + 2);
                p.left(row.x + 22, row.y + 2, row.width - 26, &text, 12, color);
                hide_text_since(p, mark);
                p.region(row, &format!("freecad:sk:constraint:{i}"), &text);
                announce(
                    p,
                    "option",
                    Some(selected_state(e.constraints.contains(&i))),
                );
                y += 20;
            }
        }
        y += 6;
    }
    y = section(p, rs, y, "Elements", Some(("elements", folded("elements"))));
    if !folded("elements") {
        y = filter_bar(p, rs, y, "elements", false);
        if let Some(s) = s {
            list_area(p, rs, y, "elements");
            for (i, g) in s.geos.iter().enumerate() {
                if y + 26 > r.y + r.height as i32 {
                    break;
                }
                let row = Rect::new(rs.x + 20, y, rs.width - 42, 26);
                if e.picked.contains(&(i as i32, Pos::None)) {
                    p.box_(row, SELECTED, 0);
                }
                // FreeCAD's row: a visibility check box, the element's edge, start and end
                // icons (the edge's lit), a dash, then `<n>-<kind>`.
                element_icons(p, &g.geom, row);
                let kind = match &g.geom {
                    cw_cad::sketch::Geom::Line { .. } => "Line",
                    cw_cad::sketch::Geom::Arc { .. } => "Arc",
                    other => other.type_name(),
                };
                let text = format!(
                    "{}-{kind}{}",
                    i + 1,
                    if g.construction {
                        " (construction)"
                    } else {
                        ""
                    }
                );
                p.left(
                    row.x + 136,
                    row.y + 4,
                    row.width.saturating_sub(140),
                    &text,
                    13,
                    if g.construction {
                        Color::rgb(59, 91, 219)
                    } else {
                        INK
                    },
                );
                unexposed(p);
                // FreeCAD paints its element rows itself: Qt announces them unnamed.
                p.region(row, &format!("freecad:sk:element:{i}"), "");
                announce(
                    p,
                    "option",
                    Some(selected_state(e.picked.contains(&(i as i32, Pos::None)))),
                );
                y += 26;
            }
        }
    }
}

// ---------------------------------------------------------------------------------
// Report view and status bar.

/// The document tabs under the 3D view: each document's view as `<label> : 1`, a star while
/// it has unsaved changes, its icon and a close button. Qt does not expose the tab bar;
/// a tab's click brings its document to the front.
fn document_tabs(cad: &Cad, p: &mut Painter, r: Rect, pointer: Option<(i32, i32)>) {
    p.box_(r, BG, 0);
    let mut x = r.x;
    for (k, (label, modified, front)) in cad.documents().into_iter().enumerate() {
        let text = format!("{label} : 1{}", if modified { "*" } else { "" });
        let tw = p.measure(&text, 12, false) + 72;
        let t = Rect::new(x, r.y + 2, tw, r.height.saturating_sub(5));
        p.border(
            t,
            if front {
                Color::rgb(248, 248, 248)
            } else if over(pointer, t) {
                Color::rgb(234, 234, 234)
            } else {
                Color::rgb(226, 226, 226)
            },
            2,
            EDGE,
        );
        super::icons::draw(p, "Document", t.x + 8, t.y + 4, 16, true);
        p.left(t.x + 30, t.y + 5, tw.saturating_sub(56), &text, 12, INK);
        unexposed(p);
        p.symbol("close", t.x + tw as i32 - 22, t.y + 6, 11, DIM);
        p.region(t, &format!("freecad:doc-tab:{k}"), &text);
        announce(p, "presentation", None);
        x += tw as i32 + 1;
    }
}

fn report_view(cad: &Cad, p: &mut Painter, r: Rect) {
    p.box_(r, BG, 0);
    p.hline(r.x, r.y, r.width, EDGE);
    p.strong(r.x + 6, r.y + 3, 200, "Report view", 12, INK);
    let close = Rect::new(r.x + r.width as i32 - 22, r.y + 2, 18, 18);
    p.symbol("close", close.x + 3, close.y + 3, 12, DIM);
    p.region(close, "freecad:report-close", "Close report view");
    let clear = Rect::new(close.x - 50, r.y + 2, 44, 18);
    if !cad.report.is_empty() {
        p.label(
            clear.x,
            clear.y + 1,
            clear.width,
            "Clear",
            11,
            DIM,
            false,
            Align::Center,
        );
        p.region(clear, "freecad:report-clear", "Clear the report view");
    }
    let body = Rect::new(r.x + 2, r.y + 22, r.width - 4, r.height.saturating_sub(24));
    p.box_(body, WHITE, 0);
    let lines = (body.height / 16).max(1) as usize;
    let start = cad.report.len().saturating_sub(lines);
    let mut y = body.y + 1;
    for (kind, text) in &cad.report[start..] {
        let color = match kind {
            ReportKind::Log => INK,
            ReportKind::Warning => WARN,
            ReportKind::Error => ERROR,
        };
        p.left(body.x + 4, y, body.width - 8, text, 11, color);
        y += 16;
    }
}

fn status_bar(cad: &Cad, p: &mut Painter, l: &Layout, pointer: Option<(i32, i32)>) {
    let r = l.status;
    p.box_(r, BG, 0);
    p.hline(r.x, r.y, r.width, Color(0, 0, 0, 25));
    let pre = super::view3d::preselection(cad, pointer, l);
    let text = super::view3d::preselection_text(cad, &pre)
        .or_else(|| {
            cad.sketch_edit()
                .and_then(|_| super::view3d::sketch_hover_text(cad, pointer, l))
        })
        .unwrap_or_else(|| cad.status.clone());
    let right_w = 330;
    p.left(
        r.x + 6,
        r.y + 4,
        r.width.saturating_sub(right_w + 12),
        &text,
        12,
        INK,
    );
    // The view's extent at the target, as FreeCAD shows it.
    let (vw, vh) = (l.view.width.max(1), l.view.height.max(1));
    let hh = cad.camera.half_height;
    let dims = format!(
        "{} mm x {} mm",
        fmt_num(2.0 * hh * f64::from(vw) / f64::from(vh), 2),
        fmt_num(2.0 * hh, 2)
    );
    let dw = p.measure(&dims, 12, false) + 12;
    p.right(
        r.x + r.width as i32 - dw as i32 - 6,
        r.y + 4,
        dw,
        &dims,
        12,
        DIM,
    );
    let nav = Rect::new(
        r.x + r.width as i32 - dw as i32 - 130,
        r.y + 2,
        118,
        r.height - 4,
    );
    if over(pointer, nav) || cad.menu.as_deref() == Some("nav") {
        p.border(nav, Color::TRANSPARENT, 3, EDGE);
    }
    super::icons::draw(p, "Mouse", nav.x + 4, nav.y + 2, 16, true);
    p.left(
        nav.x + 24,
        nav.y + 2,
        nav.width - 26,
        cad.nav.label(),
        12,
        INK,
    );
    // The status bar's navigation button is named by the style, as FreeCAD's is; Qt does
    // not expose it (FreeCAD's status bar announces only its message).
    p.region(nav, "freecad:nav-menu", cad.nav.label());
    announce(p, "presentation", None);
}

// ---------------------------------------------------------------------------------
// Pop-up menus.

/// A popup menu row: (label, target, enabled, shortcut); an empty label is a separator.
type PopupItem = (String, Option<String>, Result<(), String>, String);

fn popup(
    p: &mut Painter,
    l: &Layout,
    x: i32,
    y: i32,
    items: &[PopupItem],
    pointer: Option<(i32, i32)>,
) {
    let width = items
        .iter()
        .map(|(label, _, _, keys)| p.measure(label, 12, false) + p.measure(keys, 12, false) + 64)
        .max()
        .unwrap_or(120)
        .clamp(140, 360);
    let height: u32 = items
        .iter()
        .map(|i| if i.0.is_empty() { 7 } else { 22 })
        .sum::<u32>()
        + 6;
    let x = x.min(l.w as i32 - width as i32 - 2).max(0);
    let y = y.min(l.h as i32 - height as i32 - 2).max(0);
    p.drop_shadow(Rect::new(x, y, width, height), 2, 6, 60, 2);
    p.border(Rect::new(x, y, width, height), WHITE, 2, EDGE);
    let mut cy = y + 3;
    for (label, target, enabled, keys) in items {
        if label.is_empty() {
            p.hline(x + 6, cy + 3, width - 12, Color(0, 0, 0, 30));
            cy += 7;
            continue;
        }
        let row = Rect::new(x + 2, cy, width - 4, 22);
        let live = enabled.is_ok() && target.is_some();
        if live && over(pointer, row) {
            p.box_(row, SELECTED, 0);
        }
        p.left(
            row.x + 26,
            row.y + 3,
            width - if keys.is_empty() { 36 } else { 100 },
            label,
            12,
            if live { INK } else { Color::rgb(150, 150, 150) },
        );
        if !keys.is_empty() {
            p.right(row.x + width as i32 - 110, row.y + 3, 100, keys, 12, DIM);
        }
        match (target, enabled) {
            (Some(t), Ok(())) => p.region_above(row, t, label),
            (_, Err(why)) => {
                p.box_(row, Color::TRANSPARENT, 0);
                p.disabled(&format!("{label}: {why}"));
            }
            _ => {}
        }
        cy += 22;
    }
}

/// One menu of the menu bar (or a submenu) at (x, y): its rows announced as menu items, a
/// submenu's row opening it, an entry not simulated listed disabled. Returns each row's
/// label and rectangle.
#[allow(clippy::too_many_arguments)]
fn menu_panel(
    cad: &Cad,
    p: &mut Painter,
    l: &Layout,
    x: i32,
    y: i32,
    items: &[It],
    path: &str,
    open: &str,
    pointer: Option<(i32, i32)>,
) -> Vec<(&'static str, Rect)> {
    let label_of = |it: &It| match it {
        It::Cmd(label, _) | It::Off(label) | It::Sub(label, _) => *label,
        It::Sep => "",
    };
    let keys_of = |it: &It| match it {
        It::Cmd(_, id) => command(id).map(|c| c.keys).unwrap_or(""),
        _ => "",
    };
    let width = items
        .iter()
        .map(|it| p.measure(label_of(it), 12, false) + p.measure(keys_of(it), 12, false) + 72)
        .max()
        .unwrap_or(160)
        .clamp(160, 380);
    let height: u32 = items
        .iter()
        .map(|it| if matches!(it, It::Sep) { 7 } else { 22 })
        .sum::<u32>()
        + 6;
    let x = x.min(l.w as i32 - width as i32 - 2).max(0);
    let y = y.min(l.h as i32 - height as i32 - 2).max(0);
    p.drop_shadow(Rect::new(x, y, width, height), 2, 6, 60, 2);
    p.border(Rect::new(x, y, width, height), WHITE, 2, EDGE);
    let mut rows = Vec::new();
    let mut cy = y + 3;
    for it in items {
        if matches!(it, It::Sep) {
            p.hline(x + 6, cy + 3, width - 12, Color(0, 0, 0, 30));
            cy += 7;
            continue;
        }
        let label = label_of(it);
        let row = Rect::new(x + 2, cy, width - 4, 22);
        let sub_path = format!("{path}/{label}");
        let sub_open = open == sub_path || open.starts_with(&format!("{sub_path}/"));
        let available = match it {
            It::Cmd(_, id) => cad.available(id),
            It::Sub(..) => Ok(()),
            _ => Err("not simulated".to_owned()),
        };
        if sub_open || (available.is_ok() && over(pointer, row)) {
            p.box_(row, SELECTED, 0);
        }
        p.left(
            row.x + 26,
            row.y + 3,
            width - 100,
            label,
            12,
            if available.is_ok() {
                INK
            } else {
                Color::rgb(150, 150, 150)
            },
        );
        let keys = keys_of(it);
        if !keys.is_empty() {
            p.right(row.x + width as i32 - 110, row.y + 3, 100, keys, 12, DIM);
        }
        match (it, available) {
            (It::Sub(..), _) => {
                p.symbol(
                    "chevron-right",
                    row.x + width as i32 - 18,
                    row.y + 7,
                    8,
                    DIM,
                );
                p.region_above(row, &format!("freecad:menu:{sub_path}"), label);
            }
            (It::Cmd(_, id), Ok(())) => p.region_above(row, &format!("freecad:cmd:{id}"), label),
            (It::Cmd(_, id), Err(_)) => {
                p.z += 1;
                insensitive(p, row, &format!("freecad:cmd:{id}"), label);
                p.z -= 1;
            }
            _ => {
                p.z += 1;
                insensitive(p, row, &format!("freecad:off:{path}/{label}"), label);
                p.z -= 1;
            }
        }
        announce(p, "menuitem", None);
        rows.push((label, row));
        cy += 22;
    }
    rows
}

fn popups(cad: &Cad, p: &mut Painter, l: &Layout, pointer: Option<(i32, i32)>) {
    let Some(menu) = cad.menu.clone() else { return };
    p.z += 50;
    // A click anywhere outside the pop-up closes it.
    p.region_above(
        Rect::new(0, 0, l.w, l.h),
        "freecad:menu-close",
        "Close menu",
    );
    p.z += 5;
    let cmd_item = |id: &str| -> (String, Option<String>, Result<(), String>, String) {
        let c = command(id);
        (
            c.map(|c| c.label).unwrap_or(id).to_owned(),
            Some(format!("freecad:cmd:{id}")),
            cad.available(id),
            c.map(|c| c.keys).unwrap_or("").to_owned(),
        )
    };
    let titles = l.menu.map(|m| menu_titles(cad, p, m)).unwrap_or_default();
    let root = menu.split('/').next().unwrap_or("");
    if let Some((_, title)) = titles.iter().find(|(n, _)| *n == root) {
        // The menu under its title, and each open submenu beside its row.
        let sketching = cad.sketch_edit().is_some();
        let (mut x, mut y) = (title.x, title.y + title.height as i32);
        let mut path = String::new();
        for part in menu.split('/') {
            if !path.is_empty() {
                path.push('/');
            }
            path.push_str(part);
            let Some(items) = chrome::menu_items(sketching, &path) else {
                break;
            };
            let rows = menu_panel(cad, p, l, x, y, items, &path, &menu, pointer);
            let next = menu[path.len()..].trim_start_matches('/').split('/').next();
            match next.and_then(|n| rows.iter().find(|(label, _)| *label == n)) {
                Some((_, row)) => {
                    x = row.x + row.width as i32 - 2;
                    y = row.y - 3;
                }
                None => break,
            }
        }
    } else if menu == "workbench" {
        let at = workbench_rect(cad, l);
        let list = vec![
            (
                "Part Design".to_owned(),
                Some("freecad:wb:Part Design".to_owned()),
                Ok(()),
                String::new(),
            ),
            (
                "Sketcher".to_owned(),
                Some("freecad:wb:Sketcher".to_owned()),
                if cad.task.is_some() && cad.sketch_edit().is_none() {
                    Err("Close the open task first".to_owned())
                } else {
                    Ok(())
                },
                String::new(),
            ),
        ];
        popup(p, l, at.x, at.y + at.height as i32, &list, pointer);
    } else if menu == "nav" {
        let list: Vec<_> = NavStyle::ALL
            .iter()
            .map(|n| {
                let mark = if *n == cad.nav { "✓ " } else { "" };
                (
                    format!("{mark}{}", n.label()),
                    Some(format!("freecad:nav:{}", n.label())),
                    Ok(()),
                    String::new(),
                )
            })
            .collect();
        popup(p, l, l.w as i32 - 300, l.status.y - 60, &list, pointer);
    } else if menu == "navcube" {
        let list: Vec<_> = [
            "Std_OrthographicCamera",
            "Std_PerspectiveCamera",
            "Std_ViewIsometric",
            "Std_ViewFitAll",
        ]
        .iter()
        .map(|id| {
            let (label, _, ok, keys) = cmd_item(id);
            (label, Some(format!("freecad:navcube-view:{id}")), ok, keys)
        })
        .collect();
        let c = l.cube();
        popup(
            p,
            l,
            l.view.x + c.x + c.width as i32 - 180,
            l.view.y + c.y + c.height as i32,
            &list,
            pointer,
        );
    } else if let Some(target) = menu.strip_prefix("dd:") {
        let options: Vec<(String, String)> = if let Some(name) = target.strip_prefix("task/") {
            cad.task_params()
                .into_iter()
                .find_map(|pm| match pm {
                    Param::Choice {
                        name: n, options, ..
                    } if n == name => Some(options),
                    _ => None,
                })
                .unwrap_or_default()
        } else if let Some(name) = target.strip_prefix("prop/") {
            cad.selected_object()
                .and_then(|o| cad.property_rows(o).into_iter().find(|r| r.name == name))
                .and_then(|r| match r.kind {
                    Kind::Enum(v) => Some(v.into_iter().map(|x| (x.clone(), x)).collect()),
                    _ => None,
                })
                .unwrap_or_default()
        } else if target == "filetype" {
            match &cad.dialog {
                Some(Dialog::File(d)) => super::files::filters(d.purpose)
                    .iter()
                    .enumerate()
                    .map(|(i, f)| (i.to_string(), f.0.to_owned()))
                    .collect(),
                _ => vec![],
            }
        } else if target == "filepath" {
            // The Mac panel's folder pop-up: this folder, then each one above it.
            match &cad.dialog {
                Some(Dialog::File(d)) => {
                    let mut out = vec![];
                    let mut path = d.folder.trim_end_matches('/').to_owned();
                    while !path.is_empty() {
                        let name = path.rsplit('/').next().unwrap_or("").to_owned();
                        out.push((path.clone(), name));
                        path = match path.rsplit_once('/') {
                            Some((up, _)) => up.to_owned(),
                            None => String::new(),
                        };
                    }
                    out.push(("/".to_owned(), "Macintosh HD".to_owned()));
                    out
                }
                _ => vec![],
            }
        } else {
            vec![]
        };
        let list: Vec<_> = options
            .into_iter()
            .map(|(value, label)| {
                (
                    label,
                    Some(format!("freecad:choice:{target}:{value}")),
                    Ok(()),
                    String::new(),
                )
            })
            .collect();
        // The list drops down under the control that opened it.
        let opener = match target.strip_prefix("prop/") {
            Some(name) => format!("freecad:prop:{name}"),
            None => format!("freecad:choice:open:{target}"),
        };
        let anchor = p
            .scene
            .nodes
            .iter()
            .rev()
            .find(|n| n.interaction.as_deref() == Some(opener.as_str()))
            .map(|n| n.bounds)
            .unwrap_or(Rect::new(l.w as i32 / 2, l.h as i32 / 2, 0, 0));
        popup(
            p,
            l,
            anchor.x,
            anchor.y + anchor.height as i32,
            &list,
            pointer,
        );
    }
}

// ---------------------------------------------------------------------------------
// Dialogs.

fn dialog_frame(p: &mut Painter, l: &Layout, w: u32, h: u32, title: &str) -> Rect {
    p.z += 200;
    p.box_(Rect::new(0, 0, l.w, l.h), Color(0, 0, 0, 40), 0);
    // A modal dialog holds the pointer: clicks outside it only remind.
    p.region(
        Rect::new(0, 0, l.w, l.h),
        "freecad:dialog:block",
        "Finish the dialog first",
    );
    let w = w.min(l.w.saturating_sub(20));
    let h = h.min(l.h.saturating_sub(20));
    let r = Rect::new(
        (l.w as i32 - w as i32) / 2,
        (l.h as i32 - h as i32) / 2,
        w,
        h,
    );
    p.drop_shadow(r, 4, 12, 70, 4);
    p.border(r, BG, 4, EDGE);
    p.box_(
        Rect::new(r.x + 1, r.y + 1, r.width - 2, 26),
        Color::rgb(230, 230, 230),
        3,
    );
    p.strong(r.x + 10, r.y + 5, r.width - 20, title, 12, INK);
    Rect::new(r.x + 10, r.y + 34, r.width - 20, r.height - 44)
}

fn dialogs(cad: &Cad, p: &mut Painter, l: &Layout, env: &crate::AppEnv<'_>) {
    let pointer = env.pointer;
    let Some(d) = &cad.dialog else { return };
    match d {
        Dialog::File(fd) => super::file_dialog::draw(cad, p, l, fd, env),
        Dialog::Dimension { index, title } => {
            let r = dialog_frame(p, l, 300, 130, title);
            let label = match cad
                .sketch()
                .and_then(|s| s.constraints.get(*index))
                .map(|c| c.kind)
            {
                Some(T::Angle) => "Angle:",
                Some(T::Radius) => "Radius:",
                Some(T::Diameter) => "Diameter:",
                _ => "Length:",
            };
            p.left(r.x, r.y + 6, 80, label, 12, INK);
            let text = cad
                .field
                .as_ref()
                .map(|f| f.text.clone())
                .unwrap_or_default();
            text_field(
                p,
                Rect::new(r.x + 80, r.y + 2, r.width - 80, 24),
                &text,
                cad.field.is_some(),
                &format!("freecad:field:constraint:{index}"),
            );
            let cancel = Rect::new(
                r.x + r.width as i32 - 80,
                r.y + r.height as i32 - 28,
                80,
                26,
            );
            let ok = Rect::new(cancel.x - 86, cancel.y, 80, 26);
            button(p, ok, "OK", "freecad:dialog:ok", pointer, Ok(()));
            button(
                p,
                cancel,
                "Cancel",
                "freecad:dialog:cancel",
                pointer,
                Ok(()),
            );
        }
        Dialog::Unsaved { .. } => {
            let r = dialog_frame(p, l, 420, 150, "Unsaved document");
            p.paragraph(
                r.x,
                r.y,
                r.width,
                &format!(
                    "The document '{}' has been modified. Do you want to save your changes?",
                    cad.doc.label
                ),
                12,
                INK,
            );
            let cancel = Rect::new(
                r.x + r.width as i32 - 80,
                r.y + r.height as i32 - 28,
                80,
                26,
            );
            let discard = Rect::new(cancel.x - 86, cancel.y, 80, 26);
            let save = Rect::new(discard.x - 86, cancel.y, 80, 26);
            button(p, save, "Save", "freecad:dialog:save", pointer, Ok(()));
            button(
                p,
                discard,
                "Discard",
                "freecad:dialog:discard",
                pointer,
                Ok(()),
            );
            button(
                p,
                cancel,
                "Cancel",
                "freecad:dialog:cancel",
                pointer,
                Ok(()),
            );
        }
        Dialog::Message { title, text } => {
            let r = dialog_frame(p, l, 420, 150, title);
            p.paragraph(r.x, r.y, r.width, text, 12, INK);
            let ok = Rect::new(
                r.x + r.width as i32 - 80,
                r.y + r.height as i32 - 28,
                80,
                26,
            );
            button(p, ok, "OK", "freecad:dialog:ok", pointer, Ok(()));
        }
        Dialog::About => {
            let r = dialog_frame(p, l, 420, 190, "About FreeCAD");
            super::icons::draw(p, "FreeCAD", r.x, r.y, 48, true);
            p.strong(r.x + 60, r.y + 4, r.width - 60, "FreeCAD 1.0.2", 16, INK);
            p.paragraph(
                r.x + 60,
                r.y + 30,
                r.width - 60,
                "Your own 3D parametric modeler. Part Design and Sketcher over the simulator's deterministic geometry kernel.",
                12,
                DIM,
            );
            let ok = Rect::new(
                r.x + r.width as i32 - 80,
                r.y + r.height as i32 - 28,
                80,
                26,
            );
            button(p, ok, "OK", "freecad:dialog:ok", pointer, Ok(()));
        }
    }
}
