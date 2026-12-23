//! What `models dev` reads in the checkout of a model: its app, and what is
//! missing to run it.

use crate::commands::chapkit::serve;
use crate::output;
use std::path::{Path, PathBuf};

/// The one chapkit app of a checkout: `main.py` at the top, or in a package
/// at the top or under `src/`. The error is the message.
pub(super) fn find_app(dir: &Path) -> std::result::Result<String, String> {
    if serves_app(&dir.join("main.py")) {
        return Ok("main:app".to_string());
    }
    let mut found: Vec<String> = [dir.to_path_buf(), dir.join("src")]
        .iter()
        .flat_map(|parent| subdirectories(parent))
        .filter(|package| serves_app(&package.join("main.py")))
        .filter_map(|package| Some(format!("{}.main:app", package.file_name()?.to_str()?)))
        .collect();
    found.sort();
    match found.as_slice() {
        [app] => Ok(app.clone()),
        [] if serve::MLPROJECT_FILES
            .iter()
            .any(|name| dir.join(name).is_file()) =>
        {
            Err(format!(
                "{dir} is an MLproject model with no chapkit app; run `chap-devops chapkit \
                 mlproject run {dir}` to serve it",
                dir = dir.display()
            ))
        }
        [] => Err(format!(
            "{} has no `main.py` with a chapkit `app`; give the checkout of a chapkit model, or \
             name the app with `--app MODULE:APP`",
            dir.display()
        )),
        several => Err(format!(
            "{} has more than one chapkit app ({}); name one with `--app`",
            dir.display(),
            several.join(", ")
        )),
    }
}

fn subdirectories(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect()
}

/// Whether a Python file uses chapkit and sets a top-level `app`.
fn serves_app(file: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(file) else {
        return false;
    };
    text.contains("chapkit")
        && text.lines().any(|line| {
            line.strip_prefix("app").is_some_and(|rest| {
                rest.contains('=') && !rest.starts_with(|c: char| c.is_alphanumeric() || c == '_')
            })
        })
}

/// What the checkout or this machine lacks, before the model starts.
pub(super) fn warn_about(dir: &Path) {
    match serve::git_revision(dir) {
        None => output::warn(&format!(
            "{} is not a git checkout with a commit, so chap-core cannot store the model; run \
             `git init`, and commit",
            dir.display()
        )),
        Some(revision) if revision.dirty => output::warn(&format!(
            "{} has changes that are not committed, and chap-core records the last commit, {}, \
             with each backtest; before you compare or share scores, commit, and raise `version` \
             in the model",
            dir.display(),
            revision.commit.get(..7).unwrap_or(&revision.commit)
        )),
        Some(_) => {}
    }
    if has_r_scripts(dir) && !on_path("Rscript") {
        output::warn(
            "the model has R scripts, and `Rscript` was not found on PATH; install R \
             (https://cran.r-project.org) and the packages of the model",
        );
    }
}

/// Whether there is an R script at the top or one directory down.
pub(super) fn has_r_scripts(dir: &Path) -> bool {
    let holds_one = |dir: &Path| {
        std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .any(|entry| {
                let path = entry.path();
                path.extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("r"))
            })
    };
    holds_one(dir) || subdirectories(dir).iter().any(|sub| holds_one(sub))
}

fn on_path(program: &str) -> bool {
    let file = format!("{program}{}", std::env::consts::EXE_SUFFIX);
    std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(&file).is_file()))
}
