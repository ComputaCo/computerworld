//! The workbench, painted in the Dark Modern or Light Modern theme: activity bar, side
//! bar, editor group with tabs and breadcrumbs, the panel, the status bar and the
//! overlays. Geometry is computed here and nowhere else; every click target carries the
//! numbers the model needs to resolve it, so a click lands where it was painted.
use super::commands::{self, display_keys, MENUS};
use super::frame;
use super::glyphs;
use super::icons;
use super::problems::Severity;
use super::syntax::{self, Language, Span};
use super::ContextKind;
use super::{basename, Focus, PanelTab, Platform, QuickMode, Tab, TabKind, View, Workbench};
use crate::desktop_scene::{shared::Align, Painter};
use cw_scene::{text_cell, Color, Primitive, Rect};

const ACT_W: u32 = 48;
/// The status bar: 1.143's is 32 px below the panes' cards, with no edge of its own.
const STATUS_H: u32 = 32;
/// The editor's tab bar, to the breadcrumbs (1.143: 33 px, the card's top edge included).
const TABS_H: u32 = 33;
const CRUMBS_H: u32 = 22;
const ROW: u32 = 22;
const TERM_SIZE: u16 = 13;
/// What 1.143 names a Monaco editor's input when no screen reader is in use.
const EDITOR_INPUT: &str = "The editor is not accessible at this time. To enable screen reader optimized mode, use Shift+Alt+F4";
/// An icon painter: (painter, x, y, size, colour).
type Draw = fn(&mut Painter, i32, i32, u32, Color);
/// A terminal row: coloured runs, and the command decoration (success or failure).
type TermLine = (Vec<(String, Color)>, Option<bool>);

/// Editor cell: the monospace advance at this font size and VS Code's line height
/// (1.5 × the font size on macOS, 1.35 × elsewhere).
pub fn cell(size: u16, platform: Platform) -> (u32, u32) {
    let (w, h) = text_cell(size);
    let ratio = if platform == Platform::Mac { 150 } else { 135 };
    (w, (u32::from(size) * ratio).div_ceil(100).max(h))
}
pub fn terminal_cell() -> (u32, u32) {
    (text_cell(TERM_SIZE).0, text_cell(TERM_SIZE).1 + 1)
}

fn hex(v: u32) -> Color {
    Color::rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}
pub struct Pal {
    pub editor: Color,
    pub fg: Color,
    pub side: Color,
    pub activity: Color,
    pub activity_fg: Color,
    pub activity_dim: Color,
    pub border: Color,
    pub accent: Color,
    pub tab_active: Color,
    pub tab_inactive: Color,
    pub tab_fg: Color,
    pub tab_dim: Color,
    pub input: Color,
    pub input_border: Color,
    pub placeholder: Color,
    pub line_no: Color,
    pub line_no_active: Color,
    pub line_highlight: Color,
    pub selection: Color,
    pub match_other: Color,
    pub match_current: Color,
    pub list_active: Color,
    pub list_inactive: Color,
    pub widget: Color,
    pub widget_border: Color,
    pub quick: Color,
    pub desc: Color,
    pub badge: Color,
    pub badge_fg: Color,
    pub button_fg: Color,
    pub error: Color,
    pub warning: Color,
    pub menu: Color,
    pub modified: Color,
    pub added: Color,
    pub deleted: Color,
    pub untracked: Color,
    pub link: Color,
    pub caret: Color,
    pub slider: Color,
    pub bracket: Color,
    pub term_red: Color,
    pub option_on: Color,
    /// The dots and arrows of `editor.renderWhitespace`, and the minimap's ink.
    pub whitespace: Color,
    /// A breakpoint's dot, and a disabled or unverified one's.
    pub bp: Color,
    pub bp_off: Color,
    /// The line the debugger has the program stopped on.
    pub stopped: Color,
    /// The line of another frame of the call stack, when that frame is the one on show.
    pub focused_frame: Color,
}
pub fn pal(dark: bool) -> Pal {
    if dark {
        Pal {
            editor: hex(0x1F1F1F),
            fg: hex(0xCCCCCC),
            side: hex(0x181818),
            activity: hex(0x181818),
            activity_fg: hex(0xD7D7D7),
            activity_dim: hex(0x868686),
            border: hex(0x2B2B2B),
            accent: hex(0x0078D4),
            tab_active: hex(0x1F1F1F),
            tab_inactive: hex(0x181818),
            tab_fg: hex(0xFFFFFF),
            tab_dim: hex(0x9D9D9D),
            input: hex(0x313131),
            input_border: hex(0x3C3C3C),
            placeholder: hex(0x989898),
            line_no: hex(0x6E7681),
            line_no_active: hex(0xCCCCCC),
            line_highlight: hex(0x282828),
            selection: hex(0x264F78),
            match_other: Color(234, 92, 0, 85),
            match_current: hex(0x9E6A03),
            list_active: hex(0x04395E),
            list_inactive: hex(0x37373D),
            widget: hex(0x202020),
            widget_border: hex(0x313131),
            quick: hex(0x222222),
            desc: hex(0x9D9D9D),
            badge: hex(0x616161),
            badge_fg: hex(0xF8F8F8),
            button_fg: hex(0xFFFFFF),
            error: hex(0xF14C4C),
            warning: hex(0xCCA700),
            menu: hex(0x1F1F1F),
            modified: hex(0xE2C08D),
            added: hex(0x81B88B),
            deleted: hex(0xC74E39),
            untracked: hex(0x73C991),
            link: hex(0x2AAAFF),
            caret: hex(0xAEAFAD),
            slider: Color(121, 121, 121, 102),
            bracket: hex(0x888888),
            term_red: hex(0xF14C4C),
            option_on: Color(36, 137, 219, 130),
            whitespace: hex(0x404040),
            bp: hex(0xE51400),
            bp_off: hex(0x848484),
            stopped: Color(255, 213, 0, 45),
            focused_frame: Color(122, 189, 122, 70),
        }
    } else {
        Pal {
            editor: hex(0xFFFFFF),
            fg: hex(0x3B3B3B),
            side: hex(0xF8F8F8),
            activity: hex(0xF8F8F8),
            activity_fg: hex(0x1F1F1F),
            activity_dim: hex(0x616161),
            border: hex(0xE5E5E5),
            accent: hex(0x005FB8),
            tab_active: hex(0xFFFFFF),
            tab_inactive: hex(0xF8F8F8),
            tab_fg: hex(0x3B3B3B),
            tab_dim: hex(0x616161),
            input: hex(0xFFFFFF),
            input_border: hex(0xCECECE),
            placeholder: hex(0x767676),
            line_no: hex(0x6E7681),
            line_no_active: hex(0x171184),
            line_highlight: hex(0xEEEEEE),
            selection: hex(0xADD6FF),
            match_other: Color(234, 92, 0, 85),
            match_current: hex(0xA8AC94),
            list_active: hex(0xE8E8E8),
            list_inactive: hex(0xE4E6F1),
            widget: hex(0xF8F8F8),
            widget_border: hex(0xE5E5E5),
            quick: hex(0xF8F8F8),
            desc: hex(0x616161),
            badge: hex(0xCCCCCC),
            badge_fg: hex(0x3B3B3B),
            button_fg: hex(0xFFFFFF),
            error: hex(0xE51400),
            warning: hex(0xBF8803),
            menu: hex(0xFFFFFF),
            modified: hex(0x895503),
            added: hex(0x587C0C),
            deleted: hex(0xAD0707),
            untracked: hex(0x007100),
            link: hex(0x0066BF),
            caret: hex(0x000000),
            slider: Color(100, 100, 100, 102),
            bracket: hex(0xB9B9B9),
            term_red: hex(0xCD3131),
            option_on: hex(0xBED6ED),
            whitespace: hex(0xC8C8C8),
            bp: hex(0xE51400),
            bp_off: hex(0x848484),
            stopped: Color(255, 213, 0, 60),
            focused_frame: Color(122, 189, 122, 80),
        }
    }
}

/// Display columns `text` occupies, with tabs running on to the next tab stop, which is
/// how an editor lays a line out: `\tx` is one tab stop then an `x`, not two characters.
pub fn columns(text: &str, tab: usize) -> usize {
    let tab = tab.max(1);
    let mut col = 0;
    for (i, part) in text.split('\t').enumerate() {
        if i > 0 {
            col = col + tab - col % tab;
        }
        col += cells(part);
    }
    col
}
/// The columns one character takes: two for a wide one, none for a combining mark.
fn char_cells(c: char) -> usize {
    cells(c.encode_utf8(&mut [0u8; 4]))
}
/// The byte offset in `text` at display column `col`, rounded to the nearer character
/// boundary: the inverse of `columns`, for turning a click into a caret.
pub fn byte_at_column(text: &str, col: usize, tab: usize) -> usize {
    let tab = tab.max(1);
    let mut at = 0;
    for (i, c) in text.char_indices() {
        let next = if c == '\t' {
            at + tab - at % tab
        } else {
            at + char_cells(c)
        };
        if col < next {
            // Past the middle of a wide tab or character, the caret belongs after it.
            return if col * 2 >= at + next {
                i + c.len_utf8()
            } else {
                i
            };
        }
        at = next;
    }
    text.len()
}
/// `text` with its tabs expanded to spaces, for painting one row.
fn expand_tabs(text: &str, start_col: usize, tab: usize) -> String {
    let tab = tab.max(1);
    let mut out = String::new();
    let mut col = start_col;
    for c in text.chars() {
        if c == '\t' {
            let stop = col + tab - col % tab;
            out.extend(std::iter::repeat_n(' ', stop - col));
            col = stop;
        } else {
            out.push(c);
            col += char_cells(c);
        }
    }
    out
}
fn label(p: &mut Painter, x: i32, y: i32, w: u32, text: &str, size: u16, c: Color) -> u32 {
    if w == 0 {
        return 0;
    }
    p.label(x, y, w, text, size, c, false, Align::Left)
}
fn bold(p: &mut Painter, x: i32, y: i32, w: u32, text: &str, size: u16, c: Color) -> u32 {
    if w == 0 {
        return 0;
    }
    p.label(x, y, w, text, size, c, true, Align::Left)
}
fn cells(text: &str) -> usize {
    cw_scene::text::terminal::columns(text)
}
fn mono(p: &mut Painter, x: i32, y: i32, text: &str, size: u16, c: Color) {
    if text.is_empty() {
        return;
    }
    let (cw, ch) = text_cell(size);
    // Cells, not characters: wide characters take two (see `cw_scene::text::terminal`).
    p.node(
        Rect::new(x, y, cw * cells(text) as u32 + 2, ch + 2),
        Primitive::Text {
            text: text.into(),
            size,
            color: c,
        },
        None,
    );
}
// ----- what the workbench exposes ---------------------------------------------------
//
// VS Code is a page in Chromium, and what it exposes to assistive technology is its DOM:
// tab lists of tabs, trees of tree items, tool bars, headings, menu items. The painted
// regions below say the same, by role and name, so a comparison with real VS Code pairs
// control with control. A container or heading the page exposes but does not act on gets a
// region of its own (`code:ax:<key>`, a click on which does nothing), painted before the
// controls inside it so they keep their hit tests. What the page draws without exposing (the
// editor's text, which Monaco keeps out of the tree unless a screen reader is on; the
// terminal's rows; icon glyphs) is presentational: it still takes clicks, by the same
// interaction ids, but is not announced.

/// Give the region just painted the role Chromium exposes for it, and its states.
fn announce(p: &mut Painter, role: &str, selected: Option<bool>, expanded: Option<bool>) {
    if let Some(n) = p.scene.nodes.last_mut() {
        if let Some(s) = &mut n.semantic {
            s.role = role.into();
        }
        if selected.is_some() || expanded.is_some() {
            let st = n.state.unwrap_or_default();
            n.state = Some(cw_scene::NodeState {
                selected: selected.or(st.selected),
                expanded: expanded.or(st.expanded),
                ..st
            });
        }
    }
}
/// A check box just painted that is not checked, as the page says of it.
fn unchecked(p: &mut Painter) {
    if let Some(n) = p.scene.nodes.last_mut() {
        n.state = Some(cw_scene::NodeState {
            checked: Some(false),
            ..n.state.unwrap_or_default()
        });
    }
}
/// Announce the region just painted as insensitive, as the page marks a disabled control.
fn insensitive(p: &mut Painter) {
    if let Some(s) = p.scene.nodes.last_mut().and_then(|n| n.semantic.as_mut()) {
        s.disabled = true;
    }
}
/// A container or heading the page exposes without acting on it: a tool bar, a tab list, a
/// view's heading. Paint it before what it holds.
fn exposed(p: &mut Painter, r: Rect, key: &str, role: &str, name: &str) {
    p.region(r, &format!("code:ax:{key}"), name);
    announce(p, role, None, None);
}
/// A control the page exposes with a name of its own, which does nothing here: the title
/// bar's Customize Layout, a view's "Views and More Actions".
fn exposed_button(p: &mut Painter, r: Rect, key: &str, name: &str) {
    p.region(r, &format!("code:ax:{key}"), name);
    // A button that opens a menu says it is collapsed, as the page's menu buttons do.
    if matches!(
        name,
        "More Actions" | "Views and More Actions" | "Launch Profile"
    ) {
        announce(p, "button", None, Some(false));
    }
}
/// A label the page exposes (a span of text), with the bounds of its text.
fn exposed_label(p: &mut Painter, r: Rect, text: &str) {
    p.node(r, Primitive::Region, None);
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
/// Leave everything painted since `mark` out of the accessibility tree, interactive or not:
/// it keeps its interaction ids and takes clicks, as the page's undecorated canvas does.
fn presentational_since(p: &mut Painter, mark: usize) {
    for n in &mut p.scene.nodes[mark..] {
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
}
/// The node just painted as presentational (a glyph, a painted caption the page does not
/// expose).
fn presentational(p: &mut Painter) {
    let mark = p.scene.nodes.len().saturating_sub(1);
    presentational_since(p, mark);
}
/// A painted text the page exposes as a label: its glyphs, then a label over them.
#[allow(clippy::too_many_arguments)]
fn text_label(p: &mut Painter, x: i32, y: i32, w: u32, text: &str, size: u16, c: Color) -> u32 {
    let tw = label(p, x, y, w, text, size, c);
    presentational(p);
    exposed_label(p, Rect::new(x, y + 2, tw.max(1), u32::from(size) + 2), text);
    tw
}

/// A control the model refuses right now: drawn, and announced disabled with why.
fn inert(p: &mut Painter, r: Rect, why: &str) {
    p.box_(r, Color::TRANSPARENT, 0);
    p.disabled(why);
}
fn icon_button(p: &mut Painter, r: Rect, target: &str, label: &str, enabled: Result<(), &str>) {
    match enabled {
        Ok(()) => p.region(r, target, label),
        Err(why) => inert(p, r, &format!("{label}: {why}")),
    }
}
fn badge(p: &mut Painter, pal: &Pal, x: i32, y: i32, n: usize, bg: Color, fg: Color) -> u32 {
    let text = if n > 999 {
        "999+".to_owned()
    } else {
        n.to_string()
    };
    let w = (p.measure(&text, 11, false) + 10).max(18);
    p.box_(Rect::new(x, y, w, 18), bg, 9);
    p.label(x, y + 1, w, &text, 11, fg, false, Align::Center);
    let _ = pal;
    w
}
fn button(p: &mut Painter, pal: &Pal, r: Rect, text: &str, target: &str) {
    p.button(r, pal.accent, 2, target, text);
    p.label(
        r.x,
        r.y + (r.height as i32 - 18) / 2 + 1,
        r.width,
        text,
        13,
        pal.button_fg,
        false,
        Align::Center,
    );
}
#[allow(clippy::too_many_arguments)]
fn input_box(
    p: &mut Painter,
    pal: &Pal,
    r: Rect,
    value: &str,
    placeholder: &str,
    focused: bool,
    target: &str,
    label_text: &str,
) {
    p.border(
        r,
        pal.input,
        2,
        if focused {
            pal.accent
        } else {
            pal.input_border
        },
    );
    p.region(r, target, label_text);
    let (text, color) = if value.is_empty() {
        (placeholder, pal.placeholder)
    } else {
        (value, pal.fg)
    };
    let shown = label(
        p,
        r.x + 6,
        r.y + (r.height as i32 - 18) / 2 + 1,
        r.width.saturating_sub(12),
        text,
        13,
        color,
    );
    if focused {
        let x = if value.is_empty() {
            r.x + 6
        } else {
            r.x + 6 + shown as i32
        };
        p.box_(
            Rect::new(
                x.min(r.x + r.width as i32 - 4),
                r.y + 4,
                1,
                r.height.saturating_sub(8),
            ),
            pal.fg,
            0,
        );
    }
}
fn toggle(p: &mut Painter, pal: &Pal, r: Rect, text: &str, on: bool, target: &str, name: &str) {
    if on {
        p.border(r, pal.option_on, 3, pal.accent);
    }
    p.button(r, Color::TRANSPARENT, 3, target, name);
    p.label(r.x, r.y + 2, r.width, text, 11, pal.fg, on, Align::Center);
}
fn zigzag(p: &mut Painter, x0: i32, x1: i32, y: i32, c: Color) {
    let mut pts = vec![];
    let mut x = x0;
    let mut up = false;
    while x <= x1 {
        pts.push((x, if up { y - 2 } else { y }));
        up = !up;
        x += 2;
    }
    if pts.len() > 1 {
        p.line(pts, c, 1);
    }
}

/// 1.143 sets the side bar, the editor and the panel on cards: rounded edges a pixel wide
/// over the window's background, 4 px apart, the editor's 4 px in from the window's right;
/// `bottom` is the row of their lower edges, the status bar's first.
fn cards(p: &mut Painter, pal: &Pal, side_w: u32, area: Rect, panel_h: u32, bottom: u32, w: u32) {
    // The cards' edges, #252526 on the window's #181818 (measured on 1.143).
    let edge = if pal.side == hex(0x181818) {
        hex(0x252526)
    } else {
        pal.border
    };
    let back = pal.side;
    if side_w > 0 {
        // The side bar's card ends 4 px short of the editor's.
        let right = ACT_W as i32 + side_w as i32 - 4;
        p.box_(Rect::new(right + 1, 0, 4, bottom), back, 0);
        p.border(
            Rect::new(
                ACT_W as i32 - 2,
                0,
                (right - ACT_W as i32 + 3) as u32,
                bottom,
            ),
            Color::TRANSPARENT,
            6,
            edge,
        );
    }
    // The editor's card stops 4 px short of the window's right edge.
    let right = w as i32 - 4;
    p.box_(Rect::new(right + 1, 0, 3, bottom), back, 0);
    let editor_h = if panel_h > 0 { area.height } else { bottom };
    let editor = Rect::new(area.x, 0, (right + 1 - area.x) as u32, editor_h);
    p.border(editor, Color::TRANSPARENT, 6, edge);
    if panel_h > 0 {
        // The panel's card, 4 px below the editor's.
        let top = area.height as i32 + 4;
        p.border(
            Rect::new(
                area.x,
                top,
                (right + 1 - area.x) as u32,
                bottom.saturating_sub(top as u32),
            ),
            Color::TRANSPARENT,
            6,
            edge,
        );
    }
}

/// The panel's height in a workbench body this tall.
fn panel_height(body_h: u32) -> u32 {
    (body_h * 3675 / 10000)
        .clamp(120, 340)
        .min(body_h.saturating_sub(120))
}

pub fn render(app: &Workbench, p: &mut Painter, env: &crate::AppEnv<'_>) {
    super::frame::in_page_font(p, app.platform == Platform::Linux, |p| {
        render_page(app, p, env)
    });
}

fn render_page(app: &Workbench, p: &mut Painter, env: &crate::AppEnv<'_>) {
    let (w, h) = (env.width, env.height);
    let pal = pal(app.settings.dark);
    p.scene.background = pal.editor;
    let status_y = h.saturating_sub(STATUS_H) as i32;
    let body_h = h.saturating_sub(STATUS_H);
    // Activity bar.
    p.box_(Rect::new(0, 0, ACT_W, body_h), pal.activity, 0);
    activity(app, p, &pal, body_h);
    // VS Code 1.143's side bar in a 969 px window is 245 px wide.
    let side_w = if app.sidebar && w >= 420 {
        (w * 253 / 1000).clamp(170, 300)
    } else {
        0
    };
    if side_w > 0 {
        let r = Rect::new(ACT_W as i32, 0, side_w, body_h);
        p.box_(r, pal.side, 0);
        sidebar(app, p, &pal, r);
    }
    let mx = ACT_W as i32 + side_w as i32 + i32::from(side_w > 0);
    let mw = w.saturating_sub(mx as u32);
    let panel_h = if app.panel_open {
        panel_height(body_h)
    } else {
        0
    };
    let area = Rect::new(mx, 0, mw, body_h.saturating_sub(panel_h));
    // One group, or several side by side and stacked: the layout says where each goes.
    for (g, (gx, gy, gw, gh)) in app.group_rects((area.x, area.y, area.width, area.height)) {
        editor_group(app, p, &pal, Rect::new(gx, gy, gw, gh), g);
    }
    // A session floats its toolbar over the editors, as VS Code does.
    debug_toolbar(app, p, &pal, area);
    if panel_h > 0 {
        let r = Rect::new(mx, area.height as i32, mw, panel_h);
        panel(app, p, &pal, r);
    }
    hover_plate(app, p, &pal, env);
    status_bar(app, p, &pal, Rect::new(0, status_y, w, STATUS_H));
    // Over the status bar's top row, which holds the cards' lower edges.
    cards(p, &pal, side_w, area, panel_h, body_h + 1, w);
    if let Some(notice) = &app.notice {
        let nw = 380.min(w.saturating_sub(20));
        let r = Rect::new(w as i32 - nw as i32 - 10, status_y - 70, nw, 60);
        p.drop_shadow(r, 4, 8, 90, 2);
        p.border(r, pal.menu, 4, pal.border);
        icons::glyph(p, "info", r.x + 12, r.y + 12, 16, pal.link);
        p.paragraph(
            r.x + 38,
            r.y + 10,
            nw.saturating_sub(74),
            notice,
            13,
            pal.fg,
        );
        let close = Rect::new(r.x + nw as i32 - 30, r.y + 8, 22, 22);
        icons::glyph(p, "close", close.x + 5, close.y + 5, 12, pal.fg);
        p.region(close, "code:notice-close", "Clear Notification");
    }
    if let Some(menu) = &app.menu {
        menu_overlay(app, p, &pal, menu, w, h);
    }
    if app.quick.is_some() {
        quick_overlay(app, p, &pal, w, h);
    }
    if let Some(dialog) = &app.dialog {
        dialog_box(p, &pal, dialog, w, h);
    }
}

/// A dialog in the window, as VS Code 1.143 draws its own (`window.dialogStyle: custom`)
/// and exposes it: no window of its own, its message and detail as labels, a Close Dialog
/// button in a tool bar at the top right, and its buttons along the foot with the default
/// at the right, the others to its left in their order.
fn dialog_box(p: &mut Painter, pal: &Pal, dialog: &super::Dialog, w: u32, h: u32) {
    p.box_(Rect::new(0, 0, w, h), Color(0, 0, 0, 76), 0);
    let dw = 420.min(w.saturating_sub(20));
    let text_w = dw.saturating_sub(70);
    let lines = (p.measure(&dialog.detail, 13, false) / text_w.max(1))
        + 1
        + dialog.detail.matches('\n').count() as u32;
    let dh = 124 + lines * 18;
    let r = Rect::new(
        (w as i32 - dw as i32) / 2,
        (h as i32 - dh as i32) * 47 / 100,
        dw,
        dh,
    );
    p.drop_shadow(r, 6, 16, 120, 4);
    p.border(r, pal.menu, 6, pal.widget_border);
    let close = Rect::new(r.x + dw as i32 - 32, r.y + 8, 23, 22);
    exposed(p, close, "dialog-close-bar", "toolbar", "");
    icons::glyph(p, "close", close.x + 5, close.y + 5, 12, pal.fg);
    p.region(close, "code:dialog:close", "Close Dialog");
    icons::warning(p, r.x + 14, r.y + 22, 20, pal.warning);
    bold(p, r.x + 44, r.y + 22, text_w, &dialog.message, 13, pal.fg);
    let mark = p.scene.nodes.len();
    let dh_text = p.paragraph(r.x + 44, r.y + 58, text_w, &dialog.detail, 13, pal.desc);
    presentational_since(p, mark);
    if !dialog.detail.is_empty() {
        exposed_label(
            p,
            Rect::new(r.x + 44, r.y + 60, text_w, dh_text.max(15)),
            &dialog.detail,
        );
    }
    let mut x = r.x + dw as i32 - 9;
    for (i, (text, _)) in dialog.buttons.iter().enumerate() {
        let bw = p.measure(text, 13, false) + 22;
        x -= bw as i32;
        let b = Rect::new(x, r.y + dh as i32 - 40, bw, 26);
        if i == 0 {
            button(p, pal, b, text, &format!("code:dialog:{i}"));
        } else {
            p.button(b, Color::TRANSPARENT, 2, &format!("code:dialog:{i}"), text);
            p.border(b, Color::TRANSPARENT, 2, pal.input_border);
            p.label(b.x, b.y + 4, bw, text, 13, pal.fg, false, Align::Center);
        }
        x -= 7;
    }
}

fn activity(app: &Workbench, p: &mut Painter, pal: &Pal, body_h: u32) {
    const TAB: u32 = 36;
    const STEP: i32 = 44;
    let (x, top) = (7, 4);
    exposed(
        p,
        Rect::new(x, top, TAB, (STEP * 4) as u32 + TAB),
        "activity",
        "tablist",
        "Active View Switcher",
    );
    let unsaved = app.tabs.iter().filter(|t| t.dirty()).count();
    let pending = app.scm.changes.len() + app.scm.staged.len();
    for (i, (view, name, label_text)) in [
        (Some(View::Explorer), "explorer", "Explorer (Ctrl+Shift+E)"),
        (Some(View::Search), "search", "Search (Ctrl+Shift+F)"),
        (Some(View::Scm), "scm", "Source Control (Ctrl+Shift+G)"),
        (Some(View::Run), "run", "Run and Debug (Ctrl+Shift+D)"),
        (None, "extensions", "Extensions (Ctrl+Shift+X)"),
    ]
    .into_iter()
    .enumerate()
    {
        let y = top + i as i32 * STEP;
        let on = view.is_some_and(|v| app.sidebar && app.view == v);
        let c = if on {
            pal.activity_fg
        } else {
            pal.activity_dim
        };
        // 1.143 marks the view on show with a rounded plate behind its icon.
        if on {
            p.box_(Rect::new(x + 2, y + 2, 32, 32), Color(255, 255, 255, 32), 5);
        }
        let (x0, y0) = (x + 6, y + 6);
        match view {
            Some(View::Explorer) => icons::files(p, x0, y0, 24, c),
            Some(View::Search) => icons::glyph(p, "search-large", x0, y0, 24, c),
            Some(View::Scm) => icons::scm(p, x0, y0, 24, c),
            Some(View::Run) => icons::debug(p, x0, y0, 24, c),
            None => icons::extensions(p, x0, y0, 24, c),
        }
        let count = match view {
            Some(View::Explorer) => unsaved,
            Some(View::Scm) => pending,
            _ => 0,
        };
        let full = match view {
            Some(View::Explorer) if count > 0 => format!(
                "{label_text} - {count} unsaved file{}",
                if count == 1 { "" } else { "s" }
            ),
            // Selected with changes pending, Chromium names it twice (its label and its
            // badge's description, measured on 1.143).
            Some(View::Scm) if count > 0 && on => {
                let one = format!("{label_text} - {count} pending changes");
                format!("{one} {one}")
            }
            Some(View::Scm) if count > 0 => format!("{label_text} - {count} pending changes"),
            _ => label_text.to_owned(),
        };
        let hit = Rect::new(x, y, TAB, TAB);
        match view {
            Some(_) => p.region(hit, &format!("code:activity:{name}"), &full),
            None => exposed_button(p, hit, name, &full),
        }
        announce(p, "tab", Some(on), Some(on));
        if count > 0 {
            let text = count.to_string();
            let bw = (p.measure(&text, 9, false) + 8).max(16);
            let bx = x + 31 - bw as i32 / 2;
            p.box_(Rect::new(bx, y + 18, bw, 16), pal.accent, 8);
            p.label(bx, y + 19, bw, &text, 9, Color::WHITE, false, Align::Center);
            presentational(p);
            exposed_label(p, Rect::new(x + 22, y + 21, 6, 10), &text);
        }
    }
    let foot = body_h as i32 - 83;
    exposed(
        p,
        Rect::new(x, foot, TAB, 80),
        "manage",
        "toolbar",
        "Manage",
    );
    icons::glyph(p, "person", x + 6, foot + 6, 24, pal.activity_dim);
    exposed_button(p, Rect::new(x, foot, TAB, TAB), "accounts", "Accounts");
    let gear = Rect::new(x, foot + STEP, TAB, TAB);
    icons::glyph(
        p,
        "gear",
        x + 6,
        gear.y + 6,
        24,
        if app.menu.as_deref() == Some("manage") {
            pal.activity_fg
        } else {
            pal.activity_dim
        },
    );
    p.region(gear, "code:menu:manage", "Manage");
}

/// A view's title as VS Code 1.143 exposes it: a heading with its label, and the view's
/// tool bar ("Explorer actions") at the right holding "Views and More Actions".
fn section_title(p: &mut Painter, pal: &Pal, r: Rect, title: &str) {
    let right = r.x + r.width as i32;
    let key = title.to_lowercase().replace(' ', "-");
    exposed(
        p,
        Rect::new(r.x + 11, r.y + 1, 147.min(r.width.saturating_sub(98)), 32),
        &format!("{key}-heading"),
        "heading",
        title,
    );
    // The view's title, in 1.143's 12 px bold.
    let tw = bold(
        p,
        r.x + 11,
        r.y + 8,
        r.width.saturating_sub(100),
        title,
        12,
        pal.fg,
    );
    presentational(p);
    exposed_label(p, Rect::new(r.x + 11, r.y + 9, tw.max(1), 14), title);
    exposed(
        p,
        Rect::new(right - 83, r.y + 1, 75, 32),
        &format!("{key}-actions"),
        "toolbar",
        &format!("{title} actions"),
    );
    let more = Rect::new(right - 31, r.y + 6, 23, 22);
    icons::glyph(p, "ellipsis", more.x + 3, more.y + 3, 16, pal.fg);
    exposed_button(p, more, &format!("{key}-more"), "Views and More Actions");
}

fn sidebar(app: &Workbench, p: &mut Painter, pal: &Pal, r: Rect) {
    match app.view {
        View::Explorer => explorer(app, p, pal, r),
        View::Search => search_view(app, p, pal, r),
        View::Scm => scm_view(app, p, pal, r),
        View::Run => run_view(app, p, pal, r),
    }
}

fn no_folder(app: &Workbench, p: &mut Painter, pal: &Pal, r: Rect, y: i32) {
    let h = p.paragraph(
        r.x + 20,
        y,
        r.width.saturating_sub(40),
        "You have not yet opened a folder.",
        13,
        pal.fg,
    );
    button(
        p,
        pal,
        Rect::new(r.x + 20, y + h as i32 + 12, r.width.saturating_sub(40), 28),
        "Open Folder",
        "code:cmd:workbench.action.files.openFolder",
    );
    let _ = app;
}

fn explorer(app: &Workbench, p: &mut Painter, pal: &Pal, r: Rect) {
    section_title(p, pal, r, "Explorer");
    let Some(folder) = app.workspace() else {
        bold(
            p,
            r.x + 8,
            r.y + 40,
            r.width.saturating_sub(16),
            "NO FOLDER OPENED",
            11,
            pal.fg,
        );
        no_folder(app, p, pal, r, r.y + 66);
        return;
    };
    // The folder's section header, with the Explorer's own title actions, as 1.143 exposes
    // it: a section button and a heading named "Explorer Section: <folder>", the folder's
    // name as a label, and the actions as a "<folder> actions" tool bar.
    let hy = r.y + 37;
    let name = basename(folder);
    let section = format!("Explorer Section: {name}");
    exposed(
        p,
        Rect::new(r.x + 4, r.y + 33, r.width.saturating_sub(13), 28),
        "explorer-section",
        "button",
        &section,
    );
    announce(p, "button", None, Some(true));
    icons::glyph(p, "chevron-down", r.x + 9, hy + 2, 14, pal.fg);
    let nw = p.measure(name, 11, true) + 2;
    exposed(
        p,
        Rect::new(r.x + 28, r.y + 33, nw, 28),
        "explorer-section-heading",
        "heading",
        &section,
    );
    bold(
        p,
        r.x + 28,
        hy + 1,
        r.width.saturating_sub(120),
        name,
        11,
        pal.fg,
    );
    presentational(p);
    exposed_label(p, Rect::new(r.x + 28, r.y + 40, nw, 14), name);
    exposed(
        p,
        Rect::new(r.x + r.width as i32 - 106, hy, 97, 20),
        "explorer-folder-actions",
        "toolbar",
        &format!("{name} actions"),
    );
    let actions: [(&str, &str, Draw); 4] = [
        ("explorer.newFile", "New File...", icons::new_file),
        ("explorer.newFolder", "New Folder...", icons::new_folder),
        (
            "workbench.files.action.refreshFilesExplorer",
            "Refresh Explorer",
            |p, x, y, s, c| icons::glyph(p, "reload", x, y, s, c),
        ),
        (
            "workbench.files.action.collapseExplorerFolders",
            "Collapse Folders in Explorer",
            icons::collapse,
        ),
    ];
    for (i, (id, name, draw)) in actions.into_iter().enumerate() {
        let b = Rect::new(r.x + r.width as i32 - 106 + i as i32 * 24, hy, 21, 20);
        draw(p, b.x + 2, b.y + 2, 16, pal.fg);
        icon_button(p, b, &format!("code:cmd:{id}"), name, app.enabled(id));
    }
    // The Outline and Timeline sections, collapsed, at the foot of the side bar.
    let foot = r.y + r.height as i32 - 61;
    for (i, title) in ["Outline", "Timeline"].into_iter().enumerate() {
        let y = foot + i as i32 * 28;
        p.hline(r.x, y, r.width, pal.border);
        exposed(
            p,
            Rect::new(r.x + 4, y, r.width.saturating_sub(13), 28),
            &format!("{}-section", title.to_lowercase()),
            "button",
            &format!("{title} Section"),
        );
        announce(p, "button", None, Some(false));
        icons::glyph(p, "chevron-right", r.x + 9, y + 7, 14, pal.fg);
        let tw = p.measure(title, 12, true) + 2;
        exposed(
            p,
            Rect::new(r.x + 28, y, tw, 28),
            &format!("{}-heading", title.to_lowercase()),
            "heading",
            title,
        );
        bold(p, r.x + 28, y + 6, tw + 4, title, 12, pal.fg);
        presentational(p);
        exposed_label(p, Rect::new(r.x + 28, y + 7, tw, 14), title);
    }
    let top = r.y + 61;
    let tree_h = (foot - top).max(1) as u32;
    p.region(
        Rect::new(r.x + 4, top, r.width.saturating_sub(13), tree_h),
        "code:explorer",
        "Files Explorer",
    );
    announce(p, "tree", None, None);
    let mut rows = app.tree_rows();
    // The inline name box sits where the new entry will appear.
    let inline_at = app.inline.as_ref().map(|i| match &i.from {
        Some(from) => rows.iter().position(|row| &row.0 == from).unwrap_or(0),
        None if i.parent.is_empty() => 0,
        None => rows
            .iter()
            .position(|row| row.0 == i.parent)
            .map_or(0, |p| p + 1),
    });
    let changed = |rel: &str| {
        app.scm
            .changes
            .iter()
            .chain(&app.scm.staged)
            .find(|(_, p)| p == rel)
            .map(|(s, _)| *s)
    };
    // The tree scrolls under its header; rows out of view are counted, not painted.
    let pane = p.pane("explorer", Rect::new(r.x, top, r.width, tree_h));
    let mut y = pane.top();
    let mut index = 0;
    // Where the context menu hangs from, once the row it belongs to has been painted.
    let mut anchor = (r.x + 40, top + ROW as i32);
    rows.truncate(2000);
    let mut i = 0;
    while i <= rows.len() {
        if let (Some(at), Some(inline)) = (inline_at, &app.inline) {
            if at == index && (inline.from.is_none() || i < rows.len()) {
                let depth = if inline.parent.is_empty() {
                    0
                } else {
                    inline.parent.matches('/').count() + 1
                };
                let x = r.x + 8 + depth as i32 * 8 + 16;
                let bx = Rect::new(
                    x,
                    y + 1,
                    (r.x + r.width as i32 - x - 6).max(40) as u32,
                    ROW - 2,
                );
                // The new entry's row, named by the folder it goes in, and its name box.
                let folder = app.abs(&inline.parent);
                let shown = match folder.strip_prefix(app.home.trim_end_matches('/')) {
                    Some(rest) if !app.home.is_empty() => format!("~{rest}/"),
                    _ => format!("{folder}/"),
                };
                exposed(
                    p,
                    Rect::new(r.x + 4, y, r.width.saturating_sub(13), ROW),
                    "explorer-inline-row",
                    "treeitem",
                    &shown,
                );
                let what = match inline.kind {
                    super::InlineKind::NewFolder => "folder",
                    _ => "file",
                };
                let mark = p.scene.nodes.len();
                input_box(
                    p,
                    pal,
                    bx,
                    &inline.value,
                    "",
                    app.focus == super::Focus::Inline,
                    "code:inline",
                    &format!("Type {what} name. Press Enter to confirm or Escape to cancel."),
                );
                for n in &mut p.scene.nodes[mark..] {
                    match (&n.interaction, &mut n.semantic) {
                        (Some(_), Some(s)) => s.role = "textbox".into(),
                        _ => {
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
                y += ROW as i32;
                index += 1;
                if inline.from.is_some() {
                    i += 1;
                    continue;
                }
            }
        }
        let Some((rel, depth, dir)) = rows.get(i).cloned() else {
            break;
        };
        if !pane.shows(y, ROW) {
            y += ROW as i32;
            index += 1;
            i += 1;
            continue;
        }
        let row = Rect::new(r.x, y, r.width, ROW);
        let selected = app.selected.as_deref() == Some(rel.as_str());
        let open = app.active_tab().and_then(|t| app.rel(&t.path)).as_deref() == Some(rel.as_str());
        if selected {
            let focused = app.focus == super::Focus::Explorer;
            p.box_(
                row,
                if focused {
                    pal.list_active
                } else {
                    pal.list_inactive
                },
                0,
            );
            if focused {
                p.border(row, Color::TRANSPARENT, 0, pal.accent);
            }
        } else if open {
            p.box_(row, pal.list_inactive, 0);
        }
        let x = r.x + 8 + depth as i32 * 8;
        let name = basename(&rel);
        let status = changed(&rel);
        let color = match status {
            Some('M') => pal.modified,
            Some('A') => pal.added,
            Some('U') => pal.untracked,
            Some('D') => pal.deleted,
            _ => pal.fg,
        };
        if dir {
            let chevron = if app.expanded.contains(&rel) {
                "chevron-down"
            } else {
                "chevron-right"
            };
            icons::glyph(p, chevron, x, y + 4, 14, pal.fg);
        } else {
            let (glyph, c) = glyphs::file_glyph(Language::from_path(name), name);
            let gw = p.measure(glyph, 10, true);
            p.label(
                x + 16 + (16 - gw as i32) / 2,
                y + 4,
                18,
                glyph,
                10,
                c,
                true,
                Align::Left,
            );
            // A file icon is a picture (an icon font's glyph on the page).
            presentational(p);
        }
        let tx = x + if dir { 18 } else { 36 };
        let room = (r.x + r.width as i32 - tx - 30).max(0) as u32;
        label(p, tx, y + 3, room, name, 13, color);
        if let Some(s) = status.filter(|_| !dir) {
            label(
                p,
                r.x + r.width as i32 - 27,
                y + 3,
                14,
                &s.to_string(),
                12,
                color,
            );
        }
        let item = Rect::new(r.x + 4, y, r.width.saturating_sub(13), ROW);
        p.region(item, &format!("code:tree:{rel}"), name);
        announce(
            p,
            "treeitem",
            Some(selected),
            dir.then(|| app.expanded.contains(&rel)),
        );
        if selected {
            anchor = (row.x + 40, row.y + ROW as i32);
        }
        y += ROW as i32;
        index += 1;
        i += 1;
    }
    if app.truncated {
        label(
            p,
            r.x + 20,
            y + 4,
            r.width.saturating_sub(28),
            "Only the first 4000 entries are shown.",
            12,
            pal.desc,
        );
        y += ROW as i32;
    }
    let extent = (y - pane.top()) as u32 + ROW;
    p.end_pane(pane, Some(extent));
    // Outside the pane, so the menu is not clipped to the tree it came from.
    if app.context == Some(ContextKind::Explorer) {
        context_menu(app, p, pal, ContextKind::Explorer, anchor.0, anchor.1);
    }
}

fn search_view(app: &Workbench, p: &mut Painter, pal: &Pal, r: Rect) {
    section_title(p, pal, r, "Search");
    let s = &app.search;
    for (i, (target, name, draw)) in [
        ("code:search:clear", "Clear Search Results", 0),
        ("code:search:collapse", "Collapse All", 1),
    ]
    .into_iter()
    .enumerate()
    {
        let b = Rect::new(r.x + r.width as i32 - 52 + i as i32 * 24, r.y + 7, 22, 22);
        if draw == 0 {
            icons::glyph(p, "close", b.x + 5, b.y + 5, 12, pal.fg);
        } else {
            icons::collapse(p, b.x + 3, b.y + 3, 16, pal.fg);
        }
        if s.query.is_empty() && s.results.is_empty() {
            inert(p, b, &format!("{name}: there are no results"));
        } else {
            p.region(b, target, name);
        }
    }
    let x = r.x + 22;
    let iw = r.width.saturating_sub(30);
    let chev = Rect::new(r.x + 4, r.y + 38, 16, if s.show_replace { 56 } else { 26 });
    icons::glyph(
        p,
        if s.show_replace {
            "chevron-down"
        } else {
            "chevron-right"
        },
        chev.x,
        chev.y + 5,
        14,
        pal.fg,
    );
    p.region(chev, "code:search:toggle-replace", "Toggle Replace");
    let q = Rect::new(x, r.y + 38, iw, 26);
    input_box(
        p,
        pal,
        Rect::new(q.x, q.y, iw.saturating_sub(72), 26),
        &s.query,
        "Search",
        app.focus == Focus::Search,
        "code:search-input",
        "Search",
    );
    p.border(
        Rect::new(q.x + iw.saturating_sub(72) as i32 - 1, q.y, 72, 26),
        pal.input,
        0,
        if app.focus == Focus::Search {
            pal.accent
        } else {
            pal.input_border
        },
    );
    for (i, (name, text, on, title)) in [
        ("case", "Aa", s.opts.case, "Match Case"),
        ("word", "ab", s.opts.word, "Match Whole Word"),
        ("regex", ".*", s.opts.regex, "Use Regular Expression"),
    ]
    .into_iter()
    .enumerate()
    {
        let b = Rect::new(q.x + iw as i32 - 70 + i as i32 * 23, q.y + 3, 20, 20);
        toggle(p, pal, b, text, on, &format!("code:search:{name}"), title);
    }
    let mut y = q.y + 32;
    if s.show_replace {
        let rr = Rect::new(x, y - 2, iw.saturating_sub(28), 26);
        input_box(
            p,
            pal,
            rr,
            &s.replace,
            "Replace",
            app.focus == Focus::SearchReplace,
            "code:search-replace-input",
            "Replace",
        );
        let b = Rect::new(x + iw as i32 - 24, y + 1, 22, 22);
        icons::replace_all(p, b.x + 3, b.y + 3, 16, pal.fg);
        if s.results.is_empty() {
            inert(p, b, "Replace All: there are no results");
        } else {
            p.region(b, "code:search-replace-all", "Replace All");
        }
        y += 30;
    }
    let summary = if let Some(e) = &s.error {
        Some((e.clone(), pal.error))
    } else if s.searched && s.results.is_empty() {
        Some(("No results found. Review your settings for configured exclusions and check your gitignore files.".to_owned(), pal.desc))
    } else if !s.results.is_empty() {
        let files = s.results.len();
        let total = s.total();
        Some((
            format!(
                "{total} result{} in {files} file{}",
                if total == 1 { "" } else { "s" },
                if files == 1 { "" } else { "s" }
            ),
            pal.desc,
        ))
    } else if app.workspace().is_none() {
        Some(("Open a folder to search its files.".to_owned(), pal.desc))
    } else {
        None
    };
    if let Some((text, c)) = summary {
        let hh = p.paragraph(r.x + 22, y + 2, r.width.saturating_sub(30), &text, 12, c);
        y += hh as i32 + 8;
    }
    // The results tree scrolls; rows out of view are counted, not painted.
    let pane = p.pane(
        "search",
        Rect::new(r.x, y, r.width, (r.y + r.height as i32 - y).max(1) as u32),
    );
    let first = y;
    y = pane.top();
    for (fi, file) in s.results.iter().enumerate() {
        let collapsed = s.collapsed.contains(&file.path);
        let row = Rect::new(r.x, y, r.width, ROW);
        icons::glyph(
            p,
            if collapsed {
                "chevron-right"
            } else {
                "chevron-down"
            },
            r.x + 6,
            y + 4,
            14,
            pal.fg,
        );
        let name = basename(&file.path);
        let (glyph, gc) = glyphs::file_glyph(Language::from_path(name), name);
        p.label(r.x + 22, y + 4, 18, glyph, 10, gc, true, Align::Left);
        let nw = label(
            p,
            r.x + 42,
            y + 3,
            r.width.saturating_sub(90),
            name,
            13,
            pal.fg,
        );
        let dir = super::parent(&file.path);
        label(
            p,
            r.x + 48 + nw as i32,
            y + 4,
            r.width.saturating_sub(96 + nw),
            dir,
            12,
            pal.desc,
        );
        badge(
            p,
            pal,
            r.x + r.width as i32 - 30,
            y + 2,
            file.hits.len(),
            pal.badge,
            pal.badge_fg,
        );
        p.region(row, &format!("code:search-file:{}", file.path), name);
        y += ROW as i32;
        if collapsed {
            continue;
        }
        for (hi, hit) in file.hits.iter().enumerate() {
            if !pane.shows(y, ROW) {
                y += ROW as i32;
                continue;
            }
            let row = Rect::new(r.x, y, r.width, ROW);
            // Show the match with some context before it, as the results tree does.
            let pre = &hit.preview[..hit.start.min(hit.preview.len())];
            let lead = pre.trim_start();
            let skip = lead.chars().count().saturating_sub(12);
            let before: String = lead.chars().skip(skip).collect();
            let matched = hit.preview.get(hit.start..hit.end).unwrap_or("");
            let after = hit.preview.get(hit.end..).unwrap_or("");
            let mut x = r.x + 40;
            let room = |x: i32| (r.x + r.width as i32 - x - 6).max(0) as u32;
            x += label(p, x, y + 3, room(x), &before, 13, pal.fg) as i32;
            let mw = p.measure(matched, 13, false).min(room(x));
            p.box_(Rect::new(x, y + 3, mw, 16), pal.match_other, 0);
            x += label(p, x, y + 3, room(x), matched, 13, pal.fg) as i32;
            label(p, x, y + 3, room(x), after, 13, pal.fg);
            p.region(
                row,
                &format!("code:search-result:{fi}:{hi}"),
                &format!("{}:{}", file.path, hit.line),
            );
            y += ROW as i32;
        }
    }
    let extent = (y - pane.top()) as u32 + ROW / 2;
    let _ = first;
    p.end_pane(pane, Some(extent));
}

fn scm_view(app: &Workbench, p: &mut Painter, pal: &Pal, r: Rect) {
    section_title(p, pal, r, "Source Control");
    if app.workspace().is_none() {
        no_folder(app, p, pal, r, r.y + 44);
        return;
    }
    let scm = &app.scm;
    match scm.repo {
        None => {
            label(
                p,
                r.x + 20,
                r.y + 44,
                r.width.saturating_sub(28),
                "Scanning folder for Git repositories...",
                13,
                pal.desc,
            );
        }
        Some(false) => {
            let hh = p.paragraph(
                r.x + 20,
                r.y + 44,
                r.width.saturating_sub(40),
                "The folder currently open doesn't have a git repository. You can initialize a repository which will enable source control features powered by Git.",
                13,
                pal.fg,
            );
            button(
                p,
                pal,
                Rect::new(
                    r.x + 20,
                    r.y + 56 + hh as i32,
                    r.width.saturating_sub(40),
                    28,
                ),
                "Initialize Repository",
                "code:cmd:git.init",
            );
        }
        Some(true) => scm_changes(app, p, pal, r),
    }
}

/// A source-control status letter as the page words it in a row's name.
fn status_word(status: char, staged: bool) -> &'static str {
    match (status, staged) {
        ('U', _) => "Untracked",
        ('A', _) => "Index Added",
        ('D', true) => "Index Deleted",
        ('D', false) => "Deleted",
        ('M', true) => "Index Modified",
        ('R', _) => "Index Renamed",
        _ => "Modified",
    }
}

/// The Source Control view of a repository as VS Code 1.143 lays it out and exposes it:
/// the Changes section with its tool bar, the message box and the Commit button as rows of
/// the section's tree, the change groups and their files as tree items, and the Graph
/// section's header below.
fn scm_changes(app: &Workbench, p: &mut Painter, pal: &Pal, r: Rect) {
    let scm = &app.scm;
    let right = r.x + r.width as i32;
    let row_w = r.width.saturating_sub(13);
    // The Changes section and its actions.
    exposed(
        p,
        Rect::new(r.x + 4, r.y + 33, row_w, 28),
        "scm-section",
        "button",
        "Changes Section",
    );
    announce(p, "button", None, Some(true));
    icons::glyph(p, "chevron-down", r.x + 9, r.y + 40, 14, pal.fg);
    let cw = p.measure("Changes", 11, true) + 2;
    exposed(
        p,
        Rect::new(r.x + 28, r.y + 33, cw, 28),
        "scm-section-heading",
        "heading",
        "Changes",
    );
    bold(p, r.x + 28, r.y + 38, cw + 4, "Changes", 11, pal.fg);
    presentational(p);
    exposed_label(p, Rect::new(r.x + 28, r.y + 40, cw, 14), "Changes");
    exposed(
        p,
        Rect::new(right - 82, r.y + 37, 73, 20),
        "scm-actions",
        "toolbar",
        "Changes actions",
    );
    let b = Rect::new(right - 82, r.y + 37, 21, 20);
    icons::glyph(p, "check", b.x + 3, b.y + 2, 16, pal.fg);
    exposed_button(p, b, "scm-commit-action", "Commit");
    let b = Rect::new(right - 58, r.y + 37, 21, 20);
    icons::glyph(p, "reload", b.x + 3, b.y + 2, 16, pal.fg);
    icon_button(
        p,
        b,
        "code:cmd:git.refresh",
        "Refresh",
        app.enabled("git.refresh"),
    );
    let b = Rect::new(right - 34, r.y + 37, 21, 20);
    icons::glyph(p, "ellipsis", b.x + 3, b.y + 2, 16, pal.fg);
    exposed_button(p, b, "scm-more", "More Actions");
    // The message box: a row of its own, two lines tall once the message wraps.
    let mut y = r.y + 61;
    let placeholder = format!(
        "Message ({} to commit on \"{}\")",
        display_keys("Ctrl+Enter", app.platform == Platform::Mac),
        scm.branch
    );
    let tall = p.measure(&scm.message, 13, false) > row_w.saturating_sub(30);
    let mh = if tall { 54 } else { 34 };
    let focused = app.focus == Focus::ScmMessage;
    let bx = Rect::new(r.x + 12, y + 4, r.width.saturating_sub(29), mh - 8);
    p.border(
        bx,
        pal.input,
        2,
        if focused {
            pal.accent
        } else {
            pal.input_border
        },
    );
    p.region(
        Rect::new(r.x + 4, y, row_w, mh),
        "code:scm-message",
        "Source Control Input",
    );
    announce(p, "treeitem", Some(false), None);
    if scm.message.is_empty() {
        // Monaco's placeholder: the page exposes it as a label while the box is empty.
        text_label(
            p,
            bx.x + 6,
            bx.y + 4,
            bx.width.saturating_sub(12),
            &placeholder,
            13,
            pal.placeholder,
        );
    } else {
        // What is typed is in Monaco's editor, which the page does not expose.
        let mark = p.scene.nodes.len();
        p.paragraph(
            bx.x + 6,
            bx.y + 3,
            bx.width.saturating_sub(12),
            &scm.message,
            13,
            pal.fg,
        );
        presentational_since(p, mark);
    }
    if focused {
        p.box_(Rect::new(bx.x + 6, bx.y + 4, 1, 18), pal.fg, 0);
    }
    // Monaco's input inside the row, which has the focus while a message is typed.
    p.region(
        Rect::new(bx.x + 10, bx.y + 3, bx.width.saturating_sub(22), 20),
        "code:scm-input",
        EDITOR_INPUT,
    );
    announce(p, "textbox", None, None);
    y += mh as i32;
    // The action button, in a row named for it, as the git extension chooses it: Commit
    // while there are changes; else Publish Branch for a branch with commits and no
    // upstream, Sync Changes for one that has moved apart from its upstream, and Commit
    // (disabled) when there is nothing to do.
    let commit = Rect::new(r.x + 23, y + 5, r.width.saturating_sub(62), 26);
    let changed = !scm.staged.is_empty() || !scm.changes.is_empty();
    let other = if changed {
        None
    } else if app.enabled("git.publish").is_ok() {
        Some((
            "git.publish",
            "Publish Branch".to_owned(),
            format!("Publish Branch \"{}\"", scm.branch),
            "cloud-upload",
        ))
    } else if app.enabled("git.sync").is_ok() && (scm.ahead > 0 || scm.behind > 0) {
        let up = scm.upstream.as_deref().unwrap_or("");
        let counts = |n: usize| {
            if n > 0 {
                format!(" {n}")
            } else {
                String::new()
            }
        };
        let tooltip = match (scm.ahead, scm.behind) {
            (a, 0) => format!("Push {a} commits to {up}"),
            (0, b) => format!("Pull {b} commits from {up}"),
            (a, b) => format!("Pull {b} and push {a} commits between {up}"),
        };
        Some((
            "git.sync",
            format!("Sync Changes{}{}", counts(scm.behind), counts(scm.ahead)),
            tooltip,
            "reload",
        ))
    } else {
        None
    };
    if let Some((id, row_name, button_name, symbol)) = other {
        exposed(
            p,
            Rect::new(r.x + 4, y, row_w, 36),
            "scm-action-row",
            "treeitem",
            &row_name,
        );
        announce(p, "treeitem", Some(false), None);
        // No secondary actions: the button spans the row.
        let b = Rect::new(commit.x, commit.y, commit.width + 26, commit.height);
        p.button(b, pal.accent, 2, &format!("code:cmd:{id}"), &button_name);
        let text = row_name.as_str();
        let tw = p.measure(text, 13, false) as i32;
        let tx = b.x + (b.width as i32 - tw) / 2 + 10;
        icons::glyph(p, symbol, tx - 20, b.y + 5, 16, pal.button_fg);
        p.label(
            tx,
            b.y + 5,
            tw as u32 + 2,
            text,
            13,
            pal.button_fg,
            false,
            Align::Left,
        );
        presentational(p);
    } else {
        exposed(
            p,
            Rect::new(r.x + 4, y, row_w, 36),
            "scm-commit-row",
            "treeitem",
            "Commit",
        );
        announce(p, "treeitem", Some(false), None);
        let commit_name = format!("Commit Changes on \"{}\"", scm.branch);
        match app.enabled("git.commit") {
            Ok(()) => {
                p.button(commit, pal.accent, 2, "code:cmd:git.commit", &commit_name);
                icons::glyph(
                    p,
                    "check",
                    commit.x + commit.width as i32 / 2 - 38,
                    commit.y + 6,
                    14,
                    pal.button_fg,
                );
                p.label(
                    commit.x + 12,
                    commit.y + 5,
                    commit.width,
                    "Commit",
                    13,
                    pal.button_fg,
                    false,
                    Align::Center,
                );
                presentational(p);
            }
            Err(_) => {
                p.box_(
                    commit,
                    Color(pal.accent.0, pal.accent.1, pal.accent.2, 110),
                    2,
                );
                // Listed disabled under its own name, as the page does; a click is refused
                // with why.
                p.insensitive(commit, "code:cmd:git.commit", &commit_name);
                p.label(
                    commit.x,
                    commit.y + 5,
                    commit.width,
                    "Commit",
                    13,
                    Color(255, 255, 255, 150),
                    false,
                    Align::Center,
                );
                presentational(p);
            }
        }
        let more = Rect::new(right - 39, y + 5, 26, 26);
        p.box_(more, pal.accent, 2);
        icons::glyph(p, "chevron-down", more.x + 6, more.y + 6, 14, pal.button_fg);
        exposed_button(p, more, "scm-commit-more", "More Actions");
    }
    y += 36;
    if let Some(err) = &scm.error {
        let hh = p.paragraph(r.x + 12, y, r.width.saturating_sub(24), err, 12, pal.error);
        y += hh as i32 + 6;
    }
    let graph_y = r.y + (r.height * 52 / 100) as i32;
    // The row of the active editor's file is selected, and shows its actions.
    let active = app.active_tab().and_then(|t| app.rel(&t.path));
    let groups = [
        ("Staged Changes", &scm.staged, true),
        ("Changes", &scm.changes, false),
    ];
    'groups: for (title, items, staged) in groups {
        if items.is_empty() {
            continue;
        }
        // The group's row: its buttons show on hover only.
        let group = Rect::new(r.x + 4, y, row_w, ROW);
        p.region(
            group,
            &format!(
                "code:ax:scm-group:{}",
                if staged { "staged" } else { "changes" }
            ),
            title,
        );
        announce(p, "treeitem", Some(false), Some(true));
        icons::glyph(p, "chevron-down", r.x + 12, y + 4, 14, pal.fg);
        label(
            p,
            r.x + 28,
            y + 3,
            r.width.saturating_sub(90),
            title,
            13,
            pal.fg,
        );
        let mark = p.scene.nodes.len();
        if staged {
            let b = Rect::new(right - 58, y, 22, 22);
            icons::glyph(p, "minus", b.x + 4, b.y + 4, 14, pal.fg);
            icon_button(
                p,
                b,
                "code:cmd:git.unstageAll",
                "Unstage All Changes",
                app.enabled("git.unstageAll"),
            );
        } else {
            let b = Rect::new(right - 82, y, 22, 22);
            icons::glyph(p, "undo", b.x + 4, b.y + 4, 14, pal.fg);
            icon_button(
                p,
                b,
                "code:cmd:git.cleanAll",
                "Discard All Changes",
                app.enabled("git.cleanAll"),
            );
            let b = Rect::new(right - 58, y, 22, 22);
            icons::glyph(p, "plus", b.x + 4, b.y + 4, 14, pal.fg);
            icon_button(
                p,
                b,
                "code:cmd:git.stageAll",
                "Stage All Changes",
                app.enabled("git.stageAll"),
            );
        }
        presentational_since(p, mark);
        let count = items.len().to_string();
        p.box_(Rect::new(right - 31, y + 3, 16, 16), pal.badge, 8);
        text_label(p, right - 27, y + 4, 10, &count, 11, pal.badge_fg);
        y += ROW as i32;
        for (status, path) in items.iter() {
            if y > graph_y - ROW as i32 {
                break 'groups;
            }
            let name = basename(path);
            let dir = super::parent(path);
            let color = match status {
                'M' => pal.modified,
                'D' => pal.deleted,
                'A' => pal.added,
                'U' => pal.untracked,
                _ => pal.fg,
            };
            let (glyph, gc) = glyphs::file_glyph(Language::from_path(name), name);
            p.label(r.x + 22, y + 4, 18, glyph, 10, gc, true, Align::Left);
            presentational(p);
            let item = Rect::new(r.x + 4, y, row_w, ROW);
            let mut full = format!("{name}, {}", status_word(*status, staged));
            if !dir.is_empty() {
                full.push_str(", ");
                full.push_str(dir);
            }
            if *status == 'D' {
                inert(p, item, &full);
            } else {
                p.region(item, &format!("code:scm-open:{path}"), &full);
            }
            let selected = active.as_deref() == Some(path.as_str());
            announce(p, "treeitem", selected.then_some(true), None);
            let nw = label(
                p,
                r.x + 42,
                y + 3,
                r.width.saturating_sub(110),
                name,
                13,
                if *status == 'D' { pal.deleted } else { pal.fg },
            );
            label(
                p,
                r.x + 48 + nw as i32,
                y + 4,
                r.width.saturating_sub(116 + nw),
                dir,
                12,
                pal.desc,
            );
            label(p, right - 31, y + 3, 14, &status.to_string(), 12, color);
            // The row's actions, shown on the selected row (and under the pointer).
            let mark = p.scene.nodes.len();
            let n = if staged { 2 } else { 3 };
            exposed(
                p,
                Rect::new(right - 103, y, 22 * n - 1, ROW),
                &format!("scm-row-actions:{path}"),
                "toolbar",
                "",
            );
            let b = Rect::new(right - 103, y + 1, 21, 20);
            icons::glyph(p, "go-to-file", b.x + 3, b.y + 2, 16, pal.fg);
            exposed_button(p, b, &format!("scm-open-file:{path}"), "Open File");
            if staged {
                let b = Rect::new(right - 81, y + 1, 21, 20);
                icons::glyph(p, "minus", b.x + 3, b.y + 2, 16, pal.fg);
                p.region(b, &format!("code:scm-unstage:{path}"), "Unstage Changes");
            } else {
                let b = Rect::new(right - 81, y + 1, 21, 20);
                icons::glyph(p, "undo", b.x + 3, b.y + 2, 16, pal.fg);
                p.region(b, &format!("code:scm-discard:{path}"), "Discard Changes");
                let b = Rect::new(right - 59, y + 1, 21, 20);
                icons::glyph(p, "plus", b.x + 3, b.y + 2, 16, pal.fg);
                p.region(b, &format!("code:scm-stage:{path}"), "Stage Changes");
            }
            if !selected {
                presentational_since(p, mark);
            }
            y += ROW as i32;
        }
    }
    // The Graph section's header and its actions.
    let yg = graph_y;
    p.hline(r.x, yg, r.width, pal.border);
    exposed(
        p,
        Rect::new(r.x + 4, yg, row_w, 28),
        "graph-section",
        "button",
        "Graph Section",
    );
    announce(p, "button", None, Some(true));
    icons::glyph(p, "chevron-down", r.x + 9, yg + 7, 14, pal.fg);
    let gw = p.measure("Graph", 11, true) + 2;
    exposed(
        p,
        Rect::new(r.x + 28, yg, gw, 28),
        "graph-heading",
        "heading",
        "Graph",
    );
    bold(p, r.x + 28, yg + 5, gw + 4, "Graph", 11, pal.fg);
    presentational(p);
    exposed_label(p, Rect::new(r.x + 28, yg + 7, gw, 14), "Graph");
    let gx = r.x + 53;
    exposed(
        p,
        Rect::new(gx, yg + 4, 196, 20),
        "graph-actions",
        "toolbar",
        "Graph actions",
    );
    let pill = Rect::new(gx, yg + 4, 48, 20);
    icons::glyph(p, "branch", pill.x + 2, pill.y + 2, 16, pal.fg);
    // The picker names the refs it shows (Auto): the branch, its upstream, and the base
    // the branch came from.
    let mut refs = vec![scm.branch.clone()];
    refs.extend(scm.upstream.clone());
    if !refs.iter().any(|r| r == "origin/main") {
        refs.push("origin/main".into());
    }
    exposed_button(p, pill, "graph-refs", &refs.join(", "));
    text_label(p, pill.x + 18, pill.y + 3, 28, "Auto", 11, pal.fg);
    for (i, (key, name, symbol, enabled)) in [
        (
            "graph-current",
            "Go to Current History Item",
            "target",
            true,
        ),
        ("graph-fetch", "Fetch From All Remotes", "git-fetch", true),
        ("graph-pull", "Pull", "repo-pull", false),
        // Push once the branch has an upstream; before, Publish Branch.
        if scm.upstream.is_some() {
            ("graph-push", "Push", "repo-push", true)
        } else {
            ("graph-publish", "Publish Branch", "cloud-upload", true)
        },
        ("graph-refresh", "Refresh", "refresh", true),
        ("graph-more", "More Actions", "ellipsis", true),
    ]
    .into_iter()
    .enumerate()
    {
        let b = Rect::new(gx + 51 + i as i32 * 24, yg + 4, 21, 20);
        icons::glyph(p, symbol, b.x + 3, b.y + 2, 16, pal.fg);
        exposed_button(p, b, key, name);
        if !enabled {
            insensitive(p);
        }
    }
    // The history HEAD reaches, a row a commit, as the graph lists it: the row is named by the
    // message and the author, its graph an unnamed image (wider while two lanes run), then the
    // subject, the current branch (or, below it, origin/main) and the author as labels.
    let mut lanes: Vec<String> = Vec::new();
    let mut y = yg + 28;
    for item in &scm.history {
        if y > r.y + r.height as i32 - ROW as i32 {
            break;
        }
        let before = lanes.len().max(1);
        let lane = match lanes.iter().position(|h| *h == item.hash) {
            Some(l) => l,
            None => {
                lanes.push(item.hash.clone());
                lanes.len() - 1
            }
        };
        match item.parents.first() {
            Some(first) => lanes[lane] = first.clone(),
            None => {
                lanes.remove(lane);
            }
        }
        for p in item.parents.iter().skip(1) {
            if !lanes.contains(p) {
                lanes.push(p.clone());
            }
        }
        let mut seen = std::collections::BTreeSet::new();
        lanes.retain(|h| seen.insert(h.clone()));
        let width = 11 + 11 * before.max(lanes.len()).max(1) as u32;
        let words: Vec<&str> = item.message.split_whitespace().collect();
        let name = format!("{}, {}", words.join(" "), item.author);
        exposed(
            p,
            Rect::new(r.x + 4, y, row_w, ROW),
            &format!("graph:{}", item.hash),
            "treeitem",
            &name,
        );
        announce(p, "treeitem", Some(false), Some(false));
        // The graph: a lane line and the commit's dot.
        let cx = r.x + 15 + lane as i32 * 11;
        p.vline(cx, y, ROW, pal.accent);
        p.circle(cx, y + 11, 4, pal.accent);
        exposed(
            p,
            Rect::new(r.x + 4, y, width, ROW),
            &format!("graph-img:{}", item.hash),
            "img",
            "",
        );
        // As 1.143 lays a row out: the badges (an icon, the branch, a cloud) at its right
        // end; the subject in the room left, cut short; the author after the subject's whole
        // text, so out of view (overflow hidden) unless the subject is short.
        let subject = item.message.lines().next().unwrap_or("");
        let x = r.x + 4 + width as i32;
        let row_right = r.x + 4 + row_w as i32;
        let head = item
            .refs
            .iter()
            .find_map(|r| r.strip_prefix("HEAD -> "))
            .map(str::to_owned);
        // The current branch's badge carries a cloud too while its upstream is at the same
        // commit; a remote's badge starts with the cloud, the branch's with a target.
        let synced = head.is_some()
            && scm
                .upstream
                .as_ref()
                .is_some_and(|u| item.refs.iter().any(|r| r == u));
        let lead = if head.is_some() { "target" } else { "cloud" };
        let shown = head.or_else(|| {
            item.refs
                .iter()
                .find(|r| **r == "origin/main" || **r == format!("origin/{}", scm.branch))
                .cloned()
        });
        let mut end = row_right - 8;
        if let Some(badge) = &shown {
            let lw = p.measure(badge, 12, false);
            let cloud = row_right - 5 - 17;
            let lx = if synced {
                cloud - 11 - lw as i32
            } else {
                row_right - 15 - lw as i32
            };
            let bx = lx - 18;
            p.box_(
                Rect::new(bx, y + 2, (row_right - 4 - bx) as u32, 18),
                pal.badge,
                9,
            );
            icons::glyph(p, lead, bx + 1, y + 3, 16, pal.badge_fg);
            text_label(p, lx, y + 2, lw + 2, badge, 12, pal.badge_fg);
            if synced {
                icons::glyph(p, "cloud", cloud, y + 3, 16, pal.badge_fg);
            }
            end = bx - 3;
        }
        let full = p.measure(subject, 13, false);
        let room = (end - x).max(0) as u32;
        text_label(p, x, y + 1, room, subject, 13, pal.fg);
        let ax = x + full as i32 + 6 + if shown.is_some() { 43 } else { 0 };
        let aw = p.measure(&item.author, 12, false);
        if ax + aw as i32 <= end {
            text_label(p, ax, y + 2, aw + 2, &item.author, 12, pal.desc);
        } else {
            exposed_label(p, Rect::new(ax, y + 4, aw, 14), &item.author);
        }
        y += ROW as i32;
    }
}

/// The Run and Debug view: what will run, what it is stopped on, and the breakpoints
/// and watch expressions that hold whether or not anything is running.
fn run_view(app: &Workbench, p: &mut Painter, pal: &Pal, r: Rect) {
    section_title(p, pal, r, "Run and Debug");
    let w = r.width.saturating_sub(24);
    let mut y = r.y + 36;
    let session = app.debug.session.as_ref();
    if session.is_none() {
        // Nothing is running: the button that starts one, and how to configure it.
        let b = Rect::new(r.x + 12, y, w, 28);
        match app.enabled("workbench.action.debug.start") {
            Ok(()) => button(
                p,
                pal,
                b,
                "Run and Debug",
                "code:cmd:workbench.action.debug.start",
            ),
            Err(why) => {
                p.box_(b, Color(pal.accent.0, pal.accent.1, pal.accent.2, 110), 2);
                p.disabled(&format!("Run and Debug: {why}"));
                p.label(
                    b.x,
                    b.y + 6,
                    b.width,
                    "Run and Debug",
                    13,
                    Color(255, 255, 255, 150),
                    false,
                    Align::Center,
                );
            }
        }
        y += 36;
        if app.debug.configs.is_empty() {
            let hh = p.paragraph(r.x + 12, y, w, "To customize Run and Debug", 12, pal.desc);
            let link = Rect::new(r.x + 12, y + hh as i32, w, 20);
            label(
                p,
                link.x,
                link.y,
                w,
                "create a launch.json file",
                12,
                pal.link,
            );
            icon_button(
                p,
                link,
                "code:cmd:debug.addConfiguration",
                "create a launch.json file",
                app.enabled("debug.addConfiguration"),
            );
            y += hh as i32 + 26;
        } else {
            for (i, config) in app.debug.configs.iter().enumerate().take(6) {
                let row = Rect::new(r.x + 12, y, w, 22);
                if i == app.debug.config {
                    p.box_(row, pal.list_active, 2);
                }
                label(
                    p,
                    row.x + 6,
                    row.y + 3,
                    w.saturating_sub(12),
                    &format!("{} ({})", config.name, config.kind),
                    12,
                    pal.fg,
                );
                p.region(
                    row,
                    &format!("code:debug-config:{i}"),
                    &format!("Configuration: {}", config.name),
                );
                y += 24;
            }
            y += 6;
        }
    }
    // What the machine last said about a request that failed.
    if let Some(error) = &app.debug.error {
        let hh = p.paragraph(r.x + 12, y, w, error, 12, pal.error);
        y += hh as i32 + 10;
    }
    if let Some(session) = session {
        y = variables_section(app, p, pal, r, y, session);
    }
    y = watch_section(app, p, pal, r, y);
    if let Some(session) = session {
        y = stack_section(app, p, pal, r, y, session);
    }
    breakpoints_section(app, p, pal, r, y);
}

/// A section header in the Run and Debug view, with its chevron.
fn debug_header(p: &mut Painter, pal: &Pal, r: Rect, y: i32, title: &str) -> i32 {
    icons::glyph(p, "chevron-down", r.x + 6, y + 3, 12, pal.fg);
    bold(
        p,
        r.x + 22,
        y + 2,
        r.width.saturating_sub(40),
        title,
        11,
        pal.fg,
    );
    y + 22
}

/// Every variable of the frame on show, with what an expanded one holds.
fn variables_section(
    app: &Workbench,
    p: &mut Painter,
    pal: &Pal,
    r: Rect,
    y: i32,
    session: &super::debug::Session,
) -> i32 {
    let mut y = debug_header(p, pal, r, y, "VARIABLES");
    let bottom = r.y + r.height as i32;
    for scope in session.shown_scopes() {
        if y > bottom - 20 {
            return y;
        }
        y = variable_row(app, p, pal, r, y, 0, &scope.name, "", scope.reference, true);
        if app.debug.expanded.contains(&scope.reference) {
            y = children(app, p, pal, r, y, 1, scope.reference, bottom);
        }
    }
    y + 8
}
/// The children of a reference, and of whatever of them is expanded.
#[allow(clippy::too_many_arguments)]
fn children(
    app: &Workbench,
    p: &mut Painter,
    pal: &Pal,
    r: Rect,
    mut y: i32,
    depth: i32,
    reference: u64,
    bottom: i32,
) -> i32 {
    let Some(values) = app.debug.values.get(&reference) else {
        label(
            p,
            r.x + 22 + depth * 12,
            y + 3,
            r.width.saturating_sub(40),
            "Loading...",
            12,
            pal.desc,
        );
        return y + 20;
    };
    for v in values {
        if y > bottom - 20 {
            return y;
        }
        y = variable_row(
            app,
            p,
            pal,
            r,
            y,
            depth,
            &v.name,
            &v.value,
            v.reference,
            false,
        );
        if v.reference != 0 && app.debug.expanded.contains(&v.reference) {
            y = children(app, p, pal, r, y, depth + 1, v.reference, bottom);
        }
    }
    y
}
#[allow(clippy::too_many_arguments)]
fn variable_row(
    app: &Workbench,
    p: &mut Painter,
    pal: &Pal,
    r: Rect,
    y: i32,
    depth: i32,
    name: &str,
    value: &str,
    reference: u64,
    scope: bool,
) -> i32 {
    let row = Rect::new(r.x, y, r.width, 20);
    let x = r.x + 10 + depth * 12;
    if reference != 0 {
        let open = app.debug.expanded.contains(&reference);
        icons::glyph(
            p,
            if open {
                "chevron-down"
            } else {
                "chevron-right"
            },
            x,
            y + 4,
            12,
            pal.fg,
        );
    }
    let text = if value.is_empty() {
        name.to_owned()
    } else {
        format!("{name}: {value}")
    };
    label(
        p,
        x + 14,
        y + 3,
        r.width.saturating_sub((x - r.x) as u32 + 24),
        &text,
        12,
        if scope { pal.fg } else { pal.desc },
    );
    if reference != 0 {
        p.region(
            row,
            &format!("code:var:{reference}"),
            &format!("Expand {name}"),
        );
    }
    y + 20
}

/// The watch list: expressions evaluated in the frame on show.
fn watch_section(app: &Workbench, p: &mut Painter, pal: &Pal, r: Rect, y: i32) -> i32 {
    let mut y = debug_header(p, pal, r, y, "WATCH");
    let add = Rect::new(r.x + r.width as i32 - 28, y - 22, 20, 20);
    icons::glyph(p, "plus", add.x + 4, add.y + 4, 12, pal.fg);
    icon_button(
        p,
        add,
        "code:cmd:workbench.debug.viewlet.action.addWatchExpression",
        "Add Expression",
        app.enabled("workbench.debug.viewlet.action.addWatchExpression"),
    );
    if let Some(prompt) = app
        .debug
        .prompt
        .as_ref()
        .filter(|p| matches!(p.kind, super::debug::PromptKind::Watch))
    {
        let box_ = Rect::new(r.x + 12, y, r.width.saturating_sub(24), 24);
        input_box(
            p,
            pal,
            box_,
            &prompt.value,
            prompt.label(),
            app.focus == Focus::Debug,
            "code:debug-prompt",
            prompt.label(),
        );
        y += 28;
    }
    for (i, watch) in app.debug.watches.iter().enumerate() {
        let row = Rect::new(r.x, y, r.width, 20);
        let text = match &watch.value {
            Some(v) => format!("{}: {v}", watch.expression),
            None => format!("{}: not available", watch.expression),
        };
        label(
            p,
            r.x + 22,
            y + 3,
            r.width.saturating_sub(56),
            &text,
            12,
            if watch.failed { pal.error } else { pal.fg },
        );
        let remove = Rect::new(r.x + r.width as i32 - 28, y, 20, 20);
        icons::glyph(p, "close", remove.x + 4, remove.y + 4, 12, pal.desc);
        p.region(
            remove,
            &format!("code:watch-remove:{i}"),
            &format!("Remove watch {}", watch.expression),
        );
        if watch.reference != 0 {
            p.region(
                Rect::new(row.x, row.y, row.width.saturating_sub(32), row.height),
                &format!("code:var:{}", watch.reference),
                &format!("Expand {}", watch.expression),
            );
        }
        y += 20;
    }
    y + 8
}

/// The value of the name the pointer rests on, as a plate beside the pointer, above
/// everything else. It is drawn only while the pointer is over this window, so moving
/// away takes it with it; a value the machine has not answered yet shows nothing.
fn hover_plate(app: &Workbench, p: &mut Painter, pal: &Pal, env: &crate::AppEnv<'_>) {
    let (Some(hover), Some((px, py))) = (&app.debug.hover, env.pointer) else {
        return;
    };
    let Some(value) = &hover.value else {
        return;
    };
    // One line of it: a structure's repr can run long.
    let value: String = value
        .lines()
        .next()
        .unwrap_or("")
        .chars()
        .take(160)
        .collect();
    let text = format!("{}: {}", hover.word, value);
    let (cw, ch) = text_cell(12);
    let w = (cw * cells(&text) as u32 + 16).clamp(24, env.width.saturating_sub(8).max(24));
    let h = ch + 12;
    let x = (px + 12).min(env.width as i32 - w as i32 - 4).max(4);
    let y = if py + 20 + h as i32 <= env.height as i32 {
        py + 20
    } else {
        (py - 8 - h as i32).max(4)
    };
    let plate = Rect::new(x, y, w, h);
    p.z += 2;
    p.border(plate, pal.widget, 3, pal.widget_border);
    mono(p, x + 8, y + 5, &text, 12, pal.fg);
    p.region(plate, "code:hover", &text);
    p.z -= 2;
}

/// The call stack, innermost frame first.
fn stack_section(
    app: &Workbench,
    p: &mut Painter,
    pal: &Pal,
    r: Rect,
    y: i32,
    session: &super::debug::Session,
) -> i32 {
    let mut y = debug_header(p, pal, r, y, "CALL STACK");
    let reason = match (&session.stopped, app.debug.busy) {
        (_, true) => "Running".to_owned(),
        (Some(stopped), _) => stopped.label(),
        (None, _) => "Starting".to_owned(),
    };
    label(
        p,
        r.x + 22,
        y + 2,
        r.width.saturating_sub(40),
        &reason,
        11,
        pal.desc,
    );
    y += 18;
    for (i, frame) in session.frames.iter().enumerate().take(12) {
        let row = Rect::new(r.x, y, r.width, 20);
        if i == session.frame {
            p.box_(row, pal.list_active, 0);
        }
        label(
            p,
            r.x + 22,
            y + 3,
            r.width.saturating_sub(40),
            &format!(
                "{}  {}:{}",
                frame.name,
                super::basename(&frame.path),
                frame.line
            ),
            12,
            pal.fg,
        );
        p.region(
            row,
            &format!("code:frame:{i}"),
            &format!("Frame {}", frame.name),
        );
        y += 20;
    }
    y + 8
}

/// The breakpoints, and the exception filters above them.
fn breakpoints_section(app: &Workbench, p: &mut Painter, pal: &Pal, r: Rect, y: i32) -> i32 {
    let mut y = debug_header(p, pal, r, y, "BREAKPOINTS");
    let clear = Rect::new(r.x + r.width as i32 - 28, y - 22, 20, 20);
    icons::glyph(p, "close", clear.x + 4, clear.y + 4, 12, pal.fg);
    icon_button(
        p,
        clear,
        "code:cmd:workbench.debug.viewlet.action.removeAllBreakpoints",
        "Remove All Breakpoints",
        app.enabled("workbench.debug.viewlet.action.removeAllBreakpoints"),
    );
    let bottom = r.y + r.height as i32;
    for (name, on, target, what) in [
        (
            "Raised Exceptions",
            app.debug.exceptions.raised,
            "code:exception:raised",
            "Stop wherever an exception is raised",
        ),
        (
            "Uncaught Exceptions",
            app.debug.exceptions.uncaught,
            "code:exception:uncaught",
            "Stop on an exception nothing handles",
        ),
    ] {
        let row = Rect::new(r.x, y, r.width, 20);
        check(p, pal, Rect::new(r.x + 8, y + 4, 12, 12), on);
        label(
            p,
            r.x + 26,
            y + 3,
            r.width.saturating_sub(40),
            name,
            12,
            pal.fg,
        );
        p.region(row, target, what);
        y += 20;
    }
    for (i, point) in app.debug.breakpoints.iter().enumerate() {
        if y > bottom - 20 {
            break;
        }
        check(p, pal, Rect::new(r.x + 8, y + 4, 12, 12), point.enabled);
        p.region(
            Rect::new(r.x, y, 26, 20),
            &format!("code:bp:{i}"),
            &format!(
                "{} the breakpoint at {}:{}",
                if point.enabled { "Disable" } else { "Enable" },
                super::basename(&point.path),
                point.line
            ),
        );
        let text = match &point.condition {
            Some(c) => format!("{}:{}  when {c}", super::basename(&point.path), point.line),
            None => format!("{}:{}", super::basename(&point.path), point.line),
        };
        label(
            p,
            r.x + 26,
            y + 3,
            r.width.saturating_sub(60),
            &text,
            12,
            if point.verified == Some(false) {
                pal.desc
            } else {
                pal.fg
            },
        );
        p.region(
            Rect::new(r.x + 26, y, r.width.saturating_sub(58), 20),
            &format!("code:bp-open:{i}"),
            "Open the breakpoint's line",
        );
        let remove = Rect::new(r.x + r.width as i32 - 28, y, 20, 20);
        icons::glyph(p, "close", remove.x + 4, remove.y + 4, 12, pal.desc);
        p.region(remove, &format!("code:bp-remove:{i}"), "Remove breakpoint");
        y += 20;
    }
    if app.debug.breakpoints.is_empty() {
        label(
            p,
            r.x + 22,
            y + 3,
            r.width.saturating_sub(40),
            "No breakpoints. Click a line's gutter to set one.",
            12,
            pal.desc,
        );
        y += 20;
    }
    y
}

/// A tick box, on or off.
fn check(p: &mut Painter, pal: &Pal, r: Rect, on: bool) {
    p.border(
        r,
        if on { pal.accent } else { pal.input },
        2,
        pal.input_border,
    );
    if on {
        icons::glyph(p, "check", r.x, r.y, 12, pal.button_fg);
    }
}

/// The Debug Console: what the program wrote, and what was evaluated in its frame.
fn debug_console(app: &Workbench, p: &mut Painter, pal: &Pal, r: Rect) {
    let (cw, rh) = terminal_cell();
    let input_h = 26;
    let body = Rect::new(r.x, r.y, r.width, r.height.saturating_sub(input_h));
    let cap = (body.height / rh).max(1) as usize;
    let skip = app.debug.console.len().saturating_sub(cap);
    let cols = (body.width.saturating_sub(24) / cw) as usize;
    for (i, line) in app.debug.console.iter().skip(skip).enumerate() {
        let colour = match line.kind {
            super::debug::ConsoleKind::Error => pal.error,
            super::debug::ConsoleKind::Input => pal.link,
            super::debug::ConsoleKind::Result => pal.fg,
            super::debug::ConsoleKind::Output => pal.fg,
            super::debug::ConsoleKind::Notice => pal.desc,
        };
        let prefix = match line.kind {
            super::debug::ConsoleKind::Input => "> ",
            super::debug::ConsoleKind::Result => "< ",
            _ => "",
        };
        let text = format!("{prefix}{}", line.text);
        let shown: String = text.chars().take(cols).collect();
        mono(
            p,
            body.x + 12,
            body.y + (i as u32 * rh) as i32,
            &shown,
            TERM_SIZE,
            colour,
        );
    }
    let input = Rect::new(
        r.x + 8,
        r.y + body.height as i32,
        r.width.saturating_sub(16),
        24,
    );
    input_box(
        p,
        pal,
        input,
        &app.debug.input,
        "Evaluate an expression in the selected frame",
        app.focus == Focus::Debug && app.debug.prompt.is_none(),
        "code:repl-input",
        "Debug Console input",
    );
}

/// The floating toolbar a session puts over the editor.
fn debug_toolbar(app: &Workbench, p: &mut Painter, pal: &Pal, r: Rect) {
    let Some(session) = app.debug.session.as_ref() else {
        return;
    };
    let buttons: [(&str, &str, &str); 6] = [
        (
            if app.debug.busy {
                "workbench.action.debug.pause"
            } else {
                "workbench.action.debug.continue"
            },
            if app.debug.busy { "Pause" } else { "Continue" },
            "play",
        ),
        ("workbench.action.debug.stepOver", "Step Over", "over"),
        ("workbench.action.debug.stepInto", "Step Into", "into"),
        ("workbench.action.debug.stepOut", "Step Out", "out"),
        ("workbench.action.debug.restart", "Restart", "reload"),
        ("workbench.action.debug.stop", "Stop", "stop"),
    ];
    let (bw, bh) = (30u32, 28u32);
    let width = bw * buttons.len() as u32 + 16;
    let bar = Rect::new(
        r.x + (r.width.saturating_sub(width) / 2) as i32,
        r.y + 4,
        width,
        bh + 8,
    );
    p.box_(bar, pal.widget, 4);
    p.border(bar, Color::TRANSPARENT, 4, pal.widget_border);
    for (i, (command, name, icon)) in buttons.into_iter().enumerate() {
        let b = Rect::new(bar.x + 8 + (i as u32 * bw) as i32, bar.y + 4, bw, bh);
        let enabled = app.enabled(command);
        let colour = if enabled.is_ok() { pal.fg } else { pal.desc };
        let (x, y) = (b.x + 8, b.y + 6);
        match icon {
            "play" if app.debug.busy => icons::glyph(p, "pause", x, y, 16, colour),
            "play" => icons::play(p, x, y, 16, colour),
            "over" => icons::step_over(p, x, y, 16, colour),
            "into" => icons::step_into(p, x, y, 16, colour),
            "out" => icons::step_out(p, x, y, 16, colour),
            "reload" => icons::glyph(p, "reload", x, y, 16, colour),
            _ => icons::stop(p, x, y, 16, colour),
        }
        icon_button(p, b, &format!("code:cmd:{command}"), name, enabled);
    }
    // What it is stopped on, beside the toolbar, so the state is never only a colour.
    let text = match (&session.stopped, app.debug.busy) {
        (_, true) => "Running".to_owned(),
        (Some(stopped), _) => stopped.label(),
        (None, _) => "Starting".to_owned(),
    };
    label(
        p,
        bar.x + bar.width as i32 + 8,
        bar.y + 10,
        220,
        &text,
        11,
        pal.desc,
    );
}
fn editor_group(app: &Workbench, p: &mut Painter, pal: &Pal, r: Rect, group: usize) {
    p.box_(Rect::new(r.x, r.y, r.width, TABS_H), pal.tab_inactive, 0);
    // The groups are divided by a hairline, as VS Code divides them.
    if group > 0 {
        p.vline(r.x, r.y, r.height, pal.border);
        p.hline(r.x, r.y, r.width, pal.border);
    }
    let Some(active) = app.group_active(group).and_then(|i| app.tabs.get(i)) else {
        p.box_(r, pal.editor, 0);
        p.region(r, &format!("code:group:{group}"), "Editor group");
        // An empty group is a surface, not a control.
        presentational(p);
        if app.shows_welcome() {
            welcome(app, p, pal, r);
        } else {
            watermark(app, p, r);
        }
        return;
    };
    tabs(app, p, pal, Rect::new(r.x, r.y, r.width, TABS_H), group);
    let mut top = r.y + TABS_H as i32;
    if active.kind == TabKind::File {
        breadcrumbs(app, p, pal, active, Rect::new(r.x, top, r.width, CRUMBS_H));
        top += CRUMBS_H as i32;
    }
    let body = Rect::new(
        r.x,
        top,
        r.width,
        r.height.saturating_sub((top - r.y) as u32),
    );
    match active.kind {
        TabKind::Settings => settings_editor(app, p, pal, body),
        _ if active.error.is_some() => {
            p.box_(body, pal.editor, 0);
            let text = active.error.as_deref().unwrap_or("");
            let message = if text.contains("not found") || text.contains("No such") {
                "The editor could not be opened because the file was not found.".to_owned()
            } else {
                format!("The editor could not be opened: {text}")
            };
            p.paragraph(
                body.x + 40,
                body.y + 40,
                body.width.saturating_sub(80),
                &message,
                13,
                pal.fg,
            );
        }
        _ if !active.loaded => {
            p.box_(body, pal.editor, 0);
        }
        _ => text_editor(app, p, pal, active, body, group),
    }
}

/// The Welcome page, as VS Code 1.143 shows it in an empty window: an editor of its own
/// (a "Welcome, preview" tab with its tab and editor actions), the page a document of
/// headings, entries and links: Start's five entries, the walkthroughs, Recent, and the
/// "show on startup" check box.
fn welcome(app: &Workbench, p: &mut Painter, pal: &Pal, r: Rect) {
    // Its tab.
    p.box_(Rect::new(r.x, r.y, r.width, TABS_H), pal.tab_inactive, 0);
    p.hline(r.x, r.y + TABS_H as i32 - 1, r.width, pal.border);
    exposed(
        p,
        Rect::new(r.x + 1, r.y + 1, r.width.saturating_sub(66), 32),
        "welcome-tabs",
        "tablist",
        "",
    );
    let tw = 118;
    p.box_(Rect::new(r.x, r.y, tw, TABS_H), pal.tab_active, 0);
    p.box_(Rect::new(r.x, r.y, tw, 1), pal.accent, 0);
    exposed(
        p,
        Rect::new(r.x + 1, r.y + 1, tw, 31),
        "welcome-tab",
        "tab",
        "Welcome, preview",
    );
    announce(p, "tab", Some(true), None);
    icons::logo(p, r.x + 9, r.y + 10, 14, None);
    p.label(
        r.x + 28,
        r.y + 9,
        62,
        "Welcome",
        13,
        pal.tab_dim,
        cw_scene::Style::new(false, true, cw_scene::Lang::Auto),
        Align::Left,
    );
    presentational(p);
    exposed_label(p, Rect::new(r.x + 28, r.y + 8, 60, 16), "Welcome");
    let close = Rect::new(r.x + 91, r.y + 6, 21, 21);
    exposed(
        p,
        Rect::new(close.x - 2, r.y + 2, 25, 29),
        "welcome-tab-actions",
        "toolbar",
        "Tab actions",
    );
    icons::glyph(p, "close-small", close.x + 2, close.y + 2, 16, pal.tab_fg);
    exposed_button(p, close, "welcome-close", "Close (Ctrl+W)");
    let right = r.x + r.width as i32 - 8;
    exposed(
        p,
        Rect::new(right - 48, r.y + 1, 48, 31),
        "welcome-editor-actions",
        "toolbar",
        "Editor actions",
    );
    icons::glyph(p, "split", right - 45, r.y + 8, 16, pal.fg);
    exposed_button(
        p,
        Rect::new(right - 48, r.y + 5, 22, 23),
        "welcome-split",
        "Split Editor Right (Ctrl+\\) [Alt] Split Editor Down",
    );
    icons::glyph(p, "ellipsis", right - 21, r.y + 8, 16, pal.fg);
    exposed_button(
        p,
        Rect::new(right - 22, r.y + 5, 22, 23),
        "welcome-more",
        "More Actions",
    );
    // The page.
    let body = Rect::new(r.x, r.y + 32, r.width, r.height.saturating_sub(32 + 46));
    exposed(
        p,
        body,
        "welcome-page",
        "document",
        "Overview of how to get up to speed with your editor.",
    );
    // Two columns, 346 px each, centred with 57 px between them.
    let col: u32 = 346;
    let x = r.x + (r.width as i32 - (2 * col as i32 + 57)) / 2;
    let x2 = x + col as i32 + 57;
    // The page sits 112 px down in a full-height group and rises as the group shortens
    // (46 px down with the panel open), as measured on 1.143.
    let y = r.y + (46 + (r.height as i32 - 347) * 66 / 199).clamp(46, 112);
    let heading = |p: &mut Painter, x: i32, y: i32, text: &str| {
        exposed(
            p,
            Rect::new(x, y, col, 22),
            &format!("welcome-heading:{text}"),
            "heading",
            text,
        );
        // 1.143's section headings are set in 20 px.
        text_label(p, x, y - 2, col, text, 20, pal.fg);
    };
    heading(p, x, y, "Start");
    for (i, (text, target, symbol)) in [
        (
            "New File...",
            "code:cmd:workbench.action.files.newUntitledFile",
            "new-file",
        ),
        ("Open File...", "code:ax:welcome-open-file", "go-to-file"),
        (
            "Open Folder...",
            "code:cmd:workbench.action.files.openFolder",
            "folder-opened",
        ),
        (
            "Clone Git Repository...",
            "code:ax:welcome-clone",
            "source-control",
        ),
        ("Connect to...", "code:ax:welcome-connect", "remote"),
    ]
    .into_iter()
    .enumerate()
    {
        let ry = y + 26 + i as i32 * 32;
        exposed(
            p,
            Rect::new(x, ry, col, 33),
            &format!("welcome-entry:{i}"),
            "option",
            "",
        );
        icons::glyph(p, symbol, x + 4, ry + 8, 16, pal.link);
        let tw = label(p, x + 28, ry + 7, 260, text, 13, pal.link);
        presentational(p);
        p.region(Rect::new(x + 2, ry + 2, tw + 30, 29), target, text);
    }
    heading(p, x2, y, "Walkthroughs");
    let card = Rect::new(x2, y + 34, col.saturating_sub(16), 70);
    p.box_(card, pal.side, 4);
    p.region(
        card,
        "code:ax:welcome-get-started",
        "Get started with VS Code Customize your editor, learn the basics, and start coding",
    );
    icons::glyph(p, "star", card.x + 8, card.y + 8, 16, pal.link);
    let titles = |p: &mut Painter, x: i32, y: i32, text: &str| {
        let tw = p.measure(text, 13, true) + 2;
        exposed(
            p,
            Rect::new(x, y, tw, 16),
            &format!("welcome-heading:{text}"),
            "heading",
            text,
        );
        bold(p, x, y - 1, tw + 4, text, 13, pal.fg);
        presentational(p);
        exposed_label(p, Rect::new(x, y, tw, 16), text);
    };
    titles(p, card.x + 34, card.y + 8, "Get started with VS Code");
    let mark = p.scene.nodes.len();
    let dh = p.paragraph(
        card.x + 34,
        card.y + 26,
        card.width.saturating_sub(42),
        "Customize your editor, learn the basics, and start coding",
        13,
        pal.desc,
    );
    presentational_since(p, mark);
    exposed_label(
        p,
        Rect::new(card.x + 34, card.y + 27, card.width.saturating_sub(41), dh),
        "Customize your editor, learn the basics, and start coding",
    );
    let card2 = Rect::new(x2, card.y + 85, col.saturating_sub(16), 32);
    p.box_(card2, pal.side, 4);
    p.region(
        card2,
        "code:ax:welcome-fundamentals",
        "Learn the Fundamentals",
    );
    icons::glyph(p, "light-bulb", card2.x + 8, card2.y + 8, 16, pal.link);
    let tw = p.measure("Learn the Fundamentals", 13, true) + 2;
    exposed(
        p,
        Rect::new(card2.x + 34, card2.y + 8, tw, 16),
        "welcome-heading:Learn the Fundamentals",
        "heading",
        "Learn the Fundamentals",
    );
    bold(
        p,
        card2.x + 34,
        card2.y + 7,
        tw + 4,
        "Learn the Fundamentals",
        13,
        pal.fg,
    );
    let ry = y + 202;
    heading(p, x, ry, "Recent");
    let lx = text_label(
        p,
        x,
        ry + 28,
        200,
        "You have no recent folders,",
        13,
        pal.fg,
    );
    let link_x = x + lx as i32 + 3;
    let link_w = label(p, link_x, ry + 28, 120, "open a folder", 13, pal.link);
    presentational(p);
    p.region(
        Rect::new(link_x, ry + 30, link_w, 16),
        "code:ax:welcome-open-a-folder",
        "open a folder",
    );
    text_label(
        p,
        link_x + link_w as i32 + 1,
        ry + 28,
        100,
        "to start.",
        13,
        pal.fg,
    );
    // Show the Welcome page on startup: off, as this window's settings have it.
    // At the foot of the group, or below Recent when the group is too short for that.
    // Centred, with its label, under the two columns.
    let pair = 28 + p.measure("Show welcome page on startup", 13, false);
    let cb = Rect::new(
        x + (2 * col as i32 + 57) / 2 - pair as i32 / 2,
        (r.y + r.height as i32 - 37).max(ry + 63),
        19,
        18,
    );
    p.border(cb, pal.input, 3, pal.input_border);
    exposed(
        p,
        cb,
        "welcome-startup",
        "checkbox",
        "When checked, this page will be shown on startup.",
    );
    unchecked(p);
    text_label(
        p,
        cb.x + 28,
        cb.y,
        260,
        "Show welcome page on startup",
        13,
        pal.fg,
    );
    let _ = app;
}

fn watermark(app: &Workbench, p: &mut Painter, r: Rect) {
    // 1.143's letterpress, alone: 250 px across (its box is 290 wide less 20 px a side),
    // smaller in a smaller group; centred, and 11 px higher in a group tall enough to hold
    // the row of hints it keeps below it (empty in a window with a folder open). Drawn, not
    // exposed.
    let size = 272.min(r.width).min(r.height);
    let cx = r.x + r.width as i32 / 2;
    let cy = r.y + r.height as i32 / 2 - if r.height >= 400 { 11 } else { 0 };
    // Darker than the editor's background in the dark theme, as the page's image is.
    let faint = if app.settings.dark {
        Color(0, 0, 0, 82)
    } else {
        Color(0, 0, 0, 14)
    };
    let mark = p.scene.nodes.len();
    icons::logo(
        p,
        cx - size as i32 / 2,
        cy - size as i32 / 2,
        size,
        Some(faint),
    );
    presentational_since(p, mark);
}

/// A tab's width as 1.143 lays it out: 28 px before the name, 31 after it for the close
/// button, and 17 more for a source-control letter.
fn tab_width(p: &Painter, tab: &Tab, letter: bool) -> u32 {
    let name = p.measure(&tab.name(), 13, false);
    (name + 59 + if letter { 17 } else { 0 }).clamp(80, 260)
}

/// A tab's name as the page announces it: a preview tab says so.
fn tab_title(tab: &Tab) -> String {
    if tab.preview {
        format!("{}, preview", tab.name())
    } else {
        tab.name()
    }
}

/// The editor group's tabs as VS Code 1.143 exposes them: a tab list of tabs, the active
/// tab's close button in a "Tab actions" tool bar, the file's source-control letter as a
/// label, and the "Editor actions" tool bar at the right.
fn tabs(app: &Workbench, p: &mut Painter, pal: &Pal, r: Rect, group: usize) {
    p.hline(r.x, r.y + TABS_H as i32 - 1, r.width, pal.border);
    let actions = 86;
    exposed(
        p,
        Rect::new(r.x + 1, r.y + 1, r.width.saturating_sub(actions), 32),
        &format!("tabs:{group}"),
        "tablist",
        "",
    );
    let mut x = r.x;
    let shown = app.group_active(group);
    for i in app.group_tabs(group) {
        let tab = &app.tabs[i];
        // The file's source-control letter, shown beside its name.
        let letter = app
            .rel(&tab.path)
            .and_then(|rel| {
                app.scm
                    .changes
                    .iter()
                    .chain(&app.scm.staged)
                    .find(|(_, p)| *p == rel)
            })
            .map(|(s, _)| s.to_string());
        let tw = tab_width(p, tab, letter.is_some());
        if x + tw as i32 > r.x + r.width as i32 - actions as i32 {
            break;
        }
        let active = shown == Some(i);
        let t = Rect::new(x, r.y, tw, TABS_H);
        p.box_(
            t,
            if active {
                pal.tab_active
            } else {
                pal.tab_inactive
            },
            0,
        );
        if active {
            p.box_(Rect::new(x, r.y, tw, 1), pal.accent, 0);
        } else {
            p.hline(x, r.y + TABS_H as i32 - 1, tw, pal.border);
        }
        p.vline(x + tw as i32 - 1, r.y, TABS_H, pal.border);
        p.region(
            Rect::new(x + 1, r.y + 1, tw.saturating_sub(1), 31),
            &format!("code:tab:{i}"),
            &tab_title(tab),
        );
        announce(p, "tab", Some(active), None);
        let fg = if active { pal.tab_fg } else { pal.tab_dim };
        match tab.kind {
            TabKind::Settings => icons::glyph(p, "gear", x + 10, r.y + 10, 14, fg),
            _ => {
                let name = tab.name();
                let (glyph, c) = glyphs::file_glyph(tab.lang, &name);
                p.label(x + 8, r.y + 11, 20, glyph, 10, c, true, Align::Left);
                presentational(p);
            }
        }
        // A preview tab's title is set in italic, as VS Code sets it apart.
        let title = if tab.preview { pal.tab_dim } else { fg };
        let room = tw.saturating_sub(if letter.is_some() { 76 } else { 59 });
        if room > 0 {
            let nw = p.label(
                x + 28,
                r.y + 9,
                room,
                &tab.name(),
                13,
                title,
                cw_scene::Style::new(false, tab.preview, cw_scene::Lang::Auto),
                Align::Left,
            );
            presentational(p);
            // A preview tab's italic name is a span of its own, which the page exposes.
            if tab.preview {
                exposed_label(p, Rect::new(x + 28, r.y + 8, nw.max(1), 16), &tab.name());
            }
        }
        if let Some(letter) = &letter {
            text_label(p, x + tw as i32 - 41, r.y + 8, 12, letter, 12, fg);
        }
        let close = Rect::new(x + tw as i32 - 27, r.y + 6, 21, 21);
        // Every tab has its Tab actions; an inactive tab's close button is drawn on hover
        // only, but the page exposes it all the same.
        exposed(
            p,
            Rect::new(close.x - 2, r.y + 2, 25, 29),
            &format!("tab-actions:{i}"),
            "toolbar",
            "Tab actions",
        );
        if tab.dirty() {
            p.circle(close.x + 10, close.y + 10, 4, fg);
        } else if active {
            icons::glyph(p, "close-small", close.x + 2, close.y + 2, 16, fg);
        }
        p.region(close, &format!("code:tab-close:{i}"), "Close (Ctrl+W)");
        x += tw as i32;
    }
    // Editor actions, right to left: More Actions, Split Editor Right, and Open Changes for
    // a file with changes.
    let right = r.x + r.width as i32 - 8;
    let changed = app
        .active_tab()
        .and_then(|t| app.rel(&t.path))
        .is_some_and(|rel| {
            app.scm
                .changes
                .iter()
                .chain(&app.scm.staged)
                .any(|(_, p)| *p == rel)
        });
    // A Markdown file adds its two preview buttons, as 1.143's Markdown extension does.
    let markdown = app
        .active_tab()
        .is_some_and(|t| t.lang == Language::Markdown && t.kind == TabKind::File);
    let n = 2 + i32::from(changed) + 2 * i32::from(markdown);
    let ax = right - 26 * n + 4;
    exposed(
        p,
        Rect::new(ax, r.y + 1, (26 * n - 4) as u32, 31),
        &format!("editor-actions:{group}"),
        "toolbar",
        "Editor actions",
    );
    let mut bx = ax;
    if changed {
        icons::glyph(p, "git-compare", bx + 3, r.y + 8, 16, pal.fg);
        exposed_button(
            p,
            Rect::new(bx, r.y + 5, 22, 23),
            "open-changes",
            "Open Changes",
        );
        bx += 26;
    }
    if markdown {
        for (key, name) in [
            (
                "open-preview-side",
                "Open Preview to the Side (Ctrl+K V) [Alt] Open Preview",
            ),
            ("open-as-preview", "Open as Preview"),
        ] {
            icons::glyph(p, "split", bx + 3, r.y + 8, 16, pal.fg);
            exposed_button(p, Rect::new(bx, r.y + 5, 22, 23), key, name);
            bx += 26;
        }
    }
    icons::glyph(p, "split", bx + 3, r.y + 8, 16, pal.fg);
    exposed_button(
        p,
        Rect::new(bx, r.y + 5, 22, 23),
        "split-editor",
        "Split Editor Right (Ctrl+\\) [Alt] Split Editor Down",
    );
    bx += 26;
    icons::glyph(p, "ellipsis", bx + 3, r.y + 8, 16, pal.fg);
    exposed_button(
        p,
        Rect::new(bx, r.y + 5, 22, 23),
        "editor-more",
        "More Actions",
    );
    // Run, for a file that can run: VS Code's run button comes with a language's
    // extension, which the page here does not expose.
    let run = Rect::new(ax - 28, r.y + 6, 24, 22);
    let id = match app.active_tab().map(|t| t.lang) {
        Some(Language::Python) => "python.execInTerminal",
        _ => "workbench.action.terminal.runActiveFile",
    };
    if app.enabled(id).is_ok() {
        let mark = p.scene.nodes.len();
        icons::play(p, run.x + 4, run.y + 3, 16, pal.fg);
        p.region(
            run,
            &format!("code:cmd:{id}"),
            if id.starts_with("python") {
                "Run Python File"
            } else {
                "Run Active File"
            },
        );
        presentational_since(p, mark);
    }
}

fn breadcrumbs(app: &Workbench, p: &mut Painter, pal: &Pal, tab: &Tab, r: Rect) {
    p.box_(r, pal.editor, 0);
    let (parts, root): (Vec<&str>, bool) = match app.rel(&tab.path) {
        Some(rel) => (
            rel.split('/')
                .collect::<Vec<_>>()
                .into_iter()
                .map(|s| {
                    let start = tab.path.len() - rel.len();
                    let off = rel.find(s).unwrap_or(0);
                    &tab.path[start + off..start + off + s.len()]
                })
                .collect(),
            true,
        ),
        None => (tab.path.trim_start_matches('/').split('/').collect(), false),
    };
    // Each part is an option the page leaves unnamed, its text a label: a folder with its
    // icon, the file with its own, each followed by a chevron.
    exposed(p, r, "crumbs", "list", "");
    let mut x = r.x + 1;
    let mut acc = String::new();
    for (i, part) in parts.iter().enumerate() {
        if x > r.x + r.width as i32 - 40 {
            break;
        }
        let last = i + 1 == parts.len();
        let start = x;
        if last {
            let (glyph, c) = glyphs::file_glyph(tab.lang, part);
            p.label(x + 4, r.y + 5, 18, glyph, 9, c, true, Align::Left);
            presentational(p);
            x += 22;
        } else {
            icons::glyph(p, "folder", x + 1, r.y + 4, 14, pal.desc);
            x += 16;
        }
        let tw = p.measure(part, 13, false);
        if !acc.is_empty() {
            acc.push('/');
        }
        acc.push_str(part);
        let width = tw + if last { 8 } else { 16 };
        let option = Rect::new(start, r.y, (x - start) as u32 + width, r.height);
        if !last && root {
            p.region(option, &format!("code:crumb:{acc}"), "");
            announce(p, "option", None, None);
        } else {
            exposed(p, option, &format!("crumb:{i}"), "option", "");
        }
        // Its text is a label of the page's own.
        text_label(
            p,
            x,
            r.y + 1,
            (r.x + r.width as i32 - x).max(0) as u32,
            part,
            13,
            if last { pal.fg } else { pal.desc },
        );
        x += tw as i32;
        if !last {
            icons::glyph(p, "chevron-right", x + 2, r.y + 5, 12, pal.desc);
            x += 16;
        }
    }
    // A Markdown file names the editor it is open in at the bar's right end, a button that
    // reopens it with another (1.143's Markdown preview extension).
    if tab.lang == Language::Markdown && r.width > 200 {
        let b = Rect::new(r.x + r.width as i32 - 86, r.y, 86, r.height);
        label(p, b.x + 6, r.y + 3, 78, "Text Editor", 12, pal.desc);
        presentational(p);
        exposed_button(p, b, "reopen-with", "Text Editor");
    }
}

fn settings_editor(app: &Workbench, p: &mut Painter, pal: &Pal, r: Rect) {
    p.box_(r, pal.editor, 0);
    let x = r.x + 40;
    let w = r.width.saturating_sub(80);
    label(p, x, r.y + 16, w, "User", 13, pal.fg);
    p.box_(Rect::new(x, r.y + 38, 36, 1), pal.accent, 0);
    p.hline(r.x + 20, r.y + 40, r.width.saturating_sub(40), pal.border);
    let mut y = r.y + 56;
    let s = app.settings;
    // Four settings share the height there is; the description goes before it squeezes.
    let step = ((r.height.saturating_sub(84)) / 4).clamp(52, 96) as i32;
    let roomy = step >= 72;
    let mut row =
        |p: &mut Painter, title: &str, detail: &str, choices: Vec<(String, String, bool)>| {
            let mut cx = x;
            let first = title.find(": ").map_or(0, |i| i + 2);
            label(p, x, y, w, &title[..first], 13, pal.fg);
            bold(
                p,
                x + p.measure(&title[..first], 13, false) as i32,
                y,
                w,
                &title[first..],
                13,
                pal.fg,
            );
            if roomy {
                label(p, x, y + 22, w, detail, 13, pal.desc);
            }
            let chips = y + if roomy { 44 } else { 22 };
            for (text, target, on) in choices {
                let bw = p.measure(&text, 13, false) + 20;
                let b = Rect::new(cx, chips, bw, 24);
                p.border(
                    b,
                    if on { pal.option_on } else { pal.input },
                    2,
                    if on { pal.accent } else { pal.input_border },
                );
                if target.is_empty() {
                    inert(p, b, &format!("{title}: {text}"));
                } else {
                    p.region(b, &target, &text);
                }
                p.label(b.x, b.y + 3, bw, &text, 13, pal.fg, false, Align::Center);
                cx += bw as i32 + 6;
            }
            y += step;
        };
    row(
        p,
        "Workbench: Color Theme",
        "Specifies the color theme used in the workbench.",
        vec![
            (
                "Default Dark Modern".into(),
                "code:settings:theme:dark".into(),
                s.dark,
            ),
            (
                "Default Light Modern".into(),
                "code:settings:theme:light".into(),
                !s.dark,
            ),
        ],
    );
    row(
        p,
        "Editor: Font Size",
        &format!(
            "Controls the font size in pixels. Currently {}.",
            s.font_size
        ),
        vec![
            ("−".into(), "code:settings:font:-".into(), false),
            (s.font_size.to_string(), String::new(), false),
            ("+".into(), "code:settings:font:+".into(), false),
        ],
    );
    row(
        p,
        "Editor: Tab Size",
        "The number of spaces a tab is equal to.",
        [2, 4, 8]
            .into_iter()
            .map(|n| {
                (
                    n.to_string(),
                    format!("code:settings:tab:{n}"),
                    s.tab_size == n,
                )
            })
            .collect(),
    );
    row(
        p,
        "Editor: Word Wrap",
        "Controls how lines should wrap.",
        vec![
            ("off".into(), "code:settings:wrap".into(), !s.word_wrap),
            ("on".into(), "code:settings:wrap".into(), s.word_wrap),
        ],
    );
    row(
        p,
        "Editor: Render Whitespace",
        "Controls how the editor should render whitespace characters.",
        vec![
            (
                "none".into(),
                "code:settings:whitespace".into(),
                !s.render_whitespace,
            ),
            (
                "all".into(),
                "code:settings:whitespace".into(),
                s.render_whitespace,
            ),
        ],
    );
    label(
        p,
        x,
        y,
        w,
        &format!("Saved to {}", app.settings_path()),
        12,
        pal.desc,
    );
}

/// Width of the minimap, when the editor is wide enough to have one.
pub const MINIMAP_W: u32 = 76;
/// A minimap row is two pixels tall and a character is one pixel wide, so a page of
/// code is a page of the map.
pub const MINIMAP_ROW: u32 = 2;

/// The minimap: every row of the file as a line of coloured slices, the part on screen
/// lit, and the whole thing a drag surface that scrolls the editor to where it is
/// pressed (`code:minimap:<first row of the map>:<rows it holds>`).
#[allow(clippy::too_many_arguments)]
fn minimap(
    app: &Workbench,
    p: &mut Painter,
    pal: &Pal,
    tab: &Tab,
    r: Rect,
    rows: &[(usize, usize)],
    first: usize,
    cap: usize,
    group: usize,
) {
    let text = &tab.doc.text;
    let holds = (r.height / MINIMAP_ROW).max(1) as usize;
    // The map scrolls only once the file is longer than it: a short file sits still.
    let map_first = if rows.len() <= holds {
        0
    } else {
        let over = rows.len() - holds;
        let travel = rows.len().saturating_sub(cap).max(1);
        (first * over / travel).min(over)
    };
    p.box_(r, pal.editor, 0);
    p.vline(r.x, r.y, r.height, pal.border);
    let spans = syntax::lines(tab.lang, text);
    let mut line_starts = vec![0usize];
    for (i, b) in text.bytes().enumerate() {
        if b == b'\n' {
            line_starts.push(i + 1);
        }
    }
    let line_of = |pos: usize| line_starts.partition_point(|s| *s <= pos).saturating_sub(1);
    for (i, &(s, e)) in rows.iter().enumerate().skip(map_first).take(holds) {
        let y = r.y + ((i - map_first) as u32 * MINIMAP_ROW) as i32;
        let line = line_of(s);
        let ls = line_starts[line];
        let lead = text[s..e].len() - text[s..e].trim_start().len();
        if s + lead >= e {
            continue;
        }
        let row_spans = spans.get(line).cloned().unwrap_or_default();
        let column = |pos: usize| {
            (columns(&text[s..pos.clamp(s, e)], app.settings.tab_size) as u32).min(r.width - 4)
        };
        // The line as a bar, with each coloured token drawn over it.
        let x0 = r.x + 2 + column(s + lead) as i32;
        let x1 = r.x + 2 + column(e) as i32;
        if x1 > x0 {
            p.box_(
                Rect::new(x0, y, (x1 - x0) as u32, MINIMAP_ROW.saturating_sub(1)),
                pal.whitespace,
                0,
            );
        }
        for sp in row_spans
            .iter()
            .filter(|sp| ls + sp.end > s && ls + sp.start < e)
        {
            let a = (ls + sp.start).max(s);
            let b = (ls + sp.end).min(e);
            let (sx, ex) = (r.x + 2 + column(a) as i32, r.x + 2 + column(b) as i32);
            if ex > sx {
                let c = syntax::color(sp.tok, app.settings.dark);
                p.box_(
                    Rect::new(sx, y, (ex - sx) as u32, MINIMAP_ROW.saturating_sub(1)),
                    Color(c.0, c.1, c.2, 190),
                    0,
                );
            }
        }
    }
    // What is on screen, lit, and the surface that drags the view to a row.
    let view_y = r.y + ((first.saturating_sub(map_first) as u32) * MINIMAP_ROW) as i32;
    let view_h = (cap as u32 * MINIMAP_ROW).min(r.height);
    p.box_(
        Rect::new(r.x, view_y, r.width, view_h),
        Color(255, 255, 255, if app.settings.dark { 18 } else { 30 }),
        0,
    );
    p.node(
        r,
        cw_scene::Primitive::Region,
        Some((
            &format!("code:minimap:{group}:{map_first}:{holds}"),
            "Minimap: drag to scroll the editor",
        )),
    );
}

fn text_editor(app: &Workbench, p: &mut Painter, pal: &Pal, tab: &Tab, r: Rect, group: usize) {
    // Monaco keeps its lines, gutter and minimap out of the tree unless a screen reader is
    // on: everything up to the find widget is presentational.
    let mark = p.scene.nodes.len();
    p.box_(r, pal.editor, 0);
    let size = app.settings.font_size;
    let (cw, rh) = cell(size, app.platform);
    let ch = text_cell(size).1;
    let text = &tab.doc.text;
    let lines = tab.doc.line_count();
    let digits = lines.to_string().len().max(2) as u32;
    let gutter = 18 + digits * cw + 26;
    let tx = r.x + gutter as i32;
    // The minimap takes the right edge of a wide enough editor, as VS Code's does.
    let map = r.width >= gutter + MINIMAP_W + 26 * cw;
    let tw = r
        .width
        .saturating_sub(gutter + 14 + if map { MINIMAP_W } else { 0 });
    let vc = (tw / cw).max(1) as usize;
    let cap = (r.height / rh).max(1) as usize;
    let wrap = if app.wraps(tab.lang) { vc } else { 0 };
    let rows = crate::editor_rows(text, wrap);
    let mut cursor = tab.doc.cursor.min(text.len());
    while !text.is_char_boundary(cursor) {
        cursor -= 1;
    }
    let (vrow, char_col) = crate::editor_caret_cell(text, cursor, wrap);
    // The caret's column on screen counts tab stops, not characters.
    let vcol = rows.get(vrow).map_or(char_col, |(s, _)| {
        columns(
            &text[(*s).min(cursor)..cursor],
            app.settings.tab_size.max(1),
        )
    });
    let mut first = tab.scroll.min(rows.len().saturating_sub(1));
    // Monaco reveals the caret when the caret moves, not when the editor shrinks: a caret
    // last moved with the panel closed is followed in the taller editor it had then, and
    // the panel opening over it hides it.
    let follow_cap = if app.panel_open && tab.reveal_panel == Some(false) {
        let body_h = p.scene.height.saturating_sub(STATUS_H);
        ((r.height + panel_height(body_h)) / rh).max(1) as usize
    } else {
        cap
    };
    if tab.follow {
        if vrow < first {
            first = vrow;
        } else if vrow >= first + follow_cap {
            first = vrow + 1 - follow_cap;
        }
    }
    let hs = if wrap == 0 && vcol + 2 > vc {
        vcol + 10 - vc.min(vcol + 10)
    } else {
        0
    };
    let focused = app.focus == Focus::Editor;
    let spans = syntax::lines(tab.lang, text);
    let (sel_a, sel_b) = tab.doc.selection();
    // Every cursor's selection is painted, not only the primary one's.
    let selections: Vec<(usize, usize)> = tab
        .doc
        .all_carets()
        .into_iter()
        .map(|(c, a)| (c.min(a), c.max(a)))
        .filter(|(a, b)| a != b)
        .collect();
    let matches = if app.find.is_some() {
        app_find_matches(app, tab)
    } else {
        vec![]
    };
    let bracket = tab.doc.matching_bracket();
    // Where the debugger has the program stopped, when it is in this file: the
    // innermost frame's line, and the line of the frame on show when it is another.
    let debugging = app.debug.session.as_ref().filter(|s| !s.ended);
    let stopped_line = debugging
        .and_then(|s| s.frames.first())
        .filter(|f| f.path == tab.path)
        .map(|f| f.line);
    let focused_line = debugging
        .filter(|s| s.frame != 0)
        .and_then(super::debug::Session::at)
        .filter(|(path, _)| *path == tab.path)
        .map(|(_, line)| line);
    let problems: Vec<_> = app
        .problems_all()
        .into_iter()
        .filter(|pr| pr.path == tab.path)
        .collect();
    // Line starts, to map rows back to logical lines.
    let mut line_starts = vec![0usize];
    for (i, b) in text.bytes().enumerate() {
        if b == b'\n' {
            line_starts.push(i + 1);
        }
    }
    let line_of = |pos: usize| line_starts.partition_point(|s| *s <= pos).saturating_sub(1);
    let caret_line = line_of(cursor);
    let tab_size = app.settings.tab_size.max(1);
    // Columns on screen: a tab runs on to the next tab stop, and a wide character or an
    // emoji takes two cells.
    let col_in = |from: usize, to: usize| columns(&text[from..to], tab_size);
    for (i, &(s, e)) in rows.iter().enumerate().skip(first).take(cap) {
        let y = r.y + ((i - first) as u32 * rh) as i32;
        let ty = y + (rh as i32 - ch as i32) / 2;
        let line = line_of(s);
        let starts_line = line_starts[line] == s;
        let ls = line_starts[line];
        let col0 = col_in(ls, s);
        let x_of = |pos: usize| -> i32 {
            let c = col_in(s, pos.clamp(s, e)) as i64 - hs as i64;
            tx + (c.clamp(0, vc as i64) as i32) * cw as i32
        };
        if i == vrow && sel_a == sel_b {
            if app.settings.dark {
                p.border(
                    Rect::new(
                        r.x + gutter as i32 - 4,
                        y,
                        r.width.saturating_sub(gutter + 10),
                        rh,
                    ),
                    Color::TRANSPARENT,
                    0,
                    pal.line_highlight,
                );
            } else {
                p.box_(
                    Rect::new(
                        r.x + gutter as i32 - 4,
                        y,
                        r.width.saturating_sub(gutter + 10),
                        rh,
                    ),
                    pal.line_highlight,
                    0,
                );
            }
        }
        // The line the program is stopped on, as the debugger reported it, and the
        // line of the frame selected in the call stack when it is an outer one.
        if stopped_line == Some(line as u32 + 1) && starts_line {
            p.box_(Rect::new(r.x, y, r.width, rh), pal.stopped, 0);
        } else if focused_line == Some(line as u32 + 1) && starts_line {
            p.box_(Rect::new(r.x, y, r.width, rh), pal.focused_frame, 0);
        }
        // Selections, including the newline at the end of a fully selected row.
        for (from, to) in selections.iter().copied() {
            if from > e || to < s {
                continue;
            }
            let a = from.max(s);
            let b = to.min(e);
            let x0 = x_of(a);
            let mut x1 = x_of(b);
            if to > e && e < text.len() {
                x1 += cw as i32 / 2 + 2;
            }
            if x1 > x0 {
                p.box_(Rect::new(x0, y, (x1 - x0) as u32, rh), pal.selection, 0);
            }
        }
        for &(a, b) in &matches {
            if a < e && b > s || (a == b && a >= s && a < e) {
                let current = (a, b) == (sel_a, sel_b);
                let x0 = x_of(a.max(s));
                let x1 = x_of(b.min(e));
                p.box_(
                    Rect::new(x0, y, (x1 - x0).max(2) as u32, rh),
                    if current {
                        pal.match_current
                    } else {
                        pal.match_other
                    },
                    0,
                );
            }
        }
        if let Some((open, close)) = bracket {
            for at in [open, close] {
                if at >= s && at < e {
                    let x0 = x_of(at);
                    p.border(
                        Rect::new(x0, y, cw, rh),
                        Color(0, 100, 0, 26),
                        0,
                        pal.bracket,
                    );
                }
            }
        }
        if starts_line {
            // The gutter: a breakpoint dot where there is one, and a place to click for
            // one where there is not.
            let point = app.debug.at(&tab.path, line as u32 + 1);
            let dot = Rect::new(r.x + 2, y + (rh as i32 - 12) / 2, 14, 12);
            if let Some(point) = point {
                let colour = match (point.enabled, point.verified) {
                    (false, _) => pal.bp_off,
                    (true, Some(false)) => pal.bp_off,
                    _ => pal.bp,
                };
                p.circle(dot.x + 6, dot.y + 6, 5, colour);
                if point.condition.is_some() {
                    // A conditional breakpoint carries the mark VS Code puts on it.
                    mono(p, dot.x + 3, ty, "=", 9, pal.editor);
                }
            }
            let what = match point {
                None => "Set a breakpoint on this line".to_owned(),
                Some(b) => match &b.condition {
                    Some(c) => format!("Remove the breakpoint (stops when {c})"),
                    None => "Remove the breakpoint on this line".to_owned(),
                },
            };
            p.region(
                Rect::new(r.x, y, 16, rh),
                &format!("code:gutter:{group}:{}", line + 1),
                &what,
            );
            let n = (line + 1).to_string();
            let nx = r.x + 18 + (digits as usize - n.len()) as i32 * cw as i32;
            mono(
                p,
                nx,
                ty,
                &n,
                size,
                if line == caret_line {
                    pal.line_no_active
                } else {
                    pal.line_no
                },
            );
        }
        // Tokens: coloured runs, plain text between them.
        let row_spans: Vec<Span> = spans.get(line).cloned().unwrap_or_default();
        let (rs, re) = (s - ls, e - ls);
        let line_text = &text[ls..line_starts
            .get(line + 1)
            .map_or(text.len(), |n| n - 1)
            .max(ls)];
        let mut runs: Vec<(usize, usize, Color)> = Vec::new();
        let mut at = rs;
        let default = syntax::color(syntax::Tok::Text, app.settings.dark);
        for sp in row_spans.iter().filter(|sp| sp.end > rs && sp.start < re) {
            let a = sp.start.max(rs);
            let b = sp.end.min(re);
            if a > at {
                runs.push((at, a, default));
            }
            runs.push((a, b, syntax::color(sp.tok, app.settings.dark)));
            at = b;
        }
        if at < re {
            runs.push((at, re, default));
        }
        for (a, b, color) in runs {
            if a >= b || !line_text.is_char_boundary(a) || !line_text.is_char_boundary(b) {
                continue;
            }
            let start_col = col_in(ls, ls + a).saturating_sub(col0);
            // Tabs are laid out to their stops, so the run is painted with its tabs
            // expanded to the spaces that reach the next one.
            let run: String = expand_tabs(&line_text[a..b], start_col + col0, tab_size);
            let end_col = start_col + cells(&run);
            if end_col <= hs || start_col >= hs + vc {
                continue;
            }
            // The cells of the run inside the horizontal scroll window, by cluster.
            let (from, to) = (hs.saturating_sub(start_col), hs + vc - start_col);
            let clusters = cw_scene::text::terminal::cluster_columns(&run);
            let Some(&(first, first_col)) = clusters.iter().find(|c| c.1 >= from) else {
                continue;
            };
            let last = clusters
                .iter()
                .find(|c| c.1 >= to)
                .map_or(run.len(), |c| c.0);
            let visible = &run[first..last.max(first)];
            let x = tx + ((start_col + first_col - hs) as u32 * cw) as i32;
            mono(p, x, ty, visible, size, color);
        }
        // `editor.renderWhitespace`: a dot for every space and an arrow for every tab.
        if app.settings.render_whitespace {
            let mut col = col0;
            for (i, c) in line_text[rs..re].char_indices() {
                let width = if c == '\t' {
                    tab_size - col % tab_size
                } else {
                    char_cells(c)
                };
                if matches!(c, ' ' | '\t') && col >= hs && col < hs + vc {
                    let x = tx + ((col - hs) as u32 * cw) as i32;
                    mono(
                        p,
                        x,
                        ty,
                        if c == '\t' { "→" } else { "·" },
                        size,
                        pal.whitespace,
                    );
                }
                col += width;
                let _ = i;
            }
        }
        // Squiggles under what a tool reported on this line.
        for pr in problems.iter().filter(|pr| pr.line == line + 1) {
            let lead = line_text.len() - line_text.trim_start().len();
            let from = (pr.col.saturating_sub(1)).max(line_text[..lead].chars().count());
            let len = line_text.chars().count();
            if len == 0 {
                continue;
            }
            let from_byte = line_text
                .char_indices()
                .nth(from.min(len - 1))
                .map_or(0, |(i, _)| i)
                + ls;
            if from_byte >= e || ls + line_text.len() < s {
                continue;
            }
            let x0 = x_of(from_byte.max(s));
            let x1 = x_of((ls + line_text.trim_end().len()).min(e));
            let c = if pr.severity == Severity::Error {
                pal.error
            } else {
                pal.warning
            };
            zigzag(p, x0, x1.max(x0 + 6), y + rh as i32 - 2, c);
        }
    }
    // Sticky scroll, on by default in VS Code 1.143: the lines that open the scopes the
    // top row is in stay at the top of the editor, up to five.
    if first > 0 {
        let top = line_of(rows[first].0);
        let sticky = sticky_lines(text, top, tab.lang);
        let width = r.width.saturating_sub(if map { MINIMAP_W } else { 0 } + 14);
        for (k, ln) in sticky.iter().enumerate() {
            let y = r.y + (k as u32 * rh) as i32;
            p.box_(Rect::new(r.x, y, width, rh), pal.editor, 0);
            let number = (ln + 1).to_string();
            mono(
                p,
                r.x + gutter as i32 - 26 - (number.len() as u32 * cw) as i32,
                y + (rh as i32 - ch as i32) / 2,
                &number,
                size,
                pal.desc,
            );
            let line_text = text.split('\n').nth(*ln).unwrap_or("");
            let shown: String = line_text.chars().take(vc).collect();
            mono(
                p,
                tx,
                y + (rh as i32 - ch as i32) / 2,
                &expand_tabs(&shown, 0, tab_size),
                size,
                pal.fg,
            );
        }
        if !sticky.is_empty() {
            let y = r.y + (sticky.len() as u32 * rh) as i32;
            p.hline(r.x, y, width, Color(0, 0, 0, 90));
        }
    }
    if map {
        minimap(
            app,
            p,
            pal,
            tab,
            Rect::new(
                r.x + r.width as i32 - MINIMAP_W as i32 - 14,
                r.y,
                MINIMAP_W,
                r.height,
            ),
            &rows,
            first,
            cap,
            group,
        );
    }
    // The text area carries its group and the view's geometry, so a click resolves to
    // what is under it in the group it was aimed at.
    let target = format!("code:editor:{group}:{first}:{hs}:{wrap}:{cap}");
    p.region(
        Rect::new(tx, r.y, tw.max(1), r.height),
        &target,
        &format!("{} editor text", tab.name()),
    );
    if focused {
        // One caret per cursor, all of them live.
        for (cursor, _) in tab.doc.all_carets() {
            let cursor = cursor.min(text.len());
            let (row, _) = crate::editor_caret_cell(text, cursor, wrap);
            let col = rows.get(row).map_or(0, |(s, _)| {
                columns(&text[(*s).min(cursor)..cursor], tab_size)
            });
            if row < first || row >= first + cap || col < hs || col > hs + vc {
                continue;
            }
            let x = tx + ((col - hs) as u32 * cw) as i32;
            let y = r.y + ((row - first) as u32 * rh) as i32;
            p.box_(Rect::new(x, y, 2, rh), pal.caret, 0);
        }
    }
    // Scrollbar: the slider is where the view is; the track pages it.
    if rows.len() > cap {
        let track = Rect::new(r.x + r.width as i32 - 14, r.y, 14, r.height);
        let total = rows.len().max(1) as u64;
        let slider_h = ((u64::from(r.height) * cap as u64 / total) as u32)
            .max(20)
            .min(r.height);
        let slider_y = r.y
            + (u64::from(r.height - slider_h) * first as u64 / (total - cap as u64).max(1)) as i32;
        p.box_(Rect::new(track.x, slider_y, 14, slider_h), pal.slider, 0);
        if slider_y > track.y {
            p.region(
                Rect::new(track.x, track.y, 14, (slider_y - track.y) as u32),
                &format!("code:scroll:{group}:{}", first.saturating_sub(cap)),
                "Page up",
            );
        }
        let below = slider_y + slider_h as i32;
        if below < track.y + r.height as i32 {
            p.region(
                Rect::new(
                    track.x,
                    below,
                    14,
                    (track.y + r.height as i32 - below) as u32,
                ),
                &format!(
                    "code:scroll:{group}:{}",
                    (first + cap).min(rows.len().saturating_sub(1))
                ),
                "Page down",
            );
        }
    }
    presentational_since(p, mark);
    // What the page exposes of the editor without a screen reader: its input, named for the
    // mode it is not in, which Monaco keeps on the caret's line, at the text's left edge and
    // a line high: as wide as the text where lines wrap, else no width at all (so out of
    // view). A caret off the screen (scrolled away, or under a panel that opened over it)
    // puts the input one pixel high along the editor's top instead (1.143's
    // TextAreaEditContext, as measured).
    let caret_y = (vrow as i64 - first as i64) * i64::from(rh);
    let shown = vrow >= first && caret_y <= i64::from(r.height);
    let input = if !shown {
        Some(Rect::new(r.x, r.y, r.width.saturating_sub(144), 1))
    } else if wrap > 0 {
        Some(Rect::new(tx, r.y + caret_y as i32, tw, rh))
    } else {
        None
    };
    if let Some(input) = input {
        exposed(
            p,
            input,
            &format!("editor-input:{group}"),
            "textbox",
            EDITOR_INPUT,
        );
    }
    if let Some(find) = &app.find {
        find_widget(app, p, pal, find, &matches, (sel_a, sel_b), r);
    }
    // The editor's context menu hangs from the caret the right click placed.
    if app.context == Some(ContextKind::Editor) {
        let x = tx + ((vcol.saturating_sub(hs)) as u32 * cw) as i32;
        let y = r.y + ((vrow.saturating_sub(first)) as u32 * rh) as i32 + rh as i32;
        context_menu(app, p, pal, ContextKind::Editor, x, y);
    }
}
/// The lines VS Code's sticky scroll keeps above `top`: for Markdown the headings it lies
/// under, each of a higher level than the last; otherwise the lines its indentation opens,
/// outermost first (a line that is only an opening brace stands for the line before it).
pub fn sticky_lines(text: &str, top: usize, lang: Language) -> Vec<usize> {
    let lines: Vec<&str> = text.split('\n').collect();
    let indent = |l: &str| l.len() - l.trim_start().len();
    let mut out = Vec::new();
    if lang == Language::Markdown {
        let mut level = 7;
        for ln in (0..top.min(lines.len())).rev() {
            let t = lines[ln];
            let h = t.chars().take_while(|c| *c == '#').count();
            if h > 0 && h < level && t[h..].starts_with(' ') {
                out.push(ln);
                level = h;
                if level == 1 {
                    break;
                }
            }
        }
    } else {
        let Some(at) = lines.get(top) else {
            return out;
        };
        let mut want = if at.trim().is_empty() {
            usize::MAX
        } else {
            indent(at)
        };
        for ln in (0..top.min(lines.len())).rev() {
            let t = lines[ln];
            if t.trim().is_empty() || indent(t) >= want {
                continue;
            }
            want = indent(t);
            let header = if t.trim() == "{" {
                (0..ln)
                    .rev()
                    .find(|i| !lines[*i].trim().is_empty())
                    .unwrap_or(ln)
            } else {
                ln
            };
            out.push(header);
            if want == 0 {
                break;
            }
        }
    }
    out.reverse();
    out.truncate(5);
    out
}

fn app_find_matches(app: &Workbench, tab: &Tab) -> Vec<(usize, usize)> {
    match &app.find {
        Some(f) => super::find_all(&tab.doc.text, &f.query, f.opts).unwrap_or_default(),
        None => vec![],
    }
}

/// The find widget as VS Code 1.143 lays it out and exposes it: Toggle Replace, the Find
/// box with its three options as check boxes, the result count as a label, Previous and
/// Next Match, Find in Selection and Close; with Replace open, the Replace box, Preserve
/// Case, Replace and Replace All. Buttons with nothing to act on are disabled, not hidden.
fn find_widget(
    app: &Workbench,
    p: &mut Painter,
    pal: &Pal,
    find: &super::Find,
    matches: &[(usize, usize)],
    sel: (usize, usize),
    r: Rect,
) {
    let fw = 420.min(r.width.saturating_sub(40));
    let fh = if find.replace_open { 62 } else { 33 };
    // 4 px below the top of the text, 101 px from the right (1.143).
    let box_ = Rect::new(r.x + r.width as i32 - fw as i32 - 101, r.y + 4, fw, fh);
    let at = |dx: i32, dy: i32, w: u32, h: u32| Rect::new(box_.x + dx, box_.y + dy, w, h);
    p.drop_shadow(box_, 2, 6, 90, 2);
    p.border(box_, pal.widget, 0, pal.widget_border);
    let chev = at(6, 5, 19, fh.saturating_sub(10));
    icons::glyph(
        p,
        if find.replace_open {
            "chevron-down"
        } else {
            "chevron-right"
        },
        chev.x + 2,
        box_.y + 9,
        14,
        pal.fg,
    );
    p.region(chev, "code:find:toggle-replace", "Toggle Replace");
    announce(p, "button", None, Some(find.replace_open));
    // A text box whose shown text is its value.
    let field =
        |p: &mut Painter, b: Rect, value: &str, hint: &str, focused: bool, id: &str, name: &str| {
            let mark = p.scene.nodes.len();
            input_box(p, pal, b, value, hint, focused, id, name);
            for n in &mut p.scene.nodes[mark..] {
                match (&n.interaction, &mut n.semantic) {
                    (Some(_), Some(s)) => s.role = "textbox".into(),
                    _ => {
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
        };
    p.border(
        at(28, 5, 220, 23),
        pal.input,
        0,
        if app.focus == Focus::Find {
            pal.accent
        } else {
            pal.input_border
        },
    );
    field(
        p,
        at(28, 5, 149, 23),
        &find.query,
        "Find",
        app.focus == Focus::Find,
        "code:find-input",
        "Find",
    );
    let check = |p: &mut Painter, b: Rect, text: &str, on: bool, target: &str, name: &str| {
        toggle(p, pal, b, text, on, target, name);
        // `toggle` paints the region, then its glyph: the region is the one before last.
        let n = p.scene.nodes.len();
        if let Some(region) = p.scene.nodes.get_mut(n.saturating_sub(2)) {
            if let Some(s) = &mut region.semantic {
                s.role = "checkbox".into();
            }
            region.state = Some(cw_scene::NodeState {
                checked: Some(on),
                ..region.state.unwrap_or_default()
            });
        }
        presentational(p);
    };
    for (i, (name, text, on, title)) in [
        ("case", "Aa", find.opts.case, "Match Case (Alt+C)"),
        ("word", "ab", find.opts.word, "Match Whole Word (Alt+W)"),
        (
            "regex",
            ".*",
            find.opts.regex,
            "Use Regular Expression (Alt+R)",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        check(
            p,
            at(177 + i as i32 * 22, 7, 21, 20),
            text,
            on,
            &format!("code:find:{name}"),
            title,
        );
    }
    let bad = !find.query.is_empty() && super::find_all("", &find.query, find.opts).is_err();
    let status = if bad {
        "Invalid".to_owned()
    } else if find.query.is_empty() || matches.is_empty() {
        "No results".to_owned()
    } else {
        // The match selected, else the first at or after the cursor (wrapping), as 1.143
        // counts.
        let i = matches
            .iter()
            .position(|m| *m == sel)
            .unwrap_or_else(|| matches.iter().position(|m| m.0 >= sel.0).unwrap_or(0));
        format!("{} of {}", i + 1, matches.len())
    };
    let sw = label(
        p,
        box_.x + 248,
        box_.y + 8,
        68,
        &status,
        12,
        if matches.is_empty() && !find.query.is_empty() {
            pal.error
        } else {
            pal.fg
        },
    );
    // The count is a label of the page's, with the bounds of its line.
    presentational(p);
    exposed_label(
        p,
        Rect::new(box_.x + 248, box_.y + 10, sw.max(1), 14),
        &status,
    );
    let none = matches.is_empty();
    for (i, (target, up, name)) in [
        ("code:find:prev", true, "Previous Match (Shift+Enter)"),
        ("code:find:next", false, "Next Match (Enter)"),
    ]
    .into_iter()
    .enumerate()
    {
        let b = at(318 + i as i32 * 25, 5, 23, 23);
        icons::arrow(
            p,
            b.x + 3,
            b.y + 3,
            16,
            up,
            if none { pal.desc } else { pal.fg },
        );
        p.region(b, target, name);
        if none {
            insensitive(p);
        }
    }
    let sel_box = at(367, 5, 23, 23);
    icons::glyph(p, "select-rect", sel_box.x + 4, sel_box.y + 4, 14, pal.fg);
    exposed(
        p,
        sel_box,
        "find-in-selection",
        "checkbox",
        "Find in Selection (Alt+L)",
    );
    unchecked(p);
    let close = at(392, 6, 23, 22);
    icons::glyph(p, "close", close.x + 5, close.y + 5, 12, pal.fg);
    p.region(close, "code:find:close", "Close (Escape)");
    if find.replace_open {
        p.border(
            at(28, 33, 216, 23),
            pal.input,
            0,
            if app.focus == Focus::Replace {
                pal.accent
            } else {
                pal.input_border
            },
        );
        field(
            p,
            at(28, 33, 193, 23),
            &find.replace,
            "Replace",
            app.focus == Focus::Replace,
            "code:replace-input",
            "Replace",
        );
        let pc = at(221, 35, 21, 20);
        p.label(
            pc.x,
            pc.y + 2,
            pc.width,
            "AB",
            11,
            pal.fg,
            false,
            Align::Center,
        );
        presentational(p);
        exposed(p, pc, "preserve-case", "checkbox", "Preserve Case (Alt+P)");
        unchecked(p);
        for (i, (target, name)) in [
            ("code:find:replace", "Replace (Enter)"),
            ("code:find:replace-all", "Replace All (Ctrl+Alt+Enter)"),
        ]
        .into_iter()
        .enumerate()
        {
            let b = at(246 + i as i32 * 25, 33, 23, 23);
            if i == 0 {
                icons::replace_one(p, b.x + 3, b.y + 3, 16, pal.fg);
            } else {
                icons::replace_all(p, b.x + 3, b.y + 3, 16, pal.fg);
            }
            p.region(b, target, name);
            if none {
                insensitive(p);
            }
        }
    }
}

/// The panel as VS Code 1.143 exposes it: its views as an "Active View Switcher" tab list
/// (Problems, Output, Debug Console, Terminal, Ports), the terminal's "Terminal actions"
/// tool bar, and Maximize Panel and Hide Panel in a tool bar of their own.
fn panel(app: &Workbench, p: &mut Painter, pal: &Pal, r: Rect) {
    p.box_(r, pal.side, 0);
    // 1.143 sets the panel 5 px below the editor, its header 2 px and its body 3 px lower
    // than a panel flush with the editor would have them (measured on its terminal).
    let r = Rect::new(r.x, r.y + 2, r.width, r.height.saturating_sub(2));
    let (errors, warnings) = app.counts();
    let views: [(Option<PanelTab>, &str, &str, &str); 5] = [
        (
            Some(PanelTab::Problems),
            "problems",
            "Problems",
            "Problems (Ctrl+Shift+M)",
        ),
        (
            Some(PanelTab::Output),
            "output",
            "Output",
            "Output (Ctrl+K Ctrl+H)",
        ),
        (
            Some(PanelTab::Debug),
            "debug",
            "Debug Console",
            "Debug Console (Ctrl+Shift+Y)",
        ),
        (
            Some(PanelTab::Terminal),
            "terminal",
            "Terminal",
            "Terminal (Ctrl+`)",
        ),
        (None, "ports", "Ports", "Ports"),
    ];
    let widths: Vec<u32> = views
        .iter()
        .map(|(tab, _, title, _)| {
            let mut w = p.measure(title, 13, false) + 20;
            if *tab == Some(PanelTab::Problems) && errors + warnings > 0 {
                w += 24;
            }
            w
        })
        .collect();
    let total: u32 = widths.iter().sum::<u32>();
    exposed(
        p,
        Rect::new(r.x + 3, r.y + 4, total, 32),
        "panel-views",
        "tablist",
        "Active View Switcher",
    );
    let mut x = r.x + 3;
    for ((tab, name, title, full), width) in views.into_iter().zip(widths) {
        let on = tab == Some(app.panel);
        let tw = p.measure(title, 13, false);
        if on {
            p.box_(Rect::new(x + 10, r.y + 32, tw, 1), pal.accent, 0);
        }
        let hit = Rect::new(x, r.y + 4, width, 32);
        match tab {
            Some(_) => p.region(hit, &format!("code:panel:{name}"), full),
            None => exposed_button(p, hit, name, full),
        }
        announce(p, "tab", Some(on), Some(on));
        text_label(
            p,
            x + 10,
            r.y + 10,
            tw + 2,
            title,
            13,
            if on { pal.fg } else { pal.desc },
        );
        if tab == Some(PanelTab::Problems) && errors + warnings > 0 {
            badge(
                p,
                pal,
                x + tw as i32 + 14,
                r.y + 11,
                errors + warnings,
                pal.badge,
                pal.badge_fg,
            );
        }
        x += width as i32;
    }
    // Maximize Panel and Hide Panel, at the right.
    let right = r.x + r.width as i32;
    exposed(
        p,
        Rect::new(right - 56, r.y + 4, 48, 32),
        "panel-actions",
        "toolbar",
        "",
    );
    let max = Rect::new(right - 56, r.y + 9, 22, 22);
    icons::glyph(p, "screen-full", max.x + 3, max.y + 3, 16, pal.fg);
    exposed_button(p, max, "maximize-panel", "Maximize Panel");
    let close = Rect::new(right - 30, r.y + 9, 22, 22);
    icons::glyph(p, "close", close.x + 5, close.y + 5, 12, pal.fg);
    p.region(close, "code:panel-close", "Hide Panel (Ctrl+J)");
    if app.panel == PanelTab::Terminal {
        exposed(
            p,
            Rect::new(right - 276, r.y + 4, 220, 32),
            "terminal-actions",
            "toolbar",
            "Terminal actions",
        );
        let shell = app
            .terminal()
            .map_or("bash".to_owned(), |t| t.title(&app.home));
        // The button holds the terminal's icon and title, and grows leftwards with it.
        let fw = p.measure(&shell, 11, false) + 27;
        let focus = Rect::new(right - 186 - fw as i32, r.y + 7, fw, 26);
        icons::glyph(p, "terminal", focus.x + 3, focus.y + 6, 14, pal.fg);
        exposed_button(
            p,
            focus,
            "focus-terminal",
            "Focus Terminal (Ctrl+DownArrow) [Alt] Split Terminal (Ctrl+Shift+5)",
        );
        text_label(p, focus.x + 23, focus.y + 3, fw - 23, &shell, 11, pal.fg);
        for (x, w, symbol, target, name) in [
            (
                right - 182,
                22,
                "plus",
                "code:cmd:workbench.action.terminal.new",
                "New Terminal (Ctrl+Shift+`) [Alt] Split Terminal (Ctrl+Shift+5)",
            ),
            (
                right - 163,
                16,
                "chevron-down",
                "code:ax:launch-profile",
                "Launch Profile",
            ),
            (
                right - 143,
                22,
                "split",
                "code:ax:split-terminal",
                "Split Terminal (Ctrl+Shift+5)",
            ),
            (
                right - 117,
                22,
                "trash",
                "code:cmd:workbench.action.terminal.kill",
                "Kill Terminal",
            ),
            (
                right - 91,
                22,
                "more",
                "code:ax:terminal-more",
                "Views and More Actions",
            ),
        ] {
            let b = Rect::new(x, r.y + 9, w, 22);
            icons::glyph(p, symbol, b.x + 3, b.y + 4, 14, pal.fg);
            match target.strip_prefix("code:cmd:") {
                Some(id) => icon_button(p, b, target, name, app.enabled(id)),
                None => {
                    p.region(b, target, name);
                    if matches!(name, "Launch Profile" | "Views and More Actions") {
                        announce(p, "button", None, Some(false));
                    }
                }
            }
        }
    } else if app.panel == PanelTab::Output {
        let b = Rect::new(right - 160, r.y + 9, 80, 22);
        p.border(b, pal.input, 2, pal.input_border);
        label(p, b.x + 6, b.y + 3, 70, "Git", 12, pal.fg);
        p.disabled("Output channel: Git is the only channel on this machine");
    }
    let body = Rect::new(r.x, r.y + 36, r.width, r.height.saturating_sub(36));
    match app.panel {
        PanelTab::Terminal => terminal(app, p, pal, body),
        PanelTab::Problems => problems_panel(app, p, pal, body),
        PanelTab::Debug => debug_console(app, p, pal, body),
        PanelTab::Output => {
            let (cw, rh) = terminal_cell();
            let cap = (body.height / rh).max(1) as usize;
            let skip = app.output.len().saturating_sub(cap);
            let cols = (body.width.saturating_sub(24) / cw) as usize;
            for (i, line) in app.output.iter().skip(skip).enumerate() {
                // The first row's worth of cells: a wide character is never split.
                let shown = match cw_scene::text::terminal::wrap(line, cols).first() {
                    Some(row) if cols > 0 => &line[row.clone()],
                    _ => "",
                };
                mono(
                    p,
                    body.x + 12,
                    body.y + (i as u32 * rh) as i32,
                    shown,
                    TERM_SIZE,
                    pal.fg,
                );
            }
        }
    }
}

fn problems_panel(app: &Workbench, p: &mut Painter, pal: &Pal, r: Rect) {
    let all = app.problems_all();
    if all.is_empty() {
        label(
            p,
            r.x + 20,
            r.y + 4,
            r.width.saturating_sub(30),
            "No problems have been detected in the workspace.",
            13,
            pal.fg,
        );
        return;
    }
    let mut y = r.y;
    let mut last_file = String::new();
    for (i, pr) in all.iter().enumerate() {
        if y > r.y + r.height as i32 - ROW as i32 {
            break;
        }
        if pr.path != last_file {
            last_file = pr.path.clone();
            let name = basename(&pr.path);
            icons::glyph(p, "chevron-down", r.x + 6, y + 4, 14, pal.fg);
            let (glyph, gc) = glyphs::file_glyph(Language::from_path(name), name);
            p.label(r.x + 24, y + 4, 18, glyph, 10, gc, true, Align::Left);
            let nw = label(p, r.x + 44, y + 3, 300, name, 13, pal.fg);
            let dir = app.rel(&pr.path).map_or_else(
                || super::parent(&pr.path).to_owned(),
                |rel| super::parent(&rel).to_owned(),
            );
            let dw = label(p, r.x + 50 + nw as i32, y + 4, 300, &dir, 12, pal.desc);
            let n = all.iter().filter(|q| q.path == pr.path).count();
            badge(
                p,
                pal,
                r.x + 58 + (nw + dw) as i32,
                y + 2,
                n,
                pal.badge,
                pal.badge_fg,
            );
            y += ROW as i32;
        }
        let row = Rect::new(r.x, y, r.width, ROW);
        let c = if pr.severity == Severity::Error {
            pal.error
        } else {
            pal.warning
        };
        if pr.severity == Severity::Error {
            icons::error(p, r.x + 30, y + 3, 16, c);
        } else {
            icons::warning(p, r.x + 30, y + 3, 16, c);
        }
        let mw = label(
            p,
            r.x + 52,
            y + 3,
            r.width.saturating_sub(260),
            &pr.message,
            13,
            pal.fg,
        );
        label(
            p,
            r.x + 58 + mw as i32,
            y + 4,
            240,
            &format!("{}  [Ln {}, Col {}]", pr.source, pr.line, pr.col),
            12,
            pal.desc,
        );
        p.region(row, &format!("code:problem:{i}"), &pr.message);
        y += ROW as i32;
    }
}

fn terminal(app: &Workbench, p: &mut Painter, pal: &Pal, r: Rect) {
    let Some(term) = app.terminal() else {
        return;
    };
    let list_w = if app.terminals.len() > 1 { 150 } else { 0 };
    if list_w > 0 {
        let lx = r.x + r.width as i32 - list_w as i32;
        p.vline(lx, r.y, r.height, pal.border);
        for (i, t) in app.terminals.iter().enumerate() {
            let row = Rect::new(lx + 1, r.y + i as i32 * ROW as i32, list_w - 1, ROW);
            if i == app.term {
                p.box_(row, pal.list_inactive, 0);
            }
            icons::glyph(p, "terminal", row.x + 8, row.y + 4, 14, pal.fg);
            let name = if i == 0 {
                t.name.clone()
            } else {
                format!("{} ({})", t.name, i + 1)
            };
            label(p, row.x + 28, row.y + 3, list_w - 34, &name, 13, pal.fg);
            p.region(row, &format!("code:term-tab:{i}"), &name);
        }
    }
    let (cw, rh) = terminal_cell();
    let x0 = r.x + 20;
    let width = r.width.saturating_sub(list_w + 36);
    let cols = (width / cw).max(1) as usize;
    // xterm's rows are out of the tree, as Monaco's lines are: only its input is exposed.
    let mark = p.scene.nodes.len();
    p.region(
        Rect::new(r.x, r.y, r.width.saturating_sub(list_w), r.height),
        "code:terminal",
        "Terminal",
    );
    // (text, colour, decoration: None, Some(true) success, Some(false) failure)
    let mut lines: Vec<TermLine> = Vec::new();
    let wrap = |lines: &mut Vec<TermLine>, text: &str, c: Color| {
        for raw in text.trim_end_matches('\n').split('\n') {
            if raw.is_empty() {
                lines.push((vec![], None));
                continue;
            }
            for row in cw_scene::wrap_text(raw, cols) {
                lines.push((vec![(row, c)], None));
            }
        }
    };
    // The reference machine's bash prints its prompt uncoloured (no `color_prompt` in its
    // .bashrc), and 1.143 draws no command decorations beside it there.
    let prompt_color = pal.fg;
    for entry in &term.transcript {
        let prompt = crate::prompt_or_sigil(&entry.prompt).to_owned();
        let mut echo = vec![
            (format!("{prompt} "), prompt_color),
            (entry.command.clone(), pal.fg),
        ];
        let total: usize = echo.iter().map(|(t, _)| cells(t)).sum();
        if total > cols {
            let joined: String = echo.iter().map(|(t, _)| t.clone()).collect();
            let start = lines.len();
            wrap(&mut lines, &joined, pal.fg);
            if let Some(first) = lines.get_mut(start) {
                first.1 = Some(!entry.failed());
            }
        } else {
            lines.push((std::mem::take(&mut echo), Some(!entry.failed())));
        }
        if !entry.stdout.is_empty() {
            wrap(&mut lines, &entry.stdout, pal.fg);
        }
        if !entry.stderr.is_empty() {
            wrap(&mut lines, &entry.stderr, pal.term_red);
        }
        if entry.failed() {
            wrap(&mut lines, &entry.status(), pal.term_red);
        }
    }
    let prompt = format!("{} ", crate::prompt_or_sigil(&term.prompt));
    let capacity = (r.height.saturating_sub(8) / rh).max(1) as usize;
    let visible = capacity.saturating_sub(1).max(1);
    let hidden = lines.len().saturating_sub(visible);
    let scroll = term.scroll.min(hidden);
    let first = hidden - scroll;
    let mut y = r.y + 2;
    for (spans, _) in lines.iter().skip(first).take(visible) {
        let mut x = x0;
        for (text, c) in spans {
            mono(p, x, y, text, TERM_SIZE, *c);
            x += (cells(text) as u32 * cw) as i32;
        }
        y += rh as i32;
    }
    presentational_since(p, mark);
    if scroll == 0 {
        let prompt_w = (cells(&prompt) as u32 * cw) as i32;
        let mark = p.scene.nodes.len();
        mono(p, x0, y, &prompt, TERM_SIZE, prompt_color);
        mono(p, x0 + prompt_w, y, &term.input, TERM_SIZE, pal.fg);
        presentational_since(p, mark);
        // The prompt line takes clicks (one places the caret) but is drawn, not exposed.
        p.region(
            Rect::new(
                x0 + prompt_w,
                y,
                width.saturating_sub(prompt_w as u32).max(1),
                rh,
            ),
            "code:terminal-line",
            "Terminal input",
        );
        presentational(p);
        let before = cells(
            term.input
                .get(..term.cursor.min(term.input.len()))
                .unwrap_or(""),
        ) as i32;
        let caret = Rect::new(x0 + prompt_w + before * cw as i32, y, cw, rh);
        // The input: xterm's text area, a cell and a pixel wide at the caret, which VS Code
        // names after the terminal.
        p.region(
            Rect::new(caret.x, y, cw + 1, rh),
            "code:terminal-input",
            &format!(
                "Terminal {}, {} Run the command: Toggle Screen Reader Accessibility Mode for an optimized screen reader experience Use Shift+Alt+F1 for terminal accessibility help",
                app.term + 1,
                term.name
            ),
        );
        announce(p, "textbox", None, None);
        if app.focus == Focus::Terminal {
            p.box_(caret, Color(pal.fg.0, pal.fg.1, pal.fg.2, 200), 0);
        } else {
            p.border(caret, Color::TRANSPARENT, 0, pal.fg);
        }
    }
    let mark = p.scene.nodes.len();
    if hidden > 0 {
        let track_h = r.height.saturating_sub(4);
        let total = lines.len().max(1) as u32;
        let thumb = (track_h * visible as u32 / total).clamp(20, track_h.max(20));
        let travel = track_h.saturating_sub(thumb);
        let top = r.y + 2 + (travel as usize * (hidden - scroll) / hidden.max(1)) as i32;
        let bx = r.x + r.width as i32 - list_w as i32 - 14;
        p.box_(Rect::new(bx, top, 12, thumb), pal.slider, 0);
        if scroll < hidden {
            p.region(
                Rect::new(bx, r.y, 12, (top - r.y).max(1) as u32),
                &format!("code:term-scroll:{}", scroll + visible),
                "Scroll up",
            );
        }
        if scroll > 0 {
            let below = top + thumb as i32;
            p.region(
                Rect::new(bx, below, 12, (r.y + r.height as i32 - below).max(1) as u32),
                &format!("code:term-scroll:{}", scroll.saturating_sub(visible)),
                "Scroll down",
            );
        }
    }
    // xterm's scroll bar is drawn on a canvas, which the page exposes unnamed.
    presentational_since(p, mark);
    exposed(
        p,
        Rect::new(
            r.x + r.width as i32 - 14,
            r.y,
            11,
            r.height.saturating_sub(20),
        ),
        "terminal-canvas",
        "canvas",
        "",
    );
}

fn status_bar(app: &Workbench, p: &mut Painter, pal: &Pal, r: Rect) {
    let bg = if app.workspace().is_none() && app.settings.dark {
        hex(0x1F1F1F)
    } else {
        pal.side
    };
    p.box_(r, bg, 0);
    // The page's status bar, which holds its items, centred in its 32 px.
    exposed(p, r, "statusbar", "statusbar", "");
    let fg = pal.fg;
    let mut x = r.x + 8;
    let y = r.y + 3 + (r.height as i32 - 22) / 2;
    if app.scm.repo == Some(true) {
        icons::glyph(p, "git-branch", x, y + 1, 14, fg);
        let tw = label(p, x + 18, y, 160, &app.scm.branch, 12, fg);
        p.region(
            Rect::new(x - 4, r.y, tw + 26, r.height),
            "code:status:branch",
            &format!("{} (Git) - Checkout Branch/Tag...", app.scm.branch),
        );
        x += tw as i32 + 30;
    }
    let (errors, warnings) = app.counts();
    let start = x;
    icons::error(p, x, y + 1, 14, fg);
    x += 18 + label(p, x + 18, y, 40, &errors.to_string(), 12, fg) as i32 + 6;
    icons::warning(p, x, y + 1, 14, fg);
    x += 18 + label(p, x + 18, y, 40, &warnings.to_string(), 12, fg) as i32 + 4;
    p.region(
        Rect::new(start - 4, r.y, (x - start + 8) as u32, r.height),
        "code:status:problems",
        &format!("Errors: {errors}, Warnings: {warnings}"),
    );
    let Some(tab) = app
        .active_tab()
        .filter(|t| t.kind != TabKind::Settings && t.loaded)
    else {
        return;
    };
    let (line, col) = tab.doc.position();
    let selected = tab.doc.selected_text().chars().count();
    let items: Vec<(String, Option<&str>)> = vec![
        (
            if selected > 0 {
                format!("Ln {}, Col {} ({selected} selected)", line + 1, col + 1)
            } else {
                format!("Ln {}, Col {}", line + 1, col + 1)
            },
            Some("position"),
        ),
        (format!("Spaces: {}", app.settings.tab_size), Some("indent")),
        ("UTF-8".into(), None),
        ((if tab.crlf { "CRLF" } else { "LF" }).into(), Some("eol")),
        (tab.lang.name().into(), Some("language")),
    ];
    let mut rx = r.x + r.width as i32 - 10;
    for (text, target) in items.into_iter().rev() {
        let tw = p.measure(&text, 12, false);
        rx -= tw as i32;
        label(p, rx, y, tw + 2, &text, 12, fg);
        let hit = Rect::new(rx - 5, r.y, tw + 10, r.height);
        match target {
            Some(t) => p.region(hit, &format!("code:status:{t}"), &text),
            None => inert(p, hit, "Encoding: files are read and written as UTF-8"),
        }
        rx -= 14;
    }
}

/// A context menu at `(x, y)`: the same rows a menu-bar menu paints, from the list the
/// context offers, each one either a real command or shown disabled with its reason.
fn context_menu(app: &Workbench, p: &mut Painter, pal: &Pal, kind: ContextKind, x: i32, y: i32) {
    let mac = app.platform == Platform::Mac;
    let items = kind.items();
    let width = items
        .iter()
        .filter_map(|id| commands::command(id))
        .map(|c| {
            p.measure(c.label, 13, false) + p.measure(&display_keys(c.keys, mac), 12, false) + 90
        })
        .max()
        .unwrap_or(220)
        .max(230);
    let height: u32 = items
        .iter()
        .map(|i| if *i == "-" { 9 } else { 26 })
        .sum::<u32>()
        + 8;
    // Kept on screen, as a real menu is.
    let x = x.min(p.scene.width as i32 - width as i32 - 6).max(2);
    let y = y.min(p.scene.height as i32 - height as i32 - 6).max(2);
    let r = Rect::new(x, y, width, height);
    let z = p.z;
    p.z += 6;
    // A click anywhere else closes it, as on every platform.
    p.region(
        Rect::new(0, 0, p.scene.width, p.scene.height),
        "code:menu-close",
        "Close menu",
    );
    p.z += 1;
    p.drop_shadow(r, 5, 10, 110, 3);
    p.border(
        r,
        pal.menu,
        5,
        if app.settings.dark {
            hex(0x454545)
        } else {
            hex(0xCECECE)
        },
    );
    let mut iy = y + 4;
    for id in items {
        if *id == "-" {
            p.hline(x + 10, iy + 4, width.saturating_sub(20), pal.border);
            iy += 9;
            continue;
        }
        let Some(c) = commands::command(id) else {
            continue;
        };
        let row = Rect::new(x + 4, iy, width - 8, 26);
        let enabled = app.enabled(id);
        let color = if enabled.is_ok() { pal.fg } else { pal.desc };
        let keys = display_keys(c.keys, mac);
        let keys_w = p.measure(&keys, 12, false);
        // "Reveal in File Manager" is the platform's own words for it.
        let text = if *id == "revealFileInOS" {
            match app.platform {
                Platform::Mac => "Reveal in Finder",
                Platform::Windows => "Reveal in File Explorer",
                Platform::Linux => "Reveal in Files",
            }
        } else {
            c.label
        };
        label(
            p,
            row.x + 14,
            iy + 4,
            width.saturating_sub(keys_w + 46),
            text,
            13,
            color,
        );
        p.label(
            row.x,
            iy + 5,
            row.width - 14,
            &keys,
            12,
            pal.desc,
            false,
            Align::Right,
        );
        match enabled {
            Ok(()) => p.region(row, &format!("code:cmd:{id}"), text),
            Err(why) => inert(p, row, &format!("{text}: {why}")),
        }
        iy += 26;
    }
    p.z = z;
}

fn menu_overlay(app: &Workbench, p: &mut Painter, pal: &Pal, menu: &str, w: u32, h: u32) {
    // Where the title bar's More sits, which the menus that do not fit drop from.
    let more = frame::menu_more(p, w + 2);
    let shown: Vec<&str> = frame::menu_bar(p, w + 2).iter().map(|m| m.0).collect();
    if menu == "more" {
        let Some((mx, _)) = more else { return };
        p.region(Rect::new(0, 0, w, h), "code:menu-close", "Close menu");
        let hidden: Vec<(&str, &str)> = MENUS
            .iter()
            .filter(|(name, _, _)| *name != "manage" && !shown.contains(name))
            .map(|(name, label, _)| (*name, *label))
            .collect();
        let r = Rect::new(mx - 1, 0, 200, hidden.len() as u32 * 26 + 8);
        p.drop_shadow(r, 5, 10, 110, 3);
        p.border(r, pal.menu, 5, pal.widget_border);
        for (i, (name, text)) in hidden.into_iter().enumerate() {
            let row = Rect::new(r.x + 4, r.y + 4 + i as i32 * 26, 192, 26);
            label(p, row.x + 22, row.y + 4, 150, text, 13, pal.fg);
            icons::glyph(p, "chevron-right", row.x + 170, row.y + 6, 12, pal.fg);
            p.region(row, &format!("code:menu:{name}"), text);
            announce(p, "menuitem", None, None);
        }
        return;
    }
    let Some((_, _, items)) = MENUS.iter().find(|(name, _, _)| *name == menu) else {
        return;
    };
    let mac = app.platform == Platform::Mac;
    p.region(Rect::new(0, 0, w, h), "code:menu-close", "Close menu");
    let width = items
        .iter()
        .filter_map(|id| commands::command(id))
        .map(|c| {
            p.measure(c.label, 13, false) + p.measure(&display_keys(c.keys, mac), 12, false) + 90
        })
        .max()
        .unwrap_or(200)
        .max(240);
    let height: u32 = items
        .iter()
        .map(|i| if *i == "-" { 9 } else { 26 })
        .sum::<u32>()
        + 8;
    let (x, y) = if menu == "manage" {
        (
            ACT_W as i32 + 2,
            (h as i32 - STATUS_H as i32 - height as i32 - 4).max(0),
        )
    } else {
        // A menu More holds drops from More.
        let x = frame::menu_bar(p, w + 2)
            .into_iter()
            .find(|(name, ..)| *name == menu)
            .map(|(_, _, x, _)| x - 1)
            .or(more.map(|(x, _)| x - 1))
            .unwrap_or(36);
        (x, 0)
    };
    let r = Rect::new(x, y, width, height);
    p.drop_shadow(r, 5, 10, 110, 3);
    p.border(
        r,
        pal.menu,
        5,
        if app.settings.dark {
            hex(0x454545)
        } else {
            hex(0xCECECE)
        },
    );
    let mut iy = y + 4;
    for id in items.iter() {
        if *id == "-" {
            p.hline(x + 10, iy + 4, width.saturating_sub(20), pal.border);
            iy += 9;
            continue;
        }
        let Some(c) = commands::command(id) else {
            continue;
        };
        let row = Rect::new(x + 4, iy, width - 8, 26);
        let enabled = app.enabled(id);
        let color = if enabled.is_ok() { pal.fg } else { pal.desc };
        let keys = display_keys(c.keys, mac);
        let keys_w = p.measure(&keys, 12, false);
        label(
            p,
            row.x + 22,
            iy + 4,
            width.saturating_sub(keys_w + 60),
            c.label,
            13,
            color,
        );
        p.label(
            row.x,
            iy + 5,
            row.width - 14,
            &keys,
            12,
            pal.desc,
            false,
            Align::Right,
        );
        match enabled {
            Ok(()) => {
                p.region(row, &format!("code:cmd:{id}"), c.label);
                announce(p, "menuitem", None, None);
            }
            Err(why) => inert(p, row, &format!("{}: {why}", c.label)),
        }
        iy += 26;
    }
}

fn quick_overlay(app: &Workbench, p: &mut Painter, pal: &Pal, w: u32, h: u32) {
    let Some(quick) = &app.quick else { return };
    let mac = app.platform == Platform::Mac;
    p.region(
        Rect::new(0, 0, w, h),
        "code:quick-close",
        "Close Quick Input",
    );
    presentational(p);
    let qw = 600.min(w.saturating_sub(40)).max(200.min(w));
    let x = (w as i32 - qw as i32) / 2;
    let items = app.quick_items();
    let visible = items.len().min(12);
    let list_h = if items.is_empty() {
        26
    } else {
        visible as u32 * ROW
    };
    // Over the title bar, as 1.143 draws quick input: its top 8 px below the window's top
    // (the window shows this content from 35 px down, and lets it draw above), with a title
    // row first when the input has a title (Open Folder).
    let titled = quick.mode == QuickMode::OpenFolder;
    let top = 8 - frame::TITLE_H as i32;
    let input_y = top + if titled { 31 } else { 6 };
    let r = Rect::new(x, top, qw, (input_y - top) as u32 + 30 + list_h + 6);
    p.drop_shadow(r, 6, 12, 120, 3);
    p.border(r, pal.quick, 6, pal.widget_border);
    let placeholder = match quick.mode {
        QuickMode::Open if quick.value.is_empty() => {
            "Search files by name (append : to go to line)"
        }
        QuickMode::Theme => "Select Color Theme",
        QuickMode::Language => "Select Language Mode",
        QuickMode::TabSize => "Select Tab Size for the Current File",
        QuickMode::Eol => "Select End of Line Sequence",
        QuickMode::Branch => "Select a ref to checkout",
        _ => "",
    };
    let ok = quick.mode == QuickMode::OpenFolder;
    if titled {
        p.label(
            x,
            top + 5,
            qw,
            "Open Folder",
            13,
            pal.fg,
            false,
            Align::Center,
        );
        // The title is a label, and its row holds the dialog's own tool bar.
        presentational(p);
        let tw = p.measure("Open Folder", 13, false);
        exposed_label(
            p,
            Rect::new(x + (qw as i32 - tw as i32) / 2, top + 6, tw, 16),
            "Open Folder",
        );
        let hide = Rect::new(x + qw as i32 - 28, top + 3, 22, 22);
        exposed(p, hide, "quick-title-actions", "toolbar", "");
        icons::glyph(p, "eye-off", hide.x + 4, hide.y + 4, 14, pal.fg);
        exposed_button(p, hide, "quick-hide-dot-files", "Hide dot files");
    }
    let input = Rect::new(
        x + 6,
        input_y,
        qw.saturating_sub(if ok { 66 } else { 12 }),
        23,
    );
    // The input's accessible name, as 1.143 gives it in each mode.
    let name = match quick.mode {
        QuickMode::Open if quick.value.starts_with('>') => "Type the name of a command to run.",
        QuickMode::Open => {
            "Search files by name (append : to go to line or @ to go to symbol), or paste a link"
        }
        QuickMode::OpenFolder => "Folder path - Open Folder",
        QuickMode::SaveAs => "File path - Save As",
        _ => placeholder,
    };
    let mark = p.scene.nodes.len();
    input_box(
        p,
        pal,
        input,
        &quick.value,
        placeholder,
        app.focus == Focus::Quick,
        "code:quick-input",
        name,
    );
    // A text box, and what it shows is its value, not labels of the page's.
    for n in &mut p.scene.nodes[mark..] {
        match (&n.interaction, &mut n.semantic) {
            (Some(_), Some(s)) => s.role = "textbox".into(),
            _ => {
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
    if ok {
        button(
            p,
            pal,
            Rect::new(x + qw as i32 - 54, input_y - 1, 35, 26),
            "OK",
            "code:quick-ok",
        );
    }
    let mut y = input_y + 30;
    if items.is_empty() {
        label(p, x + 12, y + 3, qw - 20, "No matching results", 13, pal.fg);
        return;
    }
    let start = quick.selected.saturating_sub(visible.saturating_sub(1));
    for (i, item) in items.iter().enumerate().skip(start).take(visible) {
        let row = Rect::new(x + 4, y, qw - 8, ROW);
        let row_mark = p.scene.nodes.len();
        if i == quick.selected {
            p.box_(row, pal.list_active, 3);
            if !app.settings.dark {
                p.border(row, Color::TRANSPARENT, 3, pal.accent);
            }
        }
        let mut lx = x + 14;
        if quick.mode == QuickMode::Open
            && !quick.value.starts_with('>')
            && !quick.value.starts_with(':')
        {
            let (glyph, c) = glyphs::file_glyph(Language::from_path(&item.label), &item.label);
            p.label(lx, y + 4, 18, glyph, 10, c, true, Align::Left);
            lx += 22;
        }
        // The label, with the characters the query matched picked out.
        let chars: Vec<char> = item.label.chars().collect();
        let mut run = String::new();
        let mut run_hit = false;
        let flush = |p: &mut Painter, run: &mut String, hit: bool, lx: &mut i32| {
            if run.is_empty() {
                return;
            }
            let room = (x + qw as i32 - *lx - 150).max(0) as u32;
            let wdt = p.label(
                *lx,
                y + 3,
                room,
                run,
                13,
                if hit { pal.link } else { pal.fg },
                hit,
                Align::Left,
            );
            *lx += wdt as i32;
            run.clear();
        };
        for (ci, c) in chars.iter().enumerate() {
            let hit = item.hits.contains(&ci);
            if hit != run_hit {
                flush(p, &mut run, run_hit, &mut lx);
                run_hit = hit;
            }
            run.push(*c);
        }
        flush(p, &mut run, run_hit, &mut lx);
        if !item.detail.is_empty() {
            label(
                p,
                lx + 8,
                y + 4,
                (x + qw as i32 - lx - 160).max(0) as u32,
                &item.detail,
                12,
                pal.desc,
            );
        }
        if !item.keys.is_empty() {
            let keys = display_keys(&item.keys, mac);
            let kw = p.measure(&keys, 11, false) + 10;
            let k = Rect::new(x + qw as i32 - kw as i32 - 12, y + 3, kw, 16);
            p.border(
                k,
                if app.settings.dark {
                    Color(128, 128, 128, 44)
                } else {
                    Color(221, 221, 221, 102)
                },
                3,
                if app.settings.dark {
                    Color(51, 51, 51, 153)
                } else {
                    Color(204, 204, 204, 102)
                },
            );
            p.label(k.x, k.y + 1, kw, &keys, 11, pal.fg, false, Align::Center);
        }
        presentational_since(p, row_mark);
        p.region(row, &format!("code:quick:{i}"), &item.label);
        // The folder picker's ".." is never the active item to the page, even while
        // Enter would skip past it.
        announce(
            p,
            "option",
            Some(i == quick.selected && item.label != ".."),
            None,
        );
        y += ROW as i32;
    }
}
