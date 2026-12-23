//! The state of the `chap-devops top` screen, and the reducer that changes it.
//!
//! Nothing here asks docker or draws: a key or an answer of docker goes in, and
//! what the loop must do next comes out as an [`Effect`].

use super::data::{Node, Service};
use super::keys::Action;
use crate::output::{Level, Message};
use crate::tui::app::PAGE_JUMP;
use crate::tui::keys::Step;
use std::cell::Cell;
use std::collections::BTreeSet;
use std::path::PathBuf;

/// One line of the tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Entry {
    Node(usize),
    Service(usize, usize),
}

/// What has the keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Tree,
    Logs,
    /// The stop question.
    Confirm,
    Help,
}

/// The service a log belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogOf {
    /// The compose project name.
    pub project: String,
    /// The deployment as the tree names it.
    pub deployment: String,
    pub dir: Option<PathBuf>,
    pub service: String,
}

/// The log pane under the tree.
#[derive(Debug, Clone, Default)]
pub struct Logs {
    /// `None` when a deployment is under the cursor, which has no log.
    pub of: Option<LogOf>,
    pub lines: Vec<String>,
    /// What the pane says while it has no lines.
    pub note: &'static str,
    /// How many rows of the wrapped log are under the pane: 0 is the end.
    pub below: usize,
}

impl Logs {
    /// The log as rows of at most `width` columns. A log line keeps its
    /// spaces, so it breaks at the edge and not between words.
    pub fn rows(&self, width: usize) -> Vec<String> {
        self.lines.iter().flat_map(|l| rows_of(l, width)).collect()
    }
}

/// `line` in rows of at most `width` columns. A wide character, such as one
/// of Chinese text, can take two.
fn rows_of(line: &str, width: usize) -> Vec<String> {
    let mut rows = vec![String::new()];
    let mut used = 0;
    for c in line.chars() {
        let columns = match c.is_ascii() {
            true => 1,
            false => ratatui::text::Span::raw(c.to_string()).width(),
        };
        if used + columns > width.max(1) && used > 0 {
            rows.push(String::new());
            used = 0;
        }
        used += columns;
        if let Some(row) = rows.last_mut() {
            row.push(c);
        }
    }
    rows
}

/// How many lines at the end of `new` came after the end of `old`.
fn appended(old: &[String], new: &[String]) -> usize {
    (0..new.len())
        .find(|n| {
            let kept = &new[..new.len() - n];
            let same = kept.len().min(old.len());
            same > 0 && kept[kept.len() - same..] == old[old.len() - same..]
        })
        .unwrap_or(new.len())
}

/// A model to stop, and the deployment it leaves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stop {
    pub dir: PathBuf,
    pub id: String,
    /// The deployment as the tree names it.
    pub deployment: String,
}

/// What the loop does for the reducer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    Quit,
    /// Look at docker now, not at the next tick.
    Look,
    /// Ask docker for a log.
    Logs(LogOf),
    /// Stop a model, on a thread.
    Stop(Stop),
}

/// Everything the screen shows.
#[derive(Debug, Default)]
pub struct App {
    pub nodes: Vec<Node>,
    /// Folded deployments, by compose project name, so a fold survives a
    /// refresh that reorders nothing.
    pub folded: BTreeSet<String>,
    pub selected: usize,
    /// One line about the last key, in place of the key bar until the next.
    pub message: Option<Message>,
    /// Why docker did not answer the last look. The tree is the one before.
    pub trouble: Option<String>,
    /// The stop that waits for a yes.
    pub confirm: Option<Stop>,
    /// The stop that runs.
    pub stopping: Option<Stop>,
    pub logs: Option<Logs>,
    /// The log pane has the keys, not the tree.
    pub log_focus: bool,
    pub help: bool,
    /// When the shown snapshot was taken, as `HH:MM:SS`.
    pub refreshed: String,
    pub interval: u64,
    /// No answer has arrived yet.
    pub loading: bool,
    /// The width and height of the log inside its pane, which only the
    /// drawing knows.
    pub log_size: Cell<(usize, usize)>,
}

impl App {
    pub fn mode(&self) -> Mode {
        if self.help {
            Mode::Help
        } else if self.confirm.is_some() {
            Mode::Confirm
        } else if self.log_focus && self.logs.is_some() {
            Mode::Logs
        } else {
            Mode::Tree
        }
    }

    /// The tree, flattened to the lines it draws.
    pub fn entries(&self) -> Vec<Entry> {
        let mut out = Vec::new();
        for (n, node) in self.nodes.iter().enumerate() {
            out.push(Entry::Node(n));
            if !self.folded.contains(&node.project) {
                out.extend((0..node.services.len()).map(|s| Entry::Service(n, s)));
            }
        }
        out
    }

    /// The answer of one look at docker: a new tree, or why there is none.
    /// The cursor stays on the same line when that line is still there, and
    /// an open log is asked for again.
    pub fn looked(&mut self, answer: Result<Vec<Node>, String>, at: String) -> Option<Effect> {
        self.loading = false;
        let nodes = match answer {
            Ok(nodes) => nodes,
            Err(why) => {
                self.trouble = Some(why);
                return None;
            }
        };
        self.trouble = None;
        let keep = self.selected_key();
        self.nodes = nodes;
        self.refreshed = at;
        let entries = self.entries();
        self.selected = keep
            .and_then(|key| entries.iter().position(|e| self.key_of(*e) == key))
            .unwrap_or(self.selected)
            .min(entries.len().saturating_sub(1));
        self.follow().or_else(|| {
            let of = self.logs.as_ref()?.of.clone()?;
            Some(Effect::Logs(of))
        })
    }

    fn key_of(&self, entry: Entry) -> (String, Option<String>) {
        match entry {
            Entry::Node(n) => (self.nodes[n].project.clone(), None),
            Entry::Service(n, s) => (
                self.nodes[n].project.clone(),
                Some(self.nodes[n].services[s].service.clone()),
            ),
        }
    }

    fn selected_key(&self) -> Option<(String, Option<String>)> {
        self.selected_entry().map(|entry| self.key_of(entry))
    }

    pub fn selected_entry(&self) -> Option<Entry> {
        self.entries().get(self.selected).copied()
    }

    /// The deployment under the cursor, or the one the service under it
    /// belongs to.
    pub fn selected_node(&self) -> Option<&Node> {
        match self.selected_entry()? {
            Entry::Node(n) | Entry::Service(n, _) => self.nodes.get(n),
        }
    }

    pub fn selected_service(&self) -> Option<(&Node, &Service)> {
        match self.selected_entry()? {
            Entry::Service(n, s) => Some((&self.nodes[n], &self.nodes[n].services[s])),
            Entry::Node(_) => None,
        }
    }

    /// The stop of the model under the cursor, when a model is under it.
    pub fn stoppable(&self) -> Option<Stop> {
        let (node, service) = self.selected_service()?;
        let (Some(dir), Some(id), "model") = (&node.dir, &service.model, service.role.as_str())
        else {
            return None;
        };
        Some(Stop {
            dir: dir.clone(),
            id: id.clone(),
            deployment: node.name.clone(),
        })
    }

    /// Whether the stop that runs is the one of this service.
    pub fn is_stopping(&self, node: &Node, service: &Service) -> bool {
        self.stopping.as_ref().is_some_and(|stop| {
            node.dir.as_ref() == Some(&stop.dir) && service.model.as_ref() == Some(&stop.id)
        })
    }

    /// Take one key. The message of the key before it goes.
    pub fn reduce(&mut self, action: Action) -> Option<Effect> {
        if action == Action::Quit {
            return Some(Effect::Quit);
        }
        if action != Action::None {
            self.message = None;
        }
        match self.mode() {
            Mode::Help => {
                if action == Action::Help {
                    self.help = false;
                }
                None
            }
            Mode::Confirm => self.answer(action),
            Mode::Logs => {
                if let Action::Step(step) = action {
                    self.scroll(step);
                    return None;
                }
                self.act(action)
            }
            Mode::Tree => {
                if let Action::Step(step) = action {
                    self.step(step);
                    return self.follow();
                }
                self.act(action)
            }
        }
    }

    fn answer(&mut self, action: Action) -> Option<Effect> {
        match action {
            Action::Yes => {
                let stop = self.confirm.take()?;
                self.message = Some(quiet(format!("stopping {} ...", stop.id)));
                self.stopping = Some(stop.clone());
                Some(Effect::Stop(stop))
            }
            Action::No => {
                let stop = self.confirm.take()?;
                self.message = Some(quiet(format!("{} stays", stop.id)));
                None
            }
            _ => None,
        }
    }

    /// The keys that the tree and the log pane share.
    fn act(&mut self, action: Action) -> Option<Effect> {
        match action {
            Action::Fold => {
                self.toggle();
                return self.follow();
            }
            Action::Look => return Some(Effect::Look),
            Action::Help => self.help = true,
            Action::Back if self.logs.is_some() => self.close_logs(),
            Action::Back => return Some(Effect::Quit),
            Action::Logs if self.logs.is_some() => self.close_logs(),
            Action::Logs => {
                if self.selected_service().is_none() {
                    self.message = Some(quiet("select a service to see its log"));
                    return None;
                }
                self.logs = Some(Logs::default());
                self.log_focus = true;
                return self.follow();
            }
            Action::Focus => self.log_focus = self.logs.is_some() && !self.log_focus,
            Action::Stop => self.ask_stop(),
            _ => {}
        }
        None
    }

    fn close_logs(&mut self) {
        self.logs = None;
        self.log_focus = false;
    }

    fn ask_stop(&mut self) {
        if let Some(running) = &self.stopping {
            self.message = Some(Message::warning(format!(
                "{} still stops; wait for it before you stop another model",
                running.id
            )));
            return;
        }
        self.confirm = self.stoppable();
        if self.confirm.is_some() {
            return;
        }
        self.message = Some(Message::warning(match self.selected_node() {
            Some(Node {
                dir: Some(dir),
                name,
                ..
            }) => format!(
                "only a model stops here; `chap-devops -C {} down` stops {name}",
                dir.display()
            ),
            _ => "only a model stops here; select one first".to_string(),
        }));
    }

    /// The end of a stop. The tree has changed, so docker is asked again.
    pub fn stopped(&mut self, line: Message) -> Option<Effect> {
        self.stopping = None;
        self.message = Some(line);
        Some(Effect::Look)
    }

    fn step(&mut self, step: Step) {
        let last = self.entries().len().saturating_sub(1);
        self.selected = match step {
            Step::Up => self.selected.saturating_sub(1),
            Step::Down => self.selected + 1,
            Step::PageUp => self.selected.saturating_sub(PAGE_JUMP),
            Step::PageDown => self.selected + PAGE_JUMP,
            Step::Top => 0,
            Step::Bottom => last,
        }
        .min(last);
    }

    /// Fold or unfold the deployment under the cursor.
    fn toggle(&mut self) {
        let Some(Entry::Node(n) | Entry::Service(n, _)) = self.selected_entry() else {
            return;
        };
        let project = self.nodes[n].project.clone();
        if !self.folded.remove(&project) {
            self.folded.insert(project);
        }
        self.selected = self
            .entries()
            .iter()
            .position(|e| *e == Entry::Node(n))
            .unwrap_or(0);
    }

    /// Put the log of the service under the cursor in the open pane, and ask
    /// for it; nothing when the pane is closed or already has it.
    fn follow(&mut self) -> Option<Effect> {
        let of = self.selected_service().map(|(node, service)| LogOf {
            project: node.project.clone(),
            deployment: node.name.clone(),
            dir: node.dir.clone(),
            service: service.service.clone(),
        });
        let logs = self.logs.as_mut()?;
        if logs.of == of && !logs.note.is_empty() {
            return None;
        }
        *logs = Logs {
            note: match of {
                Some(_) => "asking docker ...",
                None => "select a service to see its log",
            },
            of: of.clone(),
            ..Logs::default()
        };
        of.map(Effect::Logs)
    }

    /// The log docker gave for `of`, or `None` when it gave none. A reader who
    /// scrolled up keeps the same lines on the screen.
    pub fn logged(&mut self, of: &LogOf, lines: Option<Vec<String>>) {
        let (width, _) = self.log_size.get();
        let Some(logs) = self.logs.as_mut().filter(|l| l.of.as_ref() == Some(of)) else {
            return;
        };
        let Some(lines) = lines else {
            // What the pane has is still the last log there was.
            logs.note = "docker gave no log for this service";
            return;
        };
        if logs.below > 0 {
            let new = appended(&logs.lines, &lines);
            logs.below += lines[lines.len() - new..]
                .iter()
                .map(|l| rows_of(l, width).len())
                .sum::<usize>();
        }
        logs.note = "no log lines";
        logs.lines = lines;
        self.scroll_by(0);
    }

    fn scroll(&mut self, step: Step) {
        let (_, height) = self.log_size.get();
        let page = PAGE_JUMP.min(height).max(1) as isize;
        self.scroll_by(match step {
            Step::Up => 1,
            Step::Down => -1,
            Step::PageUp => page,
            Step::PageDown => -page,
            Step::Top => isize::MAX,
            Step::Bottom => isize::MIN,
        });
    }

    /// Scroll the log up by `rows`, and never past its first or last row.
    fn scroll_by(&mut self, rows: isize) {
        let (width, height) = self.log_size.get();
        if let Some(logs) = &mut self.logs {
            let most = logs.rows(width).len().saturating_sub(height);
            logs.below = logs.below.saturating_add_signed(rows).min(most);
        }
    }
}

/// A line that says what happened and asks for nothing.
fn quiet(text: impl Into<String>) -> Message {
    Message {
        level: Level::Hint,
        text: text.into(),
    }
}
