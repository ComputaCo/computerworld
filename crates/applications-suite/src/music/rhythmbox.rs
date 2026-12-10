//! Rhythmbox 3.4 on Ubuntu (GTK 3, Yaru, decorated by the window manager), laid out after
//! the real one at 1280x800 (fidelity/tours, tour-music): a tool bar with previous, play
//! and next, the repeat and shuffle toggles, the song line and its seek slider, volume and
//! the menu; the source list (Library, Playlists) with Add, Remove and Eject under it; and
//! the page of the source shown: the Artist and Album browser over the song table, and a
//! count of what is listed.
use super::art::{self, Surface};
use super::{clock, summary, Music, Repeat, Track, View};
use crate::desktop_scene::{shared::Align, DesktopTheme, Painter};
use cw_scene::{Color, Rect};

const WINDOW: Color = Color::rgb(250, 250, 250);
const HEADER: Color = Color::rgb(235, 235, 235);
const SIDE: Color = Color::rgb(242, 242, 242);
const INK: Color = Color::rgb(51, 51, 51);
const MUTED: Color = Color::rgb(120, 120, 120);
const LINE: Color = Color(0, 0, 0, 24);
const ORANGE: Color = Color::rgb(233, 84, 32);
const ZEBRA: Color = Color(0, 0, 0, 9);
const BUTTON: Color = Color(0, 0, 0, 18);

/// Height of the tool bar across the top, and of the one under the source list.
const TOOLBAR: u32 = 73;
const SOURCE_BAR: u32 = 40;
/// Width of the source list.
const SIDE_W: u32 = 160;

pub fn render(app: &Music, p: &mut Painter, env: &crate::AppEnv<'_>) {
    let (w, h) = (env.width, env.height);
    p.scene.background = WINDOW;
    p.box_(Rect::new(0, 0, w, h), WINDOW, 0);
    header(app, p, env, Rect::new(0, 0, w, TOOLBAR));
    let side: u32 = if w >= 600 { SIDE_W } else { 0 };
    let body_h = h.saturating_sub(TOOLBAR + 1);
    if side > 0 {
        sources(app, p, Rect::new(0, TOOLBAR as i32 + 1, side, body_h));
    }
    let area = Rect::new(
        side as i32 + 1,
        TOOLBAR as i32,
        w.saturating_sub(side + 1),
        h.saturating_sub(TOOLBAR),
    );
    // The page area is a GTK notebook (a tab list with its tabs hidden); the page in it
    // is announced with no extents, so assistive technology lists none of its contents.
    // It is drawn and takes clicks all the same.
    p.region(area, "music:pages", "");
    p.announce("tablist", None);
    let quiet_from = p.scene.nodes.len();
    let status = 26u32;
    let list = Rect::new(
        area.x,
        area.y + 1,
        area.width,
        area.height.saturating_sub(status + 1),
    );
    // The track list scrolls; each source keeps its own place.
    let pane = p.pane(&app.view_pane(), list);
    let listed = main(
        app,
        p,
        env,
        Rect::new(list.x, pane.top(), list.width, list.height),
    );
    p.end_pane(pane, None);
    // The count of what is listed sits at the foot of the page.
    let bar = Rect::new(area.x, (h - status) as i32, area.width, status);
    p.box_(bar, WINDOW, 0);
    p.hline(area.x, bar.y, area.width, LINE);
    let text = match app.status.notice() {
        Some(notice) => notice.to_owned(),
        None => listed,
    };
    p.right(area.x, bar.y + 5, area.width - 12, &text, 12, MUTED);
    for n in &mut p.scene.nodes[quiet_from..] {
        match &mut n.semantic {
            Some(s) => s.role = "presentation".into(),
            None => {
                n.semantic = Some(cw_scene::Semantic {
                    role: "presentation".into(),
                    label: String::new(),
                    value: None,
                    disabled: false,
                    focusable: false,
                })
            }
        }
    }
    let s = Surface {
        fill: Color::rgb(255, 255, 255),
        ink: INK,
        muted: MUTED,
        line: LINE,
        accent: ORANGE,
        radius: 8,
        size: 13,
    };
    let all = Rect::new(0, 0, w, h);
    if app.menu.is_some() {
        art::menu(
            p,
            app,
            DesktopTheme::Ubuntu,
            side as i32 + 200,
            TOOLBAR as i32 + 60,
            all,
            &s,
        );
    }
    if let Some(draft) = &app.draft {
        art::composer(p, draft, all, &s);
    }
    if app.popup == Some(super::Popup::Volume) {
        volume_popover(
            app,
            p,
            Rect::new(w as i32 - 250, TOOLBAR as i32 - 12, 236, 52),
            all,
        );
    }
}

/// GTK's volume button popover: a slider for Rhythmbox's own stream volume (the sound
/// server mixes it under the master volume) and a mute toggle.
fn volume_popover(app: &Music, p: &mut Painter, r: Rect, all: Rect) {
    let Some(player) = &app.catalog.player else {
        return;
    };
    p.z += 2;
    p.region(all, "music:popup-close", "Close");
    p.drop_shadow(r, 10, 12, 60, 4);
    p.border(r, Color::WHITE, 10, LINE);
    art::icon(
        p,
        Rect::new(r.x + 8, r.y + 10, 32, 32),
        if player.audible() == 0 {
            "volume-mute"
        } else {
            "volume"
        },
        16,
        INK,
        "music:mute",
        if player.muted { "Unmute" } else { "Mute" },
    );
    art::volume_slider(
        p,
        Rect::new(r.x + 48, r.y + 16, r.width - 64, 20),
        player.audible(),
        "music:volume:",
        4,
        ORANGE,
        Color(0, 0, 0, 40),
        Some((16, Color::WHITE)),
    );
    p.z -= 2;
}

/// A tool bar button: a plate when it is on, its symbol, and its control; `None` as the
/// target shows it insensitive under `key`, for what the player cannot do now.
#[allow(clippy::too_many_arguments)]
fn tool(
    p: &mut Painter,
    r: Rect,
    symbol: &str,
    size: u32,
    target: Option<&str>,
    key: &str,
    label: &str,
    on: bool,
) {
    if on {
        p.box_(r, Color(0, 0, 0, 40), 6);
    }
    let ink = if target.is_some() {
        INK
    } else {
        Color(INK.0, INK.1, INK.2, 90)
    };
    p.symbol(
        symbol,
        r.x + (r.width as i32 - size as i32) / 2,
        r.y + (r.height as i32 - size as i32) / 2,
        size,
        ink,
    );
    match target {
        Some(t) => p.region(r, t, label),
        None => p.insensitive(r, &format!("music:off:{key}"), label),
    }
}

/// Rhythmbox 3.4's tool bar, as GTK 3 lays it out: previous, play and next as one linked
/// group; the repeat and shuffle toggles (unnamed, as GTK announces them); the cover and
/// the song line with its seek slider; the volume button and the application menu.
fn header(app: &Music, p: &mut Painter, env: &crate::AppEnv<'_>, r: Rect) {
    p.box_(r, HEADER, 0);
    p.hline(0, r.height as i32, r.width, LINE);
    p.region(r, "music:toolbar", "");
    p.announce("toolbar", None);
    let live = app.live(env.clock_us);
    let player = app.catalog.player.as_ref();
    let group = Rect::new(4, 10, 162, 52);
    p.border(group, Color::rgb(246, 246, 246), 6, Color(0, 0, 0, 40));
    let buttons = [
        ((4, 51), "skip-previous", "music:previous", "Previous"),
        (
            (55, 59),
            if live.as_ref().is_some_and(|l| l.playing) {
                "pause"
            } else {
                "play"
            },
            "music:toggle",
            "Play",
        ),
        ((114, 52), "skip-next", "music:next", "Next"),
    ];
    for (i, ((x, bw), symbol, target, label)) in buttons.into_iter().enumerate() {
        let b = Rect::new(x, 10, bw, 52);
        let able = live.is_some() && (target != "music:next" || app.can_next(env.clock_us));
        tool(
            p,
            b,
            symbol,
            20,
            able.then_some(target),
            &label.to_lowercase(),
            label,
            false,
        );
        if i > 0 {
            p.vline(b.x, 10, 52, Color(0, 0, 0, 40));
        }
    }
    let repeat = player.map_or(Repeat::Off, |p| p.repeat);
    p.border(
        Rect::new(179, 16, 71, 40),
        Color::rgb(246, 246, 246),
        6,
        Color(0, 0, 0, 40),
    );
    tool(
        p,
        Rect::new(179, 16, 35, 40),
        if repeat == Repeat::One {
            "repeat-one"
        } else {
            "repeat"
        },
        18,
        player.map(|_| "music:repeat"),
        "repeat",
        "",
        repeat != Repeat::Off,
    );
    tool(
        p,
        Rect::new(214, 16, 36, 40),
        "shuffle",
        18,
        player.map(|_| "music:shuffle"),
        "shuffle",
        "",
        player.is_some_and(|p| p.shuffle),
    );
    // The cover of what is playing; a note while nothing is.
    p.border(
        Rect::new(267, 7, 59, 59),
        Color::rgb(238, 238, 238),
        2,
        LINE,
    );
    p.symbol("music", 281, 21, 31, Color::rgb(200, 200, 200));
    let x = 333;
    let right = r.width as i32 - 80;
    match (&live, app.now()) {
        (Some(l), Some(t)) => {
            let album = app
                .catalog
                .album(&t.album)
                .map(|a| a.title.clone())
                .unwrap_or_default();
            let w = (right - 150 - x).max(80) as u32;
            p.label(x, 12, w, &t.title, 15, INK, true, Align::Left);
            p.left(
                x,
                36,
                w,
                &format!("by {} from {album}", app.catalog.artist_name(&t.artist)),
                12,
                MUTED,
            );
            p.right(
                right - 150,
                10,
                144,
                &format!("{} of {}", clock(l.position_ms), clock(l.duration_ms)),
                11,
                MUTED,
            );
            art::scrubber(
                p,
                Rect::new(right - 150, 30, 144, 18),
                l,
                4,
                ORANGE,
                Color(0, 0, 0, 40),
                Some((14, Color::WHITE)),
            );
        }
        _ => {
            p.label(x, 23, 220, "Not Playing", 15, INK, true, Align::Left);
            // The seek slider, insensitive with nothing to seek in.
            let seek = Rect::new(right - 149, 7, 144, 59);
            p.box_(Rect::new(seek.x + 10, 35, 124, 4), Color(0, 0, 0, 40), 2);
            p.border(
                Rect::new(seek.x + 2, 28, 18, 18),
                Color::WHITE,
                9,
                Color(0, 0, 0, 60),
            );
            p.insensitive(seek, "music:off:seek", "");
            p.announce("slider", Some("0"));
        }
    }
    // The volume button: GTK announces it as a slider holding the stream's volume.
    let volume = Rect::new(right + 1, 19, 36, 34);
    let level = player.map_or(0, |pl| pl.audible());
    tool(
        p,
        volume,
        if level == 0 { "volume-mute" } else { "volume" },
        16,
        player.map(|_| "music:volume-popover"),
        "volume",
        "Volume",
        app.popup == Some(super::Popup::Volume),
    );
    p.announce("slider", Some(&level.to_string()));
    // The application menu (the shell's app menu: new window, preferences, quit).
    let menu = Rect::new(right + 40, 19, 37, 35);
    p.border(menu, Color::rgb(246, 246, 246), 6, Color(0, 0, 0, 40));
    tool(
        p,
        menu,
        "menu",
        16,
        Some("shell:panel:app-menu"),
        "menu",
        "Menu",
        false,
    );
}

/// The source list: GTK 3 announces each row as five cells (the row, two expander
/// columns, the icon and the name, with the bounds below) and each group heading as a row
/// of its own, expanded. Sources the simulator has no model for (podcasts, the Last.fm and
/// Libre.fm services, the automatic playlists) are listed insensitive.
fn sources(app: &Music, p: &mut Painter, r: Rect) {
    p.box_(r, SIDE, 0);
    p.vline(r.width as i32, r.y, r.height, LINE);
    let bottom = r.y + r.height as i32 - SOURCE_BAR as i32;
    let mut y = r.y + 1;
    let music = matches!(
        app.view,
        View::Home | View::New | View::Library(_) | View::Album(_) | View::Artist(_) | View::Search
    );
    // One row: `target` is the source it opens (`None`: insensitive, keyed `key`).
    let row = |p: &mut Painter,
               y: &mut i32,
               height: u32,
               symbol: Option<&str>,
               label: &str,
               target: Option<&str>,
               key: &str,
               on: bool,
               heading: bool| {
        if *y + height as i32 > bottom {
            return;
        }
        if on {
            p.box_(Rect::new(0, *y, r.width, height), ORANGE, 0);
        }
        let ink = match (on, target.is_some() || heading) {
            (true, _) => Color::WHITE,
            (false, true) => INK,
            (false, false) => MUTED,
        };
        if heading {
            // The heading's name cell announces it.
            p.strong(8, *y + 6, r.width - 16, label, 13, ink);
            p.presentation();
        } else {
            if let Some(symbol) = symbol {
                p.symbol(symbol, 14, *y + 4, 16, ink);
            }
            p.left(32, *y + 2, r.width - 36, label, 13, ink);
        }
        for (i, (x, width)) in [(22, 136), (22, 6), (28, 6), (34, 16), (50, 132)]
            .into_iter()
            .enumerate()
        {
            let cell = Rect::new(x, *y, width, height);
            let name = if i == 4 { label } else { "" };
            match target {
                Some(t) => p.region(cell, &format!("{t}~{i}"), name),
                None => p.insensitive(cell, &format!("music:off:{key}~{i}"), name),
            }
            p.announce("cell", None);
            p.select_last(on);
            if heading {
                if let Some(n) = p.scene.nodes.last_mut() {
                    n.state.get_or_insert_with(Default::default).expanded = Some(true);
                }
            }
        }
        *y += height as i32 + 2;
    };
    row(p, &mut y, 30, None, "Library", None, "library", false, true);
    let queue = matches!(app.view, View::Queue | View::NowPlaying);
    row(
        p,
        &mut y,
        24,
        Some("queue"),
        "Play Queue",
        Some("music:queue"),
        "",
        queue,
        false,
    );
    row(
        p,
        &mut y,
        24,
        Some("music"),
        "Music",
        Some("music:library:songs"),
        "",
        music,
        false,
    );
    row(
        p,
        &mut y,
        24,
        Some("radio"),
        "Podcasts",
        None,
        "podcasts",
        false,
        false,
    );
    row(
        p,
        &mut y,
        24,
        Some("radio"),
        "Radio",
        Some("music:radio"),
        "",
        app.view == View::Radio,
        false,
    );
    row(
        p,
        &mut y,
        24,
        Some("globe"),
        "Last.fm",
        None,
        "lastfm",
        false,
        false,
    );
    row(
        p,
        &mut y,
        24,
        Some("globe"),
        "Libre.fm",
        None,
        "librefm",
        false,
        false,
    );
    row(
        p,
        &mut y,
        30,
        None,
        "Playlists",
        None,
        "playlists",
        false,
        true,
    );
    row(
        p,
        &mut y,
        24,
        Some("star"),
        "My Top Rated",
        Some("music:liked"),
        "",
        app.view == View::Liked,
        false,
    );
    row(
        p,
        &mut y,
        24,
        Some("list-view"),
        "Recently Added",
        None,
        "recently-added",
        false,
        false,
    );
    row(
        p,
        &mut y,
        24,
        Some("list-view"),
        "Recently Played",
        None,
        "recently-played",
        false,
        false,
    );
    for list in &app.catalog.playlists {
        let on = app.view == View::Playlist(list.id.clone());
        let target = format!("music:playlist:{}", list.id);
        row(
            p,
            &mut y,
            24,
            Some("list-view"),
            &list.title,
            Some(&target),
            "",
            on,
            false,
        );
    }
    // Under the list: Add (a new playlist), and Remove and Eject, insensitive with
    // nothing removable or ejectable selected.
    let bar = Rect::new(0, bottom, r.width, SOURCE_BAR);
    p.hline(0, bar.y, r.width, LINE);
    p.region(bar, "music:toolbar:sources", "");
    p.announce("toolbar", None);
    p.border(
        Rect::new(3, bar.y + 3, 106, 34),
        Color::rgb(246, 246, 246),
        6,
        Color(0, 0, 0, 40),
    );
    tool(
        p,
        Rect::new(3, bar.y + 3, 35, 34),
        "plus",
        16,
        Some("music:compose"),
        "add",
        "Add",
        false,
    );
    tool(
        p,
        Rect::new(38, bar.y + 3, 35, 34),
        "minus",
        16,
        None,
        "remove",
        "Remove",
        false,
    );
    tool(
        p,
        Rect::new(73, bar.y + 3, 36, 34),
        "eject",
        14,
        None,
        "eject",
        "",
        false,
    );
}

/// The Artist | Album browser. Returns where the song table starts.
fn browser(app: &Music, p: &mut Painter, area: Rect, y: i32) -> i32 {
    let c = &app.catalog;
    let height = 132u32;
    let half = area.width / 2;
    let artists: Vec<&super::Artist> = {
        let mut a: Vec<&super::Artist> = c.artists.iter().collect();
        a.sort_by_key(|a| a.name.to_lowercase());
        a
    };
    let albums: Vec<&super::Album> = c
        .albums
        .iter()
        .filter(|a| app.filter_artist.as_ref().is_none_or(|f| a.artist == *f))
        .collect();
    let pane =
        |p: &mut Painter, x: i32, width: u32, title: &str, rows: Vec<(String, String, bool)>| {
            p.box_(Rect::new(x, y, width, height), Color::WHITE, 0);
            p.box_(Rect::new(x, y, width, 22), SIDE, 0);
            p.strong(x + 8, y + 3, width - 16, title, 12, INK);
            p.hline(x, y + 22, width, LINE);
            let mut ry = y + 23;
            for (label, target, on) in rows {
                if ry + 20 > y + height as i32 {
                    break;
                }
                p.button(
                    Rect::new(x, ry, width, 20),
                    if on { ORANGE } else { Color::TRANSPARENT },
                    0,
                    &target,
                    &label,
                );
                p.left(
                    x + 8,
                    ry + 2,
                    width - 16,
                    &label,
                    12,
                    if on { Color::WHITE } else { INK },
                );
                ry += 20;
            }
            p.vline(x + width as i32 - 1, y, height, LINE);
        };
    let mut rows = vec![(
        format!(
            "All {} {} ({})",
            artists.len(),
            if artists.len() == 1 {
                "artist"
            } else {
                "artists"
            },
            c.tracks.len()
        ),
        "music:filter-artist:all".to_owned(),
        app.filter_artist.is_none(),
    )];
    rows.extend(artists.iter().map(|a| {
        let n = c.tracks.iter().filter(|t| t.artist == a.id).count();
        (
            format!("{} ({n})", a.name),
            format!("music:filter-artist:{}", a.id),
            app.filter_artist.as_deref() == Some(a.id.as_str()),
        )
    }));
    pane(p, area.x, half, "Artist", rows);
    let total: usize = albums.iter().map(|a| a.tracks.len()).sum();
    let mut rows = vec![(
        format!(
            "All {} {} ({total})",
            albums.len(),
            if albums.len() == 1 { "album" } else { "albums" }
        ),
        "music:filter-album:all".to_owned(),
        app.filter_album.is_none(),
    )];
    rows.extend(albums.iter().map(|a| {
        (
            format!("{} ({})", a.title, a.tracks.len()),
            format!("music:filter-album:{}", a.id),
            app.filter_album.as_deref() == Some(a.id.as_str()),
        )
    }));
    pane(p, area.x + half as i32, area.width - half, "Album", rows);
    p.hline(area.x, y + height as i32, area.width, LINE);
    y + height as i32 + 1
}

/// The song table. Returns the status line's summary of what it lists.
#[allow(clippy::too_many_arguments)]
fn table(
    app: &Music,
    p: &mut Painter,
    env: &crate::AppEnv<'_>,
    area: Rect,
    mut y: i32,
    tracks: &[&Track],
    context: &str,
    jump: bool,
) -> String {
    let c = &app.catalog;
    let live = app.live(env.clock_us);
    let w = area.width;
    let cols: [(u32, &str); 6] = [
        (0, ""),
        (28, "Track"),
        (80, "Title"),
        (w * 40 / 100, "Genre"),
        (w * 55 / 100, "Artist"),
        (w * 75 / 100, "Album"),
    ];
    p.box_(Rect::new(area.x, y, w, 24), Color::WHITE, 0);
    for (dx, label) in cols {
        p.left(area.x + dx as i32 + 6, y + 4, 120, label, 12, INK);
    }
    p.right(area.x + w as i32 - 78, y + 4, 50, "Time", 12, INK);
    p.hline(area.x, y + 24, w, LINE);
    y += 25;
    for (i, t) in tracks.iter().enumerate() {
        let current = live
            .as_ref()
            .is_some_and(|l| l.id == t.id && (!jump || l.index == i));
        let target = if jump {
            format!("music:jump:{i}")
        } else {
            format!("music:play:{context}@{}", t.id)
        };
        art::row(
            p,
            Rect::new(area.x, y, w, 24),
            if i % 2 == 1 {
                ZEBRA
            } else {
                Color::TRANSPARENT
            },
            0,
            &target,
            &t.title,
        );
        if current {
            p.symbol(
                if live.as_ref().is_some_and(|l| l.playing) {
                    "volume"
                } else {
                    "pause"
                },
                area.x + 8,
                y + 4,
                14,
                INK,
            );
        }
        let album = c.album(&t.album);
        let number = album
            .and_then(|a| a.tracks.iter().position(|x| *x == t.id))
            .map(|n| (n + 1).to_string())
            .unwrap_or_default();
        let cells = [
            number,
            t.title.clone(),
            album.map(|a| a.genre.clone()).unwrap_or_default(),
            c.artist_name(&t.artist),
            album.map(|a| a.title.clone()).unwrap_or_default(),
        ];
        for (k, text) in cells.iter().enumerate() {
            let (dx, _) = cols[k + 1];
            let next = cols.get(k + 2).map_or(w - 90, |n| n.0);
            p.label(
                area.x + dx as i32 + 6,
                y + 4,
                (next - dx).saturating_sub(12),
                text,
                12,
                INK,
                current,
                Align::Left,
            );
        }
        p.right(
            area.x + w as i32 - 78,
            y + 4,
            50,
            &clock(t.duration_ms),
            12,
            INK,
        );
        // The row's context menu; a right click in Rhythmbox, a "…" here.
        art::icon(
            p,
            Rect::new(area.x + w as i32 - 24, y, 24, 24),
            "more",
            14,
            MUTED,
            &format!("music:menu:{}", t.id),
            &format!("More for {}", t.title),
        );
        y += 24;
    }
    summary(tracks)
}

fn search_field(app: &Music, p: &mut Painter, area: Rect, y: i32) -> i32 {
    let field = Rect::new(area.x + 8, y + 6, area.width.saturating_sub(100), 30);
    p.button(
        field,
        Color::WHITE,
        6,
        "music:search-field",
        "Search all fields",
    );
    p.border(
        field,
        Color::TRANSPARENT,
        6,
        if app.focus == super::Focus::Search {
            ORANGE
        } else {
            LINE
        },
    );
    p.symbol("search", field.x + 8, field.y + 8, 14, MUTED);
    p.left(
        field.x + 30,
        field.y + 7,
        field.width - 40,
        if app.query.is_empty() {
            "Search all fields"
        } else {
            &app.query
        },
        13,
        if app.query.is_empty() { MUTED } else { INK },
    );
    let go = Rect::new(field.x + field.width as i32 + 6, field.y, 80, 30);
    if app.query.trim().is_empty() {
        p.box_(go, Color(0, 0, 0, 8), 6);
        p.label(
            go.x,
            go.y + 7,
            go.width,
            "Search",
            13,
            MUTED,
            false,
            Align::Center,
        );
        p.disabled("Type something to search for");
    } else {
        p.button(go, BUTTON, 6, "music:search", "Search");
        p.label(
            go.x,
            go.y + 7,
            go.width,
            "Search",
            13,
            INK,
            false,
            Align::Center,
        );
    }
    y + 42
}

fn main(app: &Music, p: &mut Painter, env: &crate::AppEnv<'_>, area: Rect) -> String {
    let c = &app.catalog;
    if !app.loaded {
        p.center(
            area.x,
            area.y + 100,
            area.width,
            app.status.notice().unwrap_or("Loading…"),
            13,
            MUTED,
        );
        return String::new();
    }
    match &app.view {
        View::Radio => {
            let mut y = area.y;
            p.box_(Rect::new(area.x, y, area.width, 24), Color::WHITE, 0);
            p.left(area.x + 30, y + 4, 200, "Title", 12, INK);
            p.left(area.x + area.width as i32 / 2, y + 4, 200, "Genre", 12, INK);
            p.hline(area.x, y + 24, area.width, LINE);
            y += 25;
            let live_context = c
                .player
                .as_ref()
                .map(|p| p.context.clone())
                .unwrap_or_default();
            for (i, a) in c.artists.iter().enumerate() {
                let context = format!("station:{}", a.id);
                art::row(
                    p,
                    Rect::new(area.x, y, area.width, 24),
                    if i % 2 == 1 {
                        ZEBRA
                    } else {
                        Color::TRANSPARENT
                    },
                    0,
                    &format!("music:play:{context}"),
                    &format!("{} Radio", a.name),
                );
                if live_context == context {
                    p.symbol("volume", area.x + 8, y + 4, 14, INK);
                }
                p.left(
                    area.x + 30,
                    y + 4,
                    area.width / 2 - 40,
                    &format!("{} Radio", a.name),
                    12,
                    INK,
                );
                let genre = c
                    .albums
                    .iter()
                    .find(|al| al.artist == a.id)
                    .map(|al| al.genre.clone())
                    .unwrap_or_default();
                p.left(
                    area.x + area.width as i32 / 2,
                    y + 4,
                    area.width / 2 - 10,
                    &genre,
                    12,
                    INK,
                );
                y += 24;
            }
            format!("{} stations", c.artists.len())
        }
        View::Queue | View::NowPlaying => {
            let Some(player) = &c.player else {
                p.center(
                    area.x,
                    area.y + 60,
                    area.width,
                    "The play queue is empty.",
                    13,
                    MUTED,
                );
                return "0 songs".into();
            };
            let tracks: Vec<&Track> = player.queue.iter().filter_map(|id| c.track(id)).collect();
            table(app, p, env, area, area.y, &tracks, "", true)
        }
        View::Playlist(id) => {
            let Some(l) = c.playlist(id) else {
                return String::new();
            };
            let tracks: Vec<&Track> = l.items.iter().filter_map(|t| c.track(t)).collect();
            if tracks.is_empty() {
                p.center(
                    area.x,
                    area.y + 60,
                    area.width,
                    "This playlist is empty. Add songs from a song's menu.",
                    13,
                    MUTED,
                );
            }
            table(
                app,
                p,
                env,
                area,
                area.y,
                &tracks,
                &format!("playlist:{id}"),
                false,
            )
        }
        View::Liked => {
            let tracks = c.liked_songs();
            table(app, p, env, area, area.y, &tracks, "liked", false)
        }
        View::Search => {
            let y = search_field(app, p, area, area.y);
            let tracks: Vec<&Track> = match &app.results {
                Some(r) => r.tracks.iter().filter_map(|t| c.track(t)).collect(),
                None => vec![],
            };
            if app.results.as_ref().is_some_and(|r| r.is_empty()) {
                p.center(area.x, y + 60, area.width, "No matches.", 13, MUTED);
            }
            table(app, p, env, area, y, &tracks, "track", false)
        }
        // Music: the whole collection through the browser. Opening an album or artist from
        // a menu narrows the browser to it, which is how Rhythmbox shows one.
        view => {
            let (artist, album) = match view {
                View::Album(id) => (c.album(id).map(|a| a.artist.clone()), Some(id.clone())),
                View::Artist(id) => (Some(id.clone()), None),
                _ => (app.filter_artist.clone(), app.filter_album.clone()),
            };
            let mut y = search_field(app, p, area, area.y);
            let mut shown = app.clone();
            shown.filter_artist = artist.clone();
            shown.filter_album = album.clone();
            y = browser(&shown, p, area, y);
            let mut tracks: Vec<&Track> = c
                .tracks
                .iter()
                .filter(|t| artist.as_ref().is_none_or(|a| t.artist == *a))
                .filter(|t| album.as_ref().is_none_or(|a| t.album == *a))
                .collect();
            tracks.sort_by_key(|t| {
                let album = c.album(&t.album);
                (
                    c.artist_name(&t.artist).to_lowercase(),
                    album.map(|a| a.title.to_lowercase()).unwrap_or_default(),
                    album
                        .and_then(|a| a.tracks.iter().position(|x| *x == t.id))
                        .unwrap_or(0),
                )
            });
            table(app, p, env, area, y, &tracks, "charts", false)
        }
    }
}
