use super::*;

#[test]
fn a_bounded_run_reports_a_binary_that_is_not_there() {
    let outcome = run_bounded(
        "chap-devops-no-such-binary-exists",
        &["--help"],
        Duration::from_secs(5),
    );
    assert_eq!(outcome, Outcome::Missing);
    assert!(!outcome.succeeded());
    assert_eq!(outcome.stderr(), "the binary is not on PATH");
}

#[test]
fn a_bounded_run_captures_what_the_command_said() {
    // `cargo` is what is running this test, so it is on PATH by
    // construction, and `--version` is the same two words everywhere.
    let outcome = run_bounded("cargo", &["--version"], Duration::from_secs(5));
    let Outcome::Done { ok, stdout, .. } = &outcome else {
        panic!("expected a finished command, got {outcome:?}");
    };
    assert!(ok);
    assert!(stdout.starts_with("cargo "), "{stdout}");
    assert!(outcome.succeeded());
}

/// The command starts a process of its own that keeps the pipes open, as the
/// compose plugin of docker can. The limit holds for that too.
#[cfg(unix)]
#[test]
fn a_command_that_does_not_end_is_given_up_on() {
    let began = Instant::now();
    let outcome = run_bounded(
        "sh",
        &["-c", "sleep 20 & echo started; sleep 20"],
        Duration::from_millis(300),
    );
    assert_eq!(outcome, Outcome::TimedOut);
    assert!(began.elapsed() < Duration::from_secs(10));
}

/// `docker compose config` of a large deployment is more than a pipe holds.
#[cfg(unix)]
#[test]
fn a_bounded_run_reads_more_than_a_pipe_holds() {
    let outcome = run_bounded(
        "sh",
        &["-c", "head -c 1000000 /dev/zero | tr '\\0' x"],
        Duration::from_secs(20),
    );
    assert_eq!(outcome.stdout().len(), 1_000_000);
}
