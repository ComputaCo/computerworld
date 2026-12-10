//! The closed native applications: KiCad, FreeCAD, the office suite (a spreadsheet, Excel and
//! a database), the video editors, Music, Maps and Visual Studio Code. ComputaCo keeps them
//! private; the open engine (`cw-applications`) carries the base applications and the shells.
//!
//! They join the engine through its registry of outside applications
//! (`cw_applications::apps::external`): [`install`] registers them, and from then on a world
//! launches, draws, snapshots and hashes them exactly as it did when they were variants of
//! `NativeApp` (their state is the same JSON, under the same `app` tag). Call [`install`]
//! before booting a world that installs one (`computerworld_pro::install` does).
#![allow(clippy::too_many_arguments)]
// A build that leaves applications out leaves arms, helpers and arguments unused.
#![cfg_attr(
    not(all(
        feature = "code",
        feature = "freecad",
        feature = "kicad",
        feature = "office",
        feature = "video",
        feature = "music",
        feature = "maps"
    )),
    allow(
        unused_variables,
        unused_mut,
        dead_code,
        unused_imports,
        unreachable_patterns,
        unreachable_code,
        clippy::needless_return
    )
)]

// The closed applications were written inside `cw-applications`, and name its items by
// `crate::` and `super::` paths; these bring the same names into this crate's root.
#[allow(unused_imports)]
pub(crate) use cw_applications::apps::*;
#[allow(unused_imports)]
pub(crate) use cw_applications::*;

#[cfg(feature = "code")]
pub mod code;
#[cfg(feature = "office")]
pub mod database;
#[cfg(feature = "freecad")]
pub mod freecad;
#[cfg(feature = "kicad")]
pub mod kicad;
#[cfg(feature = "maps")]
pub mod maps;
#[cfg(feature = "music")]
pub mod music;
#[cfg(feature = "office")]
pub mod sheet;
#[cfg(feature = "video")]
pub mod video;

use cw_applications::apps::declare::Declaration;
use cw_applications::apps::external::{External, Registration};
use cw_applications::desktop_scene::{DesktopTheme, Painter};
use cw_applications::{AppEffect, AppEnv};
use serde::{Deserialize, Serialize};
use std::any::Any;

/// A variant's tag as `#[serde(rename_all = "snake_case")]` writes it.
fn serde_tag(variant: &str) -> String {
    let mut out = String::with_capacity(variant.len() + 2);
    for (i, ch) in variant.char_indices() {
        if i > 0 && ch.is_uppercase() {
            out.push('_');
        }
        out.push(ch.to_ascii_lowercase());
    }
    out
}

macro_rules! pro_apps {
    ($($(#[$m:meta])* $variant:ident => $module:ident = $tag:literal),+ $(,)?) => {
        /// One closed application. Serialized as `NativeApp` serializes its variants:
        /// internally tagged by `app`.
        #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(tag = "app", rename_all = "snake_case")]
        pub enum ProApp {
            $($(#[$m])* $variant($module::$variant),)+
            /// No application: keeps the type inhabited by a variant when a build's features
            /// name none of the others.
            #[doc(hidden)]
            #[serde(skip)]
            None(std::convert::Infallible),
        }
        impl ProApp {
            /// The applications this build carries, as (kind, tag).
            pub const APPS: &'static [(&'static str, &'static str)] =
                &[$($(#[$m])* ($module::$variant::KIND, $tag),)+];
            fn kind_(&self) -> &'static str {
                match self { $($(#[$m])* Self::$variant(a) => a.kind(),)+ Self::None(never) => match *never {} }
            }
            fn title_(&self, theme: DesktopTheme) -> String {
                match self { $($(#[$m])* Self::$variant(a) => a.title(theme),)+ Self::None(never) => match *never {} }
            }
            fn document_(&self) -> String {
                match self { $($(#[$m])* Self::$variant(a) => a.document(),)+ Self::None(never) => match *never {} }
            }
            fn caption_(&self) -> String {
                match self { $($(#[$m])* Self::$variant(a) => a.caption(),)+ Self::None(never) => match *never {} }
            }
            fn modified_(&self) -> bool {
                match self { $($(#[$m])* Self::$variant(a) => a.modified(),)+ Self::None(never) => match *never {} }
            }
            fn text_(&mut self, text: &str) -> Result<(), String> {
                match self { $($(#[$m])* Self::$variant(a) => a.text(text),)+ Self::None(never) => match *never {} }
            }
            fn key_(&mut self, window: u64, key: &str, clock_us: u64) -> Result<Vec<AppEffect>, String> {
                match self { $($(#[$m])* Self::$variant(a) => a.key(window, key, clock_us),)+ Self::None(never) => match *never {} }
            }
            fn click_(&mut self, window: u64, target: &str, clock_us: u64) -> Result<Vec<AppEffect>, String> {
                match self { $($(#[$m])* Self::$variant(a) => a.click(window, target, clock_us),)+ Self::None(never) => match *never {} }
            }
            fn http_(&mut self, window: u64, tag: &str, status: u16, body: &str) -> Result<Vec<AppEffect>, String> {
                match self { $($(#[$m])* Self::$variant(a) => a.http(window, tag, status, body),)+ Self::None(never) => match *never {} }
            }
            fn offline_(&mut self, tag: &str, reason: &str) {
                match self { $($(#[$m])* Self::$variant(a) => a.offline(tag, reason),)+ Self::None(never) => match *never {} }
            }
            fn page_(&self, page: &mut cw_protocol::Page) {
                match self { $($(#[$m])* Self::$variant(a) => a.page(page),)+ Self::None(never) => match *never {} }
            }
            fn render_(&self, p: &mut Painter, env: &AppEnv<'_>) {
                match self { $($(#[$m])* Self::$variant(a) => a.render(p, env),)+ Self::None(never) => match *never {} }
            }
            /// Launch application `kind`, or `None` when it is not one of these.
            pub fn launch(kind: &str, argument: &str, window: u64, clock_us: u64) -> Option<(Self, Vec<AppEffect>)> {
                $($(#[$m])* if kind == $module::$variant::KIND {
                    let (app, effects) = $module::$variant::launch(argument, window, clock_us);
                    return Some((Self::$variant(app), effects));
                })+
                None
            }
            /// The application whose state `text` is, read as its own type, when `tag` is one
            /// of these.
            pub fn from_json(tag: &str, text: &str) -> Option<Result<Self, String>> {
                let read = |e: serde_json::Error| e.to_string();
                $($(#[$m])* if tag == serde_tag(stringify!($variant)) {
                    return Some(serde_json::from_str::<$module::$variant>(text).map(Self::$variant).map_err(read));
                })+
                None
            }
        }
    };
}

pro_apps! {
    #[cfg(feature = "music")]
    Music => music = "music",
    #[cfg(feature = "maps")]
    Maps => maps = "maps",
    #[cfg(feature = "code")]
    Code => code = "code",
    #[cfg(feature = "freecad")]
    Freecad => freecad = "freecad",
    #[cfg(feature = "office")]
    Spreadsheet => sheet = "spreadsheet",
    #[cfg(feature = "office")]
    Excel => sheet = "excel",
    #[cfg(feature = "office")]
    Database => database = "database",
    #[cfg(feature = "kicad")]
    Kicad => kicad = "kicad",
    #[cfg(feature = "video")]
    Clipchamp => video = "clipchamp",
    #[cfg(feature = "video")]
    Imovie => video = "imovie",
    #[cfg(feature = "video")]
    Kdenlive => video = "kdenlive",
    #[cfg(feature = "video")]
    VideoEditor => video = "video_editor",
}

impl ProApp {
    /// The video editors, whichever platform's.
    #[cfg(feature = "video")]
    pub fn video(&self) -> Option<&video::Editor> {
        match self {
            Self::Clipchamp(a) => Some(&a.0),
            Self::Imovie(a) => Some(&a.0),
            Self::Kdenlive(a) => Some(&a.0),
            Self::VideoEditor(a) => Some(&a.0),
            #[allow(unreachable_patterns)]
            _ => None,
        }
    }
    #[cfg(feature = "video")]
    pub fn video_mut(&mut self) -> Option<&mut video::Editor> {
        match self {
            Self::Clipchamp(a) => Some(&mut a.0),
            Self::Imovie(a) => Some(&mut a.0),
            Self::Kdenlive(a) => Some(&mut a.0),
            Self::VideoEditor(a) => Some(&mut a.0),
            #[allow(unreachable_patterns)]
            _ => None,
        }
    }
    #[cfg(feature = "office")]
    fn book_mut(&mut self) -> Option<&mut sheet::Book> {
        match self {
            Self::Spreadsheet(a) => Some(&mut a.0),
            Self::Excel(a) => Some(&mut a.0),
            #[allow(unreachable_patterns)]
            _ => None,
        }
    }
    /// Menu entries FreeCAD puts in the Mac's global menu bar panel `panel`.
    #[cfg(feature = "freecad")]
    pub fn mac_menu(&self, panel: &str) -> Option<Vec<freecad::MenuEntry>> {
        match self {
            Self::Freecad(a) => a.mac_menu(panel),
            #[allow(unreachable_patterns)]
            _ => None,
        }
    }
    fn field(on: bool, name: &str) -> Option<String> {
        on.then(|| name.to_owned())
    }
}

/// Each method answers what the variant's arm of the same `NativeApp` method answered
/// when these applications were variants of it; an application with no arm of its own
/// answers what that method answered for an application that is neither a web
/// application nor an image editor.
#[allow(unreachable_patterns, unused_variables)]
impl External for ProApp {
    fn kind(&self) -> &'static str {
        self.kind_()
    }
    fn title(&self, theme: DesktopTheme) -> String {
        self.title_(theme)
    }
    fn document(&self) -> String {
        self.document_()
    }
    fn caption(&self) -> String {
        self.caption_()
    }
    fn modified(&self) -> bool {
        self.modified_()
    }
    fn text(&mut self, text: &str) -> Result<(), String> {
        self.text_(text)
    }
    fn key(&mut self, window: u64, key: &str, clock_us: u64) -> Result<Vec<AppEffect>, String> {
        self.key_(window, key, clock_us)
    }
    fn click(
        &mut self,
        window: u64,
        target: &str,
        clock_us: u64,
    ) -> Result<Vec<AppEffect>, String> {
        self.click_(window, target, clock_us)
    }
    fn http(
        &mut self,
        window: u64,
        tag: &str,
        status: u16,
        body: &str,
    ) -> Result<Vec<AppEffect>, String> {
        self.http_(window, tag, status, body)
    }
    fn offline(&mut self, tag: &str, reason: &str) {
        self.offline_(tag, reason)
    }
    fn page(&self, page: &mut cw_protocol::Page) {
        self.page_(page)
    }
    fn render(&self, p: &mut Painter, env: &AppEnv<'_>) {
        self.render_(p, env)
    }
    fn image(&mut self, path: &str, width: u32, height: u32, rgba: Vec<u8>) -> Result<(), String> {
        Err("this application shows no images".into())
    }
    fn image_failed(&mut self, path: &str, reason: &str) {
        #[cfg(feature = "video")]
        if path == cw_applications::TEXT_IMAGE {
            if let Some(v) = self.video_mut() {
                v.text_failed(reason);
                return;
            }
        }
        self.offline(path, reason)
    }
    fn click_at(
        &mut self,
        window: u64,
        target: &str,
        dx: i32,
        dy: i32,
        clock_us: u64,
    ) -> Result<Vec<AppEffect>, String> {
        match self {
            #[cfg(feature = "code")]
            Self::Code(a) => a.click_at(window, target, dx, dy, clock_us),
            #[cfg(feature = "freecad")]
            Self::Freecad(a) => a.click_at(window, target, dx, dy, clock_us),
            #[cfg(feature = "kicad")]
            Self::Kicad(a) => a.click_at(window, target, dx, dy, clock_us),
            other => other.click(window, target, clock_us),
        }
    }
    fn press_at(&mut self, target: &str, dx: i32, dy: i32) -> Result<(), String> {
        match self {
            #[cfg(feature = "code")]
            Self::Code(a) => a.press_at(target, dx, dy),
            _ => Ok(()),
        }
    }
    fn activate(
        &mut self,
        window: u64,
        target: &str,
        clock_us: u64,
    ) -> Result<Vec<AppEffect>, String> {
        match self {
            #[cfg(feature = "code")]
            Self::Code(a) => a.activate(window, target, clock_us),
            #[cfg(feature = "freecad")]
            Self::Freecad(a) => a.activate(window, target, clock_us),
            #[cfg(feature = "office")]
            Self::Spreadsheet(a) => a.activate(window, target, clock_us),
            #[cfg(feature = "office")]
            Self::Excel(a) => a.activate(window, target, clock_us),
            #[cfg(feature = "office")]
            Self::Database(a) => a.activate(window, target, clock_us),
            #[cfg(feature = "kicad")]
            Self::Kicad(a) => a.activate(window, target, clock_us),
            other => other.click(window, target, clock_us),
        }
    }
    fn text_effects(&mut self, window: u64, text: &str) -> Result<Vec<AppEffect>, String> {
        match self {
            #[cfg(feature = "code")]
            Self::Code(a) => a.text_effects(window, text),
            #[cfg(feature = "kicad")]
            Self::Kicad(a) => a.text_effects(window, text),
            #[cfg(feature = "video")]
            other if other.video().is_some() => other.video_mut().unwrap().text(window, text),
            other => other.text(text).map(|()| vec![]),
        }
    }
    fn paste(&mut self, window: u64, text: &str) -> Result<Vec<AppEffect>, String> {
        match self {
            #[cfg(feature = "code")]
            Self::Code(a) => a.paste(window, text),
            #[cfg(feature = "office")]
            Self::Spreadsheet(a) => a.paste(text).map(|()| vec![]),
            #[cfg(feature = "office")]
            Self::Excel(a) => a.paste(text).map(|()| vec![]),
            #[cfg(feature = "office")]
            Self::Database(a) => a.0.paste(text).map(|()| vec![]),
            #[cfg(feature = "video")]
            other if other.video().is_some() => other.video_mut().unwrap().text(window, text),
            other => other.text(text).map(|()| vec![]),
        }
    }
    fn dark_chrome(&self) -> bool {
        match self {
            #[cfg(feature = "code")]
            Self::Code(a) => a.dark(),
            _ => false,
        }
    }
    fn chrome(&self) -> Vec<(String, String)> {
        match self {
            #[cfg(feature = "code")]
            Self::Code(a) => vec![
                ("menu".into(), a.menu.clone().unwrap_or_default()),
                ("sidebar".into(), if a.sidebar { "1" } else { "0" }.into()),
                ("panel".into(), if a.panel_open { "1" } else { "0" }.into()),
                // Go Back has somewhere to go once an editor has been opened.
                (
                    "back".into(),
                    if a.tabs.is_empty() { "0" } else { "1" }.into(),
                ),
                (
                    "quick".into(),
                    if a.quick.is_some() { "1" } else { "0" }.into(),
                ),
                ("enabled".into(), a.enabled_menu_commands().join(",")),
            ],
            #[cfg(feature = "freecad")]
            Self::Freecad(a) => a.chrome(),
            // GNOME Maps' search entry sits in the header bar the frame draws.
            #[cfg(feature = "maps")]
            Self::Maps(a) => vec![
                ("query".into(), a.query.clone()),
                ("typing".into(), if a.typing { "1" } else { "0" }.into()),
            ],
            _ => vec![],
        }
    }
    fn accepts_text(&self) -> bool {
        match self {
            #[cfg(feature = "office")]
            Self::Spreadsheet(a) => a.accepts_text(),
            #[cfg(feature = "office")]
            Self::Excel(a) => a.accepts_text(),
            #[cfg(feature = "office")]
            Self::Database(a) => a.0.accepts_text(),
            #[cfg(feature = "kicad")]
            Self::Kicad(a) => a.accepts_text(),
            #[cfg(feature = "video")]
            other if other.video().is_some() => other.video().unwrap().accepts_text(),
            _ => true,
        }
    }
    fn drags(&self, target: &str) -> bool {
        match self {
            #[cfg(feature = "code")]
            Self::Code(a) => a.drags(target),
            #[cfg(feature = "kicad")]
            Self::Kicad(a) => a.drags(target),
            #[cfg(feature = "freecad")]
            Self::Freecad(a) => a.drags(target),
            #[cfg(feature = "office")]
            Self::Spreadsheet(_) | Self::Excel(_) => sheet::Book::drags(target),
            #[cfg(feature = "video")]
            other if other.video().is_some() => video::Editor::drags(target),
            _ => false,
        }
    }
    fn bytes(
        &mut self,
        window: u64,
        path: &str,
        result: Result<Vec<u8>, String>,
        clock_us: u64,
    ) -> Result<Vec<AppEffect>, String> {
        #[cfg(feature = "freecad")]
        if let Self::Freecad(a) = self {
            a.bytes_loaded(path, result)?;
            return Ok(vec![]);
        }
        #[cfg(feature = "office")]
        if let Self::Database(a) = self {
            a.0.bytes(path, result, clock_us);
            return Ok(vec![]);
        }
        #[cfg(feature = "video")]
        if let Some(v) = self.video_mut() {
            return v.bytes(window, path, result);
        }
        #[cfg(feature = "office")]
        if let Some(book) = self.book_mut() {
            book.bytes(path, result, clock_us);
            return Ok(vec![]);
        }
        Err("this application reads no files".into())
    }
    fn bytes_saved(
        &mut self,
        window: u64,
        path: &str,
        result: Result<(), String>,
    ) -> Result<Vec<AppEffect>, String> {
        // FreeCAD reports a failed write in its Report view; the action fails with it.
        #[cfg(feature = "freecad")]
        if let Self::Freecad(a) = self {
            result?;
            a.written(path);
            return Ok(vec![]);
        }
        #[cfg(feature = "office")]
        if let Self::Database(a) = self {
            a.0.saved(path, result);
            return Ok(vec![]);
        }
        #[cfg(feature = "video")]
        if let Some(v) = self.video_mut() {
            v.saved(path, result);
            return Ok(vec![]);
        }
        #[cfg(feature = "office")]
        if let Some(book) = self.book_mut() {
            book.saved(path, result);
            return Ok(vec![]);
        }
        Err("this application writes no files".into())
    }
    fn pointer_button(&mut self, button: u8) {
        match self {
            #[cfg(feature = "freecad")]
            Self::Freecad(a) => a.pointer_button(button),
            #[cfg(feature = "code")]
            Self::Code(a) => a.button = button,
            _ => {}
        }
    }
    fn takes_secondary(&self, target: &str) -> bool {
        match self {
            #[cfg(feature = "freecad")]
            Self::Freecad(a) => a.drags(target),
            // Visual Studio Code has context menus of its own.
            #[cfg(feature = "code")]
            Self::Code(a) => a.takes_secondary(target),
            _ => false,
        }
    }
    fn wheel(
        &mut self,
        target: &str,
        x: i32,
        y: i32,
        wheel: cw_applications::Wheel,
    ) -> Result<bool, String> {
        match self {
            #[cfg(feature = "freecad")]
            Self::Freecad(a) => a.wheel(target, x, y, wheel.dy),
            #[cfg(feature = "code")]
            Self::Code(a) => a.wheel(target, wheel),
            #[cfg(feature = "office")]
            Self::Spreadsheet(a) => a.0.wheel(target, wheel),
            #[cfg(feature = "office")]
            Self::Excel(a) => a.0.wheel(target, wheel),
            #[cfg(feature = "kicad")]
            Self::Kicad(a) => a.wheel(target, x, y, wheel),
            #[cfg(feature = "office")]
            Self::Database(a) => a.0.wheel(target, wheel),
            #[cfg(feature = "video")]
            other if other.video().is_some() => match other.video_mut() {
                Some(video) => video.timeline_wheel(target, x, wheel),
                None => Ok(false),
            },
            _ => Ok(false),
        }
    }
    fn hovers(&self, target: &str) -> bool {
        match self {
            #[cfg(feature = "kicad")]
            Self::Kicad(a) => a.drags(target),
            #[cfg(feature = "code")]
            Self::Code(a) => a.hovers(target),
            _ => false,
        }
    }
    fn hover(&mut self, window: u64, target: &str, x: i32, y: i32) -> Vec<AppEffect> {
        match self {
            #[cfg(feature = "kicad")]
            Self::Kicad(a) => {
                a.hover(target, x, y);
                vec![]
            }
            #[cfg(feature = "code")]
            Self::Code(a) => a.hover(window, target, x, y),
            _ => vec![],
        }
    }
    fn hover_cursor(&self, target: &str) -> &'static str {
        match self {
            #[cfg(feature = "code")]
            Self::Code(_) if target.starts_with("code:editor:") => "text",
            #[cfg(feature = "code")]
            Self::Code(_) => "pointer",
            _ => "crosshair",
        }
    }
    fn pointer_modifiers(&mut self, modifiers: u8) {
        #[cfg(feature = "code")]
        if let Self::Code(a) = self {
            a.modifiers = modifiers;
        }
    }
    fn pointer(
        &mut self,
        window: u64,
        target: &str,
        phase: cw_applications::PointerPhase,
        x: i32,
        y: i32,
        clock_us: u64,
    ) -> Result<Vec<AppEffect>, String> {
        #[cfg(feature = "freecad")]
        if let Self::Freecad(a) = self {
            return a.pointer(window, target, phase, x, y);
        }
        #[cfg(feature = "code")]
        if let Self::Code(a) = self {
            return a.pointer(target, phase, x, y);
        }
        #[cfg(feature = "office")]
        if let Some(book) = self.book_mut() {
            return book.pointer(target, phase, x, y);
        }
        #[cfg(feature = "kicad")]
        if let Self::Kicad(a) = self {
            return a.pointer(window, target, phase, x, y, clock_us);
        }
        #[cfg(feature = "video")]
        if let Some(v) = self.video_mut() {
            let command = target
                .strip_prefix(video::PREFIX)
                .and_then(|t| t.strip_prefix(':'))
                .ok_or("that surface belongs to another application")?
                .to_owned();
            return v.pointer(window, &command, phase, x, y, clock_us);
        }
        Err("this application has no drag surfaces".into())
    }
    fn listed(&mut self, entries: Vec<String>) -> Result<(), String> {
        #[cfg(feature = "freecad")]
        if let Self::Freecad(a) = self {
            a.listed(entries);
            return Ok(());
        }
        #[cfg(feature = "office")]
        if let Some(book) = self.book_mut() {
            book.listed(entries);
            return Ok(());
        }
        #[cfg(feature = "office")]
        if let Self::Database(a) = self {
            a.0.listed(entries);
            return Ok(());
        }
        #[cfg(feature = "kicad")]
        if let Self::Kicad(a) = self {
            a.listed(entries);
            return Ok(());
        }
        #[cfg(feature = "video")]
        if let Some(v) = self.video_mut() {
            v.listed(entries);
            return Ok(());
        }
        Err("window is not a file manager".into())
    }
    fn image_saved(&mut self, window: u64, path: &str) -> Result<Vec<AppEffect>, String> {
        Err("this application saves no images".into())
    }
    fn text_rasterized(&mut self, width: u32, height: u32, alpha: Vec<u8>) -> Result<(), String> {
        #[cfg(feature = "video")]
        if let Some(v) = self.video_mut() {
            return v.text_rasterized(width, height, alpha);
        }
        Err("this application draws no text into images".into())
    }
    fn busy(&self) -> bool {
        #[cfg(feature = "video")]
        return self.video().is_some_and(video::Editor::busy);
        #[cfg(not(feature = "video"))]
        false
    }
    fn background(&mut self, window: u64) -> Vec<AppEffect> {
        #[cfg(feature = "video")]
        return self
            .video_mut()
            .map(|v| v.background(window))
            .unwrap_or_default();
        #[cfg(not(feature = "video"))]
        vec![]
    }
    fn phone_back(&self, theme: DesktopTheme) -> Option<String> {
        None
    }
    fn phone_nav(&self, theme: DesktopTheme) -> Option<(&'static str, String, String)> {
        None
    }
    fn pull_to_refresh(&self) -> Option<&'static str> {
        None
    }
    fn text_field(&self, mobile: bool) -> Option<String> {
        match self {
            #[cfg(feature = "maps")]
            Self::Maps(a) => Self::field(a.typing, "maps:search-field"),
            #[cfg(feature = "music")]
            Self::Music(a) => Self::field(a.takes_text(), "music:search"),
            // Visual Studio Code types into whatever has its focus, bar the Explorer
            // tree and an editor group with no file open: named by the text box the page
            // focuses (Monaco's input, xterm's text area, the find widget's fields).
            #[cfg(feature = "code")]
            Self::Code(a) => match a.focus {
                code::Focus::Explorer => None,
                code::Focus::Editor if a.active.is_none() => None,
                code::Focus::Editor => Some(format!("code:ax:editor-input:{}", a.focus_group)),
                code::Focus::Terminal => Some("code:terminal-input".into()),
                code::Focus::Search => Some("code:search-input".into()),
                code::Focus::SearchReplace => Some("code:search-replace-input".into()),
                code::Focus::ScmMessage => Some("code:scm-input".into()),
                code::Focus::Quick => Some("code:quick-input".into()),
                code::Focus::Find => Some("code:find-input".into()),
                code::Focus::Replace => Some("code:replace-input".into()),
                code::Focus::Inline => Some("code:inline".into()),
                code::Focus::Debug if a.debug.prompt.is_some() => Some("code:debug-prompt".into()),
                code::Focus::Debug => Some("code:repl-input".into()),
            },
            #[cfg(feature = "freecad")]
            Self::Freecad(a) => Self::field(a.0.field.is_some(), "freecad:field"),
            other => Self::field(other.accepts_text(), "field"),
        }
    }
    fn client_size(&self) -> Option<(u32, u32)> {
        match self {
            #[cfg(feature = "kicad")]
            Self::Kicad(a) => a.client_size(),
            _ => None,
        }
    }
    fn window_origin(&self) -> Option<(i32, i32)> {
        match self {
            #[cfg(feature = "kicad")]
            Self::Kicad(a) => a.window_origin(),
            _ => None,
        }
    }
    fn opens_maximized(&self) -> bool {
        match self {
            #[cfg(feature = "kicad")]
            Self::Kicad(a) => a.opens_maximized(),
            _ => false,
        }
    }
    fn link_key(&self) -> Option<&'static str> {
        match self {
            #[cfg(feature = "kicad")]
            Self::Kicad(_) => Some("kicad"),
            _ => None,
        }
    }
    fn link_revision(&self) -> u64 {
        match self {
            #[cfg(feature = "kicad")]
            Self::Kicad(a) => a.session.revision,
            _ => 0,
        }
    }
    fn share_from(&mut self, other: &dyn External) {
        #[cfg(feature = "kicad")]
        if let (Self::Kicad(a), Some(Self::Kicad(b))) =
            (self, other.as_any().downcast_ref::<Self>())
        {
            a.adopt(b);
        }
    }
    fn instance_key(&self) -> Option<String> {
        match self {
            #[cfg(feature = "kicad")]
            Self::Kicad(a) => Some(a.instance_key()),
            _ => None,
        }
    }
    fn reopen(&mut self, window: u64, argument: &str) -> Vec<AppEffect> {
        match self {
            #[cfg(feature = "kicad")]
            Self::Kicad(a) => a.reopen(window, argument),
            _ => vec![],
        }
    }
    fn files_read(
        &mut self,
        window: u64,
        tag: &str,
        files: Vec<(String, Result<String, String>)>,
    ) -> Result<Vec<AppEffect>, String> {
        match self {
            #[cfg(feature = "kicad")]
            Self::Kicad(a) => Ok(a.files_read(window, tag, files)),
            #[cfg(feature = "code")]
            Self::Code(a) => Ok(a.files_read(window, tag, files)),
            _ => Err("this application reads no files".into()),
        }
    }
    fn tree_listed(
        &mut self,
        window: u64,
        path: &str,
        result: Result<Vec<String>, String>,
    ) -> Result<Vec<AppEffect>, String> {
        match self {
            #[cfg(feature = "kicad")]
            Self::Kicad(a) => Ok(a.tree_listed(window, path, result)),
            _ => Err("this application lists no folder trees".into()),
        }
    }
    fn written_content(
        &mut self,
        window: u64,
        path: &str,
        content: &str,
    ) -> Option<Vec<AppEffect>> {
        match self {
            #[cfg(feature = "code")]
            Self::Code(a) => Some(a.written(window, path, content)),
            #[cfg(feature = "freecad")]
            Self::Freecad(a) => {
                a.written(path);
                Some(vec![])
            }
            #[cfg(feature = "kicad")]
            Self::Kicad(a) => {
                a.written(path);
                Some(vec![])
            }
            _ => None,
        }
    }
    fn tree_listed_at(
        &mut self,
        window: u64,
        path: &str,
        depth: u32,
        result: Result<Vec<String>, String>,
    ) -> Result<Vec<AppEffect>, String> {
        match self {
            #[cfg(feature = "code")]
            Self::Code(a) => Ok(a.tree_listed(window, path, depth, result)),
            other => other.tree_listed(window, path, result),
        }
    }
    fn attach(
        &mut self,
        home: &str,
        trash: &str,
        window: u64,
        theme: Option<DesktopTheme>,
    ) -> Vec<AppEffect> {
        match self {
            #[cfg(feature = "code")]
            Self::Code(a) => a.attach(home, trash, window),
            #[cfg(feature = "freecad")]
            Self::Freecad(a) => {
                a.attach(home, theme);
                vec![]
            }
            _ => vec![],
        }
    }
    fn is_code_editor(&self) -> bool {
        match self {
            #[cfg(feature = "code")]
            Self::Code(_) => true,
            _ => false,
        }
    }
    fn shell_ran(
        &mut self,
        window: u64,
        tag: &str,
        outcome: cw_applications::ShellOutcome,
    ) -> Result<Vec<AppEffect>, String> {
        match self {
            #[cfg(feature = "code")]
            Self::Code(a) => Ok(a.shell_ran(window, tag, outcome)),
            _ => Err("window is not Visual Studio Code".into()),
        }
    }
    fn debug_reply(
        &mut self,
        window: u64,
        tag: &str,
        reply: Result<cw_protocol::debug::Reply, String>,
    ) -> Result<Vec<AppEffect>, String> {
        match self {
            #[cfg(feature = "code")]
            Self::Code(a) => Ok(a.debug_reply(window, tag, reply)),
            _ => Err("window is not Visual Studio Code".into()),
        }
    }
    fn clone_box(&self) -> Box<dyn External> {
        Box::new(self.clone())
    }
    fn equals(&self, other: &dyn External) -> bool {
        other.as_any().downcast_ref::<Self>() == Some(self)
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

fn launch(
    kind: &str,
    argument: &str,
    window: u64,
    clock_us: u64,
    _theme: DesktopTheme,
) -> Option<cw_applications::apps::external::Launched> {
    let (app, effects) = ProApp::launch(kind, argument, window, clock_us)?;
    Some(Ok((Box::new(app) as Box<dyn External>, effects)))
}
fn from_json(tag: &str, text: &str) -> Option<Result<Box<dyn External>, String>> {
    ProApp::from_json(tag, text).map(|read| read.map(|app| Box::new(app) as Box<dyn External>))
}
/// What these applications declare: their commands' prefix, command table and the structure of their state. Maps
/// joins the rules; the others are walked by the explorer for the state league (`cw_explorer::apps::WALKED`,
/// ops/engineering/state-league.md § More applications) and join the rules when their rules are measured
/// (ops/engineering/compiled-operation.md § Stage 10).
fn declared(kind: &str) -> Option<&'static Declaration> {
    match kind {
        #[cfg(feature = "maps")]
        "maps" => Some(&maps::DECLARATION),
        #[cfg(feature = "office")]
        "spreadsheet" | "excel" => Some(&sheet::DECLARATION),
        #[cfg(feature = "office")]
        "database" => Some(&database::DECLARATION),
        #[cfg(feature = "code")]
        "code" => Some(&code::DECLARATION),
        #[cfg(feature = "music")]
        "music" => Some(&music::DECLARATION),
        #[cfg(feature = "freecad")]
        "freecad" => Some(&freecad::DECLARATION),
        #[cfg(feature = "video")]
        "clipchamp" | "imovie" | "kdenlive" => Some(&video::DECLARATION),
        _ => None,
    }
}

static REGISTRATION: Registration = Registration {
    apps: ProApp::APPS,
    launch,
    from_json,
    declared,
};

/// Carry the closed applications from now on (each one this build's features name).
/// Calling it again changes nothing.
pub fn install() {
    cw_applications::apps::external::register(&REGISTRATION)
        .expect("the closed applications register once, under kinds of their own");
}

/// The closed application behind `app`, when it is one.
pub fn of(app: &cw_applications::NativeApp) -> Option<&ProApp> {
    match app {
        cw_applications::NativeApp::External(e) => e.downcast_ref::<ProApp>(),
        _ => None,
    }
}
pub fn of_mut(app: &mut cw_applications::NativeApp) -> Option<&mut ProApp> {
    match app {
        cw_applications::NativeApp::External(e) => e.downcast_mut::<ProApp>(),
        _ => None,
    }
}
/// `app` as the engine holds it.
pub fn native(app: ProApp) -> cw_applications::NativeApp {
    cw_applications::NativeApp::External(cw_applications::apps::external::ExternalApp(Box::new(
        app,
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cw_applications::NativeApp;
    #[test]
    fn every_closed_kind_launches_and_round_trips_as_a_variant_did() {
        install();
        for (kind, _) in ProApp::APPS {
            let (app, _) = NativeApp::launch(kind, "", 1, 0).expect("kind launches");
            assert_eq!(app.kind(), *kind);
            let text = serde_json::to_string(&app).unwrap();
            let restored: NativeApp = serde_json::from_str(&text).unwrap();
            assert_eq!(app, restored);
            // Read as its own type (what a snapshot does), it is the same application.
            let read = NativeApp::from_json(&text).unwrap();
            assert_eq!(app, read, "{kind}");
            assert_eq!(serde_json::to_string(&read).unwrap(), text, "{kind}");
            // And the enum writes what the application's own type writes.
            assert_eq!(
                serde_json::to_string(of(&app).unwrap()).unwrap(),
                text,
                "{kind}"
            );
            let bytes = cw_snapshot::to_bytes(&app).unwrap();
            assert_eq!(
                cw_snapshot::from_bytes::<NativeApp>(&bytes).unwrap(),
                app,
                "{kind}"
            );
        }
    }
    #[test]
    #[cfg(feature = "kicad")]
    fn kicad_zooms_about_the_pointer_and_pans_with_modifiers() {
        super::install();
        let (mut app, _) = NativeApp::launch("kicad", "", 1, 0).unwrap();
        let Some(ProApp::Kicad(k)) = super::of_mut(&mut app) else {
            unreachable!()
        };
        // Wheel away from a canvas, or in the project manager, is not KiCad's.
        assert!(!k
            .wheel("kicad:open", 10, 10, cw_applications::Wheel::vertical(-120))
            .unwrap());
        let target = "kicad:canvas:sch:0:0:100:800:600";
        let before = kicad::View {
            x0: 0,
            y0: 0,
            zoom: 100,
            fit: false,
            per: 0,
        };
        // A notch towards the screen zooms in, keeping the world point under the pointer.
        assert!(k
            .wheel(target, 400, 300, cw_applications::Wheel::vertical(-120))
            .unwrap());
        let v = k.ui.view;
        assert!(v.zoom > before.zoom);
        assert_eq!(v.world(400, 300), before.world(400, 300));
        // Shift pans up and down, Ctrl left and right, a tenth of the canvas a notch at
        // the zoom the canvas showed (600 px and 800 px at 100 px per 1000 mils).
        let shift = cw_applications::Wheel {
            dy: 120,
            shift: true,
            ..Default::default()
        };
        assert!(k.wheel(target, 400, 300, shift).unwrap());
        assert_eq!((k.ui.view.x0, k.ui.view.y0), (0, 600));
        let ctrl = cw_applications::Wheel {
            dy: 120,
            ctrl: true,
            ..Default::default()
        };
        assert!(k.wheel(target, 400, 300, ctrl).unwrap());
        assert_eq!((k.ui.view.x0, k.ui.view.y0), (800, 0));
    }
    #[test]
    #[cfg(feature = "code")]
    fn the_code_terminal_walks_its_scrollback_by_lines() {
        super::install();
        let (mut app, _) = NativeApp::launch("code", "", 1, 0).unwrap();
        let Some(ProApp::Code(c)) = super::of_mut(&mut app) else {
            unreachable!()
        };
        if c.terminals.is_empty() {
            c.terminals.push(Default::default());
        }
        assert!(c
            .wheel("code:terminal", cw_applications::Wheel::vertical(-120))
            .unwrap());
        let lifted = c.terminals[c.term].scroll;
        assert!(lifted > 0, "rolling back lifts the view off the tail");
        assert!(c
            .wheel("code:terminal", cw_applications::Wheel::vertical(10_000))
            .unwrap());
        assert_eq!(c.terminals[c.term].scroll, 0);
        assert!(!c
            .wheel("code:terminal", cw_applications::Wheel::vertical(120))
            .unwrap());
        // No file is open: the editor has nothing to scroll.
        assert!(!c
            .wheel(
                "code:editor:0:0:0:30",
                cw_applications::Wheel::vertical(120)
            )
            .unwrap());
    }
    #[test]
    fn documents_open_in_the_application_that_owns_their_kind() {
        install();
        use cw_applications::opener;
        assert_eq!(opener("Budget.xlsx"), "spreadsheet");
        assert_eq!(opener("Inventory.db"), "database");
        assert_eq!(opener("Documents/Parts/bracket.FCStd.json"), "freecad");
        assert_eq!(opener("bracket.STEP"), "freecad");
        assert_eq!(opener("mesh.stl"), "freecad");
        assert_eq!(
            opener("Documents/KiCad/sensor-node/sensor-node.kicad_pro"),
            "kicad"
        );
        assert_eq!(opener("sensor-node.kicad_sch"), "kicad");
        assert_eq!(opener("sensor-node.kicad_pcb"), "kicad");
        assert_eq!(opener("notes.txt"), "editor");
        assert_eq!(opener("Parts/"), "editor");
    }
}
