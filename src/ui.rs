use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{
        Block, BorderType, Cell, List, ListItem, ListState, Paragraph, Row, Table, TableState,
    },
};

use crate::{
    app::{App, BottomPanel, Focus, Mode},
    fs::{TreeEntry, format_time, human_size, icon_for, mode_string},
    viewer::{ViewKind, Viewer},
};

/// Paleta pastel.
const ACCENT: Color = Color::Rgb(166, 200, 250); // azul pastel: barra, borde con foco, chip
const ON_ACCENT: Color = Color::Rgb(30, 30, 46); // texto sobre ACCENT
const WARM: Color = Color::Rgb(249, 226, 175); // amarillo pastel: etiquetados y `[+]`
const INACTIVE_BG: Color = Color::Rgb(69, 71, 90); // barra sin foco
const INACTIVE_FG: Color = Color::Rgb(205, 214, 244);

/// Marcadores del árbol (estado de la rama, ancho 3).
const MARK_COLLAPSED: &str = "[+]";
const MARK_EXPANDED: &str = "[-]";

pub fn draw(f: &mut Frame, app: &App) {
    let [main, bottom] =
        Layout::vertical([Constraint::Min(3), Constraint::Length(5)]).areas(f.area());
    if let Some(v) = &app.viewer {
        draw_viewer(f, v, main);
    } else {
        draw_browser(f, app, main);
    }

    // --- Panel inferior: ayuda o resumen (más el prompt de filespec si se está escribiendo) ---
    let filter = if app.filter_text.is_empty() {
        "*".to_string()
    } else {
        app.filter_text.clone()
    };
    let status_line = Line::from(vec![
        Span::styled(
            format!(
                " Etiquetados: {} ({}) ",
                app.tagged.len(),
                human_size(app.tagged_size())
            ),
            Style::default().fg(ON_ACCENT).bg(ACCENT),
        ),
        Span::raw(format!(
            " Filespec: {filter}  Archivos: {}  Ocultos: {}",
            app.files.len(),
            if app.show_hidden { "sí" } else { "no" }
        )),
    ]);
    let dim = Style::default().fg(Color::DarkGray);

    let (title, lines): (&str, Vec<Line>) = if let Some(v) = &app.viewer {
        (" Visor ", viewer_panel_lines(v))
    } else {
        let (title, body): (&str, Vec<Line>) = match (&app.mode, app.bottom) {
            (Mode::Filter(buf), _) => (
                " Filespec ",
                vec![
                    Line::styled(format!(" Filespec: {buf}_   (Enter aplica, Esc cancela)"), dim),
                    Line::raw(""),
                ],
            ),
            (Mode::Normal, BottomPanel::Help) => (
                " Ayuda  (i: resumen) ",
                vec![
                    Line::styled(
                        " Tab panel  ←→ expandir / ir al padre  +/- rama  . ocultos  V visor",
                        dim,
                    ),
                    Line::styled(
                        " t marcar  Ctrl+A / * todos  u quitar marcas  f filespec  F limpiar  q salir",
                        dim,
                    ),
                ],
            ),
            (Mode::Normal, BottomPanel::Summary) => (" Resumen  (?: ayuda) ", summary_lines(app)),
        };
        let mut lines = vec![status_line];
        lines.extend(body);
        (title, lines)
    };
    f.render_widget(
        Paragraph::new(lines).block(pane_block(Some(title), false)),
        bottom,
    );
}

/// Árbol de carpetas + lista de archivos.
fn draw_browser(f: &mut Frame, app: &App, main: Rect) {
    let [tree_area, files_area] =
        Layout::horizontal([Constraint::Percentage(40), Constraint::Percentage(60)]).areas(main);

    // --- Árbol ---
    let tree_items: Vec<ListItem> = tree_lines(&app.tree)
        .into_iter()
        .map(ListItem::new)
        .collect();
    let mut tree_state = ListState::default().with_selected(Some(app.tree_sel));
    let tree = List::new(tree_items)
        .block(pane_block(None, app.focus == Focus::Tree))
        .highlight_style(highlight(app.focus == Focus::Tree));
    f.render_stateful_widget(tree, tree_area, &mut tree_state);

    // --- Archivos ---
    // Columnas opcionales según el ancho disponible (el nombre conserva al menos NAME_MIN).
    const NAME_MIN: usize = 20;
    let owner_w = app
        .files
        .iter()
        .map(|e| e.owner.chars().count())
        .max()
        .unwrap_or(0)
        .max(5);
    let inner = files_area.width.saturating_sub(2) as usize;
    let mut used = 9 + 2; // tamaño + separador
    let mut fits = |w: usize| {
        let ok = NAME_MIN + used + w + 2 <= inner;
        if ok {
            used += w + 2;
        }
        ok
    };
    let show_date = fits(16);
    let show_mode = fits(9);
    let show_owner = fits(owner_w);

    let rows: Vec<Row> = app
        .files
        .iter()
        .map(|e| {
            let tagged = app.tagged.contains(&e.path);
            let mark = if tagged { "*" } else { " " };
            let style = if tagged {
                Style::default().fg(WARM)
            } else {
                Style::default()
            };
            let mut cells = vec![Cell::from(format!("{mark}{} {}", icon_for(&e.name), e.name))];
            if show_mode {
                cells.push(Cell::from(mode_string(e.mode)));
            }
            if show_owner {
                cells.push(Cell::from(e.owner.clone()));
            }
            if show_date {
                cells.push(Cell::from(format_time(e.modified)));
            }
            cells.push(Cell::from(Line::from(human_size(e.size)).right_aligned()));
            Row::new(cells).style(style)
        })
        .collect();

    let mut widths = vec![Constraint::Fill(1)];
    if show_mode {
        widths.push(Constraint::Length(9));
    }
    if show_owner {
        widths.push(Constraint::Length(owner_w as u16));
    }
    if show_date {
        widths.push(Constraint::Length(16));
    }
    widths.push(Constraint::Length(9));

    let mut files_state = TableState::default();
    if !app.files.is_empty() {
        files_state.select(Some(app.file_sel));
    }
    let title = format!(" {} ", app.current_dir().display());
    let files = Table::new(rows, widths)
        .column_spacing(2)
        .block(pane_block(Some(&title), app.focus == Focus::Files))
        .row_highlight_style(highlight(app.focus == Focus::Files));
    f.render_stateful_widget(files, files_area, &mut files_state);
}

/// Información del archivo abierto y atajos del visor (panel inferior).
fn viewer_panel_lines(v: &Viewer) -> Vec<Line<'static>> {
    let dim = Style::default().fg(Color::DarkGray);
    let mut info = format!(
        "  Tamaño: {}  Modo: {}  Dueño: {}  Modif.: {}",
        human_size(v.size),
        v.mode.map(mode_string).unwrap_or_else(|| "-".into()),
        if v.owner.is_empty() { "-" } else { &v.owner },
        format_time(v.modified),
    );
    if v.truncated {
        info.push_str(&format!("  (cargado: {})", human_size(v.loaded_len() as u64)));
    }
    let second = match &v.error {
        Some(e) => Line::styled(format!(" {e}"), Style::default().fg(WARM)),
        None => Line::raw(format!(" Posición: {}", v.position())),
    };
    vec![
        Line::from(vec![
            Span::styled(
                format!(" {} ", kind_label(v)),
                Style::default().fg(ON_ACCENT).bg(ACCENT),
            ),
            Span::raw(info),
        ]),
        second,
        Line::styled(
            " Esc/q cerrar  ↑↓ línea  PgUp/PgDn página  g/G inicio/fin  Tab texto⇄hex  ←→ lateral",
            dim,
        ),
    ]
}

fn kind_label(v: &Viewer) -> &'static str {
    match (v.kind, v.detected == v.kind) {
        (ViewKind::Text, true) => "Texto",
        (ViewKind::Text, false) => "Texto (forzado)",
        (ViewKind::Hex, true) => "Binario · hex",
        (ViewKind::Hex, false) => "Hex (forzado)",
    }
}

/// Estadísticas de la carpeta en foco (no recursivas).
fn summary_lines(app: &App) -> Vec<Line<'static>> {
    let st = &app.stats;
    let files = if app.files.len() == st.files {
        st.files.to_string()
    } else {
        format!("{} de {}", app.files.len(), st.files)
    };
    let largest = st
        .largest
        .as_ref()
        .map(|(n, sz)| format!("{} ({})", trunc(n, 28), human_size(*sz)))
        .unwrap_or_else(|| "-".into());
    let newest = st
        .newest
        .as_ref()
        .map(|(n, t)| format!("{} ({})", trunc(n, 28), format_time(Some(*t))))
        .unwrap_or_else(|| "-".into());
    vec![
        Line::raw(format!(
            " Archivos: {files}   Subdirectorios: {}   Tamaño total: {}",
            st.dirs,
            human_size(st.bytes)
        )),
        Line::raw(format!(" Más grande: {largest}   Más reciente: {newest}")),
    ]
}

fn trunc(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        s.chars().take(max - 1).collect::<String>() + "…"
    }
}

/// Dibuja el árbol con guías (`│ ├─ └─`) alineadas como en `tree`: el conector de cada
/// hijo arranca justo debajo del nombre de su padre. Cada nivel ocupa `INDENT` columnas.
fn tree_lines(tree: &[TreeEntry]) -> Vec<Line<'static>> {
    // "├─" (2) + espacio (1): el conector de cada hijo arranca bajo el nombre del padre
    const INDENT: usize = 3;

    let n = tree.len();
    let max_depth = tree.iter().map(|e| e.depth).max().unwrap_or(0);

    // ¿Es el último hijo de su padre? (pasada hacia atrás)
    let mut more = vec![false; max_depth + 2];
    let mut is_last = vec![false; n];
    for i in (0..n).rev() {
        let d = tree[i].depth;
        for m in more.iter_mut().skip(d + 1) {
            *m = false;
        }
        is_last[i] = !more[d];
        more[d] = true;
    }

    let guide = Style::default().fg(Color::DarkGray);
    let mut last_at = vec![false; max_depth + 1];
    let mut lines = Vec::with_capacity(n);
    for (i, e) in tree.iter().enumerate() {
        last_at[e.depth] = is_last[i];
        let mut spans = vec![Span::raw(" ")]; // margen izquierdo

        if e.depth == 0 {
            spans.push(Span::styled(
                e.name.clone(),
                Style::default().add_modifier(Modifier::BOLD),
            ));
            lines.push(Line::from(spans));
            continue;
        }

        let mut prefix = String::new();
        for &ancestor_last in &last_at[1..e.depth] {
            if ancestor_last {
                prefix.push_str(&" ".repeat(INDENT));
            } else {
                prefix.push('│');
                prefix.push_str(&" ".repeat(INDENT - 1));
            }
        }
        let branch = if is_last[i] { "└─" } else { "├─" };
        spans.push(Span::styled(format!("{prefix}{branch}"), guide));
        spans.push(Span::raw(format!(" {}", e.name)));
        if e.has_children {
            spans.push(Span::raw(" "));
            spans.push(if e.expanded {
                Span::raw(MARK_EXPANDED)
            } else {
                Span::styled(MARK_COLLAPSED, Style::default().fg(WARM))
            });
        }
        lines.push(Line::from(spans));
    }
    lines
}

fn pane_block<'a>(title: Option<&'a str>, focused: bool) -> Block<'a> {
    let color = if focused { ACCENT } else { Color::DarkGray };
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(color));
    match title {
        Some(t) => block.title(t),
        None => block,
    }
}

/// Barra de selección: fg/bg explícitos para que toda la fila quede de un solo color.
fn highlight(focused: bool) -> Style {
    if focused {
        Style::default()
            .fg(ON_ACCENT)
            .bg(ACCENT)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(INACTIVE_FG).bg(INACTIVE_BG)
    }
}

/// Visor: ocupa todo el espacio de los paneles de carpetas y archivos.
fn draw_viewer(f: &mut Frame, v: &Viewer, area: Rect) {
    let dim = Style::default().fg(Color::DarkGray);
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(ACCENT))
        .title(Line::styled(
            format!(" {} ", v.name),
            Style::default().add_modifier(Modifier::BOLD),
        ));

    // Alto útil: sin bordes.
    let height = area.height.saturating_sub(2) as usize;
    v.height.set(height.max(1));
    let total = v.total_rows();
    let (scroll, end) = v.window();

    let body: Vec<Line> = if v.error.is_some() {
        Vec::new()
    } else if total == 0 {
        vec![Line::styled(" (archivo vacío)", dim)]
    } else {
        match v.kind {
            ViewKind::Text => {
                let digits = total.to_string().len();
                let content_w = (area.width as usize).saturating_sub(2 + digits + 3);
                v.lines()[scroll..end]
                    .iter()
                    .enumerate()
                    .map(|(i, l)| {
                        let text: String = l.chars().skip(v.hscroll).take(content_w).collect();
                        Line::from(vec![
                            Span::styled(format!("{:>digits$} │ ", scroll + i + 1), dim),
                            Span::raw(text),
                        ])
                    })
                    .collect()
            }
            ViewKind::Hex => (scroll..end)
                .map(|row| {
                    let (off, hex, ascii) = v.hex_row(row);
                    Line::from(vec![
                        Span::styled(format!(" {off}  "), dim),
                        Span::raw(hex),
                        Span::styled(format!(" {ascii}"), Style::default().fg(WARM)),
                    ])
                })
                .collect(),
        }
    };

    f.render_widget(Paragraph::new(body).block(block), area);
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{Terminal, backend::TestBackend};

    #[test]
    fn render_preview() {
        let mut app = App::new(std::env::current_dir().unwrap());
        app.focus = Focus::Files;
        app.apply(crate::app::Action::ToggleAll);
        let mut term = Terminal::new(TestBackend::new(90, 16)).unwrap();
        term.draw(|f| draw(f, &app)).unwrap();
        let out = format!("{}", term.backend());
        assert!(out.contains("Cargo.toml"));
        assert!(!out.contains("Árbol"));
        assert!(out.contains("└─"));
        assert!(out.contains("Ayuda"));
    }

    #[test]
    fn summary_panel() {
        let mut app = App::new(std::env::current_dir().unwrap());
        app.apply(crate::app::Action::ShowSummary);
        let mut term = Terminal::new(TestBackend::new(100, 16)).unwrap();
        term.draw(|f| draw(f, &app)).unwrap();
        let out = format!("{}", term.backend());
        assert!(out.contains("Resumen"));
        assert!(out.contains("Tamaño total"));
        assert!(out.contains("Más grande"));
    }

    fn render(app: &App, w: u16, h: u16) -> String {
        let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
        term.draw(|f| draw(f, app)).unwrap();
        format!("{}", term.backend())
    }

    #[test]
    fn viewer_text_and_hex() {
        let mut app = App::new(std::env::current_dir().unwrap());
        app.viewer = Some(Viewer::open(std::path::Path::new("Cargo.toml")));
        let out = render(&app, 100, 20);
        assert!(out.contains("Texto"));
        assert!(out.contains("arbolito"));
        // el visor reemplaza a los paneles de carpetas/archivos y ajusta el panel inferior
        assert!(!out.contains("Etiquetados"));
        assert!(out.contains("Esc/q cerrar"));
        assert!(out.contains("Tamaño:"));

        app.apply(crate::app::Action::ViewerToggle);
        let out = render(&app, 100, 20);
        assert!(out.contains("00000000"));
        assert!(out.contains("Hex (forzado)"));

        app.viewer = Some(Viewer::from_bytes("bin".into(), 6, vec![0, 1, 2, 0x7f, b'A', 0], false));
        let out = render(&app, 100, 20);
        assert!(out.contains("Binario"));
        assert!(out.contains("|....A.|"));
    }
}