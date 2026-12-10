//! Where FreeCAD's main window puts its parts, shared by drawing and pointer handling.
use crate::desktop_scene::DesktopTheme;
use cw_scene::Rect;

pub const MENU_H: u32 = 22;
pub const STATUS_H: u32 = 24;
pub const REPORT_H: u32 = 96;
pub const TAB_H: u32 = 30;
pub const ROW_H: u32 = 22;
/// The Combo View dock's width with the model tree or a Sketcher panel in it: FreeCAD
/// 1.0.2's 3D view starts 266 px into the window, past the dock and its 4 px splitter.
/// A feature's task panel widens the dock to the panel's own minimum (see `dock`).
pub const COMBO_W: u32 = 262;
/// The document tab bar's height under the 3D view.
pub const DOC_TABS_H: u32 = 30;
/// Navigation cube square, and its margin from the view's top-right corner.
pub const CUBE: u32 = 120;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub w: u32,
    pub h: u32,
    /// The in-window menu bar; macOS shows FreeCAD's menus in the global menu bar.
    pub menu: Option<Rect>,
    pub toolbar: Rect,
    /// The Combo View dock on the left.
    pub combo: Rect,
    pub view: Rect,
    /// The document tabs under the 3D view, one per open document.
    pub tabs: Rect,
    pub report: Option<Rect>,
    pub status: Rect,
}

/// `sketching`: the Sketcher's edit mode, whose toolbars take a fourth row. `dock`: the
/// Combo View's width.
pub fn layout(
    theme: DesktopTheme,
    w: u32,
    h: u32,
    report: bool,
    sketching: bool,
    dock: u32,
) -> Layout {
    let menu_h = if theme == DesktopTheme::Macos {
        0
    } else {
        MENU_H
    };
    let menu = (menu_h > 0).then(|| Rect::new(0, 0, w, menu_h));
    let toolbar_h = super::chrome::height(sketching);
    let toolbar = Rect::new(0, menu_h as i32, w, toolbar_h);
    let top = menu_h + toolbar_h;
    let status = Rect::new(0, h.saturating_sub(STATUS_H) as i32, w, STATUS_H);
    let report_h = if report { REPORT_H.min(h / 4) } else { 0 };
    let report = (report_h > 0).then(|| {
        Rect::new(
            0,
            (h.saturating_sub(STATUS_H + report_h)) as i32,
            w,
            report_h,
        )
    });
    let body_h = h.saturating_sub(top + STATUS_H + report_h).max(1);
    let combo_w = dock.min(w / 2);
    let combo = Rect::new(0, top as i32, combo_w, body_h);
    // FreeCAD's main window shows its documents as tabs, 30 px under the 3D view.
    let view_h = body_h.saturating_sub(DOC_TABS_H).max(1);
    let view = Rect::new(
        combo_w as i32 + 4,
        top as i32,
        w.saturating_sub(combo_w + 4).max(1),
        view_h,
    );
    let tabs = Rect::new(
        view.x,
        top as i32 + view_h as i32,
        view.width,
        body_h - view_h,
    );
    Layout {
        w,
        h,
        menu,
        toolbar,
        combo,
        view,
        tabs,
        report,
        status,
    }
}

impl Layout {
    /// The navigation cube's square, relative to the 3D view.
    pub fn cube(&self) -> Rect {
        Rect::new(self.view.width as i32 - CUBE as i32 - 6, 6, CUBE, CUBE)
    }
}
