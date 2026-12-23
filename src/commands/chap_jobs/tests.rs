use super::*;

fn api() -> Api {
    Api::new("http://localhost:8700", None, Duration::from_secs(1))
}

#[test]
fn each_backtest_is_its_own_request_before_the_dataset() {
    assert_eq!(
        row_paths(&[1, 2], Some(9)),
        [
            "/v1/crud/backtests/1",
            "/v1/crud/backtests/2",
            "/v1/crud/datasets/9"
        ]
    );
}

#[test]
fn nothing_made_is_nothing_to_delete() {
    assert!(row_paths(&[], None).is_empty());
    assert_eq!(kept_line(&api(), &[], None), None);
}

#[test]
fn the_kept_line_names_the_rows_and_how_to_remove_them() {
    assert_eq!(
        kept_line(&api(), &[8], Some(7)).unwrap(),
        "kept backtest 8 and dataset 7; remove them with `chap-devops api DELETE \
         /v1/crud/backtests/8` then `chap-devops api DELETE /v1/crud/datasets/7`"
    );
    assert_eq!(
        kept_line(&api(), &[25, 26, 27, 28], Some(7)).unwrap(),
        "kept backtests 25, 26, 27 and 28 and dataset 7; remove each backtest with \
         `chap-devops api DELETE /v1/crud/backtests/ID`, then the dataset with \
         `chap-devops api DELETE /v1/crud/datasets/7`"
    );
    assert_eq!(
        kept_line(&api(), &[], Some(7)).unwrap(),
        "kept dataset 7; remove it with `chap-devops api DELETE /v1/crud/datasets/7`"
    );
}

#[test]
fn the_kept_line_reaches_a_chap_core_that_url_named() {
    let away = Api::new("http://chap.test:8000", None, Duration::from_secs(1)).by_url(true);
    assert_eq!(
        kept_line(&away, &[8], None).unwrap(),
        "kept backtest 8; remove it with `chap-devops api DELETE /v1/crud/backtests/8 --url \
         http://chap.test:8000`"
    );
    // `jobs` has no --url, so a job there is read with `api`.
    assert_eq!(
        away.job_command("logs", "abc"),
        "`chap-devops api GET /v1/jobs/abc/logs --url http://chap.test:8000`"
    );
    assert_eq!(
        away.job_command("show", "abc"),
        "`chap-devops api GET /v1/jobs/abc --url http://chap.test:8000`"
    );
    assert_eq!(
        api().job_command("logs", "abc"),
        "`chap-devops jobs logs abc`"
    );
}
