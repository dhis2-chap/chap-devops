//! `chap-devops cleanup`: remove what deployments that no longer exist left in
//! docker - their volumes and their network.
//!
//! Only what chap-devops can prove is left over goes. A deployment counts as gone
//! when chap-devops recorded it ([`crate::known`]) and its directory no longer holds
//! it; a deployment that is only down still has its directory, and its data
//! stays. Volumes chap-devops never recorded a deployment for are not touched, and
//! neither is anything a container still uses.

use crate::cli::CleanupArgs;
use crate::commands::Ctx;
use crate::docker;
use crate::error::Result;
use crate::output::Report;
use serde::Serialize;
use std::io::{BufRead, IsTerminal, Write};
use std::path::PathBuf;

/// One deployment that is gone, and what it left.
#[derive(Debug, Clone, Serialize)]
pub struct Leftover {
    /// The compose project name it ran under.
    pub project: String,
    /// The directory it was in, which no longer holds it.
    pub dir: PathBuf,
    /// What says that the deployment is gone.
    pub evidence: String,
    /// Its volumes no container uses.
    pub volumes: Vec<String>,
    /// Its volumes a container still uses. They stay, and so does the
    /// deployment in the record, so that the next run finds them.
    pub held: Vec<String>,
    /// Its network, `<project>_default`, when docker still has it.
    pub network: Option<String>,
}

/// A gone deployment left as it is, and why.
#[derive(Debug, Clone, Serialize)]
pub struct Kept {
    pub project: String,
    pub dir: PathBuf,
    pub reason: String,
    /// Kept because its directory could be on a disk that is not mounted.
    #[serde(skip)]
    pub unmounted: bool,
}

/// The volumes of a deployment that still exists, which `cleanup` keeps.
#[derive(Debug, Clone, Serialize)]
pub struct InPlace {
    pub project: String,
    pub dir: PathBuf,
    pub volumes: Vec<String>,
}

/// What looking found.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Findings {
    pub leftovers: Vec<Leftover>,
    pub kept: Vec<Kept>,
    /// Gone deployments that left nothing, only a line in the record.
    pub forgotten: Vec<String>,
    /// How many recorded deployments are still in place.
    pub present: usize,
}

impl Findings {
    /// How many volumes the leftovers hold.
    pub fn volume_count(&self) -> usize {
        self.leftovers.iter().map(|l| l.volumes.len()).sum()
    }
}

/// What `chap-devops cleanup` did, for `--json`.
#[derive(Debug, Serialize)]
struct CleanupReport {
    dry_run: bool,
    #[serde(flatten)]
    findings: Findings,
    /// The deployments that still exist and have volumes.
    in_place: Vec<InPlace>,
    removed_volumes: Vec<String>,
    removed_networks: Vec<String>,
    refused: Vec<Refusal>,
    /// What went wrong on the way that did not stop the run.
    #[serde(skip)]
    warnings: Vec<String>,
}

#[derive(Debug, Serialize)]
struct Refusal {
    volume: String,
    why: String,
}

/// Look for what gone deployments left, without changing anything. `None`
/// when docker could not be asked, which is not the same as nothing found.
pub fn find() -> Option<Findings> {
    let mut findings = Findings::default();
    for (project, dir) in crate::known::load() {
        let evidence = match crate::known::presence(&project, &dir) {
            crate::known::Presence::Present => {
                findings.present += 1;
                continue;
            }
            // Another directory can still need the volumes, but there are none.
            crate::known::Presence::Unsure(_)
                if !dir.exists()
                    && !docker::project_has_containers(&project)?
                    && docker::volumes_of_project(&project)?.is_empty() =>
            {
                findings.forgotten.push(project);
                continue;
            }
            crate::known::Presence::Unsure(reason) => {
                findings.kept.push(Kept {
                    project,
                    dir,
                    reason,
                    unmounted: false,
                });
                continue;
            }
            crate::known::Presence::Unmounted(reason) => {
                findings.kept.push(Kept {
                    project,
                    dir,
                    reason,
                    unmounted: true,
                });
                continue;
            }
            crate::known::Presence::Gone(found) => found,
        };
        if docker::project_has_containers(&project)? {
            findings.kept.push(Kept {
                reason: format!(
                    "containers of {project} still exist; `docker compose -p {project} down` \
                     removes them"
                ),
                project,
                dir,
                unmounted: false,
            });
            continue;
        }
        let (mut volumes, mut held) = (Vec::new(), Vec::new());
        for volume in docker::volumes_of_project(&project)? {
            match docker::volume_in_use(&volume)? {
                true => held.push(volume),
                false => volumes.push(volume),
            }
        }
        if let Some(first) = held.first() {
            findings.kept.push(Kept {
                project: project.clone(),
                dir: dir.clone(),
                reason: format!(
                    "a container still uses {}; `docker ps -a --filter volume={first}` shows it",
                    held.join(", ")
                ),
                unmounted: false,
            });
        }
        let network =
            docker::default_network_exists(&project).then(|| format!("{project}_default"));
        if volumes.is_empty() && network.is_none() {
            if held.is_empty() {
                findings.forgotten.push(project);
            }
            continue;
        }
        findings.leftovers.push(Leftover {
            project,
            dir,
            evidence,
            volumes,
            held,
            network,
        });
    }
    Some(findings)
}

pub fn run(ctx: &Ctx, args: &CleanupArgs) -> Result<()> {
    let Some(findings) = find() else {
        return Err(anyhow::anyhow!(
            "docker is not answering, so nothing was checked; start Docker, then `chap-devops cleanup` \
             again"
        ));
    };
    let mut report = CleanupReport {
        dry_run: args.dry_run,
        findings,
        in_place: volumes_in_place(),
        removed_volumes: Vec::new(),
        removed_networks: Vec::new(),
        refused: Vec::new(),
        warnings: Vec::new(),
    };
    if report.findings.leftovers.is_empty() {
        if !args.dry_run {
            crate::known::forget(&report.findings.forgotten)?;
        }
        return ctx.out.report_ok(&report, |lines| summary(&report, lines));
    }
    if !args.dry_run {
        if !args.yes {
            confirm(ctx, &report.findings)?;
        }
        remove(&mut report);
    }
    ctx.out.report_ok(&report, |lines| summary(&report, lines))
}

/// The volumes of the recorded deployments that still exist.
fn volumes_in_place() -> Vec<InPlace> {
    crate::known::load()
        .into_iter()
        .filter(|(project, dir)| {
            matches!(
                crate::known::presence(project, dir),
                crate::known::Presence::Present
            )
        })
        .map(|(project, dir)| InPlace {
            volumes: docker::volume_names_of_project(&project),
            project,
            dir,
        })
        .filter(|deployment| !deployment.volumes.is_empty())
        .collect()
}

/// Remove every leftover, and forget each deployment that left nothing
/// behind once it is done.
fn remove(report: &mut CleanupReport) {
    let mut done = report.findings.forgotten.clone();
    for leftover in &report.findings.leftovers {
        // Asked again: the question can wait for minutes, and it tells the reader
        // to run `sync` in a deployment that moved.
        let dir = crate::known::load()
            .remove(&leftover.project)
            .unwrap_or_else(|| leftover.dir.clone());
        if !matches!(
            crate::known::presence(&leftover.project, &dir),
            crate::known::Presence::Gone(_)
        ) {
            for volume in &leftover.volumes {
                report.refused.push(Refusal {
                    volume: volume.clone(),
                    why: format!("the deployment in {} may still use it", dir.display()),
                });
            }
            continue;
        }
        let mut all_gone = leftover.held.is_empty();
        for volume in &leftover.volumes {
            match docker::remove_volume(volume) {
                docker::Removal::Removed => report.removed_volumes.push(volume.clone()),
                docker::Removal::NotFound => {}
                docker::Removal::Refused(why) => {
                    all_gone = false;
                    report.refused.push(Refusal {
                        volume: volume.clone(),
                        why,
                    });
                }
            }
        }
        if let Some(network) = &leftover.network {
            docker::remove_default_network(&leftover.project);
            // Asked again rather than assumed: docker refuses a network a
            // container is still attached to.
            match docker::default_network_exists(&leftover.project) {
                false => report.removed_networks.push(network.clone()),
                true => {
                    all_gone = false;
                    report.refused.push(Refusal {
                        volume: network.clone(),
                        why: "docker kept the network; a container is still attached to it"
                            .to_string(),
                    });
                }
            }
        }
        if all_gone {
            done.push(leftover.project.clone());
        }
    }
    if let Err(err) = crate::known::forget(&done) {
        report.warnings.push(format!("{err:#}"));
    }
}

/// Name what will go, and get a yes. Nobody to ask - `--json`, or no
/// terminal - is a refusal, as for `chap-devops down --volumes`: there is no
/// undoing this.
fn confirm(ctx: &Ctx, findings: &Findings) -> Result<()> {
    if ctx.out.json {
        return Err(anyhow::anyhow!(
            "--json cannot ask before deleting data; `chap-devops cleanup --dry-run` lists it, and \
             `chap-devops cleanup --yes` deletes it"
        ));
    }
    if !std::io::stdin().is_terminal() {
        return Err(anyhow::anyhow!(
            "this deletes data and there is no terminal to confirm at; `chap-devops cleanup --yes` \
             deletes it without asking"
        ));
    }
    for line in listing(findings) {
        eprintln!("{line}");
    }
    eprint!(
        "\ndelete {} volume{} of {} removed deployment{}? [y/N] ",
        findings.volume_count(),
        plural(findings.volume_count()),
        findings.leftovers.len(),
        plural(findings.leftovers.len())
    );
    let _ = std::io::stderr().flush();
    let mut answer = String::new();
    std::io::stdin()
        .lock()
        .read_line(&mut answer)
        .map_err(|e| anyhow::anyhow!("reading the answer: {e}"))?;
    match matches!(answer.trim(), "y" | "Y" | "yes" | "Yes") {
        true => Ok(()),
        false => Err(anyhow::anyhow!("cancelled; nothing was removed")),
    }
}

/// Each gone deployment with the evidence for that and what it left, one line
/// each. A deployment that was moved can look gone, so the last line says what
/// to do about one.
fn listing(findings: &Findings) -> Vec<String> {
    let mut lines = Vec::new();
    for leftover in &findings.leftovers {
        lines.push(format!(
            "{} (was {}): {}",
            leftover.project,
            leftover.dir.display(),
            leftover.evidence
        ));
        for volume in &leftover.volumes {
            lines.push(format!("  volume {volume}"));
        }
        if let Some(network) = &leftover.network {
            lines.push(format!("  network {network}"));
        }
    }
    lines.push(
        "if you moved one of these deployments, run `chap-devops sync` in its new directory first"
            .to_string(),
    );
    lines
}

/// `1 recorded deployment is still in place`, `2 ... are ...`.
fn in_place(present: usize) -> String {
    format!(
        "{present} recorded deployment{} still in place",
        match present {
            1 => " is",
            _ => "s are",
        }
    )
}

/// One warning for each kept deployment, except those that could be on a disk
/// that is not mounted: two or more of them make one warning, and the hints
/// (`-v`) name each one.
fn kept_lines(kept: &[Kept], lines: &mut Report) {
    let line = |kept: &Kept| {
        format!(
            "kept {} (was {}): {}",
            kept.project,
            kept.dir.display(),
            kept.reason
        )
    };
    let unmounted = kept.iter().filter(|k| k.unmounted).count();
    for kept in kept.iter().filter(|k| unmounted < 2 || !k.unmounted) {
        lines.warning(line(kept));
    }
    if unmounted < 2 {
        return;
    }
    lines.warning(format!(
        "kept {unmounted} deployments whose directory is missing, as on a disk that is not \
         mounted; mount it, or see `chap-devops cleanup -v` for the list"
    ));
    for kept in kept.iter().filter(|k| k.unmounted) {
        lines.hint(line(kept));
    }
}

/// The volumes `cleanup` keeps because their deployment still exists, and the
/// command that deletes them. The hints (`-v`) name each deployment.
fn in_place_lines(in_place: &[InPlace], lines: &mut Report) {
    if in_place.is_empty() {
        return;
    }
    let volumes: usize = in_place.iter().map(|d| d.volumes.len()).sum();
    lines.info(format!(
        "kept {volumes} volume{} of {} deployment{} that still exist{}; to delete the data of a \
         deployment, run `chap-devops down --volumes` in its directory",
        plural(volumes),
        in_place.len(),
        plural(in_place.len()),
        match in_place.len() {
            1 => "s",
            _ => "",
        }
    ));
    for deployment in in_place {
        lines.hint(format!(
            "{} ({}): {}",
            deployment.project,
            deployment.dir.display(),
            deployment.volumes.join(", ")
        ));
    }
}

fn summary(report: &CleanupReport, lines: &mut Report) {
    let findings = &report.findings;
    kept_lines(&findings.kept, lines);
    for warning in &report.warnings {
        lines.warning(warning.as_str());
    }
    if findings.leftovers.is_empty() {
        lines.info("nothing to clean up");
        match findings.forgotten.len() {
            0 => {}
            n if report.dry_run => {
                lines.hint(format!("{n} removed deployment{} left nothing", plural(n)));
            }
            n => {
                lines.hint(format!(
                    "forgot {n} removed deployment{} that left nothing",
                    plural(n)
                ));
            }
        }
        in_place_lines(&report.in_place, lines);
        lines.hint(in_place(findings.present));
        return;
    }
    if report.dry_run {
        for line in listing(findings) {
            lines.info(line);
        }
        lines
            .info(format!(
                "would delete {} volume{} of {} removed deployment{}",
                findings.volume_count(),
                plural(findings.volume_count()),
                findings.leftovers.len(),
                plural(findings.leftovers.len())
            ))
            .hint("`chap-devops cleanup` deletes them");
        in_place_lines(&report.in_place, lines);
        return;
    }
    for volume in &report.removed_volumes {
        lines.info(format!("removed volume {volume}"));
    }
    for network in &report.removed_networks {
        lines.info(format!("removed network {network}"));
    }
    for refusal in &report.refused {
        lines.warning(format!(
            "kept {}: {}; `docker ps -a` shows what holds it",
            refusal.volume, refusal.why
        ));
    }
    lines.info(format!(
        "cleaned up {} removed deployment{}",
        findings.leftovers.len(),
        plural(findings.leftovers.len())
    ));
    in_place_lines(&report.in_place, lines);
    lines.hint(in_place(findings.present));
}

fn plural(n: usize) -> &'static str {
    match n {
        1 => "",
        _ => "s",
    }
}
