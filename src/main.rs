mod app;
mod fs;
mod ui;
mod viewer;

use std::{env, path::PathBuf};

use anyhow::{Context, Result};
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use app::{Action, App, Mode};

/// Carpeta inicial: el primer argumento, o la carpeta actual si no se pasa ninguno.
fn start_dir() -> Result<PathBuf> {
    let arg = env::args().nth(1);
    if matches!(arg.as_deref(), Some("-h" | "--help")) {
        println!("arbolito - explorador de archivos en terminal\n");
        println!("Uso: arbolito [CARPETA]\n");
        println!("  CARPETA   carpeta desde la que arrancar (por defecto, la actual)");
        std::process::exit(0);
    }
    let path = match arg {
        Some(p) => PathBuf::from(p),
        None => env::current_dir()?,
    };
    let root = path
        .canonicalize()
        .with_context(|| format!("No se puede abrir '{}'", path.display()))?;
    anyhow::ensure!(root.is_dir(), "'{}' no es una carpeta", root.display());
    Ok(root)
}

fn main() -> Result<()> {
    let mut app = App::new(start_dir()?);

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
    // Con el visor abierto, las teclas son del visor.
    if let Some(v) = app.viewer.as_mut() {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            app.apply(Action::Quit);
            return;
        }
        // Escribiendo en el prompt de búsqueda.
        if v.input.is_some() {
            match key.code {
                KeyCode::Enter => v.submit_search(),
                KeyCode::Esc => v.cancel_input(),
                KeyCode::Backspace => v.input_backspace(),
                KeyCode::Char(c) => v.input_char(c),
                _ => {}
            }
            return;
        }
        if let Some(action) = map_viewer_key(key) {
            app.apply(action);
        }
        return;
    }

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
        KeyCode::Right | KeyCode::Char('l') => Action::Right,
        KeyCode::Enter => Action::ToggleBranch,
        KeyCode::Char('+') => Action::Expand,
        KeyCode::Char('-') => Action::Collapse,
        KeyCode::Tab => Action::SwitchFocus,
        KeyCode::Char('t') | KeyCode::Char(' ') => Action::ToggleTag,
        KeyCode::Char('*') => Action::ToggleAll,
        KeyCode::Char('u') => Action::UntagAll,
        KeyCode::Char('f') => Action::StartFilter,
        KeyCode::Char('F') => Action::ClearFilter,
        KeyCode::Char('v') | KeyCode::Char('V') => Action::OpenViewer,
        KeyCode::Char('.') => Action::ToggleHidden,
        KeyCode::Char('?') => Action::ShowHelp,
        KeyCode::Char('i') => Action::ShowSummary,
        KeyCode::Char('s') => Action::CycleSortField,
        KeyCode::Char('o') => Action::ToggleSortDir,
        _ => return None,
    })
}

/// Teclas del visor de archivos.
fn map_viewer_key(key: KeyEvent) -> Option<Action> {
    if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
        return Some(Action::Quit);
    }
    Some(match key.code {
        KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('v') | KeyCode::Char('V') => {
            Action::CloseViewer
        }
        KeyCode::Up | KeyCode::Char('k') => Action::ViewerUp,
        KeyCode::Down | KeyCode::Char('j') => Action::ViewerDown,
        KeyCode::PageUp | KeyCode::Char('b') => Action::ViewerPageUp,
        KeyCode::PageDown | KeyCode::Char(' ') | KeyCode::Char('f') => Action::ViewerPageDown,
        KeyCode::Char('g') => Action::ViewerEdge,
        KeyCode::Home => Action::ViewerTop,
        KeyCode::End | KeyCode::Char('G') => Action::ViewerBottom,
        KeyCode::Char('/') => Action::ViewerSearch,
        KeyCode::Char('n') => Action::ViewerNext,
        KeyCode::Char('N') => Action::ViewerPrev,
        KeyCode::Left | KeyCode::Char('h') => Action::ViewerLeft,
        KeyCode::Right | KeyCode::Char('l') => Action::ViewerRight,
        KeyCode::Tab | KeyCode::Char('x') => Action::ViewerToggle,
        _ => return None,
    })
}