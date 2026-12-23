//! Commands with a time limit. A docker daemon that hangs answers nothing, and
//! a command that only asks it a question must not hang with it.

use std::io::Read;
use std::process::{Command, Output, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

/// How often a command that closed its output is asked whether it ended.
const POLL: Duration = Duration::from_millis(5);

/// Sets the limit of [`query_limit`] in seconds, for the tests.
const QUERY_SECONDS_ENV_VAR: &str = "CHAP_DEVOPS_DOCKER_QUERY_SECONDS";

/// How long one question to docker can take. A busy machine answers in some
/// seconds. This limit is only for a daemon that does not answer at all.
pub(super) fn query_limit() -> Duration {
    let seconds = std::env::var(QUERY_SECONDS_ENV_VAR)
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(30);
    Duration::from_secs(seconds)
}

/// What came of running one external command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// It ran to completion, for better or worse.
    Done {
        ok: bool,
        stdout: String,
        stderr: String,
    },
    /// The binary is not on PATH.
    Missing,
    /// It was still running when its deadline passed, and was killed.
    TimedOut,
    /// It could not be started for some other reason.
    Failed(String),
}

impl Outcome {
    /// Whether the command ran and exited zero.
    pub fn succeeded(&self) -> bool {
        matches!(self, Outcome::Done { ok: true, .. })
    }

    /// What the command printed on stdout, empty when it never ran.
    pub fn stdout(&self) -> &str {
        match self {
            Outcome::Done { stdout, .. } => stdout,
            _ => "",
        }
    }

    /// Whatever the command said about its own failure.
    pub fn stderr(&self) -> &str {
        match self {
            Outcome::Done { stderr, .. } => stderr,
            Outcome::Failed(why) => why,
            Outcome::Missing => "the binary is not on PATH",
            Outcome::TimedOut => "it did not finish in time",
        }
    }
}

/// Run `program args...` and give up on it after `timeout`.
pub fn run_bounded(program: &str, args: &[&str], timeout: Duration) -> Outcome {
    crate::output::verbose(&format!("$ {program} {}", args.join(" ")));
    let trimmed = |bytes: &[u8]| String::from_utf8_lossy(bytes).trim().to_string();
    match output_within(Command::new(program).args(args), timeout) {
        Ok(Some(output)) => Outcome::Done {
            ok: output.status.success(),
            stdout: trimmed(&output.stdout),
            stderr: trimmed(&output.stderr),
        },
        Ok(None) => Outcome::TimedOut,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Outcome::Missing,
        Err(err) => Outcome::Failed(format!("could not run `{program}`: {err}")),
    }
}

/// [`Command::output`] with a time limit and no stdin: `None` when the command
/// was still running after `limit`, and was killed.
///
/// Each stream is read on a thread of its own, so a command can print more
/// than a pipe holds. The threads are not joined: the killed command can leave
/// a process behind that keeps the pipes open.
pub(super) fn output_within(
    command: &mut Command,
    limit: Duration,
) -> std::io::Result<Option<Output>> {
    let until = Instant::now() + limit;
    let left = || until.saturating_duration_since(Instant::now());
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let stdout = read_all(child.stdout.take());
    let stderr = read_all(child.stderr.take());
    let streams = stdout
        .recv_timeout(left())
        .and_then(|out| Ok((out, stderr.recv_timeout(left())?)));
    if let Ok((stdout, stderr)) = streams {
        loop {
            if let Some(status) = child.try_wait()? {
                return Ok(Some(Output {
                    status,
                    stdout,
                    stderr,
                }));
            }
            if left().is_zero() {
                break;
            }
            std::thread::sleep(POLL);
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    Ok(None)
}

/// Read a stream to its end on a thread, and send what it held.
fn read_all(stream: Option<impl Read + Send + 'static>) -> Receiver<Vec<u8>> {
    let (send, receive) = channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut stream) = stream {
            let _ = stream.read_to_end(&mut bytes);
        }
        let _ = send.send(bytes);
    });
    receive
}

#[cfg(test)]
mod tests;
