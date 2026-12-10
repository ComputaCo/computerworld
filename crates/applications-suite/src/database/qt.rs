//! DB Browser for SQLite 3.12 as Ubuntu 24.04 shows it, laid out from the real window's client
//! area at 1037x766 (fidelity/tours, tour-database): the menu bar of menu items; the DB, Project
//! and Extra DB tool bars; the four tabs in a 487 px pane on the left, each with its own tool
//! bar; and on the right the docks Qt opens by default, Edit Database Cell and Remote, over the
//! SQL Log, Plot, DB Schema and Remote tab bar. Every control is announced with the role, name
//! and bounds Qt's AT-SPI gives it. The docks have no model here (the cell is edited in the
//! grid, there is no DBHub.io), so their controls are insensitive.
use super::view::{browse, changes, execute, menu, menu_items, ok, pragmas, structure, Style};
use super::{Client, Tab};
use crate::apps::announce::{
    bar, check_last, control as ax, disable_last, focus_last, glyph, node, quiet,
};
use crate::desktop_scene::shared::Align;
use crate::desktop_scene::Painter;
use crate::AppEnv;
use cw_scene::{Color, Rect};

const BG: Color = Color::rgb(239, 239, 239);
const INK: Color = Color::rgb(33, 33, 33);
const FAINT: Color = Color::rgb(170, 170, 170);
const LINE: Color = Color::rgb(200, 200, 200);
/// The pane the tabs fill, from the client's left edge.
pub const PANE_W: u32 = 487;

fn slug(label: &str) -> String {
    label
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect()
}
/// A tool bar button drawn as Qt draws one: a glyph, with its name beside it when `text`.
#[allow(clippy::too_many_arguments)]
pub(super) fn tool(
    p: &mut Painter,
    r: Rect,
    role: &str,
    label: &str,
    symbol: &str,
    target: Result<String, String>,
    text: bool,
    accent: Color,
) {
    let live = target.is_ok();
    let off = format!("db:off:{}", slug(label));
    match &target {
        Ok(t) => ax(p, r, role, label, None, Ok(&format!("db:{t}"))),
        Err(_) => ax(p, r, role, label, None, Err(&off)),
    }
    let tint = if live { accent } else { FAINT };
    if text {
        glyph(
            p,
            symbol,
            r.x + 4,
            r.y + (r.height as i32 - 16) / 2,
            16,
            tint,
        );
        quiet(
            p,
            r.x + 22,
            r.y + (r.height as i32 - 18) / 2,
            r.width.saturating_sub(24),
            label,
            14,
            if live { INK } else { FAINT },
            false,
            Align::Left,
        );
    } else {
        glyph(
            p,
            symbol,
            r.x + (r.width as i32 - 18) / 2,
            r.y + (r.height as i32 - 18) / 2,
            18,
            tint,
        );
    }
}

pub fn window(c: &Client, p: &mut Painter, env: &AppEnv<'_>) {
    let (w, h) = (env.width, env.height);
    let (wi, hi) = (w as i32, h as i32);
    let st = Style {
        accent: Color::rgb(48, 140, 198),
        chrome: BG,
        font: 12,
        row_h: 22,
        header_bg: Color::rgb(245, 245, 245),
        selection: Color(48, 140, 198, 60),
        stripe: Some(Color::rgb(250, 250, 250)),
        ubuntu: true,
    };
    p.scene.background = BG;
    p.box_(Rect::new(0, 0, w, h), BG, 0);
    // The menu bar.
    p.box_(Rect::new(0, 0, w, 24), Color::rgb(246, 246, 246), 0);
    bar(p, Rect::new(0, 0, w, 24), "db:noop:menubar", "menubar", "");
    let menus: [(&str, i32, u32, Option<&str>); 5] = [
        ("File", 6, 32, Some("file")),
        ("Edit", 44, 35, Some("edit")),
        ("View", 85, 42, Some("view")),
        ("Tools", 133, 44, Some("tools")),
        ("Help", 183, 40, None),
    ];
    for (label, x, mw, id) in menus {
        let r = Rect::new(x, 0, mw, 24);
        match id {
            Some(m) => {
                if c.menu.as_deref() == Some(m) {
                    p.box_(r, Color(48, 140, 198, 50), 0);
                }
                ax(p, r, "menuitem", label, None, Ok(&format!("db:menu:{m}")));
            }
            // Help's pages are on the web.
            None => ax(p, r, "menuitem", label, None, Err("db:off:menu-help")),
        }
        quiet(p, x + 4, 3, mw, label, 14, INK, false, Align::Left);
    }
    // The tool bars: DB, Project, Extra DB.
    let ty = 24;
    p.hline(0, ty, w, Color::rgb(225, 225, 225));
    bar(
        p,
        Rect::new(0, ty, 605, 40),
        "db:noop:db-toolbar",
        "toolbar",
        "DB Toolbar",
    );
    for (label, symbol, x, bw, target) in [
        ("New Database", "new-tab", 13, 141, ok("new")),
        ("Open Database", "folder", 155, 147, ok("open")),
        ("Write Changes", "download", 310, 141, changes(c, "write")),
        ("Revert Changes", "undo", 452, 149, changes(c, "revert")),
    ] {
        tool(
            p,
            Rect::new(x, ty + 4, bw, 32),
            "button",
            label,
            symbol,
            target,
            true,
            st.accent,
        );
    }
    bar(
        p,
        Rect::new(605, ty, 247, 40),
        "db:noop:project-toolbar",
        "toolbar",
        "Project Toolbar",
    );
    tool(
        p,
        Rect::new(618, ty + 4, 132, 32),
        "button",
        "Open Project",
        "archive",
        Err("projects are not modeled".into()),
        true,
        st.accent,
    );
    ax(
        p,
        Rect::new(837, ty + 4, 12, 32),
        "checkbox",
        "",
        None,
        Err("db:off:project-more"),
    );
    quiet(p, 837, ty + 10, 12, "»", 13, INK, false, Align::Left);
    bar(
        p,
        Rect::new(852, ty, 185, 40),
        "db:noop:extra-toolbar",
        "toolbar",
        "Extra DB toolbar",
    );
    tool(
        p,
        Rect::new(865, ty + 4, 155, 32),
        "button",
        "Attach Database",
        "link",
        Err("attached databases are not modeled".into()),
        true,
        st.accent,
    );
    ax(
        p,
        Rect::new(1022, ty + 4, 12, 32),
        "checkbox",
        "",
        None,
        Err("db:off:extra-more"),
    );
    quiet(p, 1022, ty + 10, 12, "»", 13, INK, false, Align::Left);
    // The tabs, in the left pane.
    let tabs = [
        ("Database Structure", Tab::Structure, "structure", 3, 155),
        ("Browse Data", Tab::Browse, "browse", 158, 111),
        ("Edit Pragmas", Tab::Pragmas, "pragmas", 269, 114),
        ("Execute SQL", Tab::Execute, "execute", 383, 110),
    ];
    let current = tabs.iter().find(|t| t.1 == c.tab).map_or("", |t| t.0);
    bar(
        p,
        Rect::new(3, 67, PANE_W, 31),
        "db:noop:tabs",
        "tablist",
        current,
    );
    for (label, tab, id, x, tw) in tabs {
        let r = Rect::new(x, 67, tw, 31);
        let on = c.tab == tab;
        p.box_(
            Rect::new(
                r.x,
                r.y + if on { 0 } else { 2 },
                r.width.min((PANE_W as i32 + 3 - x).max(0) as u32),
                r.height - 2,
            ),
            if on {
                Color::WHITE
            } else {
                Color::rgb(228, 228, 228)
            },
            2,
        );
        ax(p, r, "tab", label, None, Ok(&format!("db:tab:{id}")));
        p.select_last(on);
        if on {
            focus_last(p);
        }
        quiet(
            p,
            x,
            74,
            tw.min((459 - x).max(0) as u32),
            label,
            14,
            INK,
            false,
            Align::Center,
        );
    }
    for (label, x) in [("Scroll Left", 459), ("Scroll Right", 474)] {
        p.box_(Rect::new(x, 67, 16, 31), BG, 0);
        ax(
            p,
            Rect::new(x, 67, 16, 31),
            "button",
            label,
            None,
            Err(&format!("db:off:{}", slug(label))),
        );
        glyph(
            p,
            if x == 459 {
                "chevron-left"
            } else {
                "chevron-right"
            },
            x + 2,
            76,
            12,
            INK,
        );
    }
    let body = Rect::new(3, 98, PANE_W, h.saturating_sub(98 + 32));
    p.box_(body, Color::rgb(246, 246, 246), 0);
    p.border(body, Color::TRANSPARENT, 0, LINE);
    match c.tab {
        Tab::Structure => structure(c, p, body, &st),
        Tab::Browse => browse(c, p, body, &st),
        Tab::Pragmas => pragmas(c, p, body, &st),
        Tab::Execute => execute(c, p, body, &st),
    }
    docks(p, wi, hi);
    if let Some(m) = &c.menu {
        let x = menus
            .iter()
            .find(|(_, _, _, id)| *id == Some(m.as_str()))
            .map_or(6, |(_, x, _, _)| *x);
        let items = menu_items(c, m);
        if !items.is_empty() && m != "tables" {
            menu(p, x, 24, &items, wi);
        }
    }
}

/// Edit Database Cell and Remote, and the tab bar of the docks below them.
fn docks(p: &mut Painter, w: i32, h: i32) {
    let off = |name: &str| format!("db:off:dock-{}", slug(name));
    // Edit Database Cell, insensitive with no cell chosen in it.
    quiet(
        p,
        504,
        73,
        300,
        "Edit Database Cell",
        14,
        FAINT,
        false,
        Align::Left,
    );
    for (y, label) in [(67, "Float"), (297, "Float")] {
        ax(
            p,
            Rect::new(1009, y, 13, 15),
            "button",
            label,
            None,
            Err(&off(&format!("{label}-{y}"))),
        );
        if y == 67 {
            disable_last(p);
        }
        glyph(p, "close", 1024, y + 1, 12, INK);
    }
    node(p, Rect::new(508, 94, 43, 40), "label", "Mode");
    disable_last(p);
    quiet(p, 508, 104, 43, "Mode:", 14, FAINT, false, Align::Left);
    let mode = Rect::new(557, 100, 87, 27);
    p.border(mode, Color::rgb(246, 246, 246), 2, LINE);
    ax(p, mode, "combobox", "Text", None, Err(&off("mode")));
    quiet(p, 562, 105, 60, "Text", 14, FAINT, false, Align::Left);
    ax(
        p,
        Rect::new(650, 102, 24, 23),
        "checkbox",
        "Auto-switch",
        None,
        Err(&off("auto-switch")),
    );
    check_last(p, true);
    bar(
        p,
        Rect::new(749, 94, 279, 40),
        "db:noop:cell-toolbar",
        "toolbar",
        "",
    );
    disable_last(p);
    for (i, (label, check, symbol)) in [
        ("Word Wrap", true, "document"),
        ("Autoformat", true, "list-view"),
        ("Import", false, "download"),
        ("Export", false, "share"),
        ("Open in external application", false, "share"),
        ("Open in application", false, "new-tab"),
        ("Set as NULL", false, "x-circle"),
        ("Print", false, "document"),
    ]
    .iter()
    .enumerate()
    {
        let r = Rect::new(753 + 34 * i as i32, 98, 33, 32);
        if i == 0 {
            p.box_(r, Color::rgb(225, 225, 225), 2);
        }
        ax(
            p,
            r,
            if *check { "checkbox" } else { "button" },
            label,
            None,
            Err(&off(label)),
        );
        if i == 0 {
            check_last(p, true);
        }
        glyph(p, symbol, r.x + 8, r.y + 7, 18, FAINT);
    }
    p.border(
        Rect::new(517, 147, 502, 71),
        Color::rgb(246, 246, 246),
        0,
        LINE,
    );
    for (y, label) in [
        (235, "Type of data currently in cell"),
        (260, "Size of data currently in table"),
    ] {
        node(p, Rect::new(508, y, 434, 19), "label", label);
        disable_last(p);
        quiet(p, 508, y, 434, label, 14, FAINT, false, Align::Left);
    }
    let apply = Rect::new(948, 243, 80, 27);
    p.border(apply, Color::rgb(246, 246, 246), 2, LINE);
    ax(p, apply, "button", "Apply", None, Err(&off("apply")));
    quiet(
        p,
        apply.x,
        apply.y + 4,
        80,
        "Apply",
        14,
        FAINT,
        false,
        Align::Center,
    );
    // Remote: DBHub.io, which needs an identity and the network.
    quiet(p, 504, 303, 200, "Remote", 14, INK, false, Align::Left);
    node(p, Rect::new(517, 333, 53, 27), "label", "Identity");
    quiet(p, 517, 337, 53, "Identity", 14, INK, false, Align::Left);
    let identity = Rect::new(576, 333, 223, 27);
    p.border(identity, Color::WHITE, 2, LINE);
    ax(
        p,
        identity,
        "combobox",
        "Select an identity to connect",
        None,
        Err(&off("identity")),
    );
    quiet(
        p,
        581,
        337,
        190,
        "Select an identity to connect",
        14,
        INK,
        false,
        Align::Left,
    );
    glyph(p, "chevron-down", 783, 342, 10, INK);
    ax(
        p,
        Rect::new(995, 335, 24, 23),
        "button",
        "",
        None,
        Err(&off("identity-new")),
    );
    glyph(p, "document", 999, 338, 16, FAINT);
    bar(
        p,
        Rect::new(517, 366, 293, 31),
        "db:noop:remote-tabs",
        "tablist",
        "DBHub.io",
    );
    for (label, x, tw) in [
        ("DBHub.io", 517, 89),
        ("Local", 606, 60),
        ("Current Database", 666, 144),
    ] {
        let r = Rect::new(x, 366, tw, 31);
        p.border(
            r,
            if x == 517 {
                Color::WHITE
            } else {
                Color::rgb(228, 228, 228)
            },
            2,
            LINE,
        );
        ax(
            p,
            r,
            "tab",
            label,
            None,
            Err(&off(&format!("remote-{label}"))),
        );
        p.select_last(x == 517);
        if x == 517 {
            focus_last(p);
        }
        quiet(p, x, 373, tw, label, 14, INK, false, Align::Center);
    }
    p.border(
        Rect::new(517, 397, (w - 535).max(1) as u32, 290),
        Color::WHITE,
        0,
        LINE,
    );
    bar(
        p,
        Rect::new(521, 397, 494, 40),
        "db:noop:remote-toolbar",
        "toolbar",
        "",
    );
    for (label, x, symbol) in [
        ("Refresh", 525, "reload"),
        ("Clone from Link", 559, "download"),
    ] {
        ax(
            p,
            Rect::new(x, 401, 33, 32),
            "button",
            label,
            None,
            Err(&off(&format!("remote-{label}"))),
        );
        glyph(p, symbol, x + 8, 408, 16, FAINT);
    }
    p.box_(
        Rect::new(522, 444, (w - 541).max(1) as u32, 23),
        Color::rgb(245, 245, 245),
        0,
    );
    for (label, x, cw) in [
        ("Name", 522, 300),
        ("Last modified", 822, 104),
        ("Size", 926, 80),
        ("Commit", 1006, 104),
    ] {
        bar(
            p,
            Rect::new(x, 444, cw, 23),
            &format!("db:noop:remote-column-{}", slug(label)),
            "columnheader",
            label,
        );
        quiet(
            p,
            x + 3,
            447,
            cw.min((w - 22 - x).max(0) as u32),
            label,
            14,
            INK,
            false,
            Align::Left,
        );
        p.vline(x + cw as i32 - 1, 444, 23, LINE);
    }
    // The docks' own tab bar.
    let ty = h - 59;
    bar(
        p,
        Rect::new(499, ty, 538, 31),
        "db:noop:dock-tabs",
        "tablist",
        "Remote",
    );
    for (label, x, tw) in [
        ("SQL Log", 499, 81),
        ("Plot", 580, 53),
        ("DB Schema", 633, 101),
        ("Remote", 734, 79),
    ] {
        let on = label == "Remote";
        let r = Rect::new(x, ty, tw, 31);
        p.border(
            r,
            if on {
                Color::WHITE
            } else {
                Color::rgb(228, 228, 228)
            },
            2,
            LINE,
        );
        ax(p, r, "tab", label, None, Err(&off(&format!("tab-{label}"))));
        p.select_last(on);
        if on {
            focus_last(p);
        }
        quiet(p, x, ty + 7, tw, label, 14, INK, false, Align::Center);
    }
}

/// A tool bar of 33 px glyph buttons at the given x positions, named `name` (Qt's object name
/// where it gives one), insensitive as a whole when none of its buttons can act.
pub(super) fn bar_of_tools(
    p: &mut Painter,
    r: Rect,
    name: &str,
    action: &str,
    items: &[(&str, &str, i32, Result<String, String>)],
    st: &Style,
) {
    bar(p, r, action, "toolbar", name);
    if !items.is_empty() && items.iter().all(|i| i.3.is_err()) {
        disable_last(p);
    }
    for (label, symbol, x, target) in items {
        tool(
            p,
            Rect::new(*x, r.y + 4, 33, 32),
            "button",
            label,
            symbol,
            target.clone(),
            false,
            st.accent,
        );
    }
}
