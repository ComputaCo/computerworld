//! The documents FreeCAD holds open, each in a tab of the main window's view area: Open and
//! New add one beside the others (FreeCAD does not close "Unnamed" to open a file), and a
//! tab brings its document to the front. The document in front lives in `Cad`'s own fields;
//! the others wait in `Cad::others`, each with what FreeCAD keeps per document.
use super::*;

/// A document not in front, with its view and its undo history.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DocSlot {
    pub doc: Document,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub modified: bool,
    #[serde(default)]
    pub undo: Vec<(String, Document)>,
    #[serde(default)]
    pub redo: Vec<(String, Document)>,
    pub camera: Camera,
    #[serde(default)]
    pub selection: Vec<Sel>,
    #[serde(default)]
    pub expanded: BTreeSet<String>,
    #[serde(default)]
    pub view_props: std::collections::BTreeMap<String, ViewProps>,
    #[serde(default)]
    pub active_body: Option<String>,
    #[serde(default)]
    pub task: Option<Task>,
}

impl DocSlot {
    /// A new document with a body, as FreeCAD's start document is, its camera fresh.
    pub fn fresh(label: &str) -> DocSlot {
        let (doc, body) = document::with_body(label);
        let camera = Camera {
            half_height: 60.0,
            ..Camera::default()
        };
        DocSlot {
            doc,
            path: String::new(),
            modified: false,
            undo: vec![],
            redo: vec![],
            camera,
            selection: vec![],
            expanded: [body.clone()].into_iter().collect(),
            view_props: Default::default(),
            active_body: Some(body),
            task: None,
        }
    }
}

impl Cad {
    /// The document in front, taken out of the window's fields.
    fn front_slot(&mut self) -> DocSlot {
        DocSlot {
            doc: std::mem::take(&mut self.doc),
            path: std::mem::take(&mut self.path),
            modified: self.modified,
            undo: std::mem::take(&mut self.undo),
            redo: std::mem::take(&mut self.redo),
            camera: self.camera,
            selection: std::mem::take(&mut self.selection),
            expanded: std::mem::take(&mut self.expanded),
            view_props: std::mem::take(&mut self.view_props),
            active_body: self.active_body.take(),
            task: self.task.take(),
        }
    }
    /// Bring `s` to the front.
    fn show_slot(&mut self, s: DocSlot) {
        self.doc = s.doc;
        self.path = s.path;
        self.modified = s.modified;
        self.undo = s.undo;
        self.redo = s.redo;
        self.camera = s.camera;
        self.selection = s.selection;
        self.expanded = s.expanded;
        self.view_props = s.view_props;
        self.active_body = s.active_body;
        self.task = s.task;
        self.combo = if self.task.is_some() {
            ComboTab::Tasks
        } else {
            ComboTab::Model
        };
        self.field = None;
        self.menu = None;
        // The derived model belongs to the document that was in front.
        self.rev += 1;
    }
    /// Open `s` in a tab of its own after the others, in front.
    pub(crate) fn add_document(&mut self, s: DocSlot) {
        let front = self.front_slot();
        let at = self.front.min(self.others.len());
        self.others.insert(at, front);
        self.front = self.others.len();
        self.show_slot(s);
    }
    /// The documents in tab order: (label, unsaved changes, in front).
    pub fn documents(&self) -> Vec<(String, bool, bool)> {
        let mut v: Vec<(String, bool, bool)> = self
            .others
            .iter()
            .map(|s| (s.doc.label.clone(), s.modified, false))
            .collect();
        v.insert(
            self.front.min(v.len()),
            (self.doc.label.clone(), self.modified, true),
        );
        v
    }
    /// Bring the document of tab `k` to the front.
    pub(crate) fn switch_document(&mut self, k: usize) -> Result<(), String> {
        let n = self.others.len() + 1;
        if k >= n {
            return Err("no such document".into());
        }
        if k == self.front.min(n - 1) {
            return Ok(());
        }
        let front = self.front_slot();
        let mut all = std::mem::take(&mut self.others);
        all.insert(self.front.min(all.len()), front);
        let target = all.remove(k);
        self.others = all;
        self.front = k;
        self.show_slot(target);
        Ok(())
    }
    /// The label a new document takes: Unnamed, then Unnamed1, Unnamed2 ...
    pub(crate) fn unused_label(&self) -> String {
        let taken: BTreeSet<String> = self
            .documents()
            .into_iter()
            .map(|(label, ..)| label)
            .collect();
        (0..)
            .map(|i| {
                if i == 0 {
                    "Unnamed".to_owned()
                } else {
                    format!("Unnamed{i}")
                }
            })
            .find(|l| !taken.contains(l))
            .unwrap_or_default()
    }
}
