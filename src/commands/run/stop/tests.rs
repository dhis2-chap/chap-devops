use super::*;
use crate::output::{Level, Message};

fn disable(purged: &[&str]) -> DisableReport {
    DisableReport {
        apply: Default::default(),
        stopped: None,
        purged: purged.iter().map(|v| v.to_string()).collect(),
        kept_volumes: Vec::new(),
        retired: None,
    }
}

fn stopped(id: &str, group: Option<&str>, notes: &[&str], purged: &[&str]) -> StoppedModel {
    StoppedModel {
        group: group.map(str::to_string),
        id: id.to_string(),
        report: disable(purged),
        notes: notes.iter().map(|n| n.to_string()).collect(),
    }
}

fn said(report: &StopReport) -> String {
    let mut lines = Report::default();
    say(report, &mut lines);
    lines.text()
}

/// One stopped model is one line; what was kept and how to start it again
/// are hints.
#[test]
fn a_stop_is_one_line_and_the_rest_is_hints() {
    let kept = crate::commands::docker::kept_volume_line(
        "g_ck_m_data",
        Some("chap-devops models disable m"),
    );
    let report = StopReport {
        stopped: vec![stopped(
            "m",
            Some("default"),
            &[
                "stopped and removed the m container; the host port it published is free again",
                &kept,
            ],
            &[],
        )],
        removed: Vec::new(),
        removed_volumes: Vec::new(),
    };
    assert_eq!(
        said(&report),
        format!(
            "stopped m\n\
             hint: stopped and removed the m container; the host port it published is free again\n\
             hint: {kept}\n\
             hint: `chap-devops run m` starts it again\n"
        )
    );
}

/// What `--purge` removed is info, and a group other than the default is
/// named.
#[test]
fn a_purge_says_what_went() {
    let report = StopReport {
        stopped: vec![stopped("m", Some("trial"), &["removed volume v1"], &["v1"])],
        removed: vec!["trial".to_string()],
        removed_volumes: vec!["v2".to_string()],
    };
    assert_eq!(
        said(&report),
        "stopped m (group trial)\n\
         removed volume v1\n\
         removed group trial\n\
         hint: removed volume v2\n\
         hint: `chap-devops run m --group trial` starts it again\n"
    );
}

/// A container or a volume that did not go needs attention.
#[test]
fn what_did_not_work_is_a_warning() {
    let report = StopReport {
        stopped: vec![stopped(
            "m",
            None,
            &[
                "the m container could not be stopped; `chap-devops up` removes it as an orphan",
                "volume v could not be removed: in use",
                crate::commands::docker::UNNAMEABLE_VOLUME,
            ],
            &[],
        )],
        removed: Vec::new(),
        removed_volumes: Vec::new(),
    };
    let text = said(&report);
    assert_eq!(text.matches("warning: ").count(), 3, "{text}");
}

#[test]
fn nothing_to_stop_says_so() {
    let report = StopReport {
        stopped: Vec::new(),
        removed: Vec::new(),
        removed_volumes: Vec::new(),
    };
    assert_eq!(
        said(&report),
        "nothing was running to stop\nhint: `chap-devops ps` lists what runs\n"
    );
}

fn stop_said(stopped: Option<&str>, notes: &[&str]) -> Message {
    let report = DisableReport {
        stopped: stopped.map(str::to_string),
        ..disable(&[])
    };
    let notes = notes.iter().map(|n| n.to_string()).collect();
    stop_line("m", Path::new("/srv/chap"), &Ok((report, notes)))
}

/// The stop key of `top` says "stopped" only for a container that stopped.
#[test]
fn the_stop_line_of_top_says_what_docker_refused() {
    let done = "stopped and removed the m container";
    let line = stop_said(Some(done), &[done, "kept volume v"]);
    assert_eq!((line.level, line.text.as_str()), (Level::Info, "stopped m"));

    let refused = "the m container could not be stopped; `chap-devops up` removes it as an orphan";
    let line = stop_said(Some(refused), &[refused, "kept volume v"]);
    assert_eq!(line.level, Level::Warning);
    assert_eq!(
        line.text,
        "m is out of the deployment, but the m container could not be stopped; \
         `chap-devops -C /srv/chap up` removes it as an orphan"
    );

    let line = stop_said(None, &[]);
    assert_eq!(
        (line.level, line.text.as_str()),
        (Level::Info, "took m out of the deployment")
    );

    let failed = stop_line(
        "m",
        Path::new("/srv/chap"),
        &Err(anyhow::anyhow!("no lock")),
    );
    assert_eq!(failed.level, Level::Warning);
    assert_eq!(failed.text, "could not stop m: no lock");
}
