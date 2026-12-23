//! The PORT column: what a row asks for, and what it says without one.

use super::App;

/// What a row asks for in its PORT column.
///
/// The browser cannot pick a port itself - only [`crate::compose::apply()`]
/// knows what the compose files and the machine have taken - so `Auto` is a
/// question the save answers, and `Exact` is one the save has to honour or
/// fail on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PortWant {
    /// No decision: chap-core's proxy is the way in. Without chap-core, the
    /// save picks a port for a new model.
    #[default]
    None,
    /// The lowest free port in the project's range, picked when saving.
    Auto,
    /// This port, or a save that says who has it.
    Exact(u16),
}

impl PortWant {
    /// What the PORT column and the prompt show for it.
    pub fn text(&self) -> String {
        match self {
            PortWant::None => String::new(),
            PortWant::Auto => "auto".to_string(),
            PortWant::Exact(port) => port.to_string(),
        }
    }
}

impl App<'_> {
    /// How an enabled model without a host port of its own is reached.
    pub fn no_port_text(&self) -> &'static str {
        match self.components.has_chap_core_api() {
            true => "via chap-core",
            false => "no host port",
        }
    }
}
