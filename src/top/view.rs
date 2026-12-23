//! How the `chap-devops top` screen is drawn, with the panes, the key bar and
//! the dialogs of the terminal UI ([`crate::tui::ui`]).

mod columns;

use super::app::{App, Entry, Logs, Mode};
use super::data::{NOT_CREATED, Node, Service};
use super::keys;
use crate::output::Level;
use crate::tui::theme::Theme;
use crate::tui::ui::{
    draw_dialog, draw_help, draw_rule, fit, fit_soft, keybar, note_lines, pane, plural, split_body,
    title_line, truncate, width_of, wrap,
};
use columns::{Columns, GAP, columns, id_of, short_memory};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{List, ListItem, ListState, Paragraph};

/// The most lines the strip under the tree takes.
const STRIP_LINES: usize = 3;

/// Draw the whole screen.
pub fn draw(frame: &mut Frame, app: &App, theme: &Theme) {
    let area = frame.area();
    if area.width == 0 || area.height == 0 {
        return;
    }
    let foot = foot_lines(app, area, theme);
    let [head, body, foot_area] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(1),
        Constraint::Length(foot.len() as u16),
    ])
    .areas(area);
    frame.render_widget(Paragraph::new(title(app, head.width.into(), theme)), head);

    // The headings, a rule and the borders take four rows of the tree. The log
    // gets what the tree has no use for, and at least half.
    let tree_wants = (app.entries().len() + 4) as u16;
    let log_height = match app.logs {
        Some(_) => (body.height / 2).max(body.height.saturating_sub(tree_wants)),
        None => 0,
    };
    let [tree, logs] =
        Layout::vertical([Constraint::Min(1), Constraint::Length(log_height)]).areas(body);
    draw_tree(frame, app, theme, tree);
    if let Some(log) = &app.logs {
        draw_logs(frame, app, log, theme, logs);
    }
    frame.render_widget(Paragraph::new(foot), foot_area);

    match app.mode() {
        Mode::Help => draw_help(frame, area, keys::help_entries(), theme),
        Mode::Confirm => draw_stop_question(frame, area, app, theme),
        Mode::Tree | Mode::Logs => {}
    }
}

/// `chap-devops · top` on the left, and on the right what runs and when
/// docker was asked, as much of it as fits.
fn title<'a>(app: &App, width: usize, theme: &Theme) -> Line<'a> {
    let left = vec![
        Span::styled("chap-devops", theme.accent_style()),
        Span::styled(" · ", theme.dim_style()),
        Span::styled("top", theme.label_style()),
    ];
    if app.loading {
        let asking = vec![Span::styled("asking docker ...", theme.dim_style())];
        return title_line(left, [asking], width);
    }
    // No answer at all yet: there is nothing to count.
    if app.refreshed.is_empty() {
        return title_line(left, [], width);
    }
    let deployments = app.nodes.len();
    let running: usize = app.nodes.iter().map(Node::running).sum();
    let expected: usize = app.nodes.iter().map(Node::expected).sum();
    let counts = Span::styled(
        format!(
            "{deployments} deployment{} · {running}/{expected} running",
            plural(deployments)
        ),
        theme.dim_style(),
    );
    let at = match &app.trouble {
        Some(_) => Span::styled(format!("as of {}", app.refreshed), theme.warn_style()),
        None => Span::styled(
            format!("{}, every {} s", app.refreshed, app.interval),
            theme.dim_style(),
        ),
    };
    let gap = Span::styled(" · ", theme.dim_style());
    let rights = [vec![counts.clone(), gap, at], vec![counts]];
    title_line(left, rights, width)
}

/// The foot of the screen: why docker did not answer, while it does not, and
/// under it the message of the last key, or the key bar.
fn foot_lines<'a>(app: &App, area: Rect, theme: &Theme) -> Vec<Line<'a>> {
    let note = |text: &str, style: Style| -> Vec<Line<'a>> {
        note_lines(text, area)
            .into_iter()
            .map(|line| Line::styled(format!(" {line}"), style))
            .collect()
    };
    let mut lines = match &app.trouble {
        Some(why) => note(&format!("could not ask docker: {why}"), theme.warn_style()),
        None => Vec::new(),
    };
    match &app.message {
        Some(message) => {
            let style = match message.level {
                Level::Info => theme.ok_style(),
                Level::Hint => theme.dim_style(),
                Level::Warning => theme.warn_style(),
            };
            lines.extend(note(&message.text, style));
        }
        None => lines.push(Line::from(keybar(
            &keys::keybar(app),
            area.width.into(),
            theme,
        ))),
    }
    lines
}

/// The state cell's style: green when running and healthy, yellow while it is
/// on its way, red when it failed, and dim when it does not run and nothing
/// is wrong.
fn state_style(service: &Service, theme: &Theme) -> Style {
    match (service.state.as_str(), service.health.as_deref()) {
        ("running", Some("unhealthy")) => theme.bad_style(),
        ("running", Some("starting")) | ("created" | "paused", _) => theme.warn_style(),
        ("running", _) => theme.ok_style(),
        (NOT_CREATED, _) => theme.dim_style(),
        ("exited", _)
            if service
                .exit_code
                .is_some_and(|code| crate::docker::is_stop(code.into())) =>
        {
            theme.dim_style()
        }
        _ => theme.bad_style(),
    }
}

/// The tree in its pane: the headings, a row for each deployment and service,
/// and under a rule what the columns leave out of the row under the cursor.
fn draw_tree(frame: &mut Frame, app: &App, theme: &Theme, area: Rect) {
    let block = pane(theme, "Deployments", app.mode() != Mode::Logs);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.width == 0 || inner.height == 0 {
        return;
    }
    let width = usize::from(inner.width);
    if app.nodes.is_empty() {
        let text = match (app.loading, &app.trouble) {
            (true, _) => "asking docker ...",
            (false, Some(_)) => "docker did not answer, so there is nothing to show yet",
            (false, None) => {
                "no chap-devops deployment has a container on this machine; \
                 `chap-devops run <model>` or `chap-devops up` starts one"
            }
        };
        let lines: Vec<Line> = wrap(text, width.saturating_sub(2))
            .into_iter()
            .map(|line| Line::styled(format!(" {line}"), theme.dim_style()))
            .collect();
        frame.render_widget(Paragraph::new(lines), inner);
        return;
    }

    let entries = app.entries();
    let columns = columns(&app.nodes, width);
    let strip_of = |entry: &Entry| strip_lines(app, *entry, &columns, width - 1, theme);
    // Room for the row that needs the most, so the list does not move with
    // the cursor. An open log or a short terminal needs the room more.
    let strip_height = match app.logs {
        Some(_) => 0,
        None => entries.iter().map(|e| strip_of(e).len()).max().unwrap_or(0),
    };
    let strip_height = (strip_height as u16).min(inner.height / 5);
    let [head, rule_top, list, rule_bottom, strip] =
        Layout::vertical(split_body(inner.height, strip_height).map(Constraint::Length))
            .areas(inner);

    frame.render_widget(
        Paragraph::new(Line::styled(columns.headings(), theme.column_style())),
        head,
    );
    draw_rule(frame, rule_top, theme);
    let rows: Vec<ListItem> = entries
        .iter()
        .map(|entry| ListItem::new(row(app, *entry, &columns, theme)))
        .collect();
    let mut state = ListState::default().with_selected(Some(app.selected));
    frame.render_stateful_widget(
        List::new(rows).highlight_style(theme.selection_style()),
        list,
        &mut state,
    );
    draw_rule(frame, rule_bottom, theme);
    if let Some(entry) = app.selected_entry() {
        frame.render_widget(Paragraph::new(strip_of(&entry)), strip);
    }
}

/// One line of the tree.
fn row<'a>(app: &App, entry: Entry, columns: &Columns, theme: &Theme) -> Line<'a> {
    let (mut spans, cells) = match entry {
        Entry::Node(n) => node_cells(app, &app.nodes[n], columns, theme),
        Entry::Service(n, s) => {
            let node = &app.nodes[n];
            let last = s + 1 == node.services.len();
            service_cells(app, node, &node.services[s], last, columns, theme)
        }
    };
    truncate(&mut spans, columns.name);
    let pad = columns.name - width_of(&spans);
    spans.push(Span::raw(" ".repeat(pad)));
    let widths = [columns.state, columns.cpu, columns.memory, columns.url];
    for ((text, style), width) in cells.into_iter().zip(widths) {
        if width > 0 {
            spans.push(Span::raw(GAP));
            spans.push(Span::styled(fit(&text, width), style));
        }
    }
    Line::from(spans)
}

/// The name of a row, and its state, CPU, memory and address.
type Cells<'a> = (Vec<Span<'a>>, [(String, Style); 4]);

fn node_cells<'a>(app: &App, node: &Node, columns: &Columns, theme: &Theme) -> Cells<'a> {
    let marker = match app.folded.contains(&node.project) {
        true => "▸",
        false => "▾",
    };
    let name = vec![
        Span::styled(format!(" {marker} "), theme.dim_style()),
        Span::styled(node.name.clone(), theme.label_style()),
        Span::styled(format!("  {}", node.kind.label()), theme.dim_style()),
    ];
    // A directory cut in the middle of a name is no directory; the strip has
    // the whole of it.
    let dir = Some(directory(node)).filter(|dir| dir.chars().count() <= columns.url);
    let cells = [
        (node.count(), theme.dim_style()),
        Default::default(),
        Default::default(),
        (dir.unwrap_or_default(), theme.dim_style()),
    ];
    (name, cells)
}

fn service_cells<'a>(
    app: &App,
    node: &Node,
    service: &Service,
    last: bool,
    columns: &Columns,
    theme: &Theme,
) -> Cells<'a> {
    let branch = match last {
        true => " └─ ",
        false => " ├─ ",
    };
    let name_style = match service.is_done() || service.state == NOT_CREATED {
        true => theme.dim_style(),
        false => Style::default(),
    };
    let mut name = vec![
        Span::styled(branch, theme.dim_style()),
        Span::styled(service.service.clone(), name_style),
    ];
    if let Some(id) = id_of(service).filter(|_| columns.ids) {
        name.push(Span::styled(format!(" ({id})"), theme.dim_style()));
    }
    let state = match app.is_stopping(node, service) {
        true => ("stopping".to_string(), theme.warn_style()),
        false => (service.state_text(), state_style(service, theme)),
    };
    let memory = service.memory.as_deref().unwrap_or_default();
    let memory = match columns.full_memory {
        true => memory,
        false => short_memory(memory),
    };
    // Only a service that runs can answer at its address.
    let url_style = match service.state == "running" {
        true => theme.accent_style(),
        false => theme.dim_style(),
    };
    let cells = [
        state,
        (service.cpu.clone().unwrap_or_default(), Style::default()),
        (memory.to_string(), Style::default()),
        (service.url.clone().unwrap_or_default(), url_style),
    ];
    (name, cells)
}

fn directory(node: &Node) -> String {
    node.dir
        .as_ref()
        .map(|d| d.display().to_string())
        .unwrap_or_default()
}

/// What the columns leave out of one row, after its name: nothing on a wide
/// terminal; the address, the numbers and the model id on a narrow one.
fn strip_lines<'a>(
    app: &App,
    entry: Entry,
    columns: &Columns,
    width: usize,
    theme: &Theme,
) -> Vec<Line<'a>> {
    let cut = |text: &str, column: usize| text.chars().count() > column;
    let mut items: Vec<(String, Style)> = Vec::new();
    let name = match entry {
        Entry::Node(n) => {
            let node = &app.nodes[n];
            let dir = directory(node);
            if cut(&dir, columns.url) {
                items.push((dir, theme.dim_style()));
            }
            &node.name
        }
        Entry::Service(n, s) => {
            let service = &app.nodes[n].services[s];
            let state = service.state_text();
            if cut(&state, columns.state) {
                items.push((state, state_style(service, theme)));
            }
            if let Some(url) = service.url.as_ref().filter(|u| cut(u, columns.url)) {
                items.push((url.clone(), Style::default()));
            }
            if let Some(cpu) = service.cpu.as_ref().filter(|_| columns.cpu == 0) {
                items.push((format!("{cpu} CPU"), Style::default()));
            }
            if let Some(memory) = service.memory.as_ref().filter(|_| !columns.full_memory) {
                items.push((memory.clone(), Style::default()));
            }
            if let Some(id) = id_of(service).filter(|_| !columns.ids) {
                items.push((id.to_string(), theme.dim_style()));
            }
            &service.service
        }
    };
    if items.is_empty() {
        return Vec::new();
    }
    items.insert(0, (name.clone(), theme.accent_style()));

    // Whole items: one that does not fit beside the others starts a line.
    let mut lines: Vec<Vec<Span>> = Vec::new();
    for (text, style) in items {
        let item = Span::styled(fit_soft(&text, width.saturating_sub(1)), style);
        let wide = item.content.chars().count();
        match lines.last_mut() {
            Some(line) if width_of(line) + GAP.len() + wide <= width => {
                line.extend([Span::raw(GAP), item]);
            }
            _ => lines.push(vec![Span::raw(" "), item]),
        }
    }
    lines.truncate(STRIP_LINES);
    lines.into_iter().map(Line::from).collect()
}

/// The log pane: the rows of the log that end `below` rows before its end.
fn draw_logs(frame: &mut Frame, app: &App, logs: &Logs, theme: &Theme, area: Rect) {
    let focused = app.mode() == Mode::Logs;
    let below = match logs.below {
        0 => String::new(),
        n => format!(" {n} more below "),
    };
    let title = match &logs.of {
        Some(of) => format!("Log of {} in {}", of.service, of.deployment),
        None => "Log".to_string(),
    };
    let room = usize::from(area.width).saturating_sub(below.len() + 5);
    let block = pane(theme, &fit_soft(&title, room), focused)
        .title(Line::styled(below, theme.warn_style()).right_aligned());
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let (width, height) = (usize::from(inner.width), usize::from(inner.height));
    app.log_size.set((width, height));
    let lines: Vec<Line> = match logs.lines.is_empty() {
        true => vec![Line::styled(format!(" {}", logs.note), theme.dim_style())],
        false => {
            let rows = logs.rows(width);
            let end = rows.len() - logs.below.min(rows.len().saturating_sub(height));
            rows[end.saturating_sub(height)..end]
                .iter()
                .map(|row| Line::raw(row.clone()))
                .collect()
        }
    };
    frame.render_widget(Paragraph::new(lines), inner);
}

/// The stop question. A stop takes the model out of the deployment, not only
/// its container: `chap-devops up` does not bring it back.
fn draw_stop_question(frame: &mut Frame, area: Rect, app: &App, theme: &Theme) {
    let Some(stop) = &app.confirm else {
        return;
    };
    let question = format!(
        "Stop {} and take it out of {}? Its data stays.",
        stop.id, stop.deployment
    );
    let width = usize::from(area.width).saturating_sub(8).clamp(1, 70);
    let mut lines: Vec<Line> = wrap(&question, width)
        .into_iter()
        .map(|line| Line::styled(format!(" {line}"), theme.warn_style()))
        .collect();
    lines.push(Line::raw(""));
    let keys = keys::stop_dialog_keys();
    draw_dialog(frame, area, "Stop a model", lines, &keys, theme);
}
