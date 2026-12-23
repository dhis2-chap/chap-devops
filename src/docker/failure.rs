//! Why a question to docker went unanswered.

use std::time::Duration;

/// Why a short `docker compose` query went unanswered.
///
/// "exited with status 1" is no use on its own: a daemon that is not running,
/// a daemon in Windows-containers mode and a stack file compose will not read
/// all look the same from the exit code. Docker says which it is on stderr,
/// and its first line is what this carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryFailure {
    /// The query as it was typed after `docker compose`, such as `ps -a`.
    pub query: String,
    /// The status docker exited with, or `None` when it could not be run or
    /// did not end.
    pub code: Option<i32>,
    /// Whether docker did not answer within the time limit of a query.
    pub timed_out: bool,
    /// Docker's own first words: the first line of its stderr with anything
    /// on it, or the reason it could not be started.
    pub detail: String,
}

impl QueryFailure {
    /// Docker ran and refused to answer.
    pub(super) fn refused(query: &str, code: i32, stderr: &str) -> QueryFailure {
        QueryFailure {
            query: query.to_string(),
            code: Some(code),
            timed_out: false,
            detail: first_stderr_line(stderr).unwrap_or_default(),
        }
    }

    /// Docker could not be started at all.
    pub(super) fn unusable(query: &str, err: &std::io::Error) -> QueryFailure {
        QueryFailure {
            query: query.to_string(),
            code: None,
            timed_out: false,
            detail: err.to_string(),
        }
    }

    /// Docker ran and did not answer in time.
    pub(super) fn silent(query: &str, limit: Duration) -> QueryFailure {
        QueryFailure {
            query: query.to_string(),
            code: None,
            timed_out: true,
            detail: format!("within {} seconds", limit.as_secs()),
        }
    }

    /// Whether docker ran at all, as opposed to not being there to run.
    ///
    /// A missing `docker` is not worth a word from a command that only asked
    /// it in passing; a docker that refused or did not answer is.
    pub fn ran(&self) -> bool {
        self.code.is_some() || self.timed_out
    }
}

impl std::fmt::Display for QueryFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.timed_out {
            let (query, limit) = (&self.query, &self.detail);
            return write!(f, "`docker compose {query}` did not answer {limit}");
        }
        let detail = if self.detail.is_empty() {
            String::new()
        } else {
            format!(": {}", self.detail)
        };
        match self.code {
            Some(code) => write!(
                f,
                "`docker compose {}` exited with status {code}{detail}",
                self.query
            ),
            None => write!(f, "`docker` could not be run{detail}"),
        }
    }
}

/// The first line of docker's stderr with anything on it.
///
/// Compose pads its diagnostics with blank lines and with progress it has
/// already erased; the first line with words on it names the problem.
pub(super) fn first_stderr_line(stderr: &str) -> Option<String> {
    stderr
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_string)
}
