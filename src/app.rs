use std::{collections::HashSet, path::PathBuf};

use globset::{Glob, GlobSet, GlobSetBuilder};

use crate::fs::{self, FileEntry, TreeEntry};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Tree,
    Files,
}

#[derive(Clone, PartialEq, Eq)]
pub enum Mode {
    Normal,
    /// Escribiendo un filespec (ej. `*.rs`).
    Filter(String),
}

/// Todo lo que el usuario puede hacer. Los atajos de teclado se traducen a esto.
#[derive(Clone, Copy, Debug)]
pub enum Action {
    Quit,
    Up,
    Down,
    Left,
    Right,
    /// `+`: expande la rama actual.
    Expand,
    /// `-`: colapsa la rama actual.
    Collapse,
    SwitchFocus,
    ToggleTag,
    /// Etiqueta todos los archivos visibles; si ya lo están todos, los desetiqueta.
    ToggleAll,
    UntagAll,
    StartFilter,
    ClearFilter,
}

pub struct App {
    pub tree: Vec<TreeEntry>,
    pub tree_sel: usize,
    pub files: Vec<FileEntry>,
    pub file_sel: usize,
    pub tagged: HashSet<PathBuf>,
    pub focus: Focus,
    pub mode: Mode,
    pub filter_text: String,
    filter: Option<GlobSet>,
    pub should_quit: bool,
}

impl App {
    pub fn new(root: PathBuf) -> Self {
        let mut app = App {
            tree: vec![TreeEntry {
                name: root.to_string_lossy().into_owned(),
                has_children: fs::has_subdirs(&root),
                path: root,
                depth: 0,
                expanded: false,
            }],
            tree_sel: 0,
            files: Vec::new(),
            file_sel: 0,
            tagged: HashSet::new(),
            focus: Focus::Tree,
            mode: Mode::Normal,
            filter_text: String::new(),
            filter: None,
            should_quit: false,
        };
        app.expand();
        app.reload_files();
        app
    }

    pub fn current_dir(&self) -> &PathBuf {
        &self.tree[self.tree_sel].path
    }

    pub fn reload_files(&mut self) {
        let mut files = fs::list_files(self.current_dir());
        if let Some(set) = &self.filter {
            files.retain(|f| set.is_match(&f.name));
        }
        self.files = files;
        self.file_sel = 0;
    }

    pub fn apply(&mut self, action: Action) {
        match action {
            Action::Quit => self.should_quit = true,
            Action::SwitchFocus => {
                self.focus = match self.focus {
                    Focus::Tree => Focus::Files,
                    Focus::Files => Focus::Tree,
                };
            }
            Action::Up => self.move_sel(-1),
            Action::Down => self.move_sel(1),
            Action::Right => {
                if self.focus == Focus::Tree {
                    self.expand();
                    self.reload_files();
                }
            }
            Action::Left => {
                if self.focus == Focus::Tree {
                    self.collapse_or_parent();
                    self.reload_files();
                }
            }
            Action::Expand => self.expand(),
            Action::Collapse => {
                self.collapse();
            }
            Action::ToggleTag => self.toggle_tag(),
            Action::ToggleAll => self.toggle_all(),
            Action::UntagAll => self.tagged.clear(),
            Action::StartFilter => self.mode = Mode::Filter(self.filter_text.clone()),
            Action::ClearFilter => self.set_filter(""),
        }
    }

    fn move_sel(&mut self, delta: isize) {
        match self.focus {
            Focus::Tree => {
                let len = self.tree.len();
                self.tree_sel = step(self.tree_sel, delta, len);
                self.reload_files();
            }
            Focus::Files => {
                self.file_sel = step(self.file_sel, delta, self.files.len());
            }
        }
    }

    /// Expande el directorio seleccionado insertando sus hijos justo debajo.
    fn expand(&mut self) {
        let idx = self.tree_sel;
        if self.tree[idx].expanded {
            return;
        }
        let depth = self.tree[idx].depth + 1;
        let children: Vec<TreeEntry> = fs::subdirs(&self.tree[idx].path)
            .into_iter()
            .map(|mut c| {
                c.depth = depth;
                c
            })
            .collect();
        self.tree[idx].expanded = true;
        self.tree.splice(idx + 1..idx + 1, children);
    }

    /// Colapsa la rama seleccionada. Devuelve false si ya estaba colapsada.
    fn collapse(&mut self) -> bool {
        let idx = self.tree_sel;
        if !self.tree[idx].expanded {
            return false;
        }
        let depth = self.tree[idx].depth;
        let end = self.tree[idx + 1..]
            .iter()
            .position(|e| e.depth <= depth)
            .map_or(self.tree.len(), |p| idx + 1 + p);
        self.tree.drain(idx + 1..end);
        self.tree[idx].expanded = false;
        true
    }

    /// Si está expandido lo colapsa; si no, salta al directorio padre.
    fn collapse_or_parent(&mut self) {
        if self.collapse() {
            return;
        }
        let idx = self.tree_sel;
        let depth = self.tree[idx].depth;
        if depth > 0
            && let Some(parent) = self.tree[..idx].iter().rposition(|e| e.depth < depth)
        {
            self.tree_sel = parent;
        }
    }

    fn toggle_tag(&mut self) {
        if self.focus != Focus::Files {
            return;
        }
        if let Some(f) = self.files.get(self.file_sel) {
            if !self.tagged.remove(&f.path) {
                self.tagged.insert(f.path.clone());
            }
            self.file_sel = step(self.file_sel, 1, self.files.len());
        }
    }

    fn toggle_all(&mut self) {
        if self.focus != Focus::Files || self.files.is_empty() {
            return;
        }
        let all_tagged = self.files.iter().all(|f| self.tagged.contains(&f.path));
        for f in &self.files {
            if all_tagged {
                self.tagged.remove(&f.path);
            } else {
                self.tagged.insert(f.path.clone());
            }
        }
    }

    /// Aplica un filespec (glob). Texto vacío o inválido quita el filtro.
    pub fn set_filter(&mut self, text: &str) {
        self.filter_text = text.to_string();
        self.filter = if text.trim().is_empty() {
            None
        } else {
            Glob::new(text.trim()).ok().and_then(|g| {
                let mut b = GlobSetBuilder::new();
                b.add(g);
                b.build().ok()
            })
        };
        self.reload_files();
    }

    pub fn tagged_size(&self) -> u64 {
        self.files
            .iter()
            .filter(|f| self.tagged.contains(&f.path))
            .map(|f| f.size)
            .sum()
    }
}

fn step(cur: usize, delta: isize, len: usize) -> usize {
    if len == 0 {
        return 0;
    }
    (cur as isize + delta).clamp(0, len as isize - 1) as usize
}