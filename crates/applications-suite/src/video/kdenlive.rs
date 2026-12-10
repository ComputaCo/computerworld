//! Kdenlive 23.08 as Ubuntu 24.04 shows it, laid out from the real window's client area
//! (fidelity/tours, tour-kdenlive): the menu bar of menu items with the layout switcher at its
//! end; the Project Bin (its tool bar, Name column and the tabs of its dock) and the Project
//! Monitor with its tool bar and tab bar along the top; the timeline below with its tool bar.
//! Every control is announced with the role, name and bounds Qt's AT-SPI gives it. Two places
//! depart from the default Editing layout, so that the editor's own work still fits: the
//! Effect/Composition Stack is tabbed with the Clip Monitor in the middle dock (as Kdenlive lets
//! docks be tabbed) rather than docked beside the timeline, which keeps the window's width for
//! its clips and trim handles; and its lanes are 34 px rather than 74, so four tracks show.
//! The editor's own commands keep their names in that frame: New, Open, Save, Undo, Redo and
//! Render beside the menus (Kdenlive's main tool bar), Add Color Clip and Add Title Clip in the
//! bin's tool bar, Compositions as the bin dock's tab, and splitting, deleting, snapping,
//! tracks and zoom along the timeline's foot (its status bar). The Clip Monitor (no clip is
//! loaded in it), the timeline's edit tools and the docks Kdenlive has no model for here
//! (Effects, Clip Properties, Undo History, Library, Speech Editor, Project Notes, Audio Mixer,
//! Time Remapping) are insensitive.
use super::desktop::{inspector_column, timeline_foot, transitions};
use super::widgets::{self, target, text_button, text_button_off, tool, tool_off, Skin};
use super::Editor;
use crate::apps::announce::{bar, check_last, control, focus_last, glyph, quiet};
use crate::desktop_scene::{shared::Align, Painter};
use crate::AppEnv;
use cw_scene::{Color, Rect};

fn off(name: &str) -> String {
    let slug: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    format!("video:off:{slug}")
}
/// A control Kdenlive has no model for here: drawn as its glyph, announced insensitive.
fn dead(p: &mut Painter, s: &Skin, r: Rect, role: &str, name: &str, symbol: &str) {
    dead_in(p, s, r, role, name, symbol, "");
}
/// As `dead`, for a control whose name another one also carries (both monitors' Play).
fn dead_in(p: &mut Painter, s: &Skin, r: Rect, role: &str, name: &str, symbol: &str, scope: &str) {
    control(
        p,
        r,
        role,
        name,
        None,
        Err(&off(&format!("{scope}-{name}"))),
    );
    glyph(
        p,
        symbol,
        r.x + (r.width as i32 - 16) / 2,
        r.y + (r.height as i32 - 16) / 2,
        16,
        s.muted,
    );
}
/// A tab of a dock's tab bar; `live` is its target when it switches something.
fn tab(p: &mut Painter, s: &Skin, r: Rect, name: &str, live: Option<String>, on: bool) {
    p.box_(r, if on { s.panel } else { s.bg }, 0);
    match &live {
        Some(t) => control(p, r, "tab", name, None, Ok(t)),
        None => control(p, r, "tab", name, None, Err(&off(&format!("tab-{name}")))),
    }
    p.select_last(on);
    if on {
        focus_last(p);
    }
    quiet(
        p,
        r.x + 4,
        r.y + 7,
        r.width.saturating_sub(8),
        name,
        13,
        s.text,
        false,
        Align::Center,
    );
}

pub fn render(ed: &Editor, p: &mut Painter, env: &AppEnv<'_>, s: &Skin) {
    let (w, h) = (env.width, env.height);
    let (wi, hi) = (w as i32, h as i32);
    p.box_(Rect::new(0, 0, w, h), s.bg, 0);
    // The menu bar, Kdenlive's main tool bar after it, and the layout switcher.
    p.box_(Rect::new(0, 0, w, 39), Color::rgb(42, 46, 50), 0);
    bar(
        p,
        Rect::new(0, 0, 535, 39),
        "video:noop:menubar",
        "menubar",
        "",
    );
    for (name, x, mw) in [
        ("File", 6, 32),
        ("Edit", 44, 35),
        ("View", 85, 42),
        ("Project", 133, 57),
        ("Tool", 196, 38),
        ("Clip", 240, 34),
        ("Timeline", 280, 66),
        ("Monitor", 352, 63),
        ("Settings", 421, 64),
        ("Help", 491, 40),
    ] {
        // The menus' commands are the tool bars' here.
        control(
            p,
            Rect::new(x, 0, mw, 24),
            "menuitem",
            name,
            None,
            Err(&off(&format!("menu-{name}"))),
        );
        quiet(p, x + 4, 3, mw, name, 14, s.text, false, Align::Left);
    }
    let mut x = 548;
    for (symbol, label, command) in [
        ("document", "New", "new"),
        ("folder", "Open", "open"),
        ("download", "Save", "save"),
    ] {
        tool(
            p,
            s,
            Rect::new(x, 5, 28, 28),
            symbol,
            label,
            command,
            false,
            false,
        );
        x += 30;
    }
    x += 6;
    for (symbol, label, command, empty) in [
        ("undo", "Undo", "undo", ed.undo.is_empty()),
        ("redo", "Redo", "redo", ed.redo.is_empty()),
    ] {
        let r = Rect::new(x, 5, 28, 28);
        if empty {
            tool_off(
                p,
                s,
                r,
                symbol,
                if command == "undo" {
                    "Nothing to undo"
                } else {
                    "Nothing to redo"
                },
            );
        } else {
            tool(p, s, r, symbol, label, command, false, false);
        }
        x += 30;
    }
    let render = Rect::new(x + 8, 5, 84, 28);
    if ed.project.duration() == 0 || ed.export.is_some() {
        text_button_off(
            p,
            s,
            render,
            "Render",
            if ed.export.is_some() {
                "A render is running"
            } else {
                "The timeline is empty"
            },
        );
    } else {
        text_button(p, s, render, "Render", "export", true);
    }
    if !ed.status.is_empty() {
        p.label(
            render.x + 92,
            13,
            (wi - render.x - 360).max(0) as u32,
            &ed.status,
            11,
            s.muted,
            false,
            Align::Left,
        );
    }
    let switch_x = (wi - 315).max(render.x + 100);
    p.box_(
        Rect::new(switch_x, 0, (wi - switch_x) as u32, 39),
        Color::rgb(30, 87, 116),
        0,
    );
    for (i, name) in ["Logging", "Editing", "Audio", "Effects", "Color"]
        .iter()
        .enumerate()
    {
        let lx = switch_x + 14 + [0, 64, 136, 192, 260][i];
        if *name == "Editing" {
            p.box_(Rect::new(lx - 4, 9, 64, 22), Color::rgb(56, 102, 125), 2);
        }
        quiet(p, lx, 11, 70, name, 14, s.text, false, Align::Left);
    }
    // The Project Bin's dock, or Compositions in it.
    let compositions = ed.tab == "compositions";
    let dock_bottom = (hi - 286).max(300);
    let foot_h = 30u32;
    let ty = dock_bottom + 38;
    let lanes_r = Rect::new(0, ty + 37, w, (hi - ty - 37 - foot_h as i32).max(40) as u32);
    // Lanes shorter than Kdenlive's 74 px, so that a podcast's four tracks fit the timeline.
    let g = widgets::lanes(ed, env, lanes_r, 120, 24, 34);
    p.box_(Rect::new(0, 39, 347, (dock_bottom - 39) as u32), s.panel, 0);
    if compositions {
        transitions(p, ed, s, Rect::new(8, 47, 331, (dock_bottom - 55) as u32));
    } else {
        bar(
            p,
            Rect::new(0, 39, 347, 34),
            "video:noop:bin-toolbar",
            "toolbar",
            "",
        );
        tool(
            p,
            s,
            Rect::new(4, 44, 36, 23),
            "plus",
            "Add Clip or Folder",
            "import",
            false,
            false,
        );
        dead(
            p,
            s,
            Rect::new(41, 44, 24, 23),
            "button",
            "Create Folder",
            "folder",
        );
        dead(
            p,
            s,
            Rect::new(66, 44, 24, 23),
            "button",
            "Delete Clip",
            "trash",
        );
        dead(
            p,
            s,
            Rect::new(91, 44, 24, 23),
            "checkbox",
            "Tags Panel",
            "tag",
        );
        dead(
            p,
            s,
            Rect::new(116, 44, 24, 23),
            "button",
            "Options",
            "menu",
        );
        tool(
            p,
            s,
            Rect::new(147, 44, 24, 23),
            "palette",
            "Add Color Clip",
            "add-color:000000",
            false,
            false,
        );
        tool(
            p,
            s,
            Rect::new(172, 44, 24, 23),
            "text-tool",
            "Add Title Clip",
            "add-title:plain",
            false,
            false,
        );
        let search = Rect::new(198, 43, 145, 26);
        p.box_(search, Color::rgb(27, 30, 32), 2);
        control(p, search, "textbox", "", None, Err("video:off:bin-search"));
        quiet(
            p,
            search.x + 6,
            search.y + 4,
            130,
            "Search...",
            14,
            s.muted,
            false,
            Align::Left,
        );
        p.box_(Rect::new(1, 74, 345, 23), Color::rgb(49, 54, 59), 0);
        bar(
            p,
            Rect::new(1, 74, 345, 23),
            "video:noop:bin-name",
            "columnheader",
            "Name",
        );
        quiet(p, 4, 76, 300, "Name", 13, s.text, false, Align::Left);
        widgets::bin(
            p,
            ed,
            env,
            Rect::new(4, 100, 339, (dock_bottom - 106) as u32),
            s,
            g,
            0,
            true,
        );
    }
    let tabs_y = dock_bottom;
    bar(
        p,
        Rect::new(0, tabs_y, 347, 31),
        "video:noop:bin-tabs",
        "tablist",
        if compositions {
            "Compositions"
        } else {
            "Project Bin"
        },
    );
    tab(
        p,
        s,
        Rect::new(0, tabs_y, 59, 31),
        "Project Bin",
        Some(target("tab:bin")),
        !compositions,
    );
    tab(
        p,
        s,
        Rect::new(59, tabs_y, 78, 31),
        "Compositions",
        Some(target("tab:compositions")),
        compositions,
    );
    tab(p, s, Rect::new(137, tabs_y, 50, 31), "Effects", None, false);
    tab(
        p,
        s,
        Rect::new(187, tabs_y, 85, 31),
        "Clip Properties",
        None,
        false,
    );
    tab(
        p,
        s,
        Rect::new(272, tabs_y, 75, 31),
        "Undo History",
        None,
        false,
    );
    // The middle dock: Kdenlive tabs the Effect/Composition Stack with the Clip Monitor here,
    // so that the timeline below keeps the window's width (the editor's clips, trim handles
    // and ruler need it). No clip is loaded in the Clip Monitor.
    let bar_y = tabs_y - 38;
    let stack = Rect::new(353, 39, 381, (tabs_y - 39) as u32);
    p.box_(stack, s.panel, 0);
    bar(
        p,
        Rect::new(353, 39, 381, 31),
        "video:noop:stack-toolbar",
        "toolbar",
        "",
    );
    control(
        p,
        Rect::new(706, 43, 24, 23),
        "button",
        "",
        None,
        Err("video:off:stack-more"),
    );
    inspector_column(
        p,
        ed,
        env,
        s,
        Rect::new(363, 74, 361, (tabs_y - 80).max(1) as u32),
    );
    bar(
        p,
        Rect::new(353, tabs_y, 381, 31),
        "video:noop:middle-tabs",
        "tablist",
        "Effect/Composition Stack",
    );
    tab(
        p,
        s,
        Rect::new(353, tabs_y, 70, 31),
        "Clip Monitor",
        None,
        false,
    );
    tab(p, s, Rect::new(423, tabs_y, 50, 31), "Library", None, false);
    tab(
        p,
        s,
        Rect::new(473, tabs_y, 161, 31),
        "Effect/Composition Stack",
        Some(target("tab:effects")),
        true,
    );
    tab(
        p,
        s,
        Rect::new(634, tabs_y, 50, 31),
        "Audio Mixer",
        None,
        false,
    );
    tab(
        p,
        s,
        Rect::new(684, tabs_y, 50, 31),
        "Time Remapping",
        None,
        false,
    );
    // The Project Monitor.
    let mon = Rect::new(740, 39, (wi - 740).max(1) as u32, (bar_y - 39) as u32);
    widgets::monitor(p, ed, env, mon, s);
    bar(
        p,
        Rect::new(740, bar_y, (wi - 740).max(1) as u32, 38),
        "video:noop:project-monitor-toolbar",
        "toolbar",
        "",
    );
    p.box_(Rect::new(744, bar_y + 7, 72, 24), Color::rgb(49, 54, 59), 2);
    control(
        p,
        Rect::new(744, bar_y + 7, 72, 24),
        "combobox",
        "1:1",
        None,
        Err("video:off:project-zoom"),
    );
    quiet(
        p,
        749,
        bar_y + 10,
        40,
        "1:1",
        13,
        s.text,
        false,
        Align::Left,
    );
    dead(
        p,
        s,
        Rect::new(824, bar_y + 7, 24, 23),
        "button",
        "Set Zone In",
        "chevron-right",
    );
    dead(
        p,
        s,
        Rect::new(849, bar_y + 7, 24, 23),
        "button",
        "Set Zone Out",
        "chevron-left",
    );
    let empty = ed.project.duration() == 0;
    let playing = ed.play.is_some_and(|pl| pl.rate > 0);
    for (name, x, bw, symbol, command) in [
        ("Rewind", 874, 24, "backward", "shuttle:j"),
        (
            "Play",
            899,
            36,
            if playing { "pause" } else { "play" },
            "play",
        ),
        ("Forward", 936, 24, "forward", "shuttle:l"),
    ] {
        let r = Rect::new(x, bar_y + 7, bw, 23);
        if empty {
            dead(p, s, r, "button", name, symbol);
        } else {
            tool(
                p,
                s,
                r,
                symbol,
                name,
                command,
                command == "play" && playing,
                false,
            );
        }
    }
    dead(
        p,
        s,
        Rect::new(961, bar_y + 7, 24, 23),
        "checkbox",
        "Show/Hide edit mode",
        "crop",
    );
    check_last_semantic(p);
    let clock = widgets::clock_text(ed, env);
    let frame = ed.now(env.clock_us).to_string();
    control(
        p,
        Rect::new(993, bar_y + 8, 123, 21),
        "spinbutton",
        "",
        Some(&frame),
        Err("video:off:timecode"),
    );
    quiet(
        p,
        996,
        bar_y + 9,
        120,
        &clock,
        14,
        s.text,
        false,
        Align::Left,
    );
    dead(
        p,
        s,
        Rect::new(1117, bar_y + 7, 24, 23),
        "button",
        "More Options",
        "menu",
    );
    bar(
        p,
        Rect::new(740, tabs_y, (wi - 740).max(1) as u32, 31),
        "video:noop:project-monitor-tabs",
        "tablist",
        "Project Monitor",
    );
    tab(
        p,
        s,
        Rect::new(740, tabs_y, 131, 31),
        "Project Monitor",
        Some(target("noop:project-monitor")),
        true,
    );
    tab(
        p,
        s,
        Rect::new(871, tabs_y, 119, 31),
        "Speech Editor",
        None,
        false,
    );
    tab(
        p,
        s,
        Rect::new(990, tabs_y, 117, 31),
        "Project Notes",
        None,
        false,
    );
    // The timeline, its tool bar and its foot.
    p.box_(Rect::new(0, ty, w, 37), s.panel, 0);
    bar(
        p,
        Rect::new(0, ty, w, 37),
        "video:noop:timeline-toolbar",
        "toolbar",
        "",
    );
    dead_in(
        p,
        s,
        Rect::new(4, ty + 4, 30, 29),
        "button",
        "",
        "sliders",
        "timeline-settings",
    );
    p.box_(Rect::new(35, ty + 5, 161, 27), Color::rgb(49, 54, 59), 2);
    control(
        p,
        Rect::new(35, ty + 5, 161, 27),
        "combobox",
        "Normal Mode",
        None,
        Err("video:off:edit-mode"),
    );
    quiet(
        p,
        50,
        ty + 9,
        140,
        "Normal Mode",
        14,
        s.text,
        false,
        Align::Left,
    );
    dead(
        p,
        s,
        Rect::new(204, ty + 4, 30, 29),
        "button",
        "Do not Use Timeline Zone for Insert",
        "split",
    );
    p.box_(Rect::new(235, ty + 4, 30, 29), s.raised, 2);
    control(
        p,
        Rect::new(235, ty + 4, 30, 29),
        "checkbox",
        "Selection Tool",
        None,
        Ok(&target("noop:selection-tool")),
    );
    check_last(p, true);
    glyph(p, "hand", 242, ty + 11, 16, s.text);
    for (i, (name, symbol)) in [
        ("Razor Tool", "scissors"),
        ("Spacer Tool", "resize"),
        ("Slip Tool", "move"),
        ("Ripple Tool", "arrow-right"),
    ]
    .iter()
    .enumerate()
    {
        dead(
            p,
            s,
            Rect::new(266 + 31 * i as i32, ty + 4, 30, 29),
            "checkbox",
            name,
            symbol,
        );
    }
    let timecode = format!(
        "{} / {}",
        ed.project.timecode(ed.now(env.clock_us)),
        ed.project.timecode(ed.project.duration())
    );
    control(
        p,
        Rect::new(397, ty + 6, 252, 25),
        "button",
        &timecode,
        None,
        Ok(&target("noop:timecode")),
    );
    quiet(
        p,
        397,
        ty + 9,
        252,
        &timecode,
        15,
        s.text,
        false,
        Align::Center,
    );
    for (i, (name, symbol)) in [
        ("Mix Clips", "merge"),
        ("Insert Clip Zone in Timeline", "download"),
        ("Overwrite Clip Zone in Timeline", "layers"),
        ("Extract Timeline Zone", "share"),
    ]
    .iter()
    .enumerate()
    {
        dead(
            p,
            s,
            Rect::new(657 + 31 * i as i32, ty + 4, 30, 29),
            "button",
            name,
            symbol,
        );
    }
    control(
        p,
        Rect::new(802, ty + 4, 12, 29),
        "button",
        "",
        None,
        Err("video:off:timeline-more"),
    );
    widgets::timeline(p, ed, env, lanes_r, s, g, 120);
    timeline_foot(
        p,
        ed,
        env,
        s,
        Rect::new(0, hi - foot_h as i32, w, foot_h),
        g.width,
    );
    widgets::progress(p, ed, s, Rect::new(wi - 330, 50, 310, 40));
}
/// The last check box (or toggle) announced checked.
fn check_last_semantic(p: &mut Painter) {
    if let Some(n) = p
        .scene
        .nodes
        .iter_mut()
        .rev()
        .find(|n| n.semantic.as_ref().is_some_and(|s| s.role == "checkbox"))
    {
        n.state.get_or_insert_with(Default::default).checked = Some(true);
    }
}
