//! The KiCad project manager: the project tree, the launchers for the editors, and the
//! New/Open project dialogs over the machine's projects folder.
use super::widgets::{self as w, chrome, MenuItem};
use super::{act, icons, Dialog, Kicad, Project};
use crate::desktop_scene::{shared::Align, Painter};
use crate::AppEffect;
use cw_eda::pcb::Board;
use cw_eda::schematic::Schematic;
use cw_scene::{Color, Rect};

const TREE_W: u32 = 253;
/// The launcher's icon buttons and the distance from one tool's row to the next.
const LAUNCH_ICON: u32 = 58;
const LAUNCH_PITCH: i32 = 60;

/// The project manager's menus, as KiCad has them; what the simulation does not carry out
/// is shown and announced disabled.
fn menus(k: &Kicad) -> Vec<(&'static str, Vec<MenuItem>)> {
    let open = k.session.project.is_some();
    let need = |t: &str| -> Result<String, &'static str> {
        if open {
            Ok(t.to_owned())
        } else {
            Err("no project is open")
        }
    };
    let recent = match &k.session.project {
        Some(p) => vec![
            MenuItem::new(
                &format!("1 {}.kicad_pro", p.name),
                "",
                Err("this project is open"),
            ),
            MenuItem::absent("Clear Recent Projects", "").sep(),
        ],
        None => vec![MenuItem::absent("Clear Recent Projects", "")],
    };
    vec![
        (
            "File",
            vec![
                MenuItem::new("New Project...", "Ctrl+N", Ok("kicad:pm:new".into())),
                MenuItem::absent("New Project from Template...", "Ctrl+T"),
                MenuItem::absent("Open Demo Project...", ""),
                MenuItem::new("Open Project...", "Ctrl+O", Ok("kicad:pm:open".into())),
                MenuItem::submenu("Open Recent", recent),
                MenuItem::new("Close Project", "", need("kicad:pm:close")).sep(),
                MenuItem::absent("Save As...", "Ctrl+Shift+S"),
                MenuItem::submenu(
                    "Import Non-KiCad Project",
                    vec![
                        MenuItem::absent("CADSTAR Project...", ""),
                        MenuItem::absent("EAGLE Project...", ""),
                    ],
                ),
                MenuItem::absent("Archive Project...", ""),
                MenuItem::absent("Unarchive Project...", ""),
                MenuItem::absent("Quit", "Ctrl+Q"),
            ],
        ),
        (
            "Edit",
            vec![
                MenuItem::new("Cut", "Ctrl+X", Err("nothing is selected")),
                MenuItem::new("Copy", "Ctrl+C", Err("nothing is selected")),
                MenuItem::new("Paste", "Ctrl+V", Err("nothing to paste here")),
            ],
        ),
        (
            "View",
            vec![
                MenuItem::new("Refresh", "", need("kicad:pm:refresh")),
                MenuItem::absent("Open Text Editor", "").sep(),
                MenuItem::new("Browse Project Files", "", need("kicad:pm:folder")),
            ],
        ),
        (
            "Tools",
            vec![
                MenuItem::new("Schematic Editor", "Ctrl+E", need("kicad:pm:launch:sch")),
                MenuItem::new("Symbol Editor", "Ctrl+L", need("kicad:pm:launch:symed")),
                MenuItem::new("PCB Editor", "Ctrl+P", need("kicad:pm:launch:pcb")),
                MenuItem::new("Footprint Editor", "Ctrl+F", need("kicad:pm:launch:fped")),
                MenuItem::absent("Gerber Viewer", "Ctrl+G").sep(),
                MenuItem::absent("Image Converter", "Ctrl+B"),
                MenuItem::absent("Calculator Tools", ""),
                MenuItem::absent("Drawing Sheet Editor", "Ctrl+Y"),
                MenuItem::absent("Plugin and Content Manager", "Ctrl+M"),
                MenuItem::absent("Edit Local File...", ""),
            ],
        ),
        (
            "Preferences",
            vec![
                MenuItem::absent("Configure Paths...", ""),
                MenuItem::absent("Manage Symbol Libraries...", ""),
                MenuItem::absent("Manage Footprint Libraries...", ""),
                MenuItem::absent("Preferences...", "Ctrl+,"),
                w::languages(),
            ],
        ),
        ("Help", w::help_menu()),
    ]
}

/// A free project name: `untitled`, then `untitled-1`, … against the projects found.
fn free_name(found: &[String]) -> String {
    let taken = |n: &str| found.iter().any(|f| f.rsplit('/').nth(1) == Some(n));
    if !taken("untitled") {
        return "untitled".into();
    }
    (1..)
        .map(|i| format!("untitled-{i}"))
        .find(|n| !taken(n))
        .unwrap_or_default()
}

impl Kicad {
    pub(super) fn pm_command(&mut self, window: u64, rest: &str) -> Result<Vec<AppEffect>, String> {
        let list = || AppEffect::ListTree {
            window,
            path: String::new(),
            depth: 2,
        };
        let mut tree = list();
        if let AppEffect::ListTree { path, .. } = &mut tree {
            path.clone_from(&self.session.projects_dir);
        }
        match rest.split_once(':').unwrap_or((rest, "")) {
            ("new", _) => {
                self.ui.dialog = Some(Dialog::NewProject {
                    name: free_name(&self.session.found),
                    error: String::new(),
                });
                self.ui.focus = Some("name".into());
                // Know which names are taken before one is chosen.
                Ok(vec![tree])
            }
            ("open", _) => {
                self.ui.dialog = Some(Dialog::OpenProject { selected: None });
                Ok(vec![tree])
            }
            ("close", _) => {
                self.session.project.as_ref().ok_or("no project is open")?;
                *self.session = super::Session {
                    revision: self.session.revision,
                    projects_dir: self.session.projects_dir.clone(),
                    found: self.session.found.clone(),
                    ..Default::default()
                };
                self.ui.status = "Project closed".into();
                Ok(vec![])
            }
            ("refresh", _) => {
                let p = self.session.project.as_ref().ok_or("no project is open")?;
                Ok(vec![AppEffect::ListDirectory {
                    window,
                    tab: 0,
                    path: p.dir.clone(),
                }])
            }
            ("folder", _) => {
                let p = self.session.project.as_ref().ok_or("no project is open")?;
                Ok(vec![AppEffect::Launch {
                    window,
                    kind: "files".into(),
                    argument: p.dir.clone(),
                }])
            }
            ("launch", frame) => match frame {
                "sch" | "pcb" | "symed" | "fped" => self.launch_frame(window, frame),
                other => Err(format!("unknown editor {other}")),
            },
            ("file", i) => {
                let i: usize = i.parse().map_err(|_| "bad row")?;
                if i >= self.session.listing.len() {
                    return Err("row not found".into());
                }
                self.ui.tree_row = Some(i);
                Ok(vec![])
            }
            (other, _) => Err(format!("unknown project manager command {other}")),
        }
    }
    /// Double-clicking a file in the tree opens it in its editor.
    pub(super) fn open_tree_row(
        &mut self,
        window: u64,
        i: usize,
    ) -> Result<Vec<AppEffect>, String> {
        let name = self.session.listing.get(i).ok_or("row not found")?.clone();
        self.ui.tree_row = Some(i);
        if name.ends_with(".kicad_sch") {
            self.launch_frame(window, "sch")
        } else if name.ends_with(".kicad_pcb") {
            self.launch_frame(window, "pcb")
        } else if name.ends_with('/') {
            let p = self.session.project.as_ref().ok_or("no project is open")?;
            Ok(vec![AppEffect::Launch {
                window,
                kind: "files".into(),
                argument: format!("{}/{}", p.dir, name.trim_end_matches('/')),
            }])
        } else {
            let p = self.session.project.as_ref().ok_or("no project is open")?;
            Ok(vec![AppEffect::Launch {
                window,
                kind: "editor".into(),
                argument: format!("{}/{name}", p.dir),
            }])
        }
    }
    pub(super) fn pm_dialog(&mut self, window: u64, rest: &str) -> Result<Vec<AppEffect>, String> {
        let dialog = self.ui.dialog.clone().ok_or("no dialog is open")?;
        match (dialog, rest.split_once(':').unwrap_or((rest, ""))) {
            (Dialog::About, ("ok", _)) => {
                self.close_dialog();
                Ok(vec![])
            }
            // The file chooser's places, path bar, sorting, filter and folder option, which
            // GTK leaves sensitive: projects are made and found in the projects folder only,
            // so they do nothing here.
            (
                Dialog::NewProject { .. } | Dialog::OpenProject { .. },
                ("place" | "sort" | "filter" | "newfolder", _),
            ) => {
                self.ui.status = format!("browsing other folders is {}", w::NOT_SIMULATED);
                Ok(vec![])
            }
            (Dialog::OpenProject { .. }, ("project", i)) => {
                let i: usize = i.parse().map_err(|_| "bad row")?;
                if i >= self.session.found.len() {
                    return Err("project not found".into());
                }
                self.ui.dialog = Some(Dialog::OpenProject { selected: Some(i) });
                Ok(vec![])
            }
            (Dialog::OpenProject { selected }, ("ok", _)) => {
                let path = selected
                    .and_then(|i| self.session.found.get(i))
                    .ok_or("select a project to open")?
                    .clone();
                let project = Project::from_pro(&path).ok_or("not a project file")?;
                self.close_dialog();
                Ok(self.load(window, project))
            }
            (Dialog::NewProject { name, .. }, ("ok", _)) => {
                let name = name.trim().to_owned();
                let error = if name.is_empty() {
                    Some("A project needs a name.")
                } else if name.contains(['/', '\\', ':']) || name.starts_with('.') {
                    Some("Project names cannot contain '/', '\\' or ':' or start with '.'.")
                } else if self
                    .session
                    .found
                    .iter()
                    .any(|f| f.rsplit('/').nth(1) == Some(name.as_str()))
                {
                    Some("A project with this name already exists in the projects folder.")
                } else {
                    None
                };
                if let Some(error) = error {
                    self.ui.dialog = Some(Dialog::NewProject {
                        name,
                        error: error.into(),
                    });
                    return Ok(vec![]);
                }
                let project = Project {
                    dir: format!("{}/{name}", self.session.projects_dir.trim_end_matches('/')),
                    name: name.clone(),
                };
                self.close_dialog();
                let schematic = Schematic::new(&project.pro());
                let board = Board::new(&project.pro());
                let effects = vec![
                    AppEffect::CreateDirectory {
                        window,
                        path: project.dir.clone(),
                    },
                    AppEffect::WriteFile {
                        window,
                        path: project.pro(),
                        content: cw_eda::files::write_project(&name, &board.rules),
                    },
                    AppEffect::WriteFile {
                        window,
                        path: project.file("kicad_sch"),
                        content: cw_eda::files::write_schematic(&schematic, &name),
                    },
                    AppEffect::WriteFile {
                        window,
                        path: project.file("kicad_pcb"),
                        content: cw_eda::files::write_board(&board),
                    },
                    AppEffect::ListDirectory {
                        window,
                        tab: 0,
                        path: project.dir.clone(),
                    },
                ];
                self.session.found.push(project.pro());
                self.session.schematic = schematic;
                self.session.board = board;
                self.session.sch_history.clear();
                self.session.pcb_history.clear();
                self.session.sch_dirty = false;
                self.session.pcb_dirty = false;
                self.session.erc = None;
                self.session.drc = None;
                self.session.problem = None;
                self.session.sim = Default::default();
                self.ui.status = format!("Created {}", project.pro());
                self.session.project = Some(project);
                Ok(effects)
            }
            (_, (other, _)) => Err(format!("unknown dialog command {other}")),
        }
    }

    pub(super) fn render_pm(&self, p: &mut Painter, env: &crate::AppEnv<'_>) {
        let (w, h) = (env.width, env.height);
        let c = chrome(env.theme);
        p.scene.background = c.panel;
        let menus = menus(self);
        let top = w::MENU_H as i32;
        // Left toolbar, white as KiCad's.
        p.box_(Rect::new(0, top, w::SIDE_W, h), w::WHITE, 0);
        p.vline(w::SIDE_W as i32, top, h, w::EDGE);
        let open = self.session.project.is_some();
        let need = |t: &str| -> Result<String, &'static str> {
            if open {
                Ok(t.to_owned())
            } else {
                Err("no project is open")
            }
        };
        // KiCad 7's tool bar: new and open, archive and unarchive, refresh, and the
        // project's folder.
        w::bitmap_toolbar(
            p,
            &c,
            5,
            top + 8,
            false,
            h as i32,
            vec![
                w::tb(
                    "new_project_24",
                    Ok("kicad:pm:new".to_owned()),
                    "Create new project",
                    false,
                ),
                w::tb(
                    "open_project_24",
                    Ok("kicad:pm:open".to_owned()),
                    "Open existing project",
                    false,
                ),
                w::Tb::Sep,
                w::tb_shown("zip_24", true),
                w::tb_shown("unzip_24", true),
                w::Tb::Sep,
                w::tb(
                    "refresh_24",
                    need("kicad:pm:refresh"),
                    "Refresh project tree",
                    false,
                ),
                w::Tb::Sep,
                w::tb(
                    "directory_browser_24",
                    need("kicad:pm:folder"),
                    "Open project directory in file browser",
                    false,
                ),
            ],
        );
        // Project tree.
        let tx = w::SIDE_W as i32 + 1;
        p.box_(Rect::new(tx, top, TREE_W, h), w::WHITE, 0);
        p.vline(tx + TREE_W as i32, top, h, w::EDGE);
        // The pane caption wxAUI paints over the tree (GTK does not expose it).
        p.box_(Rect::new(tx, top, TREE_W, 17), Color::rgb(198, 198, 198), 0);
        p.label(
            tx + 4,
            top,
            TREE_W - 8,
            "Project Files",
            12,
            w::INK,
            false,
            Align::Left,
        );
        w::presentational(p);
        match &self.session.project {
            Some(project) => {
                let mut y = top + 32;
                w::bitmap(p, tx + 4, y - 2, "project_kicad_24", 24, true);
                p.label(
                    tx + 30,
                    y + 2,
                    TREE_W - 36,
                    &format!("{}.kicad_pro", project.name),
                    13,
                    w::INK,
                    true,
                    Align::Left,
                );
                y += 26;
                for (i, entry) in self.session.listing.iter().enumerate() {
                    if y + 24 > h as i32 {
                        break;
                    }
                    let r = Rect::new(tx + 18, y, TREE_W - 24, 24);
                    let selected = self.ui.tree_row == Some(i);
                    p.button(
                        r,
                        if selected {
                            c.selection
                        } else {
                            Color::TRANSPARENT
                        },
                        2,
                        &format!("kicad:pm:file:{i}"),
                        entry,
                    );
                    let bitmap = if entry.ends_with(".kicad_sch") {
                        "icon_eeschema_24_24"
                    } else if entry.ends_with(".kicad_pcb") {
                        "icon_pcbnew_24_24"
                    } else if entry.ends_with('/') {
                        "directory_24"
                    } else {
                        "editor_24"
                    };
                    w::bitmap(p, r.x, y, bitmap, 24, true);
                    p.label(
                        r.x + 26,
                        y + 3,
                        r.width - 30,
                        entry.trim_end_matches('/'),
                        13,
                        w::INK,
                        false,
                        Align::Left,
                    );
                    y += 24;
                }
            }
            None => {
                p.paragraph(tx + 12, top + 40, TREE_W - 24, "No project is open. Create a new project or open an existing one from the File menu or the toolbar.", 13, w::MUTED);
            }
        }
        // Launchers.
        let lx = tx + TREE_W as i32 + 1;
        let lw = w.saturating_sub(lx as u32);
        // wxWidgets' panel grey behind the launcher.
        p.box_(Rect::new(lx, top, lw, h), Color::rgb(234, 234, 234), 0);
        let mut y = top + 10;
        if let Some(problem) = &self.session.problem {
            p.label(
                lx + 20,
                y,
                lw.saturating_sub(40),
                problem,
                13,
                Color::rgb(190, 30, 30),
                false,
                Align::Left,
            );
            y += 26;
        }
        // KiCad's launcher: an icon button and, beside it, the tool's name over a line on
        // what it does, one row per tool. GTK exposes the icon as a nameless panel and the
        // two lines as labels; the row is one click target here.
        let tools = [
            (
                Some("sch"),
                "icon_eeschema_48",
                "Schematic Editor",
                "Edit the project schematic",
            ),
            (
                Some("symed"),
                "icon_libedit_48",
                "Symbol Editor",
                "Edit global and/or project schematic symbol libraries",
            ),
            (
                Some("pcb"),
                "icon_pcbnew_48",
                "PCB Editor",
                "Edit the project PCB design",
            ),
            (
                Some("fped"),
                "icon_modedit_48",
                "Footprint Editor",
                "Edit global and/or project PCB footprint libraries",
            ),
            (
                None,
                "icon_gerbview_48",
                "Gerber Viewer",
                "Preview Gerber files",
            ),
            (
                None,
                "icon_bitmap2component_48",
                "Image Converter",
                "Convert bitmap images to schematic symbols or PCB footprints",
            ),
            (
                None,
                "icon_pcbcalculator_48",
                "Calculator Tools",
                "Show tools for calculating resistance, current capacity, etc.",
            ),
            (
                None,
                "icon_pagelayout_editor_48",
                "Drawing Sheet Editor",
                "Edit drawing sheet borders and title blocks for use in schematics and PCB designs",
            ),
            (
                None,
                "icon_pcm_48",
                "Plugin and Content Manager",
                "Manage downloadable packages from KiCad and 3rd party repositories",
            ),
        ];
        let launch_descs: Vec<&str> = tools.iter().map(|t| t.3).collect();
        for (frame, icon, title, desc) in tools {
            if y + LAUNCH_PITCH > h as i32 {
                break;
            }
            let row = Rect::new(lx + 10, y, lw.saturating_sub(20), LAUNCH_ICON);
            let target = match frame {
                Some(f) => need(&format!("kicad:pm:launch:{f}")),
                None => Err(w::NOT_SIMULATED),
            };
            match target {
                Ok(t) => p.region(row, &t, title),
                Err(why) => {
                    p.region(row, "kicad:noop", title);
                    p.disabled(&format!("{title} — {why}"));
                }
            }
            if let Some(s) = p.scene.nodes.last_mut().and_then(|n| n.semantic.as_mut()) {
                s.role = "panel".into();
            }
            let icon_box = Rect::new(lx + 10, y, LAUNCH_ICON, LAUNCH_ICON);
            // A launcher icon is KiCad's 48 px bitmap, on no frame of its own, as
            // KiCad's bitmap buttons are.
            w::bitmap(p, icon_box.x + 5, icon_box.y + 5, icon, 48, true);
            // KiCad 7 draws the launcher alike with a project open or not (a click without
            // one is refused).
            let ink = w::INK;
            let text_x = icon_box.x + LAUNCH_ICON as i32 + 10;
            let text_w = lw.saturating_sub((text_x - lx) as u32 + 10);
            // The tool's name in bold, what it does in italics, both in the label colour.
            // The glyphs sit a pixel lower in their line than this renderer puts them.
            p.label(
                text_x,
                y + 9,
                text_w,
                title,
                w::TEXT,
                ink,
                true,
                Align::Left,
            );
            // A name's wxStaticText spans the column the sizer gives the labels: as wide as
            // the widest description.
            let column = launch_descs
                .iter()
                .map(|d| {
                    p.measure(
                        d,
                        w::TEXT,
                        cw_scene::metrics::Style {
                            italic: true,
                            ..Default::default()
                        },
                    )
                })
                .max()
                .unwrap_or(0)
                .min(text_w);
            // wxWidgets sizes a static text a pixel wider than its words under GTK (see
            // `announce_labels`).
            let wider = u32::from(env.theme == crate::desktop_scene::DesktopTheme::Ubuntu);
            w::label_box(
                p,
                Rect::new(text_x, y + 10, column + wider, w::line_height(w::TEXT)),
                title,
            );
            let shown = p.label(
                text_x,
                y + 29,
                text_w,
                desc,
                w::TEXT,
                ink,
                cw_scene::metrics::Style {
                    italic: true,
                    ..Default::default()
                },
                Align::Left,
            );
            // Announced where GTK puts the label, level with the glyphs drawn here.
            w::label_box(
                p,
                Rect::new(
                    text_x,
                    y + 29,
                    shown.max(1) + wider,
                    w::line_height(w::TEXT),
                ),
                desc,
            );
            y += LAUNCH_PITCH;
        }
        if !self.ui.status.is_empty() {
            p.label(
                lx + 20,
                h as i32 - 28,
                lw.saturating_sub(40),
                &self.ui.status,
                12,
                w::MUTED,
                false,
                Align::Left,
            );
        }
        // Menus last, so an open one is on top.
        w::menus(p, &c, w, &menus, self.ui.menu.as_deref());
    }
    /// KiCad's project dialogs are GTK file choosers: the dialog holds Cancel and the
    /// action button, and a file chooser widget (which GTK announces as a dialog of its
    /// own) holds the name or location entry, the places, the path bar, the folder's
    /// listing, the filter and the options. KiCad 7 opens it at 1205x768 (at 1280x800, the
    /// work area's height) over a 1106x608 project manager: it is a surface of its own,
    /// which the desktop places on the screen past the frame. Browsing other folders is not
    /// simulated: the places, the path bar and the listing's folders are listed insensitive.
    fn render_file_chooser(
        &self,
        p: &mut Painter,
        c: &w::Chrome,
        env: &crate::AppEnv<'_>,
        dialog: &Dialog,
        w: u32,
        h: u32,
    ) {
        let open = matches!(dialog, Dialog::OpenProject { .. });
        // Export Netlist's `Save Netlist File`: the same chooser in the project's folder.
        let netlist = matches!(dialog, Dialog::SaveNetlist { .. });
        let body = w::surface_dialog(p, c, env.theme, w, h, 1205, 768, dialog.title());
        // GTK's file chooser dialog is a dialog, not a frame.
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
        let (dw, dh) = (
            body.width + 24,
            (body.y + body.height as i32 + 10 - oy) as u32,
        );
        let bottom = oy + dh as i32;
        // The file chooser widget: 1 px in, 20 px down, 51 px clear of the bottom.
        let fw = dw - 2;
        let (fx, fy) = (ox + 1, oy + 20);
        let fh = (bottom - 51 - fy).max(200) as u32;
        p.region(
            Rect::new(fx, fy, fw, fh),
            "kicad:dlg:chooser",
            "File Chooser Widget",
        );
        w::announce(p, "file chooser", None);
        let at = |x: i32, y: i32, w: u32, h: u32| Rect::new(fx + x, fy + y, w, h);
        // GTK leaves the chooser's places, path bar, headers, filter and option sensitive;
        // the simulation lists them so, and a click on one does nothing.
        let insensitive = |_: &mut Painter, _: usize| {};
        let top = if open { 4 } else { 58 };
        // Places: a column 160 px wide on the dialog's ground, edged on its right, a rule
        // between the bookmarks and Other Locations, each place an icon and its name.
        p.vline(fx + 160, fy + 54, fh.saturating_sub(54), w::EDGE);
        let mark = p.scene.nodes.len();
        let mut places = vec![("Home", top - if open { -38 } else { 0 })];
        if open {
            places.insert(0, ("Recent", top));
        }
        places.push(("Desktop", if open { 80 } else { 96 }));
        places.push(("Other Locations", if open { 127 } else { 143 }));
        for (label, y) in &places {
            let r = at(0, *y, 160, 36);
            let on = *label == "Home" && !netlist;
            let (fill, ink) = c.row(on);
            if *label == "Other Locations" {
                p.hline(fx, r.y - 6, 160, Color::rgb(225, 225, 225));
            }
            p.button(r, fill, 0, &format!("kicad:dlg:place:{label}"), label);
            w::announce(p, "option", Some(on));
            place_icon(p, label, r.x + 14, r.y, ink);
            p.label(
                r.x + 38,
                y + fy + 8,
                108,
                label,
                w::TEXT,
                ink,
                false,
                Align::Left,
            );
        }
        insensitive(p, mark);
        if open {
            // Typing a location.
            let mark = p.scene.nodes.len();
            w::field_named(p, c, at(163, 6, fw - 169, 34), "", "location", "", false);
            insensitive(p, mark);
        } else {
            // GTK's own label, its box as wide as its words (`announce_labels` widens
            // wxWidgets' colon labels): placed, painted and announced here, its glyphs a
            // pixel above the box's top as a static text's are.
            let tw = p.label(
                fx + 10,
                fy + 17,
                50,
                "Name:",
                w::TEXT,
                w::INK,
                false,
                Align::Left,
            );
            w::label_box(p, Rect::new(fx + 10, fy + 18, tw, 18), "Name:");
            if let Dialog::NewProject { name, .. } | Dialog::SaveNetlist { name, .. } = dialog {
                w::field_named(
                    p,
                    c,
                    at(65, 10, fw - 75, 34),
                    name,
                    "name",
                    "",
                    self.ui.focus.as_deref() == Some("name"),
                );
            }
            // The path bar: up, the folder the project goes in, down, and New Folder.
            let folder = self
                .session
                .projects_dir
                .trim_end_matches('/')
                .rsplit('/')
                .next()
                .unwrap_or("")
                .to_owned();
            let mark = p.scene.nodes.len();
            w::button(p, c, at(167, 60, 26, 34), "", "kicad:dlg:place:up", false);
            chevron(p, fx + 167, fy + 60, true, w::INK);
            if let Some(n) = p
                .scene
                .nodes
                .iter_mut()
                .rev()
                .find(|n| n.interaction.is_some())
            {
                if let Some(s) = &mut n.semantic {
                    s.label = "Up Path".into();
                }
            }
            let down_x = if netlist {
                // The home folder (its house before its name), then the project's folder.
                let dir = self
                    .session
                    .project
                    .as_ref()
                    .map(|p| p.dir.clone())
                    .unwrap_or_default();
                let home = dir.split('/').nth(2).unwrap_or("").to_owned();
                let project = dir.trim_end_matches('/').rsplit('/').next().unwrap_or("");
                let hw = p.measure(&home, w::TEXT, false) + 48;
                w::button(p, c, at(193, 60, hw, 34), "", "kicad:dlg:place:home", false);
                if let Some(n) = p
                    .scene
                    .nodes
                    .iter_mut()
                    .rev()
                    .find(|n| n.interaction.is_some())
                {
                    if let Some(s) = &mut n.semantic {
                        s.label = home.clone();
                    }
                }
                place_icon(p, "Home", fx + 193 + 12, fy + 60, w::INK);
                p.label(
                    fx + 193 + 30,
                    fy + 68,
                    hw - 36,
                    &home,
                    w::TEXT,
                    w::INK,
                    false,
                    Align::Left,
                );
                let px = 193 + hw as i32;
                let pw = p.measure(project, w::TEXT, false) + 26;
                w::button(
                    p,
                    c,
                    at(px, 60, pw, 34),
                    project,
                    "kicad:dlg:place:folder",
                    false,
                );
                px + pw as i32
            } else {
                w::button(
                    p,
                    c,
                    at(193, 60, 289, 34),
                    &folder,
                    "kicad:dlg:place:folder",
                    false,
                );
                482
            };
            // Down is insensitive at the path's end (GTK's path bar on the reference).
            let down = p.scene.nodes.len();
            w::button(
                p,
                c,
                at(down_x, 60, 26, 34),
                "",
                "kicad:dlg:place:down",
                false,
            );
            chevron(p, fx + down_x, fy + 60, false, w::FAINT);
            w::insensitive_since(p, down);
            if let Some(n) = p
                .scene
                .nodes
                .iter_mut()
                .rev()
                .find(|n| n.interaction.is_some())
            {
                if let Some(s) = &mut n.semantic {
                    s.label = "Down Path".into();
                }
            }
            w::button(
                p,
                c,
                at(fw as i32 - 42, 60, 36, 34),
                "",
                "kicad:dlg:place:new",
                false,
            );
            new_folder_icon(p, fx + fw as i32 - 42, fy + 60);
            if let Some(n) = p
                .scene
                .nodes
                .iter_mut()
                .rev()
                .find(|n| n.interaction.is_some())
            {
                if let Some(s) = &mut n.semantic {
                    s.label = "Create Folder".into();
                }
            }
            insensitive(p, mark);
        }
        // The listing: column headers, then a row per entry.
        let hy = if open { 47 } else { 101 };
        let list_w = fw - 161;
        let mark = p.scene.nodes.len();
        let cols = [
            ("Name", 161, list_w - 160),
            ("Size", fw as i32 - 160, 40),
            ("Type", fw as i32 - 120, 46),
            ("Modified", fw as i32 - 74, 74),
        ];
        for (label, x, cw) in cols {
            let r = at(x, hy, cw, 25);
            p.button(r, w::WHITE, 0, &format!("kicad:dlg:sort:{label}"), label);
            w::announce(p, "columnheader", None);
            // GTK sets the headers bold in a light grey.
            p.label(
                r.x + 6,
                r.y + 2,
                cw.saturating_sub(6),
                label,
                w::TEXT,
                Color::rgb(158, 158, 158),
                true,
                Align::Left,
            );
            // The listing is sorted by name: GTK marks that header with a down chevron,
            // 9 px wide, 11 px from its right edge.
            if label == "Name" {
                let (ax, ay) = (r.x + r.width as i32 - 20, r.y + 10);
                p.line(
                    vec![(ax, ay), (ax + 4, ay + 4), (ax + 9, ay)],
                    Color::rgb(190, 190, 190),
                    1,
                );
            }
        }
        insensitive(p, mark);
        let rows: Vec<(String, Option<usize>)> = if netlist {
            // The project's folder holds no folders the simulation keeps.
            vec![]
        } else if open {
            self.session
                .found
                .iter()
                .enumerate()
                .map(|(i, f)| (f.rsplit('/').next().unwrap_or(f).to_owned(), Some(i)))
                .collect()
        } else {
            // The projects folder's project folders.
            let mut dirs: Vec<String> = self
                .session
                .found
                .iter()
                .filter_map(|f| f.rsplit('/').nth(1).map(str::to_owned))
                .collect();
            dirs.sort();
            dirs.dedup();
            dirs.into_iter().map(|d| (d, None)).collect()
        };
        let selected = match dialog {
            Dialog::OpenProject { selected } => *selected,
            _ => None,
        };
        for (k, (name, index)) in rows.iter().enumerate() {
            let y = hy + 26 + k as i32 * 23;
            if fy + y + 23 > fy + fh as i32 - 60 {
                break;
            }
            let r = at(191, y, list_w - 30, 21);
            let on = index.is_some() && *index == selected;
            let mark = p.scene.nodes.len();
            let (fill, ink) = c.row(on);
            p.button(
                r,
                fill,
                0,
                &match index {
                    Some(i) => format!("kicad:dlg:project:{i}"),
                    None => format!("kicad:dlg:place:{name}"),
                },
                name,
            );
            w::announce(p, "cell", Some(on));
            if index.is_none() {
                insensitive(p, mark);
            }
            icons::folder(p, fx + 166, fy + y);
            p.label(
                r.x + 2,
                fy + y + 2,
                r.width - 4,
                name,
                13,
                ink,
                false,
                Align::Left,
            );
        }
        // The filter and the option under the listing.
        let fb = fy + fh as i32;
        let mark = p.scene.nodes.len();
        let (filter, fwidth) = if let Dialog::SaveNetlist { spice, .. } = dialog {
            if *spice {
                ("SPICE netlist file (*.cir)", 196)
            } else {
                ("KiCad netlist files (*.net)", 200)
            }
        } else if open {
            ("All KiCad project files (*.kicad_pro; *.pro)", 307)
        } else {
            ("KiCad project files (*.kicad_pro)", 250)
        };
        w::choice(
            p,
            c,
            Rect::new(fx + fw as i32 - fwidth as i32 - 6, fb - 40, fwidth, 34),
            filter,
            filter,
            "kicad:dlg:filter",
            true,
        );
        insensitive(p, mark);
        if !open && !netlist {
            // KiCad always makes the project its own folder here.
            let mark = p.scene.nodes.len();
            w::checkbox(
                p,
                c,
                fx + 12,
                fb - 34,
                "Create a new folder for the project",
                true,
                "kicad:dlg:newfolder",
            );
            insensitive(p, mark);
        }
        if let Dialog::NewProject { error, .. } = dialog {
            if !error.is_empty() {
                p.label(
                    fx + 170,
                    fb - 70,
                    fw - 180,
                    error,
                    12,
                    Color::rgb(190, 30, 30),
                    false,
                    Align::Left,
                );
            }
        }
        let by = bottom - 45;
        w::button(
            p,
            c,
            Rect::new(ox + dw as i32 - 183, by, 86, 34),
            "Cancel",
            "kicad:dlg:cancel",
            false,
        );
        let mark = p.scene.nodes.len();
        w::button(
            p,
            c,
            Rect::new(ox + dw as i32 - 93, by, 86, 34),
            if open { "Open" } else { "Save" },
            "kicad:dlg:ok",
            true,
        );
        if open && selected.is_none() {
            w::insensitive_since(p, mark);
        }
    }
    pub(super) fn render_pm_dialog(
        &self,
        p: &mut Painter,
        env: &crate::AppEnv<'_>,
        dialog: &Dialog,
    ) {
        let c = chrome(env.theme);
        let (w, h) = (env.width, env.height);
        match dialog {
            Dialog::NewProject { .. } | Dialog::OpenProject { .. } | Dialog::SaveNetlist { .. } => {
                self.render_file_chooser(p, &c, env, dialog, w, h);
            }
            Dialog::About => {
                let body = w::dialog(p, &c, env.theme, w, h, 420, 230, dialog.title());
                icons::board(p, body.x, body.y);
                p.label(
                    body.x + 30,
                    body.y,
                    body.width - 30,
                    "KiCad EDA",
                    16,
                    w::INK,
                    true,
                    Align::Left,
                );
                p.label(
                    body.x,
                    body.y + 34,
                    body.width,
                    "Version: 8.0.4, release build",
                    13,
                    w::INK,
                    false,
                    Align::Left,
                );
                p.paragraph(body.x, body.y + 58, body.width, "Schematic capture, SPICE simulation and printed circuit board layout. Libraries: Device, power, Simulation_SPICE, Connector, Switch, 74xGxx, Timer, MCU_Microchip_ATtiny.", 12, w::MUTED);
                let by = body.y + body.height as i32 - 30;
                w::button(
                    p,
                    &c,
                    Rect::new(body.x + body.width as i32 - 88, by, 88, 28),
                    "OK",
                    "kicad:dlg:ok",
                    true,
                );
            }
            _ => {}
        }
    }
    pub(super) fn pm_page(&self, page: &mut cw_protocol::Page) {
        use cw_protocol::PageElement as E;
        for (id, label) in [
            ("kicad:pm:new", "New Project"),
            ("kicad:pm:open", "Open Project"),
            ("kicad:pm:launch:sch", "Schematic Editor"),
            ("kicad:pm:launch:pcb", "PCB Editor"),
            ("kicad:pm:launch:symed", "Symbol Editor"),
            ("kicad:pm:launch:fped", "Footprint Editor"),
        ] {
            page.elements.push(E::Button {
                id: id.into(),
                text: label.into(),
                action: act(id),
                style: None,
            });
        }
        for (i, entry) in self.session.listing.iter().enumerate() {
            let id = format!("kicad:pm:file:{i}");
            page.elements.push(E::Button {
                id: id.clone(),
                text: entry.clone(),
                action: act(&id),
                style: None,
            });
        }
        if let Some(Dialog::OpenProject { .. }) = &self.ui.dialog {
            for (i, path) in self.session.found.iter().enumerate() {
                let id = format!("kicad:dlg:project:{i}");
                page.elements.push(E::Button {
                    id: id.clone(),
                    text: path.clone(),
                    action: act(&id),
                    style: None,
                });
            }
        }
    }
}

/// A place's icon in GTK's file chooser (Adwaita's symbolic icons, 16 px, at `x` in a
/// 36 px row at `y`): Home's house, Desktop's screen, Other Locations' plus.
fn place_icon(p: &mut Painter, label: &str, x: i32, y: i32, ink: Color) {
    match label {
        "Home" => {
            p.line(vec![(x, y + 18), (x + 7, y + 11), (x + 15, y + 18)], ink, 1);
            p.line(
                vec![
                    (x + 2, y + 17),
                    (x + 2, y + 24),
                    (x + 13, y + 24),
                    (x + 13, y + 17),
                ],
                ink,
                1,
            );
            p.box_(Rect::new(x + 8, y + 19, 3, 6), ink, 0);
        }
        "Desktop" => {
            p.border(Rect::new(x, y + 12, 16, 13), Color::TRANSPARENT, 1, ink);
            p.box_(Rect::new(x, y + 12, 4, 13), ink, 0);
        }
        "Other Locations" => {
            p.box_(Rect::new(x + 7, y + 11, 1, 11), ink, 0);
            p.box_(Rect::new(x + 2, y + 16, 11, 1), ink, 0);
        }
        _ => {}
    }
}

/// The path bar's up or down chevron, 5 px wide and 9 tall, in a 26x34 button at `x`, `y`.
fn chevron(p: &mut Painter, x: i32, y: i32, back: bool, ink: Color) {
    let (tip, base) = if back {
        (x + 10, x + 14)
    } else {
        (x + 15, x + 11)
    };
    p.line(vec![(base, y + 12), (tip, y + 16), (base, y + 20)], ink, 1);
}

/// The path bar's New Folder icon (Adwaita's folder-new, 16 px), in a 36x34 button at `x`,
/// `y`: a folder's outline with a plus at its lower right.
fn new_folder_icon(p: &mut Painter, x: i32, y: i32) {
    let at = |pts: &[(i32, i32)]| pts.iter().map(|&(a, b)| (x + a, y + b)).collect::<Vec<_>>();
    for pts in [
        &[
            (10, 22),
            (10, 11),
            (11, 10),
            (16, 10),
            (18, 12),
            (24, 12),
            (25, 13),
            (25, 18),
        ][..],
        &[(10, 14), (17, 14), (18, 13)],
        &[(11, 23), (19, 23)],
        &[(23, 20), (23, 24)],
        &[(21, 22), (25, 22)],
    ] {
        p.line(at(pts), w::INK, 1);
    }
}
