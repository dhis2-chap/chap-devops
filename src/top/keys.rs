//! The keys of the `chap-devops top` screen: the ones of the terminal UI
//! ([`crate::tui::keys`]) where a key means the same thing on both.

use super::app::{App, Entry, Mode};
use crate::tui::keys::{Hint, Step, answer_for, closes_help, hint, step_for};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// Everything the screen can be asked to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Step(Step),
    /// Fold or unfold a deployment.
    Fold,
    /// Open or close the log pane.
    Logs,
    /// Give the keys to the other pane.
    Focus,
    Stop,
    /// Look at docker now.
    Look,
    Help,
    Yes,
    No,
    /// Esc: close what is open, or quit.
    Back,
    Quit,
    None,
}

/// Translate a key press into an [`Action`] for the current [`Mode`].
pub fn action_for(mode: Mode, key: &KeyEvent) -> Action {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    // A terminal in raw mode gives Ctrl-C as a key, not as a signal.
    if ctrl && key.code == KeyCode::Char('c') {
        return Action::Quit;
    }
    match mode {
        Mode::Help => match closes_help(key) {
            true => Action::Help,
            false => Action::None,
        },
        Mode::Confirm => match answer_for(key) {
            Some(true) => Action::Yes,
            Some(false) => Action::No,
            None => Action::None,
        },
        Mode::Tree | Mode::Logs => {
            if let Some(step) = step_for(key) {
                return Action::Step(step);
            }
            if ctrl || key.modifiers.contains(KeyModifiers::ALT) {
                return Action::None;
            }
            match key.code {
                KeyCode::Enter | KeyCode::Char(' ') if mode == Mode::Tree => Action::Fold,
                KeyCode::Char('l') => Action::Logs,
                KeyCode::Tab | KeyCode::BackTab => Action::Focus,
                KeyCode::Char('s') if mode == Mode::Tree => Action::Stop,
                KeyCode::Char('r') => Action::Look,
                KeyCode::Char('?') => Action::Help,
                KeyCode::Char('q') => Action::Quit,
                KeyCode::Esc => Action::Back,
                _ => Action::None,
            }
        }
    }
}

/// The bindings, as the help overlay lists them: `(keys, what they do)`.
pub fn help_entries() -> &'static [(&'static str, &'static str)] {
    &[
        ("j / k / arrows", "move the cursor, or scroll the log"),
        ("g / G / Home / End", "the first or the last line"),
        ("PageUp / PageDown", "jump a page"),
        ("ctrl-u / ctrl-d", "jump a page"),
        ("space / Enter", "fold or unfold the deployment"),
        ("l", "open or close the log of the service"),
        ("tab", "go to the log, or back to the tree"),
        ("s", "stop the model, after a yes"),
        ("r", "look at docker again now"),
        ("?", "this help"),
        ("q / ctrl-c", "quit"),
        ("Esc", "close the log, or quit"),
    ]
}

/// The key bar for what is on the screen: only the keys that do something
/// there. The rank is what the bar gives up first, the lowest one before the
/// others, as on the terminal UI.
pub fn keybar(app: &App) -> Vec<Hint> {
    let open = app.logs.is_some();
    match app.mode() {
        Mode::Help => vec![hint("? or esc", "closes this help", 9)],
        Mode::Confirm => vec![hint("esc", "do not stop it", 9)],
        Mode::Logs => vec![
            hint("j/k", "scroll", 8),
            hint("g/G", "start/end", 4),
            hint("tab", "tree", 6),
            hint("esc", "close", 9),
            hint("r", "refresh", 3),
            hint("?", "help", 5),
            hint("q", "quit", 9),
        ],
        Mode::Tree => {
            let mut hints = vec![hint("j/k", "move", 10)];
            if let Some(node) = app.selected_node() {
                let what = match app.folded.contains(&node.project) {
                    true => "unfold",
                    false => "fold",
                };
                hints.push(hint("space", what, 4));
            }
            if open {
                hints.push(hint("tab", "log", 8));
                hints.push(hint("esc", "close log", 8));
            } else if matches!(app.selected_entry(), Some(Entry::Service(..))) {
                hints.push(hint("l", "log", 8));
            }
            if app.stoppable().is_some() {
                hints.push(hint("s", "stop model", 7));
            }
            hints.push(hint("r", "refresh", 3));
            hints.push(hint("?", "help", 6));
            hints.push(hint("q", "quit", 9));
            hints
        }
    }
}

/// The key line inside the stop question.
pub fn stop_dialog_keys() -> Vec<Hint> {
    vec![hint("y", "stop it", 9), hint("n", "do not stop it", 9)]
}
