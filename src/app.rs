use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use globset::{Glob, GlobSet, GlobSetBuilder};

use crate::{
    fs::{self, DirStats, FileEntry, SortOrder, TreeEntry},
    viewer::Viewer,
};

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

/// Qué muestra el panel inferior.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BottomPanel {
    /// Estado + atajos de teclado.
    Help,
    /// Estadísticas de la carpeta en foco.
    Summary,
}

/// Todo lo que el usuario puede hacer. Los atajos de teclado se traducen a esto.
#[derive(Clone, Copy, Debug)]
pub enum Action {
    Quit,
    Up,
    Down,
    Left,
    Right,
    /// `Enter`: expande la rama si está colapsada y la colapsa si está expandida.
    ToggleBranch,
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
    ShowHelp,
    ShowSummary,
    /// `.`: muestra u oculta archivos y carpetas ocultos.
    ToggleHidden,
    /// `V`: abre el visor sobre el archivo seleccionado.
    OpenViewer,
    CloseViewer,
    /// Alterna entre vista de texto y hexadecimal.
    ViewerToggle,
    ViewerUp,
    ViewerDown,
    ViewerPageUp,
    ViewerPageDown,
    ViewerTop,
    ViewerBottom,
    ViewerLeft,
    ViewerRight,
    /// `g`: alterna entre el inicio y el final.
    ViewerEdge,
    /// `/`: abre el prompt de búsqueda.
    ViewerSearch,
    ViewerNext,
    ViewerPrev,
    /// `s`: rota el criterio de ordenamiento de archivos.
    CycleSortField,
    /// `o`: invierte ascendente/descendente.
    ToggleSortDir,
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
    pub bottom: BottomPanel,
    pub stats: DirStats,
    pub viewer: Option<Viewer>,
    /// Mostrar archivos y carpetas que empiezan con `.` (por defecto no).
    pub show_hidden: bool,
    filter: Option<GlobSet>,
    pub should_quit: bool,
    pub sort_order: SortOrder,
}

impl App {
    pub fn new(root: PathBuf) -> Self {
        let mut app = App {
            tree: vec![TreeEntry {
                name: root.to_string_lossy().into_owned(),
                has_children: fs::has_subdirs(&root, false),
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
            bottom: BottomPanel::Help,
            stats: DirStats::default(),
            viewer: None,
            show_hidden: false,
            filter: None,
            should_quit: false,
            sort_order: SortOrder::default(),
        };
        app.expand();
        app.reload_files();
        app
    }

    pub fn current_dir(&self) -> &PathBuf {
        &self.tree[self.tree_sel].path
    }

    pub fn reload_files(&mut self) {
        let dir = self.current_dir().clone();
        let mut files = fs::list_files_sorted(&dir, self.show_hidden, self.sort_order);
        self.stats = fs::dir_stats(&dir, &files, self.show_hidden);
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
            Action::ToggleBranch => {
                if self.focus == Focus::Tree && self.tree[self.tree_sel].has_children {
                    if self.tree[self.tree_sel].expanded {
                        self.collapse();
                    } else {
                        self.expand();
                    }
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
            Action::ToggleHidden => self.toggle_hidden(),
            Action::ShowHelp => self.bottom = BottomPanel::Help,
            Action::ShowSummary => self.bottom = BottomPanel::Summary,
            Action::OpenViewer => {
                if self.focus == Focus::Files
                    && let Some(f) = self.files.get(self.file_sel)
                {
                    self.viewer = Some(Viewer::open_entry(f));
                }
            }
            Action::CloseViewer => self.viewer = None,
            Action::ViewerToggle => self.with_viewer(Viewer::toggle),
            Action::ViewerUp => self.with_viewer(|v| v.scroll_by(-1)),
            Action::ViewerDown => self.with_viewer(|v| v.scroll_by(1)),
            Action::ViewerPageUp => self.with_viewer(|v| v.page(-1)),
            Action::ViewerPageDown => self.with_viewer(|v| v.page(1)),
            Action::ViewerTop => self.with_viewer(Viewer::top),
            Action::ViewerBottom => self.with_viewer(Viewer::bottom),
            Action::ViewerLeft => self.with_viewer(|v| v.hscroll_by(-8)),
            Action::ViewerRight => self.with_viewer(|v| v.hscroll_by(8)),
            Action::ViewerEdge => self.with_viewer(Viewer::toggle_edge),
            Action::ViewerSearch => self.with_viewer(Viewer::start_search),
            Action::ViewerNext => self.with_viewer(|v| v.next_match(1)),
            Action::ViewerPrev => self.with_viewer(|v| v.next_match(-1)),
            Action::CycleSortField => {
                self.sort_order.field = self.sort_order.field.next();
                self.reload_files_preserving_selection();
            }
            Action::ToggleSortDir => {
                self.sort_order.dir = self.sort_order.dir.toggle();
                self.reload_files_preserving_selection();
            },
        }
    }

    /// Alterna los ocultos y reconstruye el árbol conservando ramas abiertas y selección.
    fn toggle_hidden(&mut self) {
        self.show_hidden = !self.show_hidden;

        let expanded: HashSet<PathBuf> = self
            .tree
            .iter()
            .filter(|e| e.expanded)
            .map(|e| e.path.clone())
            .collect();
        let selected = self.current_dir().clone();

        let mut root = self.tree[0].clone();
        root.has_children = fs::has_subdirs(&root.path, self.show_hidden);
        root.expanded = expanded.contains(&root.path);
        let mut tree = vec![root];
        if tree[0].expanded {
            let root_path = tree[0].path.clone();
            fill_tree(&mut tree, &root_path, 1, &expanded, self.show_hidden);
        }
        self.tree = tree;

        // Si la carpeta seleccionada quedó oculta, se sube a su ancestro visible más cercano.
        self.tree_sel = selected
            .ancestors()
            .find_map(|a| self.tree.iter().position(|e| e.path == a))
            .unwrap_or(0);
        self.reload_files();
    }

    fn with_viewer(&mut self, f: impl FnOnce(&mut Viewer)) {
        if let Some(v) = self.viewer.as_mut() {
            f(v);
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
        let children: Vec<TreeEntry> = fs::subdirs(&self.tree[idx].path, self.show_hidden)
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

    fn reload_files_preserving_selection(&mut self) {
        let selected_path = self.files.get(self.file_sel).map(|f| f.path.clone());
        self.reload_files();
        if let Some(path) = selected_path
            && let Some(pos) = self.files.iter().position(|f| f.path == path)
        {
            self.file_sel = pos;
        }
    }

}

/// Agrega los hijos de `path` (y, recursivamente, los de las ramas que estaban abiertas).
fn fill_tree(
    out: &mut Vec<TreeEntry>,
    path: &Path,
    depth: usize,
    expanded: &HashSet<PathBuf>,
    show_hidden: bool,
) {
    for mut c in fs::subdirs(path, show_hidden) {
        c.depth = depth;
        c.expanded = expanded.contains(&c.path);
        let (child, open) = (c.path.clone(), c.expanded);
        out.push(c);
        if open {
            fill_tree(out, &child, depth + 1, expanded, show_hidden);
        }
    }
}

fn step(cur: usize, delta: isize, len: usize) -> usize {
    if len == 0 {
        return 0;
    }
    (cur as isize + delta).clamp(0, len as isize - 1) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggle_hidden_rebuilds_tree_and_selection() {
        let root = std::env::temp_dir().join(format!("arbolito-app-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join(".h")).unwrap();
        std::fs::create_dir_all(root.join("a/.x")).unwrap();
        std::fs::write(root.join(".secreto"), b"x").unwrap();
        std::fs::write(root.join("visible"), b"x").unwrap();

        let mut app = App::new(root.clone());
        let names = |a: &App| a.tree.iter().map(|e| e.name.clone()).collect::<Vec<_>>();
        let files = |a: &App| a.files.iter().map(|f| f.name.clone()).collect::<Vec<_>>();

        // Por defecto no se muestran ocultos.
        assert!(!app.show_hidden);
        assert_eq!(names(&app).len(), 2); // raíz + "a"
        assert!(!app.tree[1].has_children); // "a" solo tiene `.x`, oculta
        assert_eq!(files(&app), vec!["visible"]);

        // Con ocultos: aparece `.h`, "a" ofrece expandir y se ven los archivos ocultos.
        app.apply(Action::ToggleHidden);
        assert_eq!(names(&app).len(), 3);
        assert!(app.tree.iter().any(|e| e.name == "a" && e.has_children));
        assert_eq!(files(&app), vec![".secreto", "visible"]);

        // Parado en `.h`, al ocultar la selección vuelve a la raíz.
        app.apply(Action::Down);
        assert_eq!(app.tree[app.tree_sel].name, ".h");
        app.apply(Action::ToggleHidden);
        assert_eq!(app.tree_sel, 0);
        assert_eq!(files(&app), vec!["visible"]);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn toggle_branch_expands_and_collapses() {
        let root = std::env::temp_dir().join(format!("arbolito-enter-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("a/a1")).unwrap();
        std::fs::create_dir_all(root.join("b")).unwrap();

        let mut app = App::new(root.clone()); // raíz expandida: raíz, a, b
        assert_eq!(app.tree.len(), 3);
        app.apply(Action::Down); // a
        app.apply(Action::ToggleBranch);
        assert_eq!(app.tree.len(), 4, "Enter expande");
        assert!(app.tree[1].expanded);
        app.apply(Action::ToggleBranch);
        assert_eq!(app.tree.len(), 3, "Enter colapsa");
        assert!(!app.tree[1].expanded);

        // Sin subcarpetas no hace nada.
        app.apply(Action::Down); // b
        app.apply(Action::ToggleBranch);
        assert_eq!(app.tree.len(), 3);

        // En el panel de archivos no actúa sobre el árbol.
        app.apply(Action::Up);
        app.apply(Action::SwitchFocus);
        app.apply(Action::ToggleBranch);
        assert_eq!(app.tree.len(), 3);

        let _ = std::fs::remove_dir_all(&root);
    }
}