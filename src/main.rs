mod app;
mod fs;
mod ui;

use std::{env, path::PathBuf};

use anyhow::Result;
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use app::{Action, App, Mode};

fn main() -> Result<()> {
    let root = env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or(env::current_dir()?);
    let mut app = App::new(root.canonicalize()?);

    let mut terminal = ratatui::init();
    let result = run(&mut terminal, &mut app);
    ratatui::restore();
    result
}

fn run(terminal: &mut ratatui::DefaultTerminal, app: &mut App) -> Result<()> {
    while !app.should_quit {
        terminal.draw(|f| ui::draw(f, app))?;
        if let Event::Key(key) = event::read()? {
            if key.kind != KeyEventKind::Press {
                continue;
            }
            handle_key(app, key);
        }
    }
    Ok(())
}

fn handle_key(app: &mut App, key: KeyEvent) {
    // Modo de entrada de filespec: las teclas editan el buffer.
    if let Mode::Filter(buf) = &mut app.mode {
        match key.code {
            KeyCode::Enter => {
                let text = buf.clone();
                app.mode = Mode::Normal;
                app.set_filter(&text);
            }
            KeyCode::Esc => app.mode = Mode::Normal,
            KeyCode::Backspace => {
                buf.pop();
            }
            KeyCode::Char(c) => buf.push(c),
            _ => {}
        }
        return;
    }

    if let Some(action) = map_key(key) {
        app.apply(action);
    }
}

/// Traduce teclas a acciones (punto único donde luego se podrá leer un TOML de atajos).
fn map_key(key: KeyEvent) -> Option<Action> {
    if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
        return Some(Action::Quit);
    }
    if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('a') {
        return Some(Action::ToggleAll);
    }
    Some(match key.code {
        KeyCode::Char('q') | KeyCode::Esc => Action::Quit,
        KeyCode::Up | KeyCode::Char('k') => Action::Up,
        KeyCode::Down | KeyCode::Char('j') => Action::Down,
        KeyCode::Left | KeyCode::Char('h') => Action::Left,
        KeyCode::Right | KeyCode::Char('l') | KeyCode::Enter => Action::Right,
        KeyCode::Char('+') => Action::Expand,
        KeyCode::Char('-') => Action::Collapse,
        KeyCode::Tab => Action::SwitchFocus,
        KeyCode::Char('t') | KeyCode::Char(' ') => Action::ToggleTag,
        KeyCode::Char('*') => Action::ToggleAll,
        KeyCode::Char('u') => Action::UntagAll,
        KeyCode::Char('f') => Action::StartFilter,
        KeyCode::Char('F') => Action::ClearFilter,
        _ => return None,
    })
}