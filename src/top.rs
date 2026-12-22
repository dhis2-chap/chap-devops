//! `chap-devops top`: every chap-devops deployment on this machine as a tree that keeps
//! itself up to date - `chap-devops init` deployments and `chap-devops run` groups alike,
//! each with chap-core, its components and its models under it, and what each
//! container uses.
//!
//! Docker is only asked from threads: one that looks at the containers, one
//! that reads logs, and one for a stop. A slow docker never holds up a key
//! press; the screen draws whatever answer arrived last.

pub mod app;
pub mod data;
pub mod keys;
pub mod record;
pub mod view;

use crate::commands::Ctx;
use crate::error::Result;
use crate::output::Message;
use crate::tui::theme::Theme;
use app::{App, Effect, LogOf, Stop};
use crossterm::event::{self, Event, KeyEventKind};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

/// How many log lines the pane asks for.
const LOG_LINES: usize = 200;

/// What a thread has found out.
enum Answer {
    /// The tree and when it was taken, or why docker did not answer.
    Look(std::result::Result<Vec<data::Node>, String>, String),
    /// The log of a service, or `None` when docker gave none.
    Log(LogOf, Option<Vec<String>>),
    /// What a stop did.
    Stopped(Message),
}

/// Run the screen until `q`. Gives the line about a stop that was still
/// running then, for the caller to report.
pub fn run(ctx: &Ctx, known: Vec<PathBuf>, interval: u64) -> Result<Option<Message>> {
    let theme = Theme::detect();
    let mut terminal = ratatui::try_init().map_err(|e| {
        anyhow::anyhow!(
            "could not take over the terminal: {e}; `chap-devops top` needs an interactive \
             terminal, and `chap-devops ps` lists the same models in a script"
        )
    })?;
    // The trace of `-vv` goes to stderr, which would draw over the screen.
    crate::output::set_verbosity(0, false);
    let (answers_tx, answers) = mpsc::channel();
    let threads = Threads {
        look: spawn_looks(known, interval, answers_tx.clone()),
        logs: spawn_logs(answers_tx.clone()),
        answers: answers_tx,
    };
    let mut app = App {
        interval,
        loading: true,
        ..App::default()
    };
    let result = event_loop(ctx, &mut terminal, &theme, &mut app, &threads, &answers);
    ratatui::restore();
    result?;
    // A stop half done leaves a container with no deployment, so it ends first.
    let Some(stop) = app.stopping else {
        return Ok(None);
    };
    crate::output::notice(&format!("stopping {} ...", stop.id));
    Ok(answers.into_iter().find_map(|answer| match answer {
        Answer::Stopped(line) => Some(line),
        _ => None,
    }))
}

/// The ways to ask the threads.
struct Threads {
    look: Sender<()>,
    logs: Sender<LogOf>,
    answers: Sender<Answer>,
}

fn event_loop(
    ctx: &Ctx,
    terminal: &mut ratatui::DefaultTerminal,
    theme: &Theme,
    app: &mut App,
    threads: &Threads,
    answers: &Receiver<Answer>,
) -> Result<()> {
    loop {
        while let Ok(answer) = answers.try_recv() {
            let effect = match answer {
                Answer::Look(nodes, at) => app.looked(nodes, at),
                Answer::Log(of, lines) => {
                    app.logged(&of, lines);
                    None
                }
                Answer::Stopped(line) => {
                    // The stop may have warned on stderr, straight through the
                    // frame; a clear makes the next draw a whole one.
                    terminal.clear()?;
                    app.stopped(line)
                }
            };
            carry_out(ctx, effect, threads);
        }
        terminal.draw(|frame| view::draw(frame, app, theme))?;
        if !event::poll(Duration::from_millis(200))? {
            continue;
        }
        let Event::Key(key) = event::read()? else {
            continue;
        };
        if key.kind != KeyEventKind::Press {
            continue;
        }
        let effect = app.reduce(keys::action_for(app.mode(), &key));
        if effect == Some(Effect::Quit) {
            return Ok(());
        }
        carry_out(ctx, effect, threads);
    }
}

/// Hand an effect to the thread that does it. A thread that is gone took the
/// screen with it, so there is nobody left to tell.
fn carry_out(ctx: &Ctx, effect: Option<Effect>, threads: &Threads) {
    match effect {
        Some(Effect::Look) => {
            let _ = threads.look.send(());
        }
        Some(Effect::Logs(of)) => {
            let _ = threads.logs.send(of);
        }
        Some(Effect::Stop(stop)) => spawn_stop(ctx.clone(), stop, threads.answers.clone()),
        Some(Effect::Quit) | None => {}
    }
}

/// Look at docker every `interval` seconds, and at once for each message.
fn spawn_looks(known: Vec<PathBuf>, interval: u64, answers: Sender<Answer>) -> Sender<()> {
    let (ask, asked) = mpsc::channel();
    std::thread::spawn(move || {
        let mut first = true;
        loop {
            // One look answers every request before it. A request during the
            // look stays, and asks for one more.
            while asked.try_recv().is_ok() {}
            let containers = crate::docker::chap_devops_containers();
            // `docker stats` takes about two seconds, so the first tree comes
            // without the numbers.
            if first && let Ok(containers) = &containers {
                let tree = data::build(containers, &BTreeMap::new(), &known, &data::read);
                let _ = answers.send(Answer::Look(Ok(tree), clock()));
            }
            first = false;
            let nodes = containers.map(|c| data::build(&c, &data::usage(&c), &known, &data::read));
            if answers.send(Answer::Look(nodes, clock())).is_err() {
                return;
            }
            let pause = asked.recv_timeout(Duration::from_secs(interval));
            if pause == Err(RecvTimeoutError::Disconnected) {
                return;
            }
        }
    });
    ask
}

/// Read logs, always the one asked for last: `docker compose logs` has no
/// deadline, and a cursor that moves fast asks for many.
fn spawn_logs(answers: Sender<Answer>) -> Sender<LogOf> {
    let (ask, asked) = mpsc::channel::<LogOf>();
    std::thread::spawn(move || {
        while let Ok(first) = asked.recv() {
            let of = asked.try_iter().last().unwrap_or(first);
            let lines = log_lines(of.dir.as_deref(), &of.service);
            if answers.send(Answer::Log(of, lines)).is_err() {
                return;
            }
        }
    });
    ask
}

fn spawn_stop(ctx: Ctx, stop: Stop, answers: Sender<Answer>) {
    std::thread::spawn(move || {
        let outcome = crate::commands::run::stop_in(&ctx, &stop.dir, &stop.id, false);
        let line = crate::commands::run::stop_line(&stop.id, &stop.dir, &outcome);
        let _ = answers.send(Answer::Stopped(line));
    });
}

/// The last lines of one service's log, or `None` when docker gave none.
fn log_lines(dir: Option<&Path>, service: &str) -> Option<Vec<String>> {
    let project = crate::project::Project::load(dir?).ok()?;
    let text = crate::docker::service_logs(&project, service, LOG_LINES)?;
    let text = crate::docker::strip_ansi(text.as_bytes());
    Some(
        String::from_utf8_lossy(&text)
            .lines()
            .map(printable)
            .collect(),
    )
}

/// A log line as a terminal cell can hold it: a tab as spaces, so a stack
/// trace keeps its shape, and no other control character.
fn printable(line: &str) -> String {
    line.replace('\t', "    ")
        .chars()
        .filter(|c| !c.is_control())
        .collect()
}

/// The wall clock as `HH:MM:SS`, local time.
fn clock() -> String {
    let unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default();
    crate::output::local_clock_seconds(unix)
}

#[cfg(test)]
mod tests;
