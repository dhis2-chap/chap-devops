//! The keys and the reducer.

use super::*;
use crate::output::{Level, Message};
use crate::top::app::{Effect, Entry, LogOf, Mode, Stop};
use crate::top::keys::{Action, action_for, help_entries, keybar};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

fn press(app: &mut App, code: KeyCode) -> Option<Effect> {
    let key = KeyEvent::new(code, KeyModifiers::NONE);
    app.reduce(action_for(app.mode(), &key))
}

fn keys(app: &mut App, text: &str) -> Option<Effect> {
    text.chars()
        .map(|c| press(app, KeyCode::Char(c)))
        .last()
        .flatten()
}

fn selected(app: &App) -> Option<&str> {
    app.selected_service().map(|(_, s)| s.service.as_str())
}

fn log_of(service: &str) -> LogOf {
    LogOf {
        project: "demo".to_string(),
        deployment: "demo".to_string(),
        dir: Some(PathBuf::from("/deploy/demo")),
        service: service.to_string(),
    }
}

fn numbered(lines: std::ops::Range<usize>) -> Option<Vec<String>> {
    Some(lines.map(|n| format!("line {n}")).collect())
}

/// The keys on the bar, as `key what`.
fn bar(app: &App) -> Vec<String> {
    keybar(app)
        .iter()
        .map(|h| format!("{} {}", h.key, h.what))
        .collect()
}

/// In raw mode Ctrl-C is a key, and it means the same whatever is open.
#[test]
fn ctrl_c_quits_from_everywhere() {
    let ctrl_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
    for keys_before in ["", "jl", "Gs", "?"] {
        let mut app = app_with(&demo());
        keys(&mut app, keys_before);
        let effect = app.reduce(action_for(app.mode(), &ctrl_c));
        assert_eq!(effect, Some(Effect::Quit), "after `{keys_before}`");
    }
}

#[test]
fn the_cursor_moves_with_the_keys_of_the_terminal_ui() {
    let mut app = app_with(&demo());
    keys(&mut app, "jj");
    assert_eq!(selected(&app), Some("auto-arima-chapkit"));
    press(&mut app, KeyCode::End);
    assert_eq!(selected(&app), Some("chapkit-ewars-model"));
    press(&mut app, KeyCode::Home);
    assert_eq!(app.selected_entry(), Some(Entry::Node(0)));
    press(&mut app, KeyCode::PageDown);
    assert_eq!(selected(&app), Some("chapkit-ewars-model"));
    press(&mut app, KeyCode::PageUp);
    keys(&mut app, "k");
    assert_eq!(app.selected, 0, "it never leaves the tree");
}

#[test]
fn a_refresh_keeps_the_cursor_on_the_same_service() {
    let mut app = app_with(&demo());
    keys(&mut app, "G");
    assert_eq!(selected(&app), Some("chapkit-ewars-model"));
    // A new service sorts in ahead of it.
    let [chap, model] = demo();
    let dhis2 = container("demo", "dhis2", "dhis2", "running", "Up");
    app.looked(Ok(tree(&[chap, dhis2, model])), String::new());
    assert_eq!(selected(&app), Some("chapkit-ewars-model"));
}

/// The tree before stays on the screen, with the reason that it is old.
#[test]
fn a_docker_that_does_not_answer_keeps_the_last_tree() {
    let mut app = app_with(&demo());
    app.looked(Err("no daemon".to_string()), "12:00:02".to_string());
    assert_eq!(app.trouble.as_deref(), Some("no daemon"));
    assert_eq!(app.refreshed, "12:00:00");
    assert_eq!(app.nodes.len(), 1);
    app.looked(Ok(tree(&demo())), "12:00:04".to_string());
    assert_eq!(app.trouble, None);
}

#[test]
fn a_stop_asks_first_and_then_runs_beside_the_screen() {
    let mut app = app_with(&demo());
    keys(&mut app, "Gs");
    assert_eq!(app.mode(), Mode::Confirm);
    // Only an answer ends the question.
    keys(&mut app, "jx");
    assert_eq!(app.mode(), Mode::Confirm);
    keys(&mut app, "n");
    assert_eq!((app.mode(), &app.stopping), (Mode::Tree, &None));

    let stop = Stop {
        dir: PathBuf::from("/deploy/demo"),
        id: "chapkit_ewars_model".to_string(),
        deployment: "demo".to_string(),
    };
    assert_eq!(keys(&mut app, "sy"), Some(Effect::Stop(stop.clone())));
    let (node, service) = app.selected_service().expect("the model");
    assert!(app.is_stopping(node, service));

    // The keys work while it runs, and a second stop waits.
    keys(&mut app, "k");
    assert_eq!(selected(&app), Some("auto-arima-chapkit"));
    keys(&mut app, "s");
    assert_eq!(app.mode(), Mode::Tree);
    let said = app.message.as_ref().expect("a reason");
    assert!(said.text.starts_with("chapkit_ewars_model still stops"));

    let done = Message::info("stopped chapkit_ewars_model");
    assert_eq!(app.stopped(done), Some(Effect::Look));
    assert_eq!(app.stopping, None);
    assert_eq!(app.message.as_ref().map(|m| m.level), Some(Level::Info));
}

#[test]
fn only_a_model_stops_and_the_message_names_the_command_for_the_rest() {
    let mut app = app_with(&demo());
    keys(&mut app, "js");
    assert_eq!(app.mode(), Mode::Tree);
    assert_eq!(
        app.message.as_ref().map(|m| m.text.as_str()),
        Some("only a model stops here; `chap-devops -C /deploy/demo down` stops demo")
    );
}

#[test]
fn a_log_opens_at_its_end_and_scrolls_between_its_first_and_last_row() {
    let mut app = app_with(&demo());
    assert_eq!(keys(&mut app, "jl"), Some(Effect::Logs(log_of("chap"))));
    assert_eq!(app.mode(), Mode::Logs);
    app.log_size.set((20, 5));
    app.logged(&log_of("chap"), numbered(0..30));
    let below = |app: &App| app.logs.as_ref().map(|l| l.below);
    assert_eq!(below(&app), Some(0));
    keys(&mut app, "kk");
    assert_eq!(below(&app), Some(2));
    press(&mut app, KeyCode::PageUp);
    assert_eq!(below(&app), Some(7), "a page is no more than the pane");
    press(&mut app, KeyCode::PageDown);
    keys(&mut app, "jjj");
    assert_eq!(below(&app), Some(0));
    keys(&mut app, "g");
    assert_eq!(below(&app), Some(25));
    keys(&mut app, "k");
    assert_eq!(below(&app), Some(25));
    keys(&mut app, "G");
    assert_eq!(below(&app), Some(0));
    // The tree did not move.
    assert_eq!(selected(&app), Some("chap"));
}

/// New lines come in under what the reader looks at.
#[test]
fn a_log_that_grows_keeps_the_rows_a_reader_scrolled_to() {
    let mut app = app_with(&demo());
    keys(&mut app, "jl");
    app.log_size.set((20, 5));
    let of = log_of("chap");
    app.logged(&of, numbered(0..30));
    keys(&mut app, "kk");
    // Each look at docker asks for the open log again.
    let again = app.looked(Ok(tree(&demo())), String::new());
    assert_eq!(again, Some(Effect::Logs(of.clone())));
    app.logged(&of, numbered(3..33));
    assert_eq!(app.logs.as_ref().map(|l| l.below), Some(5));
    // At the end it follows the end.
    keys(&mut app, "G");
    app.logged(&of, numbered(6..36));
    assert_eq!(app.logs.as_ref().map(|l| l.below), Some(0));
}

#[test]
fn the_log_follows_the_cursor_and_a_late_answer_does_not_land() {
    let mut app = app_with(&demo());
    keys(&mut app, "jl");
    press(&mut app, KeyCode::Tab);
    assert_eq!(app.mode(), Mode::Tree);
    assert_eq!(
        keys(&mut app, "j"),
        Some(Effect::Logs(log_of("auto-arima-chapkit")))
    );
    app.logged(&log_of("chap"), numbered(0..3));
    let logs = app.logs.as_ref().expect("an open pane");
    assert_eq!((logs.lines.len(), logs.note), (0, "asking docker ..."));

    app.logged(&log_of("auto-arima-chapkit"), Some(Vec::new()));
    let logs = app.logs.as_ref().expect("an open pane");
    assert_eq!(logs.note, "no log lines");
    // A deployment has no log of its own.
    assert_eq!(keys(&mut app, "g"), None);
    let logs = app.logs.as_ref().expect("an open pane");
    assert_eq!(logs.note, "select a service to see its log");
    // Esc closes the pane first, and quits after that.
    assert_eq!(press(&mut app, KeyCode::Esc), None);
    assert!(app.logs.is_none());
    assert_eq!(press(&mut app, KeyCode::Esc), Some(Effect::Quit));
}

/// The bar has only the keys that do something where the screen is.
#[test]
fn the_key_bar_follows_the_mode_and_the_row() {
    let mut app = app_with(&demo());
    let has = |app: &App, entry: &str| bar(app).iter().any(|b| b == entry);
    assert!(has(&app, "space fold") && !has(&app, "s stop model") && !has(&app, "l log"));
    keys(&mut app, "j");
    assert!(has(&app, "l log") && !has(&app, "s stop model"));
    keys(&mut app, "G");
    assert!(has(&app, "s stop model"));
    keys(&mut app, "l");
    assert!(has(&app, "j/k scroll") && has(&app, "esc close") && has(&app, "tab tree"));
    assert!(!has(&app, "s stop model"));
    press(&mut app, KeyCode::Tab);
    assert!(has(&app, "tab log") && has(&app, "esc close log"));
    press(&mut app, KeyCode::Esc);
    keys(&mut app, " ");
    assert!(has(&app, "space unfold"));
    keys(&mut app, "?");
    assert_eq!(bar(&app), ["? or esc closes this help"]);
    keys(&mut app, "q");
    assert_eq!(
        app.mode(),
        Mode::Tree,
        "q closes the help and not the screen"
    );
}

/// Every key on a bar is in the help.
#[test]
fn the_help_lists_the_arrows_space_and_esc() {
    let listed: Vec<&str> = help_entries().iter().map(|(key, _)| *key).collect();
    for key in [
        "j / k / arrows",
        "space / Enter",
        "Esc",
        "PageUp / PageDown",
    ] {
        assert!(listed.contains(&key), "{key} is not in {listed:?}");
    }
}

#[test]
fn alt_is_not_a_plain_key() {
    let key = KeyEvent::new(KeyCode::Char('q'), KeyModifiers::ALT);
    assert_eq!(action_for(Mode::Tree, &key), Action::None);
}

/// A Chinese character takes two columns, so a row holds half as many.
#[test]
fn a_log_row_counts_columns_and_not_characters() {
    let logs = |line: &str| crate::top::app::Logs {
        lines: vec![line.to_string()],
        ..Default::default()
    };
    assert_eq!(logs("abcdef").rows(4), ["abcd", "ef"]);
    assert_eq!(
        logs("\u{75ab}\u{60c5}\u{9884}").rows(4),
        ["\u{75ab}\u{60c5}", "\u{9884}"]
    );
    assert_eq!(logs("").rows(4), [""]);
}
