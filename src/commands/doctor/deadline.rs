//! Running an external command with a deadline, and the first line of what it
//! said.

pub use crate::docker::{Outcome, run_bounded};

/// The first non-empty line of some output, short enough for one column.
pub(super) fn first_line(text: &str) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("")
        .to_string();
    if line.chars().count() <= 120 {
        return line;
    }
    format!("{}...", line.chars().take(117).collect::<String>())
}

#[cfg(test)]
mod tests;
