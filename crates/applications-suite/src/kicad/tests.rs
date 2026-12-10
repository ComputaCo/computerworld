use super::*;
use crate::desktop_scene::app_content_with;
use crate::AppState;

fn env(theme: DesktopTheme) -> crate::AppEnv<'static> {
    crate::AppEnv {
        theme,
        width: 1400,
        height: 900,
        clock_us: 0,
        settings: &crate::SystemSettings::DEFAULT,
        clipboard: None,
        share_to: None,
        files: Default::default(),
        editor: None,
        pointer: None,
    }
}
fn targets(app: &Kicad, theme: DesktopTheme) -> Vec<String> {
    let scene = app_content_with(
        &AppState::Native(crate::native(crate::ProApp::Kicad(app.clone()))),
        &env(theme),
    );
    scene
        .nodes
        .iter()
        .filter_map(|n| n.interaction.clone())
        .collect()
}

#[test]
fn every_frame_paints_on_every_desktop_and_its_controls_dispatch() {
    for frame in [
        "",
        "sch|/home/u/Documents/KiCad/p/p.kicad_pro",
        "pcb|/home/u/Documents/KiCad/p/p.kicad_pro",
        "sim|/home/u/Documents/KiCad/p/p.kicad_pro",
        "symed|/home/u/Documents/KiCad/p/p.kicad_pro",
        "fped|/home/u/Documents/KiCad/p/p.kicad_pro",
        "3d|/home/u/Documents/KiCad/p/p.kicad_pro",
    ] {
        let (mut app, _) = Kicad::launch(frame, 1, 0);
        app.files_read(1, "open", vec![]);
        // The library editors with something open, so their editing controls paint.
        app.session.sym_libs.push(SymLib {
            name: "mine".into(),
            file: "mine.kicad_sym".into(),
            symbols: vec![LibSymbol::blank("mine:AMP", "U")],
            dirty: false,
        });
        app.session.fp_libs.push(FpLib {
            name: "mine".into(),
            dir: "mine.pretty".into(),
            footprints: vec![LibFootprint::blank("mine:SOT")],
            dirty: false,
        });
        if app.frame == Frame::SymbolEditor {
            app.click(1, "kicad:symed:open:mine:AMP", 0).unwrap();
        }
        if app.frame == Frame::FootprintEditor {
            app.click(1, "kicad:fped:open:mine:SOT", 0).unwrap();
        }
        for theme in [
            DesktopTheme::Macos,
            DesktopTheme::Windows,
            DesktopTheme::Ubuntu,
        ] {
            let t = targets(&app, theme);
            assert!(!t.is_empty(), "{frame} paints no controls");
            for target in t {
                assert!(
                    target.starts_with("kicad:"),
                    "{target} is not a KiCad target"
                );
                // Every painted control is a command the app knows (it may refuse for
                // want of a selection, but it must not be unknown).
                let mut probe = app.clone();
                if let Err(e) = probe.click(1, &target, 0) {
                    assert!(!e.contains("unknown"), "{target}: {e}");
                }
            }
        }
    }
}

/// A board with an outline, a through-hole and an SMD footprint (one turned 45°), a
/// track and a via.
fn sample_board() -> Board {
    use cw_eda::footprints::MM;
    use cw_eda::pcb::{DrawShape, Drawing, Footprint, Track, Via};
    let mut b = Board::new("p.kicad_pro");
    let id = b.take_id();
    b.drawings.push(Drawing {
        id,
        layer: Layer::EdgeCuts,
        shape: DrawShape::Rect {
            a: Pt::new(0, 0),
            b: Pt::new(30 * MM, 20 * MM),
        },
        width: 100_000,
    });
    for (fp, at, angle) in [
        (
            "Resistor_THT:R_Axial_DIN0207_L6.3mm_D2.5mm_P10.16mm_Horizontal",
            (5, 5),
            0,
        ),
        ("Resistor_SMD:R_0805_2012Metric", (20, 12), 450),
    ] {
        let def = cw_eda::footprints::find(fp).expect("library footprint");
        let id = b.take_id();
        let mut f = Footprint::from_def(id, def, "U1", "x", Pt::new(at.0 * MM, at.1 * MM));
        f.angle = angle;
        b.footprints.push(f);
    }
    let id = b.take_id();
    b.tracks.push(Track {
        id,
        a: Pt::new(3 * MM, 15 * MM),
        b: Pt::new(12 * MM, 15 * MM),
        width: 250_000,
        layer: Layer::FCu,
        net: 0,
    });
    let id = b.take_id();
    b.vias.push(Via {
        id,
        pos: Pt::new(12 * MM, 15 * MM),
        diameter: 600_000,
        drill: 300_000,
        net: 0,
    });
    b
}

#[test]
fn the_3d_view_is_deterministic_and_shows_the_board() {
    let b = sample_board();
    let s = view3d::scene(&b);
    // Two THT pads and the via are drilled through the substrate.
    let tht = b
        .footprints
        .iter()
        .flat_map(|f| f.pads.iter())
        .filter(|p| p.drill > 0)
        .count();
    assert_eq!(s.holes, tht + 1);
    assert!(s.outlined);
    assert!(!s.bodies.tris.is_empty() && !s.copper.tris.is_empty());
    // The substrate is a closed solid 1.6 mm thick.
    let bb = s.board.bounds().unwrap();
    assert!((bb.max.z - bb.min.z - view3d::BOARD_THICKNESS).abs() < 1e-9);
    assert!(s.board.is_watertight());
    let mut v = view3d::View3dUi::default();
    let a = view3d::raster(&b, &v, 320, 200);
    let again = view3d::raster(&b, &v, 320, 200);
    assert_eq!(a, again, "the same view rendered different pixels");
    // Looking down: the mask green covers the middle of the board.
    let px = |img: &[u8], x: usize, y: usize| {
        let i = (y * 320 + x) * 4;
        (img[i], img[i + 1], img[i + 2])
    };
    let (r, g, bl) = px(&a, 160, 100);
    assert!(
        g > r && g > bl,
        "centre pixel {:?} is not solder mask",
        (r, g, bl)
    );
    // Orbiting changes the picture; hiding the bodies changes it again.
    v.pitch = 350;
    v.yaw = 450;
    let turned = view3d::raster(&b, &v, 320, 200);
    assert_ne!(a, turned);
    v.hidden.push("bodies".into());
    assert_ne!(turned, view3d::raster(&b, &v, 320, 200));
}

/// The roles a dialog announces itself with: a wxDialog's frame, or GTK's file chooser.
fn is_dialog(role: &str) -> bool {
    role == "frame" || role == "file chooser"
}
fn painted(app: &Kicad) -> cw_scene::Scene {
    app_content_with(
        &AppState::Native(crate::native(crate::ProApp::Kicad(app.clone()))),
        &env(DesktopTheme::Ubuntu),
    )
}
/// Roles and labels of the announced nodes, in paint order.
fn announced(app: &Kicad) -> Vec<(String, String)> {
    painted(app)
        .nodes
        .iter()
        .filter_map(|n| {
            let s = n.semantic.as_ref()?;
            Some((s.role.clone(), s.label.clone()))
        })
        .collect()
}
fn painted_text(app: &Kicad) -> Vec<String> {
    painted(app)
        .nodes
        .iter()
        .filter_map(|n| n.painted_text().map(str::to_owned))
        .collect()
}

#[test]
fn frames_title_themselves_as_kicad_does() {
    let pro = "/home/u/Documents/KiCad/p/p.kicad_pro";
    let (pm, _) = Kicad::launch(pro, 1, 0);
    assert_eq!(pm.title(DesktopTheme::Ubuntu), "p — KiCad 8.0");
    let (mut sch, _) = Kicad::launch(&format!("sch|{pro}"), 1, 0);
    // An unmodified root sheet's path reads like the title, and KiCad leaves it out.
    assert_eq!(sch.title(DesktopTheme::Ubuntu), "p — Schematic Editor");
    sch.session.sch_dirty = true;
    assert_eq!(sch.title(DesktopTheme::Ubuntu), "*p [p] — Schematic Editor");
}

#[test]
fn menus_are_a_menu_bar_of_kicads_menus() {
    let pro = "/home/u/Documents/KiCad/p/p.kicad_pro";
    let (mut pm, _) = Kicad::launch(pro, 1, 0);
    let menus = |app: &Kicad| -> Vec<String> {
        announced(app)
            .into_iter()
            .filter(|(r, _)| r == "menu")
            .map(|(_, l)| l)
            .collect()
    };
    assert!(announced(&pm).iter().any(|(r, _)| r == "menubar"));
    assert_eq!(
        menus(&pm),
        ["File", "Edit", "View", "Tools", "Preferences", "Help"]
    );
    let (sch, _) = Kicad::launch(&format!("sch|{pro}"), 1, 0);
    assert_eq!(
        menus(&sch),
        [
            "File",
            "Edit",
            "View",
            "Place",
            "Inspect",
            "Tools",
            "Preferences",
            "Help"
        ]
    );
    // A submenu opens beside its row and lists KiCad's entries.
    pm.click(1, "kicad:menu:Preferences", 0).unwrap();
    pm.click(1, "kicad:menu:Preferences/Set Language", 0)
        .unwrap();
    assert_eq!(pm.ui.menu.as_deref(), Some("Preferences/Set Language"));
    assert!(painted_text(&pm).iter().any(|t| t == "Čeština"));
    // Clicked again, the submenu row goes back to its menu; the bar closes it.
    pm.click(1, "kicad:menu:Preferences/Set Language", 0)
        .unwrap();
    assert_eq!(pm.ui.menu.as_deref(), Some("Preferences"));
    pm.click(1, "kicad:menubar", 0).unwrap();
    assert_eq!(pm.ui.menu, None);
}

#[test]
fn the_launcher_lists_kicads_nine_tools() {
    let (pm, _) = Kicad::launch("/home/u/Documents/KiCad/p/p.kicad_pro", 1, 0);
    let text = painted_text(&pm);
    let mut at = 0;
    for line in [
        "Schematic Editor",
        "Edit the project schematic",
        "Symbol Editor",
        "Edit global and/or project schematic symbol libraries",
        "PCB Editor",
        "Edit the project PCB design",
        "Footprint Editor",
        "Edit global and/or project PCB footprint libraries",
        "Gerber Viewer",
        "Preview Gerber files",
        "Image Converter",
        "Convert bitmap images to schematic symbols or PCB footprints",
        "Calculator Tools",
        "Show tools for calculating resistance, current capacity, etc.",
        "Drawing Sheet Editor",
        "Edit drawing sheet borders and title blocks for use in schematics and PCB designs",
        "Plugin and Content Manager",
        "Manage downloadable packages from KiCad and 3rd party repositories",
    ] {
        at += text[at..]
            .iter()
            .position(|t| t == line)
            .unwrap_or_else(|| panic!("{line:?} is not painted in order"))
            + 1;
    }
    // The four editors launch from their rows, as before.
    let t = targets(&pm, DesktopTheme::Ubuntu);
    for f in ["sch", "pcb", "symed", "fped"] {
        assert!(t.contains(&format!("kicad:pm:launch:{f}")), "{f}");
    }
}

#[test]
fn a_dialog_is_announced_and_the_frame_under_it_is_inert() {
    let (mut sch, _) = Kicad::launch("sch|/home/u/Documents/KiCad/p/p.kicad_pro", 1, 0);
    // A checker is modeless: the frame stays enabled under it.
    sch.click(1, "kicad:sch:erc", 0).unwrap();
    let under = |app: &Kicad| -> Vec<bool> {
        let scene = painted(app);
        let d = scene
            .nodes
            .iter()
            .position(|n| n.semantic.as_ref().is_some_and(|s| is_dialog(&s.role)))
            .expect("the dialog is announced");
        scene.nodes[..d]
            .iter()
            .filter(|n| n.interaction.is_some())
            .filter_map(|n| n.semantic.as_ref().map(|s| s.disabled))
            .collect()
    };
    assert!(under(&sch).iter().all(|d| !d));
    let scene = painted(&sch);
    let dialog = scene
        .nodes
        .iter()
        .position(|n| n.semantic.as_ref().is_some_and(|s| is_dialog(&s.role)))
        .expect("the dialog is announced");
    assert_eq!(
        scene.nodes[dialog].semantic.as_ref().unwrap().label,
        "Electrical Rules Checker"
    );
    sch.click(1, "kicad:dlg:frame", 0).unwrap();
    assert!(sch.ui.dialog.is_some());
    // Annotate is modal: everything under it is announced disabled.
    sch.click(1, "kicad:dlg:cancel", 0).unwrap();
    sch.click(1, "kicad:sch:annotate", 0).unwrap();
    let flags = under(&sch);
    assert!(!flags.is_empty() && flags.iter().all(|d| *d));
}

/// Roles and names of the controls a dialog announces, with whether each is enabled.
fn dialog_controls(app: &Kicad) -> Vec<(String, String, bool)> {
    let scene = painted(app);
    let d = scene
        .nodes
        .iter()
        .position(|n| n.semantic.as_ref().is_some_and(|s| is_dialog(&s.role)))
        .expect("a dialog is open");
    scene.nodes[d + 1..]
        .iter()
        .filter(|n| n.interaction.is_some())
        .filter_map(|n| {
            let s = n.semantic.as_ref()?;
            Some((s.role.clone(), s.label.clone(), !s.disabled))
        })
        .collect()
}

#[test]
fn the_schematic_dialogs_hold_kicads_controls_and_each_one_answers() {
    let (mut sch, _) = Kicad::launch("sch|/home/u/Documents/KiCad/p/p.kicad_pro", 1, 0);
    let id = sch
        .session
        .schematic
        .place("Device:R", Pt::new(1000, 1000), cw_eda::geom::Xf::IDENTITY)
        .unwrap();
    sch.ui.sch.selection = vec![Item::Symbol(id)];
    sch.click(1, "kicad:sch:properties", 0).unwrap();
    let controls = dialog_controls(&sch);
    let has = |role: &str, name: &str| controls.iter().any(|(r, n, _)| r == role && n == name);
    assert!(has("tablist", ""));
    assert!(has("tab", "General") && has("tab", "Alternate Pin Assignments"));
    assert!(has("combobox", "0") && has("combobox", "Not mirrored"));
    assert!(has("checkbox", "Exclude from board") && has("checkbox", "Do not populate"));
    assert!(has("button", "Edit Symbol...") && has("button", "Simulation Model..."));
    assert!(has("button", "OK") && has("button", "Cancel"));
    // KiCad 7 opens it with no cell editor; a click on the Value cell opens one,
    // wxGrid's nameless text control, with the value selected.
    assert!(!has("textbox", ""));
    sch.click(1, "kicad:field:Value", 0).unwrap();
    assert!(sch.ui.select_all);
    let controls = dialog_controls(&sch);
    assert!(controls
        .iter()
        .any(|(r, n, _)| r == "textbox" && n.is_empty()));
    // Every control answers with a command KiCad knows, or says why it cannot.
    for target in targets(&sch, DesktopTheme::Ubuntu) {
        let mut probe = sch.clone();
        if let Err(e) = probe.click(1, &target, 0) {
            assert!(!e.contains("unknown"), "{target}: {e}");
        }
    }
    // Angle and Mirror turn the symbol when the dialog is accepted.
    sch.click(1, "kicad:dlg:angle", 0).unwrap();
    sch.click(1, "kicad:dlg:mirror", 0).unwrap();
    sch.click(1, "kicad:dlg:ok", 0).unwrap();
    let xf = sch.session.schematic.symbol(id).unwrap().xf;
    assert_eq!(xf.decompose(), (90, Some('x')));

    // Label Properties: the text in a combo box's entry, the Formatting group.
    sch.click(1, "kicad:sch:tool:label", 0).unwrap();
    sch.ui.dialog = Some(Dialog::Label {
        pos: Pt::new(0, 0),
        kind: LabelKind::Local,
        shape: PinType::Input,
        text: "VIN".into(),
        edit: None,
    });
    sch.ui.focus = Some("text".into());
    let controls = dialog_controls(&sch);
    let has = |role: &str, name: &str| controls.iter().any(|(r, n, _)| r == role && n == name);
    assert!(has("combobox", "") && has("textbox", "") && has("combobox", "Font"));
    sch.click(1, "kicad:dlg:cancel", 0).unwrap();

    // The checker: two tabs, the Show filter, and its buttons.
    sch.click(1, "kicad:sch:erc", 0).unwrap();
    sch.click(1, "kicad:dlg:run", 0).unwrap();
    let controls = dialog_controls(&sch);
    let has = |role: &str, name: &str| controls.iter().any(|(r, n, _)| r == role && n == name);
    let violations = sch.session.erc.as_ref().map_or(0, |v| v.len());
    assert!(has("tab", &format!("Violations ({violations})")));
    assert!(has("checkbox", "Errors") && has("button", "Run ERC") && has("button", "Close"));
    assert!(controls.iter().any(|(r, _, _)| r == "cell"));
    for target in targets(&sch, DesktopTheme::Ubuntu) {
        let mut probe = sch.clone();
        if let Err(e) = probe.click(1, &target, 0) {
            assert!(!e.contains("unknown"), "{target}: {e}");
        }
    }
    // Hiding errors hides their rows.
    sch.click(1, "kicad:dlg:show:errors", 0).unwrap();
    let errors = sch.session.erc.as_ref().map_or(0, |v| {
        v.iter()
            .filter(|x| x.severity == erc::Severity::Error)
            .count()
    });
    let controls = dialog_controls(&sch);
    assert!(controls
        .iter()
        .any(|(r, n, _)| r == "tab" && *n == format!("Violations ({})", violations - errors)));
}

#[test]
fn the_board_dialogs_hold_kicads_controls_and_each_one_answers() {
    let (mut pcb, _) = Kicad::launch("pcb|/home/u/Documents/KiCad/p/p.kicad_pro", 1, 0);
    for (open, expect) in [
        ("kicad:pcb:update", ["Update PCB", "Close"]),
        ("kicad:pcb:drc", ["Run DRC", "Delete All Markers"]),
    ] {
        pcb.click(1, open, 0).unwrap();
        let controls = dialog_controls(&pcb);
        for name in expect {
            assert!(
                controls.iter().any(|(r, n, _)| r == "button" && n == name),
                "{open}: no {name} in {controls:?}"
            );
        }
        for target in targets(&pcb, DesktopTheme::Ubuntu) {
            let mut probe = pcb.clone();
            if let Err(e) = probe.click(1, &target, 0) {
                assert!(!e.contains("unknown"), "{target}: {e}");
            }
        }
        pcb.click(1, "kicad:dlg:cancel", 0).unwrap();
    }
    pcb.click(1, "kicad:pcb:drc", 0).unwrap();
    pcb.click(1, "kicad:dlg:run", 0).unwrap();
    let controls = dialog_controls(&pcb);
    assert!(controls
        .iter()
        .any(|(r, n, _)| r == "tab" && n.starts_with("Schematic Parity (")));
    assert!(controls
        .iter()
        .any(|(r, n, _)| r == "tab" && n == "Ignored Tests (0)"));
}

#[test]
fn the_project_dialogs_are_gtk_file_choosers() {
    let (mut pm, _) = Kicad::launch("/home/u/Documents/KiCad", 1, 0);
    pm.session.found = vec!["/home/u/Documents/KiCad/amp/amp.kicad_pro".into()];
    pm.session.projects_dir = "/home/u/Documents/KiCad".into();
    for (open, action) in [("kicad:pm:new", "Save"), ("kicad:pm:open", "Open")] {
        pm.click(1, open, 0).unwrap();
        let scene = painted(&pm);
        let dialogs: Vec<String> = scene
            .nodes
            .iter()
            .filter_map(|n| n.semantic.as_ref())
            .filter(|s| is_dialog(&s.role))
            .map(|s| s.label.clone())
            .collect();
        assert_eq!(dialogs.len(), 2, "{open}: {dialogs:?}");
        assert_eq!(dialogs[1], "File Chooser Widget");
        let controls = dialog_controls(&pm);
        let has = |role: &str, name: &str| controls.iter().any(|(r, n, _)| r == role && n == name);
        assert!(has("textbox", "") && has("option", "Home") && has("columnheader", "Name"));
        assert!(has("button", "Cancel") && has("button", action));
        for target in targets(&pm, DesktopTheme::Ubuntu) {
            let mut probe = pm.clone();
            if let Err(e) = probe.click(1, &target, 0) {
                assert!(!e.contains("unknown"), "{target}: {e}");
            }
        }
        pm.click(1, "kicad:dlg:cancel", 0).unwrap();
    }
    // The project is a row of the open dialog's listing, and picking it enables Open.
    pm.click(1, "kicad:pm:open", 0).unwrap();
    pm.click(1, "kicad:dlg:project:0", 0).unwrap();
    let controls = dialog_controls(&pm);
    assert!(controls
        .iter()
        .any(|(r, n, enabled)| r == "button" && n == "Open" && *enabled));
}

#[test]
fn updating_the_board_from_the_schematic_opens_the_schematic_editor_behind_it() {
    let pro = "/home/u/Documents/KiCad/p/p.kicad_pro";
    let (mut pcb, _) = Kicad::launch(&format!("pcb|{pro}"), 1, 0);
    let effects = pcb.click(1, "kicad:pcb:update", 0).unwrap();
    let launched: Vec<&str> = effects
        .iter()
        .filter_map(|e| match e {
            AppEffect::Launch { argument, .. } => Some(argument.as_str()),
            _ => None,
        })
        .collect();
    // The Schematic Editor opens, then the board editor (whose dialog it is) comes back
    // in front.
    assert_eq!(launched, [format!("sch|{pro}"), format!("pcb|{pro}")]);
    assert!(matches!(pcb.ui.dialog, Some(Dialog::UpdatePcb { .. })));
}

#[test]
fn new_footprints_ride_the_pointer_and_find_selects_one_by_reference() {
    let pro = "/home/u/Documents/KiCad/p/p.kicad_pro";
    let (mut pcb, _) = Kicad::launch(&format!("pcb|{pro}"), 1, 0);
    // Two resistors with footprints, annotated.
    for x in [1000, 3000] {
        let id = pcb
            .session
            .schematic
            .place("Device:R", Pt::new(x, 1000), cw_eda::geom::Xf::IDENTITY)
            .unwrap();
        let s = pcb.session.schematic.symbol_mut(id).unwrap();
        s.set_field(
            "Footprint",
            "Resistor_THT:R_Axial_DIN0207_L6.3mm_D2.5mm_P10.16mm_Horizontal",
        );
    }
    pcb.session.schematic.annotate(true, true);
    pcb.click(1, "kicad:pcb:update", 0).unwrap();
    pcb.click(1, "kicad:dlg:apply", 0).unwrap();
    pcb.click(1, "kicad:dlg:ok", 0).unwrap();
    // Update PCB hands the two new footprints to the move tool, selected.
    assert_eq!(pcb.ui.pcb.attached.len(), 2);
    assert_eq!(pcb.ui.pcb.selection.len(), 2);
    // The next click on the board drops both at its point, still selected.
    let at = Pt::new(30_000_000, 20_000_000);
    pcb.pcb_pointer(1, PointerPhase::Down, at).unwrap();
    pcb.pcb_pointer(1, PointerPhase::Up, at).unwrap();
    assert!(pcb.ui.pcb.attached.is_empty());
    let spots: Vec<Pt> = pcb.session.board.footprints.iter().map(|f| f.pos).collect();
    assert_eq!(spots.len(), 2);
    assert_eq!(spots[0], spots[1], "the footprints are dropped stacked");
    assert_eq!(pcb.ui.pcb.selection.len(), 2);
    // Edit ▸ Find (Ctrl+F) finds R2 by its reference and selects it alone.
    pcb.key(1, "Ctrl+f", 0).unwrap();
    assert!(matches!(pcb.ui.dialog, Some(Dialog::Find { .. })));
    pcb.text_effects(1, "R2").unwrap();
    pcb.click(1, "kicad:dlg:find", 0).unwrap();
    pcb.click(1, "kicad:dlg:cancel", 0).unwrap();
    let r2 = pcb
        .session
        .board
        .footprints
        .iter()
        .find(|f| f.reference == "R2")
        .unwrap()
        .id;
    assert_eq!(pcb.ui.pcb.selection, vec![BoardItem::Footprint(r2)]);
    // Its properties take a typed position over the selected text (Ctrl+A).
    pcb.key(1, "e", 0).unwrap();
    pcb.click(1, "kicad:field:Position X", 0).unwrap();
    pcb.key(1, "Ctrl+a", 0).unwrap();
    pcb.text_effects(1, "48").unwrap();
    pcb.click(1, "kicad:field:Position Y", 0).unwrap();
    pcb.key(1, "Ctrl+a", 0).unwrap();
    pcb.text_effects(1, "20").unwrap();
    pcb.click(1, "kicad:dlg:ok", 0).unwrap();
    let f = pcb
        .session
        .board
        .footprints
        .iter()
        .find(|f| f.id == r2)
        .unwrap();
    assert_eq!(f.pos, Pt::new(48_000_000, 20_000_000));
    // The Find dialog's own controls each answer.
    pcb.key(1, "Ctrl+f", 0).unwrap();
    for target in targets(&pcb, DesktopTheme::Ubuntu) {
        let mut probe = pcb.clone();
        if let Err(e) = probe.click(1, &target, 0) {
            assert!(!e.contains("unknown"), "{target}: {e}");
        }
    }
}

#[test]
fn the_editors_open_maximized_and_the_project_manager_at_its_size() {
    // KiCad 7 with no saved geometry (the reference home) maximizes its Schematic and PCB
    // Editors; the project manager opens at its remembered size and place.
    let pro = "/home/u/Documents/KiCad/p/p.kicad_pro";
    let (pm, _) = Kicad::launch(pro, 1, 0);
    assert!(!pm.opens_maximized());
    assert_eq!(pm.window_origin(), Some((174, 146)));
    for frame in ["sch", "pcb"] {
        let (editor, _) = Kicad::launch(&format!("{frame}|{pro}"), 1, 0);
        assert!(editor.opens_maximized(), "{frame}");
        assert_eq!(editor.window_origin(), None);
    }
}

// ---- the Spice Simulator --------------------------------------------------------------

/// bob's RC low-pass (R1 1k from /in to /out, C1 1u to ground), with V1 the 1 kHz sine of
/// the reference capture (`dc=0 ampl=1 f=1k ac=1`), J1 out of the simulation and the
/// sheet's `.tran 10u 5m`: the simulator open on it.
fn rc_sim() -> Kicad {
    const SCH: &str = include_str!(
        "../../../../worlds/company-2026/computers/bob-windows/root/C/Users/bob/Documents/KiCad/rc-filter/rc-filter.kicad_sch"
    );
    let pro = "/home/u/Documents/KiCad/rc-filter/rc-filter.kicad_pro";
    let (mut app, _) = Kicad::launch(&format!("sim|{pro}"), 1, 0);
    app.files_read(
        1,
        "open",
        vec![(
            "/home/u/Documents/KiCad/rc-filter/rc-filter.kicad_sch".into(),
            Ok(SCH.into()),
        )],
    );
    for s in &mut app.session.schematic.symbols {
        match s.reference() {
            "V1" => {
                s.set_field("Sim.Device", "V");
                s.set_field("Sim.Type", "SIN");
                s.set_field("Sim.Params", "dc=0 ampl=1 f=1k ac=1");
                s.set_field("Sim.Pins", "1=+ 2=-");
            }
            "J1" => s.exclude_from_sim = true,
            _ => {}
        }
    }
    app.session.schematic.set_sim_command(".tran 10u 5m");
    app.session.sim.command = ".tran 10u 5m".into();
    app
}
/// What the engine computes for the current tab's deck: the reference a cursor and the
/// CSV must agree with.
fn engine_result(app: &Kicad) -> cw_eda::spice::SimResult {
    let deck = &app.session.sim.tab().unwrap().deck;
    let c = cw_eda::spice::parse(deck).unwrap();
    let a = c.analyses[0].clone();
    c.simulate(&a).unwrap()
}
fn type_into(app: &mut Kicad, field: &str, text: &str) {
    app.click(1, &format!("kicad:field:{field}"), 0).unwrap();
    app.key(1, "Ctrl+a", 0).unwrap();
    app.text(text).unwrap();
}
/// Set the analysis through Settings…: `tab` and its fields, then OK.
fn set_analysis(app: &mut Kicad, tab: u8, fields: &[(&str, &str)]) {
    app.click(1, "kicad:sim:settings", 0).unwrap();
    app.click(1, &format!("kicad:dlg:tab:{tab}"), 0).unwrap();
    for (f, v) in fields {
        type_into(app, f, v);
    }
    app.click(1, "kicad:dlg:ok", 0).unwrap();
    assert!(app.ui.dialog.is_none(), "{:?}", app.ui.dialog);
}
fn add_signals(app: &mut Kicad, names: &[&str]) {
    app.click(1, "kicad:sim:signals", 0).unwrap();
    for n in names {
        app.click(1, &format!("kicad:dlg:signal:{n}"), 0).unwrap();
    }
    app.click(1, "kicad:dlg:ok", 0).unwrap();
}

#[test]
fn the_simulator_has_kicad_7s_menus_toolbar_and_title() {
    let app = rc_sim();
    let menus = sim::menu_labels(&app);
    let want: Vec<(&str, Vec<&str>)> = vec![
        (
            "File",
            vec![
                "New Plot",
                "Open Workbook...",
                "Save Workbook",
                "Save Workbook As...",
                "Export Current Plot as PNG...",
                "Export Current Plot as CSV...",
                "Close",
            ],
        ),
        (
            "Simulation",
            vec![
                "Run Simulation",
                "Add Signals…",
                "Probe from schematics",
                "Tune Component Value",
                "Show SPICE Netlist…",
                "Settings…",
            ],
        ),
        (
            "View",
            vec![
                "Zoom In",
                "Zoom Out",
                "Fit on Screen",
                "Show Grid",
                "Show Legend",
                "Dotted Current/Phase",
                "White Background",
            ],
        ),
    ];
    let got: Vec<(&str, Vec<&str>)> = menus
        .iter()
        .map(|(t, items)| (t.as_str(), items.iter().map(String::as_str).collect()))
        .collect();
    assert_eq!(got, want);
    assert_eq!(
        app.title(DesktopTheme::Ubuntu),
        " [Unsaved] — Spice Simulator"
    );
    // The five toolbar buttons, the middle three insensitive until a run, and the
    // panes' labels.
    let scene = painted(&app);
    let button = |name: &str| {
        scene
            .nodes
            .iter()
            .filter_map(|n| n.semantic.as_ref())
            .find(|s| s.role == "button" && s.label == name)
            .map(|s| s.disabled)
    };
    assert_eq!(button("Run/Stop Simulation"), Some(false));
    assert_eq!(button("Add Signals"), Some(true));
    assert_eq!(button("Probe"), Some(true));
    assert_eq!(button("Tune"), Some(true));
    assert_eq!(button("Sim Command"), Some(false));
    let roles = announced(&app);
    for l in ["Signals", "Cursors", "Tune"] {
        assert!(roles.contains(&("label".into(), l.into())), "{l}");
    }
    assert!(roles.iter().any(|(r, _)| r == "text"), "the console");
    // An open menu names its insensitive items by their labels alone.
    let mut open = app.clone();
    open.click(1, "kicad:menu:Simulation", 0).unwrap();
    let items = announced(&open);
    assert!(items.contains(&("menuitem".into(), "Add Signals…".into())));
}

#[test]
fn the_simulation_command_dialog_writes_the_sheets_directive_and_opens_plot_tabs() {
    let mut app = rc_sim();
    app.click(1, "kicad:sim:settings", 0).unwrap();
    // It opens on the command's tab, filled from it.
    match &app.ui.dialog {
        Some(d @ Dialog::SimSettings { tab: 3, .. }) => {
            assert_eq!(d.value("tstep"), "10u");
            assert_eq!(d.value("tstop"), "5m");
            assert_eq!(d.value("tstart"), "");
            assert_eq!(d.value("points"), "");
        }
        other => panic!("{other:?}"),
    }
    let roles = announced(&app);
    for (role, name) in [
        ("frame", "Simulation Command"),
        ("tab", "AC"),
        ("tab", "DC Transfer"),
        ("tab", "Operating Point"),
        ("tab", "Transient"),
        ("label", "Time step:"),
        ("label", "(optional; default 0)"),
        ("checkbox", "Save all currents"),
        ("combobox", "User configuration"),
        ("button", "OK"),
        ("button", "Cancel"),
    ] {
        assert!(
            roles.contains(&(role.into(), name.into())),
            "{role} {name}: {roles:?}"
        );
    }
    app.click(1, "kicad:dlg:ok", 0).unwrap();
    let sim = &app.session.sim;
    assert_eq!(sim.tabs.len(), 1);
    assert_eq!(sim.tabs[0].title(), "Plot1 - TRAN");
    assert_eq!(
        app.title(DesktopTheme::Ubuntu),
        "* [Unsaved] — Spice Simulator"
    );
    // Another analysis gets a tab of its own; its command is the sheet's directive.
    set_analysis(
        &mut app,
        0,
        &[("points", "10"), ("fstart", "1"), ("fstop", "1Meg")],
    );
    assert_eq!(
        app.session.schematic.sim_command().unwrap().text,
        ".ac dec 10 1 1Meg"
    );
    let titles: Vec<String> = app.session.sim.tabs.iter().map(|t| t.title()).collect();
    assert_eq!(titles, ["Plot1 - TRAN", "Plot2 - AC"]);
    assert_eq!(app.session.sim.current, 1);
    // New Plot clones the current analysis; a tab's close box removes it.
    app.click(1, "kicad:sim:newplot", 0).unwrap();
    assert_eq!(app.session.sim.tabs[2].title(), "Plot3 - AC");
    app.click(1, "kicad:sim:tabclose:3", 0).unwrap();
    app.click(1, "kicad:sim:tab:1", 0).unwrap();
    assert_eq!(app.session.sim.tab().unwrap().title(), "Plot1 - TRAN");
}

#[test]
fn a_run_offers_its_signals_and_add_signals_plots_one() {
    let mut app = rc_sim();
    app.click(1, "kicad:sim:settings", 0).unwrap();
    app.click(1, "kicad:dlg:ok", 0).unwrap();
    assert!(
        app.click(1, "kicad:sim:signals", 0).is_err(),
        "before a run"
    );
    app.click(1, "kicad:sim:run", 0).unwrap();
    let r = engine_result(&app);
    let log = &app.session.sim.log;
    for line in [
        "Note: No compatibility mode selected!",
        "Circuit: KiCad schematic",
        "Doing analysis at TEMP = 27.000000 and TNOM = 27.000000",
    ] {
        assert!(log.iter().any(|l| l == line), "{line}: {log:?}");
    }
    assert!(log.contains(&format!("No. of Data Rows : {}", r.x.len())));
    // The console reads as KiCad 7's did on the reference (console_tran.txt); its node
    // table follows the deck's device order, which is this sheet's (C1 first).
    let reference = "Note: No compatibility mode selected!\nCircuit: KiCad schematic\nDoing analysis at TEMP = 27.000000 and TNOM = 27.000000\nUsing SPARSE 1.3 as Direct Linear Solver\nInitial Transient Solution\n--------------------------\nNode                                   Voltage\n----                                   -------\n/in                                          0\nprobe_int_/out_r1                            0\n/out                                         0\nprobe_int_gnd_c1                             0\nc1#branch                                    0\nv1#branch                                    0\nr1#branch                                    0\n Reference value :  0.00000e+00\r\nNo. of Data Rows : 512";
    let want: Vec<&str> = reference.split('\n').collect();
    assert_eq!(log.len(), want.len(), "{log:#?}");
    assert_eq!(log[..8], want[..8]);
    assert_eq!(log[12..], want[12..]);
    let mut nodes = log[8..12].to_vec();
    nodes.sort();
    let mut want_nodes = want[8..12].to_vec();
    want_nodes.sort();
    assert_eq!(nodes, want_nodes);
    // A run adds no signals.
    assert!(app.session.sim.tab().unwrap().signals.is_empty());
    app.click(1, "kicad:sim:signals", 0).unwrap();
    let offered: Vec<String> = announced(&app)
        .into_iter()
        .filter(|(role, _)| role == "cell")
        .map(|(_, n)| n)
        .collect();
    assert_eq!(offered, ["I(C1)", "I(R1)", "I(V1)", "V(/in)", "V(/out)"]);
    app.click(1, "kicad:dlg:signal:V(/out)", 0).unwrap();
    app.click(1, "kicad:dlg:ok", 0).unwrap();
    assert_eq!(app.session.sim.tab().unwrap().signals, ["V(/out)"]);
    assert!(painted_text(&app).iter().any(|t| t == "V(/out)"));
    // Return in Add Signals adds and keeps the dialog, its Cancel now Done.
    app.click(1, "kicad:sim:signals", 0).unwrap();
    app.click(1, "kicad:dlg:signal:V(/in)", 0).unwrap();
    app.key(1, "Enter", 0).unwrap();
    assert!(matches!(
        app.ui.dialog,
        Some(Dialog::AddSignals { added: true, .. })
    ));
    assert!(announced(&app).contains(&("button".into(), "Done".into())));
    app.click(1, "kicad:dlg:cancel", 0).unwrap();
    assert_eq!(
        app.session.sim.tab().unwrap().signals,
        ["V(/in)", "V(/out)"]
    );
    // A double click on a row removes it.
    app.activate(1, "kicad:sim:signal:V(/in)", 0).unwrap();
    assert_eq!(app.session.sim.tab().unwrap().signals, ["V(/out)"]);
    // Colours are handed out first-free as signals arrive: V(/out) red, then I(V1) blue
    // and V(/in) green (the reference's s13).
    add_signals(&mut app, &["V(/in)", "I(V1)"]);
    let tab = app.session.sim.tab().unwrap();
    let mut colors = tab.colors.clone();
    colors.sort();
    assert_eq!(
        colors,
        [
            ("I(V1)".to_owned(), 1),
            ("V(/in)".to_owned(), 2),
            ("V(/out)".to_owned(), 0)
        ]
    );
}

#[test]
fn show_cursor_reads_the_engines_value_and_follows_a_drag() {
    let mut app = rc_sim();
    app.click(1, "kicad:sim:run", 0).unwrap();
    add_signals(&mut app, &["V(/out)"]);
    // A right click on the row opens its popup.
    app.click(1, "kicad:sim:signal:V(/out):context", 0).unwrap();
    assert_eq!(app.ui.sim.popup.as_deref(), Some("V(/out)"));
    let items = announced(&app);
    assert!(items.contains(&("menuitem".into(), "Remove Signal".into())));
    assert!(items.contains(&("menuitem".into(), "Show Cursor".into())));
    app.click(1, "kicad:sim:cursor:V(/out)", 0).unwrap();
    assert!(app.ui.sim.popup.is_none());
    let r = engine_result(&app);
    let tab = app.session.sim.tab().unwrap();
    let cx = tab.cursors[0].1;
    let x = f64::from_bits(cx);
    assert_eq!(x, (r.x[0] + r.x[r.x.len() - 1]) / 2.0, "mid range");
    let want = r.value_at("V(/out)", x).unwrap();
    assert_eq!(
        tab.plot.as_ref().unwrap().value_at("V(/out)", x),
        Some(want)
    );
    let text = painted_text(&app);
    assert!(text.contains(&"2.5m".to_owned()), "{text:?}");
    assert!(text.contains(&sim::spice_string(want)), "{want}");
    // The popup now offers Hide Cursor.
    app.click(1, "kicad:sim:signal:V(/out):context", 0).unwrap();
    assert!(announced(&app).contains(&("menuitem".into(), "Hide Cursor".into())));
    app.key(1, "Escape", 0).unwrap();
    // Drag the cursor's line from the frame's middle to 60% across, in the window
    // maximized as on the reference (a 1280x781 client).
    let scene = app_content_with(
        &AppState::Native(crate::native(crate::ProApp::Kicad(app.clone()))),
        &crate::AppEnv {
            width: 1280,
            height: 781,
            ..env(DesktopTheme::Ubuntu)
        },
    );
    let plot = scene
        .nodes
        .iter()
        .find(|n| {
            n.interaction
                .as_deref()
                .is_some_and(|i| i.starts_with("kicad:sim:plot:"))
        })
        .expect("the plot canvas");
    let id = plot.interaction.clone().unwrap();
    assert_eq!(plot.bounds, cw_scene::Rect::new(1, 116, 698, 473));
    assert!(app.drags(&id));
    let fw = (plot.bounds.width as i32 - 2 * sim::FRAME_X) as f64;
    let mid = sim::FRAME_X + (fw / 2.0) as i32;
    let to = sim::FRAME_X + (fw * 0.6) as i32;
    app.pointer(1, &id, PointerPhase::Down, mid, 200, 0)
        .unwrap();
    app.pointer(1, &id, PointerPhase::Move, to, 200, 0).unwrap();
    app.pointer(1, &id, PointerPhase::Up, to, 200, 0).unwrap();
    let moved = f64::from_bits(app.session.sim.tab().unwrap().cursors[0].1);
    let expect = 5e-3 * (to - sim::FRAME_X) as f64 / fw;
    assert!((moved - expect).abs() < 1e-12, "{moved} vs {expect}");
    // A press far from the line grabs nothing.
    app.pointer(1, &id, PointerPhase::Down, sim::FRAME_X + 10, 200, 0)
        .unwrap();
    app.pointer(1, &id, PointerPhase::Up, sim::FRAME_X + 10, 200, 0)
        .unwrap();
    assert_eq!(
        f64::from_bits(app.session.sim.tab().unwrap().cursors[0].1),
        moved
    );
}

#[test]
fn an_ac_signal_is_a_magnitude_row_and_a_phase_row() {
    let mut app = rc_sim();
    set_analysis(
        &mut app,
        0,
        &[("points", "10"), ("fstart", "1"), ("fstop", "1Meg")],
    );
    app.click(1, "kicad:sim:run", 0).unwrap();
    assert!(app
        .session
        .sim
        .log
        .contains(&"No. of Data Rows : 61".to_owned()));
    app.click(1, "kicad:sim:signals", 0).unwrap();
    let offered: Vec<String> = announced(&app)
        .into_iter()
        .filter(|(role, _)| role == "cell")
        .map(|(_, n)| n)
        .collect();
    assert_eq!(offered, ["V(/in)", "V(/out)"]);
    app.click(1, "kicad:dlg:signal:V(/out)", 0).unwrap();
    app.click(1, "kicad:dlg:ok", 0).unwrap();
    let tab = app.session.sim.tab().unwrap();
    assert_eq!(tab.signals, ["V(/out) (mag)", "V(/out) (phase)"]);
    app.click(1, "kicad:sim:cursor:V(/out) (mag)", 0).unwrap();
    app.click(1, "kicad:sim:cursor:V(/out) (phase)", 0).unwrap();
    let tab = app.session.sim.tab().unwrap();
    let x = f64::from_bits(tab.cursors[0].1);
    assert!((x - 1000.0).abs() < 1e-9, "geometric middle: {x}");
    let plot = tab.plot.as_ref().unwrap();
    let mag = plot.value_at("V(/out) (mag)", x).unwrap();
    let phase = plot.value_at("V(/out) (phase)", x).unwrap();
    // 1 kHz is 6.3 times the corner of 1k and 1u (159 Hz).
    assert!((mag + 16.2).abs() < 0.2, "{mag}");
    assert!((phase + 81.0).abs() < 0.5, "{phase}");
    let text = painted_text(&app);
    for t in ["Frequency", "Gain / Phase", "Gain", "Phase", "1kHz"] {
        assert!(text.iter().any(|s| s == t), "{t}: {text:?}");
    }
}

#[test]
fn a_tuned_value_reruns_the_simulation_and_save_writes_it_to_the_part() {
    let mut app = rc_sim();
    app.click(1, "kicad:sim:run", 0).unwrap();
    add_signals(&mut app, &["V(/out)"]);
    app.click(1, "kicad:sim:cursor:V(/out)", 0).unwrap();
    let before = {
        let t = app.session.sim.tab().unwrap();
        t.plot
            .as_ref()
            .unwrap()
            .value_at("V(/out)", f64::from_bits(t.cursors[0].1))
            .unwrap()
    };
    // Tune arms the schematic; a click on R1 there adds its tuner.
    app.click(1, "kicad:sim:tune", 0).unwrap();
    assert!(app.session.sim.tuning);
    let mut sch = app.clone();
    sch.frame = Frame::Schematic;
    sch.ui.view.zoom = 100;
    let r1 = sch.session.schematic.by_reference("R1").unwrap().pos;
    sch.sch_pointer(1, PointerPhase::Down, r1).unwrap();
    sch.sch_pointer(1, PointerPhase::Up, r1).unwrap();
    app.session = sch.session.clone();
    let t = &app.session.sim.tuners;
    assert_eq!(t.len(), 1);
    assert_eq!(
        (t[0].max.as_str(), t[0].value.as_str(), t[0].min.as_str()),
        ("2k", "1k", "500")
    );
    let roles = announced(&app);
    assert!(roles.contains(&("label".into(), "R1".into())));
    assert!(roles.contains(&("button".into(), "Save".into())));
    assert!(roles.iter().any(|(r, _)| r == "slider"));
    // 1.5k and Return: the simulation runs again with it.
    app.click(1, "kicad:sim:tuner:R1:value", 0).unwrap();
    assert!(app.accepts_text());
    app.key(1, "Ctrl+a", 0).unwrap();
    app.text("1.5k").unwrap();
    app.key(1, "Enter", 0).unwrap();
    assert_eq!(
        app.session.sim.log[0],
        "Background thread stopped with timeout = 0"
    );
    assert!(app
        .session
        .sim
        .tab()
        .unwrap()
        .deck
        .contains("R1 /in /out 1.5k"));
    let after = {
        let t = app.session.sim.tab().unwrap();
        t.plot
            .as_ref()
            .unwrap()
            .value_at("V(/out)", f64::from_bits(t.cursors[0].1))
            .unwrap()
    };
    assert_ne!(before, after);
    assert_eq!(
        app.session.schematic.by_reference("R1").unwrap().value(),
        "1k"
    );
    app.click(1, "kicad:sim:tuner:R1:save", 0).unwrap();
    assert_eq!(
        app.session.schematic.by_reference("R1").unwrap().value(),
        "1.5k"
    );
    app.click(1, "kicad:sim:tuner:R1:remove", 0).unwrap();
    assert!(app.session.sim.tuners.is_empty());
}

#[test]
fn the_csv_export_is_every_engine_point_as_kicad_writes_it() {
    assert_eq!(sim::fmt_g(0.0, 6), "0");
    assert_eq!(sim::fmt_g(1e-7, 6), "1e-07");
    assert_eq!(sim::fmt_g(6.282_559_9e-8, 6), "6.28256e-08");
    assert_eq!(sim::fmt_g(1.258_925_4, 6), "1.25893");
    assert_eq!(sim::fmt_g(-0.000_385_751_2, 6), "-0.000385751");
    assert_eq!(sim::fmt_g(1e6, 6), "1e+06");
    assert_eq!(sim::fmt_g(0.005, 6), "0.005");
    assert_eq!(sim::spice_string(2.5e-3), "2.5m");
    assert_eq!(sim::spice_string(1000.0), "1k");
    assert_eq!(sim::spice_string(-19.534), "-19.534");
    let mut app = rc_sim();
    app.click(1, "kicad:sim:run", 0).unwrap();
    add_signals(&mut app, &["V(/out)", "V(/in)", "I(V1)"]);
    app.click(1, "kicad:sim:exportcsv", 0).unwrap();
    assert!(announced(&app).contains(&("file chooser".into(), "Save Plot Data".into())));
    assert_eq!(app.ui.focus.as_deref(), Some("filename"));
    app.text("tran_3sig").unwrap();
    let effects = app.click(1, "kicad:dlg:save", 0).unwrap();
    let (path, csv) = effects
        .iter()
        .find_map(|e| match e {
            AppEffect::WriteFile { path, content, .. } => Some((path.clone(), content.clone())),
            _ => None,
        })
        .expect("a file written");
    assert_eq!(path, "/home/u/Documents/KiCad/rc-filter/tran_3sig.csv");
    let r = engine_result(&app);
    assert!(csv.ends_with(";\r\n"));
    let lines: Vec<&str> = csv.split("\r\n").collect();
    assert_eq!(lines[0], "time;I(V1);V(/in);V(/out);");
    assert_eq!(lines.len(), r.x.len() + 2, "a row per engine point");
    assert_eq!(lines[1], "0;0;0;0;");
    for (i, line) in lines[1..lines.len() - 1].iter().enumerate() {
        let want = format!(
            "{};{};{};{};",
            sim::fmt_g(r.x[i], 6),
            sim::fmt_g(r.signal("I(V1)").unwrap().re[i], 6),
            sim::fmt_g(r.signal("V(/in)").unwrap().re[i], 6),
            sim::fmt_g(r.signal("V(/out)").unwrap().re[i], 6),
        );
        assert_eq!(*line, want);
    }
    assert!(!csv.replace("\r\n", "").contains('\n'), "CRLF only");
}

#[test]
fn a_workbook_saves_as_kicad_7s_and_opens_again() {
    let mut app = rc_sim();
    app.click(1, "kicad:sim:settings", 0).unwrap();
    app.click(1, "kicad:dlg:ok", 0).unwrap();
    app.click(1, "kicad:sim:run", 0).unwrap();
    add_signals(&mut app, &["I(V1)", "V(/in)", "V(/out)"]);
    set_analysis(
        &mut app,
        0,
        &[("points", "10"), ("fstart", "1"), ("fstop", "1Meg")],
    );
    app.click(1, "kicad:sim:run", 0).unwrap();
    add_signals(&mut app, &["V(/out)"]);
    app.key(1, "Ctrl+s", 0).unwrap();
    match &app.ui.dialog {
        Some(d @ Dialog::SimFile { .. }) => {
            assert_eq!(d.title(), "Save Simulation Workbook As");
            assert_eq!(d.value("filename"), "rc-filter.wbk");
        }
        other => panic!("{other:?}"),
    }
    let effects = app.click(1, "kicad:dlg:save", 0).unwrap();
    let (path, wbk) = effects
        .iter()
        .find_map(|e| match e {
            AppEffect::WriteFile { path, content, .. } => Some((path.clone(), content.clone())),
            _ => None,
        })
        .unwrap();
    assert_eq!(path, "/home/u/Documents/KiCad/rc-filter/rc-filter.wbk");
    assert_eq!(
        wbk,
        "version 2\n2\n9\n.tran 10u 5m{return}.kicad adjustpaths{return}.save all{return}.probe alli\n3\n2\nI(V1)\n \n1\nV(/in)\n \n1\nV(/out)\n \n1\n.ac dec 10 1 1Meg{return}.kicad adjustpaths{return}.save all{return}.probe alli\n2\n9\nV(/out)\n \n5\nV(/out)\n \n"
    );
    assert_eq!(
        app.title(DesktopTheme::Ubuntu),
        "rc-filter — Spice Simulator"
    );
    // A second save writes silently.
    let again = app.key(1, "Ctrl+s", 0).unwrap();
    assert!(app.ui.dialog.is_none());
    assert!(again
        .iter()
        .any(|e| matches!(e, AppEffect::WriteFile { content, .. } if *content == wbk)));
    app.click(1, "kicad:sim:remove:V(/out) (phase)", 0).unwrap();
    assert_eq!(
        app.title(DesktopTheme::Ubuntu),
        "*rc-filter — Spice Simulator"
    );
    // Open Workbook reads the plots and their signals back.
    let mut other = rc_sim();
    other.click(1, "kicad:sim:openwbk", 0).unwrap();
    other.text("rc-filter.wbk").unwrap();
    let read = other.click(1, "kicad:dlg:save", 0).unwrap();
    assert!(read.iter().any(|e| matches!(e,
        AppEffect::ReadFiles { tag, paths, .. } if tag == "wbk" && paths.as_slice() == std::slice::from_ref(&path))));
    other.files_read(1, "wbk", vec![(path.clone(), Ok(wbk.clone()))]);
    let tabs = &other.session.sim.tabs;
    let got: Vec<(String, Vec<String>)> = tabs
        .iter()
        .map(|t| (t.title(), t.signals.clone()))
        .collect();
    assert_eq!(
        got,
        [
            (
                "Plot1 - TRAN".to_owned(),
                vec!["I(V1)".to_owned(), "V(/in)".into(), "V(/out)".into()]
            ),
            (
                "Plot2 - AC".to_owned(),
                vec!["V(/out) (mag)".to_owned(), "V(/out) (phase)".into()]
            ),
        ]
    );
    assert_eq!(other.workbook_text(), wbk, "round trip");
    // The data comes with the next run.
    other.click(1, "kicad:sim:run", 0).unwrap();
    assert!(other.session.sim.tab().unwrap().plot.is_some());
}

/// Stills of the simulator at the reference's 1280x781 client, for a person to set
/// beside KiCad 7's captures:
/// `CW_STILLS_DIR=/tmp/x cargo test -p cw-applications kicad::tests::sim_stills -- --ignored`.
#[test]
#[ignore]
fn sim_stills() {
    let dir = std::path::PathBuf::from(std::env::var("CW_STILLS_DIR").expect("CW_STILLS_DIR"));
    std::fs::create_dir_all(&dir).unwrap();
    let shoot = |app: &Kicad, name: &str| {
        let scene = app_content_with(
            &AppState::Native(crate::native(crate::ProApp::Kicad(app.clone()))),
            &crate::AppEnv {
                width: 1280,
                height: 781,
                ..env(DesktopTheme::Ubuntu)
            },
        );
        let frame = cw_render::Renderer::new().render(&scene);
        let file = std::fs::File::create(dir.join(format!("{name}.png"))).unwrap();
        let mut e = png::Encoder::new(std::io::BufWriter::new(file), frame.width, frame.height);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        e.write_header()
            .unwrap()
            .write_image_data(&frame.rgba)
            .unwrap();
    };
    let mut app = rc_sim();
    shoot(&app, "s02_sim_initial_max");
    app.click(1, "kicad:menu:File", 0).unwrap();
    shoot(&app, "s03_menu_File");
    app.click(1, "kicad:menu:Simulation", 0).unwrap();
    shoot(&app, "s03_menu_Simulation");
    app.ui.menu = None;
    app.click(1, "kicad:sim:settings", 0).unwrap();
    shoot(&app, "s04_settings_tab1");
    for (t, n) in [(0, "AC"), (1, "DC"), (2, "OP"), (4, "Custom")] {
        let mut d = app.clone();
        d.click(1, &format!("kicad:dlg:tab:{t}"), 0).unwrap();
        shoot(&d, &format!("s05_settings_{n}"));
    }
    app.click(1, "kicad:dlg:ok", 0).unwrap();
    shoot(&app, "s06_after_settings_ok");
    app.click(1, "kicad:sim:run", 0).unwrap();
    shoot(&app, "s07_after_run_tran");
    app.click(1, "kicad:sim:signals", 0).unwrap();
    shoot(&app, "s08_add_signals");
    app.click(1, "kicad:dlg:signal:V(/out)", 0).unwrap();
    app.click(1, "kicad:dlg:ok", 0).unwrap();
    shoot(&app, "s09_tran_vout");
    std::fs::write(dir.join("tran_vout.csv"), app.plot_csv().unwrap()).unwrap();
    app.click(1, "kicad:sim:signal:V(/out):context", 0).unwrap();
    shoot(&app, "s10_signal_ctxmenu");
    app.click(1, "kicad:sim:cursor:V(/out)", 0).unwrap();
    shoot(&app, "s11_cursor_tran");
    add_signals(&mut app, &["I(V1)", "V(/in)"]);
    shoot(&app, "s13_tran_3signals");
    let mut d = app.clone();
    d.click(1, "kicad:sim:exportcsv", 0).unwrap();
    shoot(&d, "s12_export_csv_dialog");
    let mut d = app.clone();
    d.click(1, "kicad:sim:netlist", 0).unwrap();
    shoot(&d, "s16_netlist_dialog");
    app.add_tuner("R1", "1k").unwrap();
    shoot(&app, "s18_tuner_r1");
    // The reference's AC run had R1 tuned to 1.5k.
    app.session.sim.tuners[0].value = "1.5k".into();
    set_analysis(
        &mut app,
        0,
        &[("points", "10"), ("fstart", "1"), ("fstop", "1Meg")],
    );
    app.click(1, "kicad:sim:run", 0).unwrap();
    add_signals(&mut app, &["V(/out)"]);
    app.click(1, "kicad:sim:cursor:V(/out) (mag)", 0).unwrap();
    app.click(1, "kicad:sim:cursor:V(/out) (phase)", 0).unwrap();
    shoot(&app, "s24_ac_cursors");
    std::fs::write(dir.join("ac_vout.csv"), app.plot_csv().unwrap()).unwrap();
    app.click(1, "kicad:sim:view:legend", 0).unwrap();
    app.click(1, "kicad:sim:view:white", 0).unwrap();
    shoot(&app, "s26_legend_whitebg");
}
