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
    fs::{FileEntry, TreeEntry, format_time, human_size, icon_for, mode_string},
    viewer::{HEX_COLS, ViewKind, Viewer},
};

use crate::fs::{SortDir, SortField, SortOrder};

fn sort_order_label(order: SortOrder) -> String {
    let field = match order.field {
        SortField::Name => "Nombre",
        SortField::Size => "Tamaño",
        SortField::Modified => "Fecha",
        SortField::Owner => "Dueño",
        SortField::Mode => "Permisos",
    };
    let dir = match order.dir {
        SortDir::Asc => "↑",
        SortDir::Desc => "↓",
    };
    format!("{field} {dir}")
}

/// Paleta pastel.
const ACCENT: Color = Color::Rgb(166, 200, 250); // azul pastel: barra, borde con foco, chip
const ON_ACCENT: Color = Color::Rgb(30, 30, 46); // texto sobre ACCENT
const WARM: Color = Color::Rgb(249, 226, 175); // amarillo pastel: etiquetados y `[+]`
const INACTIVE_BG: Color = Color::Rgb(69, 71, 90); // barra sin foco
const INACTIVE_FG: Color = Color::Rgb(205, 214, 244);
const EXEC_GREEN: Color = Color::Rgb(166, 227, 161); // verde pastel: ejecutables
const HIDDEN_GRAY: Color = Color::Rgb(108, 112, 134); // gris oscuro: archivos ocultos
const CURRENT_MATCH: Color = Color::Rgb(245, 194, 231); // rosa pastel: coincidencia actual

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
            format!(" Etiquetados: "),
            Style::default().fg(HIDDEN_GRAY),
        ),
        Span::styled(
            format!("{} ({})",
                app.tagged.len(), human_size(app.tagged_size())
            ),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!(" Filespec: "),
            Style::default().fg(HIDDEN_GRAY),
        ),
        Span::styled(
            format!("{}",filter),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!(" Archivos: "),
            Style::default().fg(HIDDEN_GRAY),
        ),
        Span::styled(
            format!("{}",app.files.len()),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!(" Ocultos: "),
            Style::default().fg(HIDDEN_GRAY),
        ),
        Span::styled(
            format!("{}",if app.show_hidden { "sí" } else { "no" }),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            " Orden: ",
            Style::default().fg(HIDDEN_GRAY),
        ),
        Span::styled(
            sort_order_label(app.sort_order),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ),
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
                        " Tab panel  ←→ expandir / ir al padre  +/-/Enter rama  . ocultos  V visor",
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
            let style = file_style(e, tagged);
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

/// Color del texto de un archivo: etiquetado (amarillo) > oculto (gris oscuro) > ejecutable (verde).
fn file_style(e: &FileEntry, tagged: bool) -> Style {
    if tagged {
        Style::default().fg(WARM)
    } else if e.name.starts_with('.') {
        Style::default().fg(HIDDEN_GRAY)
    } else if e.mode & 0o111 != 0 {
        Style::default().fg(EXEC_GREEN)
    } else {
        Style::default()
    }
}

/// Estilo de una coincidencia: `None` = sin coincidencia, `Some(true)` = la actual.
fn match_style(cur: Option<bool>) -> Style {
    match cur {
        None => Style::default(),
        Some(false) => Style::default().fg(ON_ACCENT).bg(WARM),
        Some(true) => Style::default()
            .fg(ON_ACCENT)
            .bg(CURRENT_MATCH)
            .add_modifier(Modifier::BOLD),
    }
}

/// Texto visible de una línea con las coincidencias resaltadas.
/// `ranges`: (columna, largo, es la actual), en caracteres.
fn styled_text(
    text: &str,
    hscroll: usize,
    width: usize,
    ranges: &[(usize, usize, bool)],
) -> Vec<Span<'static>> {
    if ranges.is_empty() {
        return vec![Span::raw(text.chars().skip(hscroll).take(width).collect::<String>())];
    }
    let state = |abs: usize| {
        ranges
            .iter()
            .find(|&&(c, l, _)| abs >= c && abs < c + l)
            .map(|&(_, _, cur)| cur)
    };
    let mut spans = Vec::new();
    let (mut run, mut run_state) = (String::new(), None);
    for (i, ch) in text.chars().skip(hscroll).take(width).enumerate() {
        let st = state(hscroll + i);
        if st != run_state && !run.is_empty() {
            spans.push(Span::styled(std::mem::take(&mut run), match_style(run_state)));
        }
        run_state = st;
        run.push(ch);
    }
    if !run.is_empty() {
        spans.push(Span::styled(run, match_style(run_state)));
    }
    spans
}

/// Fila hexadecimal; resalta los bytes que coinciden con la búsqueda (en hex y en ASCII).
fn hex_line(v: &Viewer, row: usize, dim: Style) -> Line<'static> {
    let warm = Style::default().fg(WARM);
    let start = row * HEX_COLS;
    let ranges = v.byte_matches(start, start + HEX_COLS);
    let (off, hex, ascii) = v.hex_row(row);
    if ranges.is_empty() {
        return Line::from(vec![
            Span::styled(format!(" {off}  "), dim),
            Span::raw(hex),
            Span::styled(format!(" {ascii}"), warm),
        ]);
    }
    let state = |i: usize| {
        ranges
            .iter()
            .find(|&&(o, l, _)| start + i >= o && start + i < o + l)
            .map(|&(_, _, cur)| cur)
    };
    let bytes = v.row_bytes(row);
    let mut spans = vec![Span::styled(format!(" {off}  "), dim)];
    for i in 0..HEX_COLS {
        if i == HEX_COLS / 2 {
            spans.push(Span::raw(" "));
        }
        match bytes.get(i) {
            Some(b) => {
                spans.push(Span::styled(format!("{b:02x}"), match_style(state(i))));
                spans.push(Span::raw(" "));
            }
            None => spans.push(Span::raw("   ")),
        }
    }
    spans.push(Span::styled(" |", warm));
    for (i, &b) in bytes.iter().enumerate() {
        let ch = if (0x20..0x7f).contains(&b) { b as char } else { '.' };
        let st = if state(i).is_some() { match_style(state(i)) } else { warm };
        spans.push(Span::styled(ch.to_string(), st));
    }
    spans.push(Span::styled("|", warm));
    Line::from(spans)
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
    let second = if let Some(buf) = &v.input {
        let what = match v.kind {
            ViewKind::Text => "texto".to_string(),
            ViewKind::Hex => "bytes (hex: de ad be ef · \"texto\")".to_string(),
        };
        Line::styled(
            format!(" Buscar {what}: {buf}_   Enter busca · Esc cancela · vacío limpia"),
            Style::default().fg(ACCENT),
        )
    } else if let Some(e) = &v.error {
        Line::styled(format!(" {e}"), Style::default().fg(WARM))
    } else {
        let mut spans = vec![Span::raw(format!(" Posición: {}", v.position()))];
        if let Some(sr) = v.search() {
            spans.push(Span::styled(
                format!(
                    "   Búsqueda '{}': {}/{}{}",
                    trunc(&sr.query, 24),
                    sr.cur + 1,
                    sr.matches.len(),
                    if sr.capped { "+" } else { "" }
                ),
                Style::default().fg(WARM),
            ));
        } else if let Some(m) = &v.search_msg {
            spans.push(Span::styled(format!("   {m}"), Style::default().fg(WARM)));
        }
        Line::from(spans)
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
            " Esc cerrar  ↑↓ PgUp/PgDn  g inicio⇄fin  / buscar  n/N sig/ant  Tab texto⇄hex  ←→",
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
    let size_str = human_size(st.bytes);

    let summary_line = Line::from(vec![
        Span::styled(
            format!(" Archivos: "),
            Style::default().fg(HIDDEN_GRAY),
        ),
        Span::styled(
            format!("{files:<6}"),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!(" Subdirectorios: "),
            Style::default().fg(HIDDEN_GRAY),
        ),
        Span::styled(
            format!("{:<6}", st.dirs),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("   Tamaño total: "),
            Style::default().fg(HIDDEN_GRAY),
        ),
        Span::styled(
            format!("{size_str:<9}"),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ),
    ]);

    let summary_files_line = Line::from(vec![
        Span::styled(
            format!(" Más grande: "),
            Style::default().fg(HIDDEN_GRAY),
        ),
        Span::styled(
            format!("{largest:<20}"),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!( " Más reciente: "),
            Style::default().fg(HIDDEN_GRAY),
        ),
        Span::styled(
            format!("{newest:<20}"),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        )
    ]);

    vec![summary_line, summary_files_line]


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
                v.width.set(content_w);
                v.lines()[scroll..end]
                    .iter()
                    .enumerate()
                    .map(|(i, l)| {
                        let line_no = scroll + i;
                        let mut spans =
                            vec![Span::styled(format!("{:>digits$} │ ", line_no + 1), dim)];
                        spans.extend(styled_text(l, v.hscroll, content_w, &v.line_matches(line_no)));
                        Line::from(spans)
                    })
                    .collect()
            }
            ViewKind::Hex => (scroll..end).map(|row| hex_line(v, row, dim)).collect(),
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
        assert!(out.contains("Esc cerrar"));
        assert!(out.contains("Tamaño:"));

        app.apply(crate::app::Action::ViewerToggle);
        let out = render(&app, 100, 20);
        assert!(out.contains("00000000"));
        assert!(out.contains("Hex (forzado)"));

        {
            // búsqueda de texto: aparece en el panel
            app.apply(crate::app::Action::ViewerToggle);
            app.apply(crate::app::Action::ViewerSearch);
            let v = app.viewer.as_mut().unwrap();
            for c in "arbolito".chars() {
                v.input_char(c);
            }
            assert!(render(&app, 100, 20).contains("Buscar texto: arbolito_"));
            app.viewer.as_mut().unwrap().submit_search();
            let out = render(&app, 100, 20);
            assert!(out.contains("Búsqueda 'arbolito': 1/"));
        }

        app.viewer = Some(Viewer::from_bytes("bin".into(), 6, vec![0, 1, 2, 0x7f, b'A', 0], false));
        let out = render(&app, 100, 20);
        assert!(out.contains("Binario"));
        assert!(out.contains("|....A.|"));
    }

    #[test]
    fn file_colors() {
        let entry = |name: &str, mode: u32| FileEntry {
            path: name.into(),
            name: name.into(),
            size: 0,
            modified: None,
            mode,
            owner: String::new(),
        };
        let fg = |e: &FileEntry, t| file_style(e, t).fg;
        assert_eq!(fg(&entry("run.sh", 0o755), false), Some(EXEC_GREEN));
        assert_eq!(fg(&entry("notas.txt", 0o644), false), None);
        assert_eq!(fg(&entry(".env", 0o644), false), Some(HIDDEN_GRAY));
        // oculto y ejecutable: gana el gris; etiquetado gana sobre todo
        assert_eq!(fg(&entry(".xinitrc", 0o755), false), Some(HIDDEN_GRAY));
        assert_eq!(fg(&entry("run.sh", 0o755), true), Some(WARM));
    }
}