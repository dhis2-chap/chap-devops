//! `DIR/.env`: whether `init` writes it, and the secrets that go in it.

use crate::auth;
use crate::components::{
    DHIS2_ENCRYPTION_PASSWORD_ENV_VAR, S3_ACCESS_KEY_ENV_VAR, S3_SECRET_KEY_ENV_VAR,
};
use crate::compose::sync::{EnvTag, set_env_chap_tag};
use crate::error::Result;
use crate::project::{AuthState, CHAP_TAG_ENV_VAR, ENV_FILE, Project};
use serde::Serialize;
use std::path::Path;

/// What `init` did with `DIR/.env`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum EnvAction {
    /// A freshly rendered file, with a new database password.
    Written,
    /// The file that was already there, byte for byte.
    Kept,
    /// No `.env` at all (`--no-env`).
    Skipped,
}

/// Decide what to do with `DIR/.env`.
///
/// `--force` is deliberately not an input: it re-renders the compose files and
/// the state, but the credentials in `.env` outlive it. Only `--fresh-env`
/// replaces a file that is already there.
pub(super) fn env_action(exists: bool, fresh_env: bool, no_env: bool) -> EnvAction {
    match (no_env, exists, fresh_env) {
        (true, _, _) => EnvAction::Skipped,
        (false, true, false) => EnvAction::Kept,
        (false, _, _) => EnvAction::Written,
    }
}

/// The warnings for the components that have no secret, one for each.
///
/// `sync` writes a secret only into a `.env` that is there, so after `--no-env`
/// compose reads each as empty. The passwords of the databases have a default.
pub(super) fn missing_secrets(project: &Project) -> Vec<String> {
    let components = &project.state.components;
    let body = std::fs::read_to_string(project.dir.join(ENV_FILE)).unwrap_or_default();
    let missing = |keys: &[&'static str]| -> Vec<&'static str> {
        keys.iter()
            .copied()
            .filter(|key| crate::dotenv::non_empty(&body, key).is_none())
            .collect()
    };
    let mut warnings = Vec::new();
    let s3 = missing(&[S3_ACCESS_KEY_ENV_VAR, S3_SECRET_KEY_ENV_VAR]);
    if components.s3.enabled && !s3.is_empty() {
        warnings.push(format!(
            "--no-env wrote no credentials for s3; set {} in `.env` before `chap-devops up`",
            s3.join(" and ")
        ));
    }
    if components.dhis2.enabled && !missing(&[DHIS2_ENCRYPTION_PASSWORD_ENV_VAR]).is_empty() {
        warnings.push(format!(
            "--no-env wrote no encryption password for dhis2; set \
             {DHIS2_ENCRYPTION_PASSWORD_ENV_VAR} in `.env`, with 24 characters or more, before \
             `chap-devops up`"
        ));
    }
    warnings
}

/// 32 lowercase hex characters, so the generated password is URL-safe inside
/// the postgres URL chap-core composes from POSTGRES_*.
pub(super) fn random_password() -> Result<String> {
    auth::random_hex(16)
}

/// The pair of secrets `--api-token` writes into `.env`.
#[derive(Debug, Clone)]
pub(super) struct Secrets {
    pub(super) api_token: String,
    pub(super) registration_key: String,
}

/// The secrets `--api-token` asks for: both of them, or neither.
///
/// A bare flag generates a token; an explicit value is used verbatim, with a
/// warning when chap-core would call it weak. The registration key is always
/// generated and can never be given on the command line: chap-core rejects an
/// unauthenticated registration once the API is protected, so a deployment with
/// a token needs a key as well, and there is no reason to make anyone type a
/// second secret.
pub(super) fn resolve_secrets(requested: Option<&Option<String>>) -> Result<Option<Secrets>> {
    let Some(value) = requested else {
        return Ok(None);
    };
    let api_token = match value.as_deref().map(str::trim) {
        Some(given) if !given.is_empty() => {
            if let Some(problem) = crate::dotenv::literal_problem(given) {
                return Err(crate::error::ChapError::Usage(format!(
                    "--api-token contains {problem}; choose another, or pass --api-token with no \
                     value and one is generated"
                ))
                .into());
            }
            let length = given.chars().count();
            if length < auth::MIN_TOKEN_LENGTH {
                crate::output::warn(&auth::weak_token_warning(length));
            }
            given.to_string()
        }
        Some(_) => {
            crate::output::warn("--api-token was given an empty value; generated one instead");
            auth::random_secret()?
        }
        None => auth::random_secret()?,
    };
    Ok(Some(Secrets {
        api_token,
        registration_key: auth::random_secret()?,
    }))
}

/// The auth state `DIR/.env` describes, once `init` has settled its fate.
///
/// The file is the single source of truth, so reading it back covers all three
/// cases at once: a file this run rendered with `--api-token`, one that was
/// kept and already carries secrets from an earlier run or `chap-devops auth enable`,
/// and `--no-env`, which has no file and therefore no secrets.
pub(super) fn env_auth(env: EnvAction, path: &Path) -> AuthState {
    if env == EnvAction::Skipped {
        return AuthState::default();
    }
    std::fs::read_to_string(path)
        .map(|body| auth::state_of(&body))
        .unwrap_or_default()
}

/// What `init` did with the `CHAP_IMAGE_TAG` line of a `.env` it keeps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum KeptTag {
    /// Nothing to do: the line already names the new tag, or the new tag does
    /// not read it.
    Same,
    /// The line held the tag this deployment recorded before, and now holds
    /// the new one.
    Moved { from: String, to: String },
    /// The line is not one `init` can move; the text says why and what to do.
    Warning(String),
}

/// Move the `CHAP_IMAGE_TAG` line of a kept `.env` to the tag this run
/// records.
///
/// `.env` is kept for its secrets, but the image pin in it is a line chap-devops
/// owns: `init` wrote it, and `chap-devops update --chap-tag` moves it the same way.
/// Left alone, a re-init from a checkout back to a release keeps
/// `CHAP_IMAGE_TAG=checkout`, and compose then asks ghcr for a tag that does
/// not exist. Only a line that still says what this deployment recorded
/// (`previous`), or the `checkout` value only chap-devops writes, is moved.
pub(super) fn move_kept_tag(dir: &Path, previous: Option<&str>, new: &str) -> Result<KeptTag> {
    let Ok(body) = std::fs::read_to_string(dir.join(ENV_FILE)) else {
        return Ok(KeptTag::Same);
    };
    let value = crate::dotenv::value(&body, CHAP_TAG_ENV_VAR);
    if value.as_deref() == Some(new) {
        return Ok(KeptTag::Same);
    }
    // A checkout build names its own images, so the line does not matter to
    // it; `latest` is what compose runs when the line is not there.
    let ignored = new == super::CHECKOUT_TAG;
    let old = match value.as_deref() {
        Some(super::CHECKOUT_TAG) => super::CHECKOUT_TAG,
        _ => previous.unwrap_or(new),
    };
    let outcome = set_env_chap_tag(dir, old, new)?;
    Ok(match outcome {
        EnvTag::NoFile => KeptTag::Same,
        EnvTag::Updated => KeptTag::Moved {
            from: value.unwrap_or_default(),
            to: new.to_string(),
        },
        EnvTag::Commented | EnvTag::Absent if ignored || new == crate::chapcore::LATEST_TAG => {
            KeptTag::Same
        }
        EnvTag::Commented | EnvTag::Absent => KeptTag::Warning(format!(
            "the kept .env has no active {CHAP_TAG_ENV_VAR} line, so compose runs chap-core \
             latest, not {new}; add `{CHAP_TAG_ENV_VAR}={new}` to `.env`"
        )),
        EnvTag::Foreign(_) if ignored => KeptTag::Same,
        EnvTag::Foreign(value) => KeptTag::Warning(format!(
            "the kept .env sets {CHAP_TAG_ENV_VAR}={value}, which this deployment did not \
             record, so compose runs chap-core {value}, not {new}; set \
             `{CHAP_TAG_ENV_VAR}={new}` in `.env`"
        )),
    })
}
