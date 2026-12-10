//! KiCad's wxWidgets chrome, drawn in each desktop's native look: menu bars, icon
//! toolbars, modal dialogs, text fields, check boxes, list rows and the status bar.
//! Every control either dispatches a real command or is announced disabled with why.
use crate::desktop_scene::{shared::Align, DesktopTheme, Painter};
use cw_scene::{Color, Rect};

/// GTK's text colour under Ubuntu's theme, which KiCad's labels and menus use (#3D3D3D).
pub const INK: Color = Color::rgb(61, 61, 61);
pub const MUTED: Color = Color::rgb(110, 110, 110);
pub const FAINT: Color = Color::rgb(170, 170, 170);
pub const EDGE: Color = Color::rgb(200, 200, 200);
pub const WHITE: Color = Color::WHITE;
/// The interface font size GTK uses on Ubuntu (Ubuntu Sans 11 at 96 dpi), for KiCad's menus,
/// buttons, check boxes, tabs and field text.
pub const TEXT: u16 = 15;
pub const MENU_H: u32 = 26;
pub const TOOL_H: u32 = 34;
pub const STATUS_H: u32 = 24;
pub const SIDE_W: u32 = 34;

/// Platform palette for the native widgets KiCad's toolkit uses.
pub struct Chrome {
    pub bar: Color,
    /// The tool bars' ground: white under Ubuntu's theme (wxAuiToolBar on Yaru, KiCad 7's
    /// frames), where the menu bar is the theme's bar colour; the bar colour elsewhere.
    pub toolbar: Color,
    pub panel: Color,
    pub accent: Color,
    pub selection: Color,
    pub radius: u32,
    /// Whether a dialog's default button is filled with the accent. GTK draws it like any
    /// other button; Windows and macOS mark it.
    pub default_filled: bool,
    /// GTK's selected row: the accent behind white text under Ubuntu's theme; elsewhere the
    /// pale selection behind the usual ink.
    pub row_selected: (Color, Color),
}

impl Chrome {
    /// A list row's fill and ink, selected or not, as GTK draws a tree view's.
    pub fn row(&self, selected: bool) -> (Color, Color) {
        if selected {
            self.row_selected
        } else {
            (Color::TRANSPARENT, INK)
        }
    }
}
pub fn chrome(t: DesktopTheme) -> Chrome {
    match t {
        DesktopTheme::Windows => Chrome {
            bar: Color::rgb(243, 243, 243),
            toolbar: Color::rgb(243, 243, 243),
            panel: Color::rgb(249, 249, 249),
            accent: Color::rgb(0, 95, 184),
            selection: Color::rgb(204, 232, 255),
            radius: 3,
            default_filled: true,
            row_selected: (Color::rgb(204, 232, 255), INK),
        },
        DesktopTheme::Ubuntu => Chrome {
            bar: Color::rgb(250, 250, 250),
            toolbar: WHITE,
            panel: Color::rgb(250, 250, 250),
            accent: Color::rgb(233, 84, 32),
            selection: Color::rgb(250, 219, 207),
            radius: 5,
            default_filled: false,
            row_selected: (Color::rgb(233, 84, 32), WHITE),
        },
        _ => Chrome {
            bar: Color::rgb(236, 236, 236),
            toolbar: Color::rgb(236, 236, 236),
            panel: Color::rgb(246, 246, 246),
            accent: Color::rgb(0, 122, 255),
            selection: Color::rgb(203, 225, 252),
            radius: 5,
            default_filled: true,
            row_selected: (Color::rgb(203, 225, 252), INK),
        },
    }
}

/// One entry of a drop-down menu.
pub struct MenuItem {
    pub label: String,
    pub shortcut: &'static str,
    /// The command it runs, or why it cannot run now.
    pub target: Result<String, &'static str>,
    pub separator_before: bool,
    /// A submenu's entries; a row with entries opens them instead of running a command.
    pub sub: Vec<MenuItem>,
}
impl MenuItem {
    pub fn new(label: &str, shortcut: &'static str, target: Result<String, &'static str>) -> Self {
        Self {
            label: label.into(),
            shortcut,
            target,
            separator_before: false,
            sub: Vec::new(),
        }
    }
    /// An entry KiCad has that the simulation does not carry out: shown, and announced
    /// disabled with why.
    pub fn absent(label: &str, shortcut: &'static str) -> Self {
        Self::new(label, shortcut, Err(NOT_SIMULATED))
    }
    /// A row that opens a submenu.
    pub fn submenu(label: &str, sub: Vec<MenuItem>) -> Self {
        Self {
            sub,
            ..Self::new(label, "", Ok(String::new()))
        }
    }
    pub fn sep(mut self) -> Self {
        self.separator_before = true;
        self
    }
}

/// Why a KiCad command the simulation leaves out is disabled.
pub const NOT_SIMULATED: &str = "not part of this simulation";

/// KiCad's Preferences ▸ Set Language submenu, in KiCad's order. The simulation runs in
/// English only.
pub fn languages() -> MenuItem {
    MenuItem::submenu(
        "Set Language",
        [
            "Default",
            "Čeština",
            "Dansk",
            "Deutsch",
            "Ελληνικά",
            "English",
            "Español",
            "Español (Latinoamericano)",
            "Français",
            "한국어",
            "Italiano",
            "Lietuvių",
            "Nederlandse",
            "日本語",
            "ภาษาไทย",
            "Polski",
            "Português",
            "Português (Brasil)",
            "Русский",
            "Suomi",
            "Svenska",
            "Українська",
            "简体中文",
            "繁體中文",
        ]
        .iter()
        .map(|l| MenuItem::new(l, "", Err("the simulation runs in English")))
        .collect(),
    )
    .sep()
}

/// KiCad's Help menu, the same in every frame.
pub fn help_menu() -> Vec<MenuItem> {
    vec![
        MenuItem::absent("Help", ""),
        MenuItem::absent("Getting Started with KiCad", ""),
        MenuItem::absent("List Hotkeys...", "Ctrl+F1"),
        MenuItem::absent("Get Involved", ""),
        MenuItem::absent("Donate", ""),
        MenuItem::absent("Report Bug", ""),
        MenuItem::new("About KiCad", "", Ok("kicad:about".into())).sep(),
    ]
}

/// The top-level menu an open menu path (`File` or `File/Export`) belongs to.
pub fn menu_root(open: &str) -> &str {
    open.split('/').next().unwrap_or(open)
}

/// Size of the menu bar's titles, which GTK sets in the desktop's interface font.
const MENU_TEXT: u16 = TEXT;
/// Width of a menu title in the bar: the text and GTK's padding either side.
/// A menu title's width: what GTK gives KiCad 7's titles under Ubuntu's font (as its
/// recorded trees measure them), the painted text and padding for any other.
fn title_width(p: &Painter, t: &str) -> u32 {
    match t {
        "File" => 40,
        "Edit" => 43,
        "View" => 49,
        "Place" => 52,
        "Route" => 56,
        "Inspect" => 64,
        "Tools" => 51,
        "Preferences" => 96,
        "Help" => 50,
        _ => p.measure(t, MENU_TEXT, false) + 16,
    }
}

/// The menu bar across the top of a frame and, when one is open, its drop-down (and an
/// open submenu beside it). The bar is announced as a menu bar holding a menu per title,
/// as GTK exposes a wxWidgets menu bar.
pub fn menus(
    p: &mut Painter,
    c: &Chrome,
    w: u32,
    menus: &[(&'static str, Vec<MenuItem>)],
    open: Option<&str>,
) {
    let titles: Vec<&str> = menus.iter().map(|m| m.0).collect();
    let xs = menubar(p, c, w, &titles, open);
    if let Some(open) = open {
        if let Some(i) = titles.iter().position(|t| *t == menu_root(open)) {
            p.z += 40;
            menu_panel(p, c, xs[i], titles[i], &menus[i].1, open);
            p.z -= 40;
        }
    }
}

/// The menu bar; returns the x of each title (for placing the open menu under it).
pub fn menubar(
    p: &mut Painter,
    c: &Chrome,
    w: u32,
    titles: &[&str],
    open: Option<&str>,
) -> Vec<i32> {
    let bar = Rect::new(0, 0, w, MENU_H);
    p.box_(bar, c.bar, 0);
    p.hline(0, MENU_H as i32 - 1, w, EDGE);
    // The bar itself: a click on it between titles only closes an open menu.
    p.region(bar, "kicad:menubar", "");
    if let Some(s) = p.scene.nodes.last_mut().and_then(|n| n.semantic.as_mut()) {
        s.role = "menubar".into();
    }
    let root = open.map(menu_root);
    let mut x = 0;
    let mut xs = vec![];
    for t in titles {
        let tw = title_width(p, t);
        let r = Rect::new(x, 0, tw, MENU_H);
        let on = root == Some(*t);
        p.button(
            r,
            if on { c.selection } else { Color::TRANSPARENT },
            3,
            &format!("kicad:menu:{t}"),
            t,
        );
        if let Some(n) = p.scene.nodes.last_mut() {
            if let Some(s) = &mut n.semantic {
                s.role = "menu".into();
            }
            n.state = Some(cw_scene::NodeState {
                selected: Some(on),
                ..Default::default()
            });
        }
        // GTK sets a title's glyphs 2 px lower in the bar than this renderer centres them,
        // and under Ubuntu's theme 8 px into its box rather than centred (KiCad 7's
        // frames: every title's ink starts 8 px in plus its first glyph's bearing, Help's
        // too, whose box is not its text's width plus even padding).
        if p.theme == DesktopTheme::Ubuntu {
            p.label(
                r.x + 8,
                3,
                tw.saturating_sub(8),
                t,
                MENU_TEXT,
                INK,
                false,
                Align::Left,
            );
        } else {
            p.label(r.x, 3, tw, t, MENU_TEXT, INK, false, Align::Center);
        }
        xs.push(x);
        x += tw as i32;
    }
    xs
}

/// A drop-down menu under the menu bar, `path` naming it (`File`), and `open` the menu
/// path that is open (`File` or `File/Export`), whose submenu is drawn beside its row.
pub fn menu_panel(p: &mut Painter, c: &Chrome, x: i32, path: &str, items: &[MenuItem], open: &str) {
    menu_panel_at(p, c, x, MENU_H as i32 - 1, path, items, open);
}

fn menu_panel_at(
    p: &mut Painter,
    c: &Chrome,
    x: i32,
    top: i32,
    path: &str,
    items: &[MenuItem],
    open: &str,
) {
    let width = items
        .iter()
        .map(|i| {
            p.measure(&i.label, TEXT, false)
                + p.measure(i.shortcut, 12, false)
                + if i.sub.is_empty() { 60 } else { 76 }
        })
        .max()
        .unwrap_or(160)
        .max(180);
    let height: u32 = items
        .iter()
        .map(|i| 26 + if i.separator_before { 9 } else { 0 })
        .sum::<u32>()
        + 8;
    let r = Rect::new(x, top, width, height);
    p.drop_shadow(r, c.radius, 8, 50, 3);
    p.border(r, WHITE, c.radius, EDGE);
    let mut y = r.y + 4;
    let mut child = None;
    for item in items {
        if item.separator_before {
            p.hline(r.x + 8, y + 4, width - 16, EDGE);
            y += 9;
        }
        let row = Rect::new(r.x + 4, y, width - 8, 26);
        if !item.sub.is_empty() {
            let sub_path = format!("{path}/{}", item.label);
            let on = open == sub_path || open.starts_with(&format!("{sub_path}/"));
            p.button(
                row,
                if on { c.selection } else { Color::TRANSPARENT },
                3,
                &format!("kicad:menu:{sub_path}"),
                &item.label,
            );
            if let Some(n) = p.scene.nodes.last_mut() {
                if let Some(s) = &mut n.semantic {
                    s.role = "menu".into();
                }
                n.state = Some(cw_scene::NodeState {
                    selected: Some(on),
                    ..Default::default()
                });
            }
            p.label(
                row.x + 22,
                y + 5,
                width - 40,
                &item.label,
                TEXT,
                INK,
                false,
                Align::Left,
            );
            p.label(
                row.x,
                y + 5,
                width - 18,
                "›",
                13,
                MUTED,
                false,
                Align::Right,
            );
            if on {
                child = Some((sub_path, y - 4, &item.sub));
            }
            y += 26;
            continue;
        }
        match &item.target {
            Ok(target) => {
                p.button(row, Color::TRANSPARENT, 3, target, &item.label);
                if let Some(s) = p.scene.nodes.last_mut().and_then(|n| n.semantic.as_mut()) {
                    s.role = "menuitem".into();
                }
                p.label(
                    row.x + 22,
                    y + 5,
                    width - 40,
                    &item.label,
                    TEXT,
                    INK,
                    false,
                    Align::Left,
                );
                p.label(
                    row.x,
                    y + 6,
                    width - 18,
                    item.shortcut,
                    12,
                    MUTED,
                    false,
                    Align::Right,
                );
            }
            Err(why) => {
                p.region(row, "kicad:noop", &item.label);
                p.disabled(&format!("{} — {why}", item.label));
                if let Some(s) = p.scene.nodes.last_mut().and_then(|n| n.semantic.as_mut()) {
                    s.role = "menuitem".into();
                }
                p.label(
                    row.x + 22,
                    y + 5,
                    width - 40,
                    &item.label,
                    TEXT,
                    FAINT,
                    false,
                    Align::Left,
                );
                p.label(
                    row.x,
                    y + 6,
                    width - 18,
                    item.shortcut,
                    12,
                    FAINT,
                    false,
                    Align::Right,
                );
            }
        }
        y += 26;
    }
    if let Some((sub_path, sy, sub)) = child {
        p.z += 1;
        menu_panel_at(p, c, r.x + width as i32 - 4, sy, &sub_path, sub, open);
        p.z -= 1;
    }
}

/// A toolbar icon button. `draw` paints the icon into a 20 px square.
pub type Icon = fn(&mut Painter, i32, i32);
/// A toolbar button: its icon, its command or why it is disabled, and its tooltip.
pub type ToolSpec<'a> = (Icon, Result<String, &'static str>, &'a str);
/// A toolbar button. KiCad's toolbars are wxAUI toolbars, which draw their tools
/// themselves: GTK exposes none of them to AT-SPI, so the button is announced
/// presentational while it still takes clicks.
#[allow(clippy::too_many_arguments)]
pub fn tool(
    p: &mut Painter,
    c: &Chrome,
    x: i32,
    y: i32,
    icon: Icon,
    target: Result<String, &'static str>,
    tip: &str,
    active: bool,
) {
    let r = Rect::new(x, y, 28, 28);
    match &target {
        Ok(t) => {
            p.button(
                r,
                if active {
                    c.selection
                } else {
                    Color::TRANSPARENT
                },
                c.radius,
                t,
                tip,
            );
            announce(p, "presentation", None);
            if active {
                p.border(r, Color::TRANSPARENT, c.radius, c.accent);
            }
            icon(p, x + 4, y + 4);
        }
        Err(why) => {
            p.region(r, "kicad:noop", tip);
            p.disabled(&format!("{tip} — {why}"));
            let mark = p.scene.nodes.len();
            icon(p, x + 4, y + 4);
            // Greyed: every stroke of the icon at a third of its strength.
            for n in &mut p.scene.nodes[mark..] {
                n.opacity = 80;
            }
        }
    }
}
pub fn separator_v(p: &mut Painter, x: i32, y: i32) {
    p.vline(x, y + 4, 20, EDGE);
}

pub fn status_bar(p: &mut Painter, c: &Chrome, w: u32, h: u32, cells: &[String]) {
    let y = h as i32 - STATUS_H as i32;
    p.box_(Rect::new(0, y, w, STATUS_H), c.bar, 0);
    p.hline(0, y, w, EDGE);
    let mut x = 8;
    for (i, cell) in cells.iter().enumerate() {
        let cw = if i + 1 == cells.len() {
            w.saturating_sub(x as u32 + 8)
        } else {
            p.measure(cell, 12, false) + 24
        };
        p.label(x, y + 5, cw, cell, 12, INK, false, Align::Left);
        x += cw as i32;
        if i + 1 < cells.len() {
            p.vline(x - 10, y + 4, STATUS_H - 8, EDGE);
        }
    }
}

/// Announce everything painted so far as disabled: the frame under a modal dialog, which
/// takes no input while the dialog is open.
pub fn inert(p: &mut Painter) {
    for n in &mut p.scene.nodes {
        if n.interaction.is_some() {
            if let Some(s) = &mut n.semantic {
                s.disabled = true;
            }
        }
    }
    insensitive_menu_titles(p);
}

/// GTK draws an insensitive frame's menu titles in the theme's insensitive ink, under a
/// modal dialog. A title is text whose box starts in the menu bar (its box, the interface
/// font's, runs past the bar).
pub fn insensitive_menu_titles(p: &mut Painter) {
    for n in &mut p.scene.nodes {
        if n.bounds.y >= 0 && n.bounds.y < MENU_H as i32 {
            if let cw_scene::Primitive::UiText { color, .. } = &mut n.primitive {
                if *color == INK {
                    *color = INSENSITIVE_INK;
                }
            }
        }
    }
}

/// The ink GTK draws insensitive text in under Ubuntu's theme (KiCad 7's menu titles
/// while a modal dialog is open).
pub const INSENSITIVE_INK: Color = Color::rgb(155, 155, 155);

/// A modal dialog centred in the frame; returns its content rectangle.
#[allow(clippy::too_many_arguments)]
pub fn dialog(
    p: &mut Painter,
    c: &Chrome,
    t: DesktopTheme,
    w: u32,
    h: u32,
    dw: u32,
    dh: u32,
    title: &str,
) -> Rect {
    let dw = dw.min(w.saturating_sub(16));
    let dh = dh.min(h.saturating_sub(16));
    // Centred in the frame, but never over its menu bar where the frame is tall enough:
    // the reference's window manager places a dialog against the screen, below its
    // parent's menu bar (the symbol chooser's top 21 px under it), where centring it in a
    // frame under the shell's taller title bar would lay it across the menu titles.
    let centred = (h as i32 - dh as i32) / 2;
    let y = if t == DesktopTheme::Ubuntu && centred < MENU_H as i32 && h >= dh + MENU_H {
        MENU_H as i32
    } else {
        centred
    };
    let r = Rect::new((w as i32 - dw as i32) / 2, y, dw, dh);
    dialog_at(p, c, t, r, title, TITLE_H)
}

/// The title bar painted on a dialog drawn inside its frame. Its interior is laid out
/// from where the reference's window begins ([`dialog_origin`]), whose window manager's
/// frame is 20 px; the 12 px more painted here lie above that origin.
const TITLE_H: u32 = 32;
/// The frame a top-level dialog's window has above its client on the reference: Openbox's
/// 1 px border and 19 px title bar (KiCad 7's file chooser at 75,32 has its client at 76,52).
const SURFACE_TITLE_H: u32 = 20;

/// A dialog GTK opens as a window of its own at the size KiCad asks for, which may exceed
/// the frame (the project file choosers): laid out centred on the frame and declared a
/// surface, so the desktop places it on the screen (moved into the work area) rather than
/// clipping it to the frame. Returns its content rectangle, as [`dialog`] does.
#[allow(clippy::too_many_arguments)]
pub fn surface_dialog(
    p: &mut Painter,
    c: &Chrome,
    t: DesktopTheme,
    w: u32,
    h: u32,
    dw: u32,
    dh: u32,
    title: &str,
) -> Rect {
    let r = Rect::new(
        (w as i32 - dw as i32) / 2,
        (h as i32 - dh as i32) / 2,
        dw,
        dh,
    );
    // The window manager places the dialog's own rectangle, and draws no shadow past it
    // (Openbox on the reference draws none).
    p.scene.surfaces.push(cw_scene::Surface { rect: r, z: p.z });
    // The window manager places the dialog's whole window, frame and all, so the frame
    // painted on it is the frame its interior's layout assumes ([`dialog_origin`]):
    // painted taller, the client would lose what the frame gained.
    dialog_at(p, c, t, r, title, SURFACE_TITLE_H)
}

fn dialog_at(
    p: &mut Painter,
    c: &Chrome,
    t: DesktopTheme,
    r: Rect,
    title: &str,
    title_h: u32,
) -> Rect {
    let (dw, dh) = (r.width, r.height);
    // The reference's window manager (Openbox, under Ubuntu's theme) draws no shadow past
    // a dialog; it would fall on the frame's menu titles beneath.
    if t != DesktopTheme::Ubuntu {
        p.drop_shadow(r, c.radius + 2, 18, 70, 6);
    }
    // The dialog itself, announced as the top-level frame GTK gives a wxDialog, so it
    // reads as a window of its own.
    p.region(r, "kicad:dlg:frame", title);
    if let Some(s) = p.scene.nodes.last_mut().and_then(|n| n.semantic.as_mut()) {
        s.role = "frame".into();
    }
    p.border(r, c.panel, c.radius + 2, EDGE);
    p.box_(
        Rect::new(r.x + 1, r.y + 1, dw - 2, title_h),
        c.bar,
        c.radius + 1,
    );
    p.hline(r.x, r.y + title_h as i32, dw, EDGE);
    let centred = t != DesktopTheme::Windows;
    // The caption and the close box, centred in the bar (8 px and 5 px down in 32).
    let inset = (title_h as i32 - 16) / 2;
    p.label(
        r.x + if centred { 0 } else { 12 },
        r.y + inset,
        if centred { dw } else { dw - 60 },
        title,
        TEXT,
        INK,
        centred,
        if centred { Align::Center } else { Align::Left },
    );
    let side = (title_h - 10).min(22);
    let close = Rect::new(
        r.x + dw as i32 - 8 - side as i32,
        r.y + (title_h as i32 - side as i32) / 2,
        side,
        side,
    );
    // The title bar's close box: Cancel by another control, so the two are announced
    // apart as a toolkit announces them.
    p.button(close, Color::TRANSPARENT, 11, "kicad:dlg:close", "Close");
    let (a, b) = (6 * side as i32 / 22, 16 * side as i32 / 22);
    p.line(
        vec![(close.x + a, close.y + a), (close.x + b, close.y + b)],
        MUTED,
        1,
    );
    p.line(
        vec![(close.x + b, close.y + a), (close.x + a, close.y + b)],
        MUTED,
        1,
    );
    Rect::new(
        r.x + 12,
        r.y + title_h as i32 + 10,
        dw - 24,
        dh - title_h - 20,
    )
}

pub fn button(p: &mut Painter, c: &Chrome, r: Rect, label: &str, target: &str, default: bool) {
    let default = default && c.default_filled;
    p.button(
        r,
        if default { c.accent } else { WHITE },
        c.radius,
        target,
        label,
    );
    if !default {
        p.border(r, Color::TRANSPARENT, c.radius, EDGE);
    }
    p.label(
        r.x,
        r.y + (r.height as i32 - 18) / 2 - gtk_lift(p),
        r.width,
        label,
        TEXT,
        if default { WHITE } else { INK },
        false,
        Align::Center,
    );
}
pub fn button_disabled(p: &mut Painter, c: &Chrome, r: Rect, label: &str, why: &str) {
    p.border(r, Color::rgb(240, 240, 240), c.radius, EDGE);
    p.disabled(&format!("{label} — {why}"));
    p.label(
        r.x,
        r.y + (r.height as i32 - 18) / 2 - gtk_lift(p),
        r.width,
        label,
        TEXT,
        FAINT,
        false,
        Align::Center,
    );
}

/// How much higher than centred GTK sets a button's or a notebook tab's label under
/// Ubuntu's theme: a pixel (KiCad 7's dialogs, every button and tab alike); nothing under
/// the other themes.
pub fn gtk_lift(p: &Painter) -> i32 {
    i32::from(p.theme == DesktopTheme::Ubuntu)
}

/// The height of one line of a GTK label in a font of `size` px: 18 px for the 15 px
/// interface font, as KiCad 7's labels report on Ubuntu.
pub fn line_height(size: u16) -> u32 {
    (u32::from(size) * 6).div_ceil(5)
}

/// Announce static text with the box GTK gives a wxStaticText (`r`), which need not be the
/// painted glyphs' extent: a label in a sizer column spans the column. Paint the text first;
/// this marks it presentational and adds the label's accessible node.
pub fn label_box(p: &mut Painter, r: Rect, text: &str) {
    presentational(p);
    p.node(r, cw_scene::Primitive::Region, None);
    if let Some(n) = p.scene.nodes.last_mut() {
        n.semantic = Some(cw_scene::Semantic {
            role: "label".into(),
            label: text.into(),
            value: None,
            disabled: false,
            focusable: false,
        });
    }
}

/// After a frame has painted: announce each painted text that nothing else announced as
/// GTK announces a label, one line tall (`line_height`) and as wide as its words, centred on
/// the painted line, and leave the glyphs presentational.
pub fn announce_labels(p: &mut Painter, mark: usize) {
    // Controls a static text can sit inside without being one (a dialog, a notebook, the
    // menu bar); inside any other control, text is that control's own.
    let containers = ["frame", "tablist", "menubar", "file chooser", "panel"];
    let controls: Vec<(Rect, i32)> = p.scene.nodes[mark..]
        .iter()
        .filter(|n| n.interaction.is_some())
        .filter(|n| {
            n.semantic
                .as_ref()
                .is_none_or(|s| !containers.contains(&s.role.as_str()))
        })
        .map(|n| (n.bounds, n.z))
        .collect();
    let mut boxes = Vec::new();
    for n in &mut p.scene.nodes[mark..] {
        if n.interaction.is_some() || n.semantic.is_some() {
            continue;
        }
        let size = match &n.primitive {
            cw_scene::Primitive::UiText { size, .. }
            | cw_scene::Primitive::UiTextBold { size, .. }
            | cw_scene::Primitive::Text { size, .. } => *size,
            _ => continue,
        };
        let Some(text) = n.painted_text().map(str::to_owned) else {
            continue;
        };
        if text.trim().is_empty() {
            continue;
        }
        // Under Ubuntu's theme the interface font is set at GTK's 14.67 px (`gtk_size`),
        // which the primitive keeps as 14 px and a fraction: it is still `TEXT`.
        let gtk_text = n.primitive.size_64() == Some(gtk_size(TEXT).as_64());
        // KiCad's info font, 13.33 px under Ubuntu's theme.
        let gtk_info = n.primitive.size_64() == Some(gtk_size(13).as_64());
        let size = if gtk_text { TEXT } else { size };
        let b = n.bounds;
        let h = line_height(size).min(b.height.max(1));
        let (cx, cy) = (b.x + b.width as i32 / 2, b.y + b.height as i32 / 2);
        // Under Ubuntu's theme a control beneath the text (the frame's canvas under a
        // dialog's label) does not hold it.
        let in_control = controls.iter().any(|&(c, z)| {
            (z >= n.z || !gtk_text)
                && cx >= c.x
                && cx < c.x + c.width as i32
                && cy >= c.y
                && cy < c.y + c.height as i32
        });
        // A wxStaticText at the interface size. GTK's box is where the label is placed, and
        // at 14.67 px its glyphs sit a pixel higher in it than this renderer sets them
        // (KiCad 7's dialogs on Ubuntu: Fields, Search for, Position, mm, all alike). At
        // the whole 15 px the other themes ask for, the glyphs are set 2 px lower, with
        // the box centred on the painted line.
        let static_text = size == TEXT && !in_control;
        // A static text in the info font (the appearance panel's Presets and Viewports
        // captions): GTK's box, 17 px tall, starts where the label is placed, as the
        // interface font's does.
        let static_info = gtk_info && !in_control;
        // wxWidgets sizes a static text a pixel wider than its words (every wxStaticText
        // of KiCad 7's on Ubuntu; a static box's title and GTK's own labels, such as the
        // file chooser's Name:, are announced by their painters at their words' width).
        let wider = u32::from(static_text && gtk_text);
        let r = Rect::new(
            b.x,
            if (static_text && gtk_text) || static_info {
                b.y
            } else {
                b.y + (b.height.saturating_sub(h) / 2) as i32
            },
            b.width.saturating_sub(2).max(1) + wider,
            if static_info { 17 } else { h },
        );
        if static_text {
            n.bounds.y += if gtk_text { -1 } else { 2 };
        }
        n.semantic = Some(cw_scene::Semantic {
            role: "presentation".into(),
            label: String::new(),
            value: None,
            disabled: false,
            focusable: false,
        });
        // Text set in the insensitive ink is an insensitive label (Symbol Properties' Unit:
        // for a symbol of one unit), as GTK announces it.
        let insensitive = matches!(
            n.primitive,
            cw_scene::Primitive::UiText { color, .. } if color == INSENSITIVE_INK
        );
        boxes.push((r, text, n.z, n.clip, n.transform, insensitive));
    }
    for (r, text, z, clip, transform, insensitive) in boxes {
        p.node(r, cw_scene::Primitive::Region, None);
        if let Some(n) = p.scene.nodes.last_mut() {
            n.z = z;
            n.clip = clip;
            n.transform = transform;
            n.semantic = Some(cw_scene::Semantic {
                role: "label".into(),
                label: text,
                value: None,
                disabled: insensitive,
                focusable: false,
            });
        }
    }
}

/// KiCad's interface text at GTK's sizes. GTK sets the default font (Ubuntu Sans 11, the
/// reference's) at 11 pt, 14.67 px at 96 dpi, and KiCad its info font (the appearance
/// panel's captions and selection filter, the status bar) at 10 pt, 13.33 px (their
/// announced widths fit it, not 0.9 of the default). The module asks for them at the whole
/// pixels nearest, 15 (`TEXT`) and 13, which set every word about 2% wide or narrow; the
/// painter measures and draws them at 14 43/64 and 13 21/64 px.
/// Every other size is as asked.
pub fn gtk_size(size: u16) -> cw_scene::TextSize {
    match size {
        TEXT => cw_scene::TextSize::from_64(14 * 64 + 43),
        13 => cw_scene::TextSize::from_64(13 * 64 + 21),
        other => other.into(),
    }
}

/// Mark the node just painted as presentational: text a toolkit draws but does not expose
/// to assistive technology (a wxAUI pane caption, wxGrid's cells, a tree's expander), so
/// the simulated accessibility tree leaves it out as the real one does.
pub fn presentational(p: &mut Painter) {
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

/// Give the node just painted the accessible role a toolkit gives the control it draws,
/// and, for a selectable one, whether it is selected.
pub fn announce(p: &mut Painter, role: &str, selected: Option<bool>) {
    if let Some(n) = p.scene.nodes.last_mut() {
        if let Some(s) = &mut n.semantic {
            s.role = role.into();
        }
        if selected.is_some() {
            n.state = Some(cw_scene::NodeState {
                selected,
                ..n.state.unwrap_or_default()
            });
        }
    }
}

/// Announce the controls painted since `mark` as disabled while keeping them in the
/// accessibility tree, as a toolkit lists an insensitive control: it takes no input.
pub fn insensitive_since(p: &mut Painter, mark: usize) {
    for n in &mut p.scene.nodes[mark..] {
        if n.interaction.is_some() {
            if let Some(s) = &mut n.semantic {
                s.disabled = true;
            }
        }
    }
}

/// Where a dialog's own coordinates start, given the body `dialog` returned: KiCad's
/// layouts are measured from the top-left of the dialog's window, under a 20 px title.
pub fn dialog_origin(body: Rect) -> (i32, i32) {
    (body.x - 12, body.y - 42 + 32 - 20)
}

/// A drop-down choice (wxChoice / wxComboBox): its value in a box with an arrow. A click
/// runs `target`; `enabled` false keeps it listed but insensitive.
#[allow(clippy::too_many_arguments)]
pub fn choice(
    p: &mut Painter,
    c: &Chrome,
    r: Rect,
    value: &str,
    label: &str,
    target: &str,
    enabled: bool,
) {
    let mark = p.scene.nodes.len();
    p.button(r, WHITE, c.radius.min(3), target, label);
    // GTK names a wxChoice by its selection and gives it no value.
    if let Some(n) = p.scene.nodes.last_mut() {
        if let Some(s) = &mut n.semantic {
            s.role = "combobox".into();
        }
    }
    p.border(r, Color::TRANSPARENT, c.radius.min(3), EDGE);
    let ink = if enabled { INK } else { FAINT };
    // Under Ubuntu's theme GTK sets a combo box's text 12 px in and a pixel above centre,
    // and its arrow 9 px wide, 23 px from the right (KiCad 7's dialogs, every one alike).
    let gtk = p.theme == DesktopTheme::Ubuntu;
    let (tx, ty) = if gtk { (12, -1) } else { (8, 0) };
    p.label(
        r.x + tx,
        r.y + (r.height as i32 - 18) / 2 + ty,
        // GTK lets the text run to 8 px short of the arrow before ellipsizing it.
        r.width
            .saturating_sub(if gtk { 20 } else { 28 } + tx as u32),
        value,
        TEXT,
        ink,
        false,
        Align::Left,
    );
    let ay = r.y + r.height as i32 / 2 - 2;
    if gtk {
        let ax = r.x + r.width as i32 - 23;
        p.line(vec![(ax, ay), (ax + 4, ay + 4), (ax + 8, ay)], ink, 1);
    } else {
        let ax = r.x + r.width as i32 - 22;
        p.line(vec![(ax, ay), (ax + 5, ay + 5), (ax + 10, ay)], ink, 1);
    }
    if !enabled {
        insensitive_since(p, mark);
    }
}

/// A grid of cells as wxGrid draws one: a header row and rows of text. GTK exposes none
/// of it, so it is painted only; its editable cells are drawn by the caller over it.
pub fn grid(p: &mut Painter, r: Rect, columns: &[(&str, u32)], row_h: u32) {
    p.box_(r, WHITE, 0);
    p.border(r, Color::TRANSPARENT, 0, EDGE);
    let head = Rect::new(r.x, r.y, r.width, 23);
    p.box_(head, Color::rgb(246, 245, 244), 0);
    p.hline(r.x, r.y + 23, r.width, EDGE);
    let mut x = r.x;
    for (title, w) in columns {
        p.label(
            x + 4,
            r.y + 3,
            w.saturating_sub(8),
            title,
            12,
            INK,
            false,
            Align::Center,
        );
        presentational(p);
        x += *w as i32;
        p.vline(x, r.y, r.height, EDGE);
    }
    let mut y = r.y + 23 + row_h as i32;
    while y < r.y + r.height as i32 {
        p.hline(r.x, y, r.width, Color::rgb(225, 225, 225));
        y += row_h as i32;
    }
}

/// Single-line text field; clicking focuses it.
pub fn field(p: &mut Painter, c: &Chrome, r: Rect, value: &str, name: &str, focused: bool) {
    field_named(p, c, r, value, name, name, focused);
}
/// A text field the toolkit announces by another name than the dialog's field (`Search`
/// for the chooser's filter).
pub fn field_named(
    p: &mut Painter,
    c: &Chrome,
    r: Rect,
    value: &str,
    name: &str,
    label: &str,
    focused: bool,
) {
    p.button(
        r,
        WHITE,
        c.radius.min(3),
        &format!("kicad:field:{name}"),
        label,
    );
    if let Some(n) = p.scene.nodes.last_mut() {
        if let Some(s) = &mut n.semantic {
            s.role = "textbox".into();
            s.value = Some(value.to_owned());
        }
    }
    p.border(
        r,
        Color::TRANSPARENT,
        c.radius.min(3),
        if focused { c.accent } else { EDGE },
    );
    if focused && p.theme == DesktopTheme::Ubuntu {
        gtk_focus_ring(p, c, r);
    }
    // Under Ubuntu's theme GTK sets an entry's text 8 px in and a pixel above centre
    // (KiCad 7's dialogs' entries, alike).
    let (tx, lift) = if p.theme == DesktopTheme::Ubuntu {
        (8, 1)
    } else {
        (6, 0)
    };
    let shown = p.label(
        r.x + tx,
        r.y + (r.height as i32 - 18) / 2 - lift,
        r.width.saturating_sub(2 * tx as u32),
        value,
        TEXT,
        INK,
        false,
        Align::Left,
    );
    if focused {
        let x = r.x + tx + 1 + shown as i32;
        p.vline(
            x.min(r.x + r.width as i32 - 4),
            r.y + 5,
            r.height.saturating_sub(10),
            INK,
        );
    }
}
#[allow(clippy::too_many_arguments)]
pub fn label_field(
    p: &mut Painter,
    c: &Chrome,
    x: i32,
    y: i32,
    lw: u32,
    fw: u32,
    label: &str,
    value: &str,
    name: &str,
    focused: bool,
) {
    p.label(x, y + 5, lw, label, TEXT, INK, false, Align::Left);
    field(
        p,
        c,
        Rect::new(x + lw as i32, y, fw, 26),
        value,
        name,
        focused,
    );
}
/// A check box. GTK announces it a 22 px row as wide as the box, its spacing and the
/// label's text.
pub fn checkbox(p: &mut Painter, c: &Chrome, x: i32, y: i32, label: &str, on: bool, target: &str) {
    checkbox_sized(p, c, x, y, label, on, target, TEXT);
}
/// A check box whose label is set at `size` (KiCad's info font, 13, in the appearance
/// panel's selection filter; `TEXT` everywhere else).
#[allow(clippy::too_many_arguments)]
pub fn checkbox_sized(
    p: &mut Painter,
    c: &Chrome,
    x: i32,
    y: i32,
    label: &str,
    on: bool,
    target: &str,
    size: u16,
) {
    let tw = p.measure(label, size, false);
    // Under Ubuntu's theme a dialog's check box (the interface font's) is GTK's: the
    // indicator 4 px into the row and 3 px down, edged in light grey over a 1 px shadow,
    // its glyphs 25 px in and the row a pixel wider (KiCad 7's dialogs, every one alike).
    let gtk = p.theme == DesktopTheme::Ubuntu && size >= TEXT;
    // In the info font (the selection filter) GTK's indicator is 4 px in as well, its
    // label's glyphs 25 px in.
    let gtk_info = p.theme == DesktopTheme::Ubuntu && size < TEXT;
    let (bx, by, edge) = if gtk {
        (x + 4, y + 3, Color::rgb(189, 189, 189))
    } else if gtk_info {
        (x + 4, y + 2, MUTED)
    } else {
        (x, y + 2, MUTED)
    };
    p.region(Rect::new(x, y, 27 + tw + u32::from(gtk), 22), target, label);
    if let Some(n) = p.scene.nodes.last_mut() {
        n.state = Some(cw_scene::NodeState {
            checked: Some(on),
            ..Default::default()
        });
        if let Some(s) = &mut n.semantic {
            s.role = "checkbox".into();
        }
    }
    if gtk {
        p.box_(Rect::new(bx + 1, by + 16, 14, 1), Color(0, 0, 0, 12), 0);
    }
    let b = Rect::new(bx, by, 16, 16);
    p.border(
        b,
        if on { c.accent } else { WHITE },
        3,
        if on { c.accent } else { edge },
    );
    if on {
        p.line(
            vec![(bx + 4, by + 8), (bx + 7, by + 11), (bx + 12, by + 4)],
            WHITE,
            2,
        );
    }
    // In the info font GTK sets the label 20 px right of the box and a row lower than a
    // line from the box's top puts it (KiCad 7's selection filter); the interface
    // font's labels stay where they were measured.
    let (dx, dy) = if gtk_info {
        (24, 2)
    } else if size < TEXT {
        (23, 2)
    } else if gtk {
        (24, 1)
    } else {
        (22, 1)
    };
    p.label(x + dx, y + dy, tw + 2, label, size, INK, false, Align::Left);
}
/// A radio button, announced as GTK announces a check box's row.
pub fn radio(p: &mut Painter, c: &Chrome, x: i32, y: i32, label: &str, on: bool, target: &str) {
    let tw = p.measure(label, TEXT, false);
    p.region(Rect::new(x, y, 27 + tw, 22), target, label);
    if let Some(n) = p.scene.nodes.last_mut() {
        n.state = Some(cw_scene::NodeState {
            checked: Some(on),
            ..Default::default()
        });
        if let Some(s) = &mut n.semantic {
            s.role = "radio".into();
        }
    }
    p.ring(x + 8, y + 10, 8, 1, if on { c.accent } else { MUTED });
    if on {
        p.circle(x + 8, y + 10, 4, c.accent);
    }
    p.label(x + 22, y + 1, tw + 2, label, TEXT, INK, false, Align::Left);
}
/// Tabs across the top of a notebook; returns the y below them.
pub fn tabs(
    p: &mut Painter,
    c: &Chrome,
    x: i32,
    y: i32,
    labels: &[&str],
    active: usize,
    prefix: &str,
) -> i32 {
    let mut tx = x;
    for (i, l) in labels.iter().enumerate() {
        let tw = p.measure(l, TEXT, false) + 24;
        let r = Rect::new(tx, y, tw, 26);
        if i == active {
            p.border(r, WHITE, 3, EDGE);
        }
        p.button(r, Color::TRANSPARENT, 3, &format!("{prefix}{i}"), l);
        announce(p, "tab", Some(i == active));
        p.label(
            r.x,
            y + 5,
            tw,
            l,
            TEXT,
            if i == active { INK } else { MUTED },
            i == active,
            Align::Center,
        );
        tx += tw as i32 + 2;
    }
    let _ = c;
    p.hline(x, y + 26, (tx - x).max(0) as u32, EDGE);
    y + 30
}
/// A selectable row in a list; returns nothing, draws highlight when selected.
pub fn row(
    p: &mut Painter,
    c: &Chrome,
    r: Rect,
    text: &str,
    target: &str,
    selected: bool,
    color: Color,
) {
    let (fill, ink) = c.row(selected);
    p.button(r, fill, 2, target, text);
    p.label(
        r.x + 6,
        r.y + (r.height as i32 - 18) / 2,
        r.width.saturating_sub(10),
        text,
        TEXT,
        if selected { ink } else { color },
        false,
        Align::Left,
    );
}

/// Widen the row of the control answering to `target` (a check box) to `width`, as a GTK
/// sizer stretches a check box across its column.
pub fn stretch_row(p: &mut Painter, target: &str, width: u32) {
    if let Some(n) = p
        .scene
        .nodes
        .iter_mut()
        .rev()
        .find(|n| n.interaction.as_deref() == Some(target))
    {
        n.bounds.width = width;
    }
}

/// GTK's notebook under Ubuntu's theme: the frame `r` edged in grey, its tabs on the
/// dialog's ground in a strip `header` px tall, the page white below the strip's edge, and
/// the selected tab (`tab`, its label's box) underlined in the accent, 3 px deep and 12 px
/// past its label each side (KiCad 7's Symbol and Footprint Properties).
pub fn gtk_notebook(p: &mut Painter, c: &Chrome, r: Rect, header: u32, tab: Rect) {
    p.border(r, Color::TRANSPARENT, 0, EDGE);
    p.box_(
        Rect::new(
            r.x + 1,
            r.y + header as i32 + 1,
            r.width - 2,
            r.height - header - 2,
        ),
        WHITE,
        0,
    );
    p.hline(r.x + 1, r.y + header as i32, r.width - 2, EDGE);
    p.box_(
        Rect::new(tab.x - 12, r.y + header as i32 - 2, tab.width + 24, 3),
        c.accent,
        0,
    );
}

/// A GTK static box under Ubuntu's theme: `r` edged in grey, its top edge broken by its
/// title, set at the box's left 9 px above the edge and announced as wide as its words
/// (a static box's title is not a wxStaticText), its glyphs placed as a static text's.
pub fn static_box(p: &mut Painter, r: Rect, title: &str) {
    p.border(r, Color::TRANSPARENT, 0, EDGE);
    let tw = p.measure(title, TEXT, false).min(r.width);
    if tw > 0 {
        p.box_(Rect::new(r.x, r.y, tw, 1), WHITE, 0);
        p.label(r.x, r.y - 10, r.width, title, TEXT, INK, false, Align::Left);
        label_box(p, Rect::new(r.x, r.y - 9, tw, line_height(TEXT)), title);
    }
}

/// GTK's focus ring on an entry under Ubuntu's theme: the accent at half strength over
/// white (243, 170, 144 on the reference), 2 px deep, in place of a solid 1 px edge.
pub fn gtk_focus_ring(p: &mut Painter, c: &Chrome, r: Rect) {
    let ring = Color::rgb(243, 170, 144);
    let radius = c.radius.min(3);
    p.border(r, Color::TRANSPARENT, radius, ring);
    p.border(
        Rect::new(
            r.x + 1,
            r.y + 1,
            r.width.saturating_sub(2),
            r.height.saturating_sub(2),
        ),
        Color::TRANSPARENT,
        radius.saturating_sub(1),
        ring,
    );
}

/// One of KiCad 7's bitmaps (`core/crates/graphics/render/assets/icons/kicad/<name>.png`),
/// `size` px square at `x`, `y`; a disabled one at 40% over what lies beneath, as
/// wxWidgets draws KiCad's disabled tools.
pub fn bitmap(p: &mut Painter, x: i32, y: i32, name: &str, size: u32, enabled: bool) {
    p.asset(Rect::new(x, y, size, size), &format!("kicad/{name}"));
    if !enabled {
        if let Some(n) = p.scene.nodes.last_mut() {
            n.opacity = 102;
        }
    }
}

/// One entry of a KiCad tool bar drawn with its bitmaps.
pub enum Tb<'a> {
    /// A tool: its 24 px bitmap; what a click does (`None` for a tool the simulation
    /// draws but does not model, `Some(Err)` for one it models that cannot act now); its
    /// tip; whether it is toggled on; and, for an unmodelled tool, whether KiCad shows it
    /// enabled.
    Tool {
        bitmap: &'a str,
        target: Option<Result<String, &'static str>>,
        tip: &'a str,
        active: bool,
        enabled: bool,
    },
    /// A separator line.
    Sep,
}

/// A modelled tool: `bitmap`, its target and tip, toggled on or not.
pub fn tb<'a>(
    bitmap: &'a str,
    target: Result<String, &'static str>,
    tip: &'a str,
    active: bool,
) -> Tb<'a> {
    let enabled = target.is_ok();
    Tb::Tool {
        bitmap,
        target: Some(target),
        tip,
        active,
        enabled,
    }
}

/// A modelled tool KiCad shows enabled even when the simulation refuses the click (a
/// rotation with nothing selected, which KiCad answers by doing nothing).
pub fn tb_lit<'a>(bitmap: &'a str, target: Result<String, &'static str>, tip: &'a str) -> Tb<'a> {
    Tb::Tool {
        bitmap,
        target: Some(target),
        tip,
        active: false,
        enabled: true,
    }
}

/// A tool the simulation draws but does not model, enabled or greyed as KiCad shows it.
pub fn tb_shown(bitmap: &str, enabled: bool) -> Tb<'_> {
    Tb::Tool {
        bitmap,
        target: None,
        tip: "",
        active: false,
        enabled,
    }
}

/// A KiCad tool bar of 24 px bitmaps, as wxAUI lays one out on the reference: a tool every
/// 32 px from the first icon's top-left at `x`, `y`, a separator (grey 187, 22 px long) 32
/// px after the icon before it and the next icon 9 px after the separator; across when
/// `across`, else down, as far as `until`. A toggled tool sits on the accent at 30% in a 30 px box edged in
/// the accent.
pub fn bitmap_toolbar(
    p: &mut Painter,
    c: &Chrome,
    x: i32,
    y: i32,
    across: bool,
    until: i32,
    items: Vec<Tb>,
) {
    let mut at = if across { x } else { y };
    for item in items {
        // The bar ends where its window does; wxAUI drops what does not fit.
        let extent = if matches!(item, Tb::Sep) { 1 } else { 24 };
        if at + extent > until {
            break;
        }
        let (ix, iy) = if across { (at, y) } else { (x, at) };
        match item {
            Tb::Sep => {
                let line = Color::rgb(187, 187, 187);
                if across {
                    p.vline(at, y + 1, 22, line);
                } else {
                    p.hline(x + 1, at, 22, line);
                }
                at += 9;
                continue;
            }
            Tb::Tool {
                bitmap: name,
                target,
                tip,
                active,
                enabled,
            } => {
                let slot = Rect::new(ix - 4, iy - 4, 32, 32);
                if active {
                    p.border(
                        Rect::new(ix - 3, iy - 3, 30, 30),
                        Color::rgb(248, 203, 188),
                        0,
                        c.accent,
                    );
                }
                match target {
                    Some(Ok(t)) => {
                        p.button(slot, Color::TRANSPARENT, 0, &t, tip);
                        announce(p, "presentation", None);
                        bitmap(p, ix, iy, name, 24, true);
                    }
                    Some(Err(why)) => {
                        p.region(slot, "kicad:noop", tip);
                        p.disabled(&format!("{tip} — {why}"));
                        bitmap(p, ix, iy, name, 24, enabled);
                    }
                    None => bitmap(p, ix, iy, name, 24, enabled),
                }
            }
        }
        at += 32;
    }
}
