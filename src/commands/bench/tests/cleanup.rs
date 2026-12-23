//! What a write run may delete.

use super::super::cleanup::{is_other, specifications, split};
use super::super::runs::baseline_of;
use super::super::write::Backtest;
use std::collections::BTreeSet;

fn row(baseline: bool, backtest: i64, specification: Option<i64>) -> Backtest {
    Backtest {
        baseline,
        backtest_id: Some(backtest),
        specification_id: specification,
        ..Backtest::default()
    }
}

#[test]
fn a_baseline_is_deleted_only_with_a_specification_of_the_run() {
    let runs = [
        row(false, 7, Some(2)),
        row(false, 8, Some(2)),
        row(true, 9, Some(2)),
        // Another person's, and one that chap-core did not describe.
        row(true, 4242, Some(5)),
        row(true, 11, None),
    ];
    assert_eq!(split(&runs, true), (vec![7, 8, 9], vec![11, 4242]));

    let own = specifications(&runs);
    assert_eq!(own, BTreeSet::from([2]));
    let others: Vec<i64> = runs
        .iter()
        .filter(|r| is_other(r, &own))
        .filter_map(|r| r.backtest_id)
        .collect();
    assert_eq!(others, [4242]);
}

#[test]
fn a_run_on_a_dataset_it_was_given_deletes_no_baseline() {
    let runs = [row(false, 7, Some(2)), row(true, 9, Some(2))];
    assert_eq!(split(&runs, false), (vec![7], vec![9]));
}

#[test]
fn without_a_specification_of_the_run_no_baseline_is_its_own_or_another_ones() {
    let runs = [row(false, 7, None), row(true, 9, Some(2))];
    assert_eq!(split(&runs, true), (vec![7], vec![9]));
    assert!(!is_other(&runs[1], &specifications(&runs)));
}

#[test]
fn a_baseline_job_names_its_model_and_in_a_newer_chap_core_its_dataset() {
    assert_eq!(baseline_of("baseline/persistence"), (None, "persistence"));
    assert_eq!(
        baseline_of("laos 2024/baseline/persistence"),
        (Some("laos 2024"), "persistence")
    );
    assert_eq!(baseline_of("other"), (None, "other"));
}
