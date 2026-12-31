use ratatui::{
    Frame,
    layout::{Constraint, Layout},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Cell, List, ListItem, ListState, Paragraph, Row, Table, TableState},
};

use crate::{
    app::{App, Focus, Mode},
    fs::{TreeEntry, format_time, human_size, icon_for},
};

pub fn draw(f: &mut Frame, app: &App) {
    let [main, bottom] =
        Layout::vertical([Constraint::Min(3), Constraint::Length(4)]).areas(f.area());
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
        .highlight_symbol("> ")
        .highlight_style(highlight(app.focus == Focus::Tree));
    f.render_stateful_widget(tree, tree_area, &mut tree_state);

    // --- Archivos ---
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
            Row::new(vec![
                Cell::from(format!("{mark}{} {}", icon_for(&e.name), e.name)),
                Cell::from(format_time(e.modified)),
                Cell::from(Line::from(human_size(e.size)).right_aligned()),
            ])
            .style(style)
        })
        .collect();
    let mut files_state = TableState::default();
    if !app.files.is_empty() {
        files_state.select(Some(app.file_sel));
    }
    let title = format!(" {} ", app.current_dir().display());
    let files = Table::new(
        rows,
        [
            Constraint::Fill(1),
            Constraint::Length(16),
            Constraint::Length(9),
        ],
    )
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
    let help_text = match &app.mode {
        Mode::Normal => " Tab panel  ←→ árbol  t marcar  Ctrl+A/* todos  u quitar  f/F filespec  q salir"
            .to_string(),
        Mode::Filter(buf) => format!(" Filespec: {buf}_   (Enter aplica, Esc cancela)"),
    };
    let help_line = Line::styled(help_text, Style::default().fg(Color::DarkGray));
    f.render_widget(
        Paragraph::new(vec![status_line, help_line]).block(pane_block(None, false)),
        bottom,
    );
}

/// Dibuja el árbol con guías (`│ ├─ └─`) y marcadores: `+` colapsado, `┬` expandido.
fn tree_lines(tree: &[TreeEntry]) -> Vec<Line<'static>> {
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
        if e.depth == 0 {
            lines.push(Line::from(Span::styled(
                e.name.clone(),
                Style::default().add_modifier(Modifier::BOLD),
            )));
            continue;
        }
        let mut prefix = String::new();
        for &ancestor_last in &last_at[1..e.depth] {
            prefix.push_str(if ancestor_last { "   " } else { "│  " });
        }
        let branch = if is_last[i] { "└─" } else { "├─" };
        let (marker, marker_style) = if !e.has_children {
            ("─", guide)
        } else if e.expanded {
            ("┬", guide)
        } else {
            ("+", Style::default().fg(Color::Yellow))
        };
        lines.push(Line::from(vec![
            Span::styled(format!("{prefix}{branch}"), guide),
            Span::styled(marker, marker_style),
            Span::raw(format!(" {}", e.name)),
        ]));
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

fn highlight(focused: bool) -> Style {
    if focused {
        Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD)
    } else {
        Style::default().add_modifier(Modifier::BOLD)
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
