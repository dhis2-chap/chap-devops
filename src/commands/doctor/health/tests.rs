use super::*;
use crate::diagnose::Unhealthy;
use crate::project::ApiPortSource;
use crate::status::{ApiVersion, ComponentState, ComponentStatus, ModelState, ModelStatus};
use std::collections::BTreeMap;

/// A `StatusReport` with the fields the stack check reads.
fn status_report(api: ApiHealth, expected: &[&str], missing: &[&str]) -> StatusReport {
    StatusReport {
        project: Some("mychap-1ab2c3".to_string()),
        api_url: "http://localhost:8000".to_string(),
        api_port: 8000,
        api_port_source: ApiPortSource::Project,
        api,
        version: ApiVersion {
            value: "v2.3.1".to_string(),
            pinned: false,
            revision: None,
        },
        chap_tag: "v2.3.1".to_string(),
        chap_tag_moving: false,
        chap_build: None,
        registered: Vec::new(),
        expected: expected.iter().map(|s| s.to_string()).collect(),
        missing: missing.iter().map(|s| s.to_string()).collect(),
        reach: BTreeMap::new(),
        models: Vec::<ModelStatus>::new(),
        unmanaged: Vec::new(),
        revision_warnings: Vec::new(),
        auth: false,
        components: Vec::new(),
        dhis2_needs_connecting: false,
        chap_core_elsewhere: false,
        api_starting: false,
        api_absent: false,
        dhis2_external: None,
        api_elsewhere: None,
        unhealthy: Vec::new(),
    }
}

/// One component row.
fn component(name: &str, state: ComponentState) -> ComponentStatus {
    ComponentStatus {
        name: name.to_string(),
        state,
        reach: "http://localhost:9000".to_string(),
        health_url: None,
        read_only: false,
        datasets: None,
        data_bytes: None,
        broken: None,
    }
}

/// A chap-core that answers does not hide a component or a model that does
/// not: `chap-devops status` exits non-zero for them.
#[test]
fn a_chap_core_that_is_up_does_not_hide_what_is_not() {
    let up = ApiHealth::Up {
        status: "ok".to_string(),
        message: String::new(),
    };
    let mut report = status_report(up, &["m"], &[]);
    report.components = vec![
        component("ogs", ComponentState::NotRunning),
        component("s3", ComponentState::Up),
    ];
    report.models = crate::status::standalone_model_rows(
        &[("m".to_string(), None)],
        &BTreeSet::from(["m".to_string()]),
        &|_| true,
    );
    report.models[0].state = ModelState::Unreachable;
    let (status, detail, fix) = stack_verdict(&report);
    assert_eq!(status, Status::Warn);
    assert_eq!(
        detail,
        "chap-core up at http://localhost:8000, not up: ogs (not running), \
         m (registered, unreachable)"
    );
    assert!(fix.unwrap().contains("chap-devops status"));
}

/// The way out is the one of `chap-devops status`: a chap-core elsewhere has
/// no log here, and one that starts is waited for.
#[test]
fn a_chap_core_that_does_not_answer_gets_the_way_out_of_status() {
    let down = || ApiHealth::Down {
        error: "connection refused".to_string(),
    };
    let mut report = status_report(down(), &[], &[]);
    report.chap_core_elsewhere = true;
    let (status, detail, fix) = stack_verdict(&report);
    assert_eq!(status, Status::Fail);
    assert!(detail.contains("is down: connection refused"), "{detail}");
    let fix = fix.unwrap();
    assert!(!fix.contains("chap-devops logs"), "{fix}");
    assert!(fix.contains("start it there"), "{fix}");

    let mut report = status_report(down(), &[], &[]);
    report.api_starting = true;
    let (status, detail, fix) = stack_verdict(&report);
    assert_eq!(status, Status::Warn, "a start is not a failure: {detail}");
    assert_eq!(detail, "chap-core at http://localhost:8000 is starting");
    assert!(fix.unwrap().contains("again in a moment"));

    let mut report = status_report(down(), &[], &[]);
    report.api_elsewhere = Some("something else answers on port 8000".to_string());
    let (_, detail, fix) = stack_verdict(&report);
    assert_eq!(detail, "something else answers on port 8000");
    assert_eq!(fix, None);
}

/// The log of another service does not explain chap-core.
#[test]
fn an_unhealthy_dhis2_does_not_explain_chap_core() {
    let mut report = status_report(
        ApiHealth::Down {
            error: "connection refused".to_string(),
        },
        &[],
        &[],
    );
    let dhis2 = "ERROR HikariPool-1 - Connection to dhis2-db:5432 refused: could not connect\n";
    report.unhealthy = vec![Unhealthy::of("dhis2", dhis2)];
    let (_, detail, fix) = stack_verdict(&report);
    assert!(detail.ends_with("is down: connection refused"), "{detail}");
    assert!(fix.unwrap().contains("chap-devops logs chap"));

    let chap = Unhealthy::of_down(API_SERVICE, "ImportError: no module named chap\n");
    report.unhealthy.push(chap);
    let (_, detail, _) = stack_verdict(&report);
    assert!(detail.contains("ImportError"), "{detail}");
    assert!(!detail.contains("Hikari"), "{detail}");
}

#[test]
fn the_stack_check_follows_what_status_found() {
    let up = || ApiHealth::Up {
        status: "ok".to_string(),
        message: String::new(),
    };

    let (status, detail, fix) = stack_verdict(&status_report(up(), &["a", "b"], &[]));
    assert_eq!(status, Status::Ok);
    assert_eq!(
        detail,
        "chap-core up at http://localhost:8000, 2 of 2 models registered"
    );
    // Green, and still with something to do: registration is a heartbeat.
    assert_eq!(fix.as_deref(), Some(crate::status::TEST_HINT));

    // A deployment with no models has nothing to test.
    let (status, _, fix) = stack_verdict(&status_report(up(), &[], &[]));
    assert_eq!(status, Status::Ok);
    assert_eq!(fix, None);

    let (status, detail, fix) = stack_verdict(&status_report(up(), &["a", "b"], &["b"]));
    assert_eq!(status, Status::Warn, "a missing model is not a dead stack");
    assert!(detail.ends_with("not registered: b"), "{detail}");
    assert!(fix.unwrap().contains("chap-devops status"));

    let down = ApiHealth::Down {
        error: "connection refused".to_string(),
    };
    let (status, detail, fix) = stack_verdict(&status_report(down, &["a"], &["a"]));
    assert_eq!(status, Status::Fail);
    assert!(detail.contains("connection refused"), "{detail}");
    assert!(fix.unwrap().contains("chap-devops logs chap"));
}

#[test]
fn the_stack_line_judges_a_deployment_without_chap_core_by_its_components() {
    let mut report = status_report(ApiHealth::Off, &[], &[]);
    report.components = vec![component("ogs", ComponentState::Up)];
    let (status, detail, fix) = stack_verdict(&report);
    assert_eq!(status, Status::Ok);
    assert_eq!(detail, "no chap-core here; up: ogs");
    assert_eq!(fix, None);

    report.components = vec![
        component("ogs", ComponentState::Starting),
        component("s3", ComponentState::Up),
    ];
    let (status, detail, fix) = stack_verdict(&report);
    assert_eq!(status, Status::Warn);
    assert_eq!(detail, "no chap-core here; not up: ogs (starting)");
    assert!(fix.unwrap().contains("chap-devops status"));
}

#[test]
fn the_nothing_running_fix_names_chap_only_with_a_chap_core_of_its_own() {
    assert_eq!(start_fix(true), "run `chap-devops up` to start Chap");
    assert_eq!(
        start_fix(false),
        "run `chap-devops up` to start the deployment"
    );
}

#[test]
fn the_stack_line_says_when_the_container_itself_is_unhealthy() {
    let mut report = status_report(
        ApiHealth::Down {
            error: "connection refused".to_string(),
        },
        &[],
        &[],
    );
    // Without a container to blame it is the port that is not answering.
    let (status, detail, fix) = stack_verdict(&report);
    assert_eq!(status, Status::Fail);
    assert!(detail.contains("is down: connection refused"), "{detail}");
    assert!(fix.unwrap().contains("chap-devops logs chap"));

    // With one, the check says which half is wrong and what its log said.
    report.unhealthy = vec![Unhealthy::of(
        API_SERVICE,
        "FATAL:  password authentication failed for user \"chap\"\n",
    )];
    let (status, detail, fix) = stack_verdict(&report);
    assert_eq!(status, Status::Fail);
    assert!(
        detail.starts_with("the chap container is up and unhealthy:"),
        "{detail}"
    );
    assert!(
        detail.contains("password authentication failed"),
        "{detail}"
    );
    assert_eq!(detail.lines().count(), 1, "one line per check: {detail}");
    assert!(fix.unwrap().contains("chap-devops down --volumes"));
}
