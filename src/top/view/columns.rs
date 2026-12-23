//! The widths of the tree's columns: what a narrow terminal gives up, and in
//! which order.

use crate::top::data::{Node, Service};
use crate::tui::ui::fit;

/// Between two columns.
pub(super) const GAP: &str = "  ";
const HEADING: &str = " DEPLOYMENT / SERVICE";
/// ` ├─ `, which every service row starts with.
const BRANCH_W: usize = 4;
/// `100.25%`, so the column does not move when a service gets busy.
const CPU_W: usize = 7;
/// `442.9MiB`, for the same reason.
const MEMORY_W: usize = 8;
/// A state cut shorter than this says nothing.
const STATE_MIN: usize = 7;

/// The widths of the columns; 0 is a column that is left out.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Columns {
    pub(super) name: usize,
    pub(super) state: usize,
    pub(super) cpu: usize,
    pub(super) memory: usize,
    pub(super) url: usize,
    /// The memory column has room for the limit too.
    pub(super) full_memory: bool,
    /// The name column has room for the id of a model too.
    pub(super) ids: bool,
}

/// Hand out `width` columns.
///
/// The name of a service comes first, whole: it is what tells the rows apart.
/// Then come the state, the CPU, the memory in use and the address, and a
/// narrow terminal leaves them out from the last one back. What a wide
/// terminal has left goes to the memory limit, the model ids and the
/// directories.
pub(super) fn columns(nodes: &[Node], width: usize) -> Columns {
    let services: Vec<&Service> = nodes.iter().flat_map(|n| &n.services).collect();
    let of_services = |width: &dyn Fn(&Service) -> usize| {
        services.iter().map(|s| width(s)).max().unwrap_or_default()
    };
    let of_nodes =
        |width: &dyn Fn(&Node) -> usize| nodes.iter().map(width).max().unwrap_or_default();
    let optional = |text: &Option<String>| text.as_deref().map_or(0, chars);

    let names = of_services(&|s| BRANCH_W + chars(&s.service))
        .max(of_nodes(&|n| 5 + chars(&n.name) + chars(n.kind.label())))
        .max(HEADING.len());
    let names_and_ids =
        of_services(&|s| BRANCH_W + chars(&s.service) + id_of(s).map_or(0, |id| chars(id) + 3))
            .max(names);
    let states = of_services(&|s| chars(&s.state_text())).max(of_nodes(&|n| chars(&n.count())));
    let memories = of_services(&|s| optional(&s.memory)).max(MEMORY_W);
    let urls = of_services(&|s| optional(&s.url)).max("URL".len());
    let urls_cut = of_services(&|s| s.url.as_deref().map_or(0, url_min)).max("URL".len());
    let dirs = of_nodes(&|n| {
        n.dir
            .as_ref()
            .map_or(0, |d| chars(&d.display().to_string()))
    });

    let mut out = Columns {
        name: names.min(width),
        ..Columns::default()
    };
    let mut left = width - out.name;
    let mut take = |want: usize, min: usize| {
        let got = want.min(left.saturating_sub(GAP.len()));
        if got < min {
            // The columns after this one do not come back in its place.
            left = 0;
            return 0;
        }
        left -= got + GAP.len();
        got
    };
    out.state = take(states, STATE_MIN);
    out.cpu = take(CPU_W, CPU_W);
    out.memory = take(MEMORY_W, MEMORY_W);
    out.url = take(urls, urls_cut);

    let mut grow = |column: &mut usize, want: usize| {
        let more = want.saturating_sub(*column);
        let fits = more <= left;
        if fits {
            left -= more;
            *column += more;
        }
        fits
    };
    if out.url > 0 {
        out.full_memory = grow(&mut out.memory, memories);
        out.ids = out.full_memory && grow(&mut out.name, names_and_ids);
        grow(&mut out.url, dirs);
    }
    out
}

impl Columns {
    /// The headings over the columns that are there.
    pub(super) fn headings(&self) -> String {
        let mut text = fit(HEADING, self.name);
        for (width, label) in [
            (self.state, "STATE"),
            (self.cpu, "CPU"),
            (self.memory, "MEMORY"),
            (self.url, "URL"),
        ] {
            if width > 0 {
                text.push_str(GAP);
                text.push_str(&fit(label, width));
            }
        }
        text
    }
}

/// The marketplace id of a model, when the service has another name.
pub(super) fn id_of(service: &Service) -> Option<&str> {
    service.model.as_deref().filter(|id| *id != service.service)
}

/// `442.9MiB` of `442.9MiB / 31.29GiB`: the limit is the same on every row.
pub(super) fn short_memory(memory: &str) -> &str {
    memory.split(" / ").next().unwrap_or_default()
}

/// The least of an address that says something: `http://localhost:8700`, and
/// the mark of the cut when a path comes after it.
fn url_min(url: &str) -> usize {
    let host = url.find("://").map_or(0, |at| at + 3);
    match url[host..].find('/') {
        Some(path) => chars(&url[..host + path]) + 1,
        None => chars(url),
    }
}

fn chars(text: &str) -> usize {
    text.chars().count()
}
