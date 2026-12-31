use ratatui::{
    Frame,
    layout::{Constraint, Layout},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Cell, List, ListItem, ListState, Paragraph, Row, Table, TableState},
};

use crate::{
    app::{App, Focus, Mode},
    fs::{TreeEntry, format_time, human_size, icon_for, mode_string},
};

/// Marcadores del árbol: cursor (emoji de ancho 2) y estado de la rama (ancho 3).
const ICON_CURSOR: &str = "👉";
const MARK_COLLAPSED: &str = "[+]";
const MARK_EXPANDED: &str = "[-]";
const MARK_LEAF: &str = "───";

pub fn draw(f: &mut Frame, app: &App) {
    let [main, bottom] =
        Layout::vertical([Constraint::Min(3), Constraint::Length(5)]).areas(f.area());
    let [tree_area, files_area] =
        Layout::horizontal([Constraint::Percentage(40), Constraint::Percentage(60)]).areas(main);

    // --- Árbol ---
    let tree_items: Vec<ListItem> = tree_lines(&app.tree, app.tree_sel)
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
                Style::default().fg(Color::Yellow)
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

    // --- Panel inferior: estado + atajos / prompt de filtro ---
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
            Style::default().fg(Color::Black).bg(Color::Cyan),
        ),
        Span::raw(format!(" Filespec: {filter}  Archivos: {}", app.files.len())),
    ]);
    let help_style = Style::default().fg(Color::DarkGray);
    let help_lines = match &app.mode {
        Mode::Normal => vec![
            Line::styled(
                " Tab panel  ←→ expandir / ir al padre  +/- expandir/colapsar rama",
                help_style,
            ),
            Line::styled(
                " t marcar  Ctrl+A / * todos  u quitar marcas  f filespec  F limpiar  q salir",
                help_style,
            ),
        ],
        Mode::Filter(buf) => vec![
            Line::styled(
                format!(" Filespec: {buf}_   (Enter aplica, Esc cancela)"),
                help_style,
            ),
            Line::raw(""),
        ],
    };
    let mut lines = vec![status_line];
    lines.extend(help_lines);
    f.render_widget(
        Paragraph::new(lines).block(pane_block(None, false)),
        bottom,
    );
}

/// Dibuja el árbol con guías (`│ ├─ └─`) alineadas como en `tree`: el conector de cada
/// hijo arranca justo debajo del nombre de su padre. Cada nivel ocupa `INDENT` columnas.
fn tree_lines(tree: &[TreeEntry], selected: usize) -> Vec<Line<'static>> {
    // "├─" (2) + marcador "[+]" (3) + espacio (1)
    const INDENT: usize = 6;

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
        let gutter = if i == selected { ICON_CURSOR } else { "  " };
        let mut spans = vec![Span::raw(gutter)];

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
        spans.push(if !e.has_children {
            Span::styled(MARK_LEAF, guide)
        } else if e.expanded {
            Span::raw(MARK_EXPANDED)
        } else {
            Span::styled(MARK_COLLAPSED, Style::default().fg(Color::Yellow))
        });
        spans.push(Span::raw(format!(" {}", e.name)));
        lines.push(Line::from(spans));
    }
    lines
}

fn pane_block<'a>(title: Option<&'a str>, focused: bool) -> Block<'a> {
    let color = if focused { Color::Cyan } else { Color::DarkGray };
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
            .fg(Color::Black)
            .bg(Color::Cyan)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(Color::White).bg(Color::DarkGray)
    }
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
    }
}