//! The prediction setups that a model update can stop.
//!
//! chap-core ties a prediction setup to one configured model, and so to one
//! version of a model. When a new version registers, chap-core refuses to run
//! the setups of the old version, and the Modeling App shows `Cannot run
//! prediction`. The update itself does not start the new version, so a warning
//! at its end still comes before the setups stop.

use super::models::ModelUpdate;
use crate::api::Api;
use crate::configs::{self, configs_of};
use crate::error::Result;
use crate::project::Project;
use serde_json::Value as Json;

/// The prediction setups chap-core has.
const PREDICTION_SETUPS_PATH: &str = "/v1/crud/prediction-setups";

/// What chap-core answered about the setups of the models that move.
#[derive(Debug, PartialEq)]
pub(super) enum Setups {
    /// One warning for each model that has setups.
    Checked(Vec<String>),
    /// chap-core did not answer, so nothing is known.
    Unknown(String),
}

/// Ask chap-core which prediction setups use a version that `models` moves
/// away from. Asks nothing when no version moves.
pub(super) fn check(project: &Project, api: &Api, models: &[ModelUpdate]) -> Setups {
    let moved: Vec<(&ModelUpdate, &str)> = models
        .iter()
        // A new digest for the same version keeps the version live.
        .filter(|m| m.changed && m.old_version != m.new_version)
        .filter_map(|m| Some((m, project.state.models.get(&m.id)?.service_id.as_str())))
        .collect();
    if moved.is_empty() {
        return Setups::Checked(Vec::new());
    }
    match ask(api) {
        Ok(Some((setups, live))) => Setups::Checked(
            moved
                .iter()
                .filter_map(|(m, service)| warning(m, count(&setups, &live, service)))
                .collect(),
        ),
        // A chap-core with no such path has no prediction setups.
        Ok(None) => Setups::Checked(Vec::new()),
        Err(err) => Setups::Unknown(format!(
            "could not check for prediction setups that use the old model versions: {err:#}; \
             they can stop when a new version starts"
        )),
    }
}

/// The setups, and the configured models of the live versions.
fn ask(api: &Api) -> Result<Option<(Json, Json)>> {
    let answer = api.send("GET", PREDICTION_SETUPS_PATH, None)?;
    if answer.status == 404 {
        return Ok(None);
    }
    if !answer.is_success() {
        return Err(api.status_error(PREDICTION_SETUPS_PATH, &answer));
    }
    let setups = answer
        .json()
        .ok_or_else(|| anyhow::anyhow!("{PREDICTION_SETUPS_PATH} answered with no JSON"))?;
    Ok(Some((setups, configs::listing(api)?)))
}

/// How many setups run a live configured model of `service`. chap-core lists
/// only the live version, so a setup that an earlier update stopped is not
/// counted again.
pub(super) fn count(setups: &Json, live: &Json, service: &str) -> usize {
    let ids: Vec<i64> = configs_of(live, service).iter().map(|c| c.id).collect();
    setups
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|setup| setup["configuredModel"]["id"].as_i64())
        .filter(|id| ids.contains(id))
        .count()
}

/// The warning for one model, or `None` when it has no setups.
pub(super) fn warning(m: &ModelUpdate, setups: usize) -> Option<String> {
    let (subject, them) = match setups {
        0 => return None,
        1 => ("1 prediction setup uses".to_string(), "it"),
        n => (format!("{n} prediction setups use"), "them"),
    };
    let (id, old, new) = (&m.id, &m.old_version, &m.new_version);
    // Only a marketplace model has an older version to enable by number.
    let keep = match m.manual {
        true => String::new(),
        false => format!(
            "; to keep {them}, run `chap-devops models enable {id} --version {old}` before you \
             start the new version"
        ),
    };
    Some(format!(
        "{subject} {id} {old}, and chap-core can refuse to run {them} when {new} starts{keep}; \
         to move to {new}, evaluate it and make a new prediction setup"
    ))
}
