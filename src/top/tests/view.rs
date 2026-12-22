//! What the screen looks like.

use super::*;
use crate::output::Message;
use crate::top::app::{Logs, Stop};
use crate::top::view::draw;
use crate::tui::theme::Theme;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::style::Modifier;

const LONG: &str = "chapkit-simple-multistep-model";

fn drawn(app: &App, width: u16, height: u16, theme: &Theme) -> Buffer {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).expect("a test backend");
    terminal
        .draw(|frame| draw(frame, app, theme))
        .expect("draw");
    terminal.backend().buffer().clone()
}

fn screen(app: &App, width: u16, height: u16) -> String {
    let buffer = drawn(app, width, height, &Theme::monochrome());
    (0..buffer.area.height)
        .map(|y| {
            (0..buffer.area.width)
                .map(|x| buffer.cell((x, y)).map(|c| c.symbol()).unwrap_or(" "))
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The line of the screen that holds `text`.
fn line_of<'a>(screen: &'a str, text: &str) -> &'a str {
    screen
        .lines()
        .find(|l| l.contains(text))
        .unwrap_or_else(|| panic!("no `{text}` in\n{screen}"))
}

/// chap-core and a model with a long name, with what they use.
fn busy() -> App {
    let containers = [
        container(
            "demo",
            "chap",
            "chap-core",
            "running",
            "Up 1 minute (healthy)",
        ),
        container("demo", LONG, "model", "running", "Up 1 minute (healthy)"),
    ];
    let used = |cpu: &str, memory: &str| Usage {
        cpu: cpu.to_string(),
        memory: format!("{memory} / 31.29GiB"),
    };
    let usage = BTreeMap::from([
        ("demo-chap-1".to_string(), used("6.52%", "442.9MiB")),
        (format!("demo-{LONG}-1"), used("101.79%", "108.9MiB")),
    ]);
    let mut nodes = build(&containers, &usage, &[], &loader);
    // Only the two: the other models of the fixture have no container.
    nodes[0].services.retain(|s| s.state == "running");
    let mut app = App {
        interval: 2,
        ..App::default()
    };
    app.looked(Ok(nodes), "12:00:00".to_string());
    app.selected = 1;
    app
}

#[test]
fn the_tree_draws_each_deployment_with_its_services_under_it_and_folds() {
    let mut app = app_with(&demo());
    let text = screen(&app, 110, 14);
    assert!(
        text.contains("1 deployment · 2/3 running · 12:00:00, every 2 s"),
        "{text}"
    );
    assert!(text.contains("▾ demo  init"), "{text}");
    assert!(text.contains("├─ chap"), "{text}");
    assert!(text.contains("└─ chapkit-ewars-model"), "{text}");
    assert!(text.contains("running (healthy)"), "{text}");
    assert!(
        line_of(&text, "auto-arima").contains("not created"),
        "{text}"
    );

    app.reduce(crate::top::keys::Action::Fold);
    let text = screen(&app, 110, 14);
    assert!(text.contains("▸ demo"), "{text}");
    assert!(!text.contains("chapkit-ewars-model"), "{text}");
}

/// The address goes first, then the memory, then the CPU. The name of the
/// service is whole at every one of these widths.
#[test]
fn a_narrow_terminal_gives_up_columns_and_never_the_name() {
    let app = busy();
    let headings = |width: u16| {
        let text = screen(&app, width, 24);
        assert!(text.contains(LONG), "{width}:\n{text}");
        ["STATE", "CPU", "MEMORY", "URL"]
            .into_iter()
            .filter(|h| line_of(&text, "DEPLOYMENT / SERVICE").contains(h))
            .collect::<Vec<_>>()
    };
    assert_eq!(headings(150), ["STATE", "CPU", "MEMORY", "URL"]);
    assert_eq!(headings(100), ["STATE", "CPU", "MEMORY", "URL"]);
    assert_eq!(headings(80), ["STATE", "CPU", "MEMORY"]);
    assert_eq!(headings(68), ["STATE", "CPU"]);
    assert_eq!(headings(60), ["STATE"]);
    assert!(headings(40).is_empty());
}

/// What a column gave up is under the tree, for the row under the cursor.
#[test]
fn the_strip_has_what_the_columns_leave_out() {
    let app = busy();
    let text = screen(&app, 60, 24);
    let strip = text.split("──│").last().expect("the strip");
    for left_out in ["http://localhost:8700", "6.52% CPU", "442.9MiB / 31.29GiB"] {
        assert!(strip.contains(left_out), "{left_out}:\n{text}");
    }
    // A wide terminal has a column for each of them.
    let text = screen(&app, 150, 24);
    assert!(line_of(&text, "├─ chap").contains("442.9MiB / 31.29GiB"));
    assert_eq!(text.matches("http://localhost:8700").count(), 1, "{text}");
}

/// The row of a one-shot that is done is quiet, and the row of a failure is
/// not.
#[test]
fn a_done_one_shot_is_dim_and_a_failure_is_red() {
    let app = app_with(&[
        container("other", "dhis2-dump", "dhis2", "exited", "Exited (0)"),
        container("other", "dhis2-prep", "dhis2", "exited", "Exited (3)"),
    ]);
    let theme = Theme::default();
    let buffer = drawn(&app, 80, 14, &theme);
    let colour_of = |text: &str| {
        let shown = screen(&app, 80, 14);
        let y = shown.lines().position(|l| l.contains(text)).expect(text);
        let line = shown.lines().nth(y).expect(text);
        let x = line[..line.find(text).expect(text)].chars().count();
        buffer.cell((x as u16, y as u16)).expect("a cell").fg
    };
    assert_eq!(colour_of("done"), theme.dim);
    assert_eq!(colour_of("exited (3)"), theme.bad);
}

/// A stop takes the model out of the deployment, and the question says so: an
/// operator who only means to restart it must not find it gone after `up`. The
/// answers are there on the narrowest terminal.
#[test]
fn the_stop_question_says_the_model_leaves_the_deployment() {
    let mut app = busy();
    app.confirm = Some(Stop {
        dir: PathBuf::from("/srv/chap"),
        id: "chapkit_ewars_model".to_string(),
        deployment: "chap".to_string(),
    });
    let text = screen(&app, 110, 20);
    assert!(
        text.contains("Stop chapkit_ewars_model and take it out of chap? Its data stays."),
        "{text}"
    );
    let text = screen(&app, 60, 20);
    assert!(text.contains("[y] stop it  [n] do not stop it"), "{text}");
}

/// A long message wraps: its last words are the way out.
#[test]
fn a_message_keeps_its_command_on_a_narrow_terminal() {
    let mut app = busy();
    app.message = Some(Message::warning(
        "only a model stops here; `chap-devops -C /home/me/deployments/mychap down` stops mychap",
    ));
    let text = screen(&app, 60, 20);
    assert!(text.contains("stops mychap"), "{text}");
}

#[test]
fn a_success_is_green_and_not_a_warning() {
    let mut app = busy();
    app.message = Some(Message::info("stopped m"));
    let theme = Theme::default();
    let buffer = drawn(&app, 80, 20, &theme);
    assert_eq!(buffer.cell((1, 19)).expect("a cell").fg, theme.ok);
}

#[test]
fn the_log_pane_wraps_long_lines_and_says_when_there_are_none() {
    let mut app = busy();
    app.logs = Some(Logs {
        note: "no log lines",
        ..Logs::default()
    });
    assert!(screen(&app, 60, 24).contains("no log lines"));

    let long = format!("start {} end", "x".repeat(70));
    app.logs = Some(Logs {
        lines: vec![long; 20],
        below: 3,
        ..Logs::default()
    });
    let text = screen(&app, 60, 24);
    assert!(text.contains("3 more below"), "{text}");
    assert!(text.contains(" end "), "the end of a line shows: {text}");
}

/// Docker that does not answer is not "no deployment".
#[test]
fn a_docker_that_does_not_answer_is_named() {
    let mut app = App::default();
    app.looked(
        Err("Cannot connect to the Docker daemon".to_string()),
        "12:00:00".to_string(),
    );
    let text = screen(&app, 80, 14);
    assert!(
        text.contains("could not ask docker: Cannot connect to the Docker daemon"),
        "{text}"
    );
    assert!(!text.contains("no chap-devops deployment"), "{text}");
    app.looked(Ok(Vec::new()), "12:00:02".to_string());
    let text = screen(&app, 80, 14);
    assert!(
        text.contains("no chap-devops deployment has a container"),
        "{text}"
    );
}

/// Without colour, the cursor is reversed and nothing carries a colour.
#[test]
fn the_monochrome_screen_has_a_cursor_and_no_colour() {
    let app = busy();
    let buffer = drawn(&app, 80, 20, &Theme::monochrome());
    let plain = ratatui::style::Color::Reset;
    assert!(
        buffer
            .content()
            .iter()
            .all(|c| c.fg == plain && c.bg == plain)
    );
    assert!(
        buffer
            .content()
            .iter()
            .any(|c| c.modifier.contains(Modifier::REVERSED))
    );
}

/// No size of terminal makes it panic.
#[test]
fn every_size_draws() {
    let mut app = busy();
    for logs in [false, true] {
        if logs {
            app.logs = Some(Logs {
                lines: vec!["a line".to_string(); 9],
                below: 4,
                ..Logs::default()
            });
        }
        for width in [0, 1, 2, 5, 21, 39, 60, 100] {
            for height in [0, 1, 2, 3, 4, 6, 9, 24] {
                app.help = !app.help;
                drawn(&app, width, height, &Theme::default());
            }
        }
    }
}
