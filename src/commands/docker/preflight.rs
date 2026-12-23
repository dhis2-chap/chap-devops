//! The port check `chap-devops up` runs before docker is let near the ports.

use super::{half_built, note};
use crate::cli::DownArgs;
use crate::commands::Ctx;
use crate::docker;
use crate::error::Result;
use crate::ports;
use crate::project::Project;
use std::io::{BufRead, IsTerminal, Write};

/// Refuse to start when a host port the stack publishes is already taken.
///
/// Docker would find the same conflict, several seconds in, and name a
/// container rather than a port; this says which port, who wanted it and how
/// to move it, before anything has started. A port that one of this project's
/// own running containers publishes now is ours, so it is skipped: `chap-devops up`
/// on a running deployment has to stay a no-op. A running service that the
/// recreate moves to another port is checked on that port.
///
/// Two services of this deployment on one port can never both start, whatever
/// runs on the machine, so that is refused first, in the words `init` and
/// `doctor` have for it.
///
/// When every taken port is published by another chap-devops deployment that runs,
/// that is almost always the one to put away, so `up` offers to: at a terminal
/// it asks, with `--replace` it does it without asking, and otherwise it
/// refuses and names both ways.
pub(crate) fn preflight(ctx: &Ctx, project: &Project, replace: bool) -> Result<()> {
    let claims = ports::claims(project);
    if claims.is_empty() {
        return Ok(());
    }
    let shared: Vec<String> = claims
        .iter()
        .filter_map(|claim| ports::shared_line(&claims, claim, &ports::is_busy))
        .collect();
    if !shared.is_empty() {
        return Err(anyhow::anyhow!(shared.join("\n")));
    }
    let own = ports::OwnPorts::of_project(project);
    let busy = ports::busy_claims(&claims, &own, &ports::is_busy);
    if busy.is_empty() {
        return Ok(());
    }
    // Who else publishes each port, and a free port above each one, found the
    // way `init` finds them: a port another deployment publishes is as good
    // as taken when suggesting one.
    let others = ports::other_deployments(&project.dir, &docker::compose_ls_json);
    // Only a deployment that runs holds a port; one that is stopped is not
    // named, and `--replace` does not stop it.
    let running_of: Vec<_> = others
        .iter()
        .map(
            |other| match busy.iter().any(|claim| other.holds(claim.port)) {
                true => Project::load(&other.dir)
                    .map(|p| docker::running_services(&p))
                    .unwrap_or_default(),
                false => Default::default(),
            },
        )
        .collect();
    let taken = |port: u16| ports::is_busy(port) || others.iter().any(|other| other.holds(port));
    let conflicts: Vec<ports::Conflict> = busy
        .into_iter()
        .map(|claim| ports::Conflict {
            suggestion: ports::first_free(claim.port.saturating_add(1), u16::MAX, &taken),
            holders: others
                .iter()
                .zip(&running_of)
                .filter(|(other, running)| other.holds_now(claim.port, running))
                .map(|(other, _)| other)
                .collect(),
            claim,
        })
        .collect();
    let message = ports::preflight_message(&conflicts);
    // Only when every conflict is another chap-devops deployment: a port some other
    // program holds is not chap-devops's to take away.
    if conflicts.iter().any(|conflict| conflict.holders.is_empty()) {
        return Err(anyhow::anyhow!(message));
    }
    let mut holders: Vec<&ports::Deployment> = Vec::new();
    for conflict in &conflicts {
        for held in &conflict.holders {
            if !holders.iter().any(|seen| seen.dir == held.dir) {
                holders.push(held);
            }
        }
    }
    let names = holders
        .iter()
        .map(|held| held.name())
        .collect::<Vec<_>>()
        .join(", ");
    if !replace {
        let interactive = !ctx.out.json && std::io::stdin().is_terminal();
        if !interactive {
            return Err(anyhow::anyhow!(
                "{message}\n  or run `chap-devops up --replace` to stop {names} first"
            ));
        }
        eprintln!("{message}");
        eprint!(
            "\n{names} {} using these ports. Stop {} and start this deployment instead? \
             Its data is kept. [y/N] ",
            if holders.len() == 1 { "is" } else { "are" },
            if holders.len() == 1 { "it" } else { "them" },
        );
        let _ = std::io::stderr().flush();
        let mut answer = String::new();
        std::io::stdin()
            .lock()
            .read_line(&mut answer)
            .map_err(|e| anyhow::anyhow!("reading the answer: {e}"))?;
        if !matches!(answer.trim(), "y" | "Y" | "yes" | "Yes") {
            return Err(anyhow::anyhow!("cancelled; nothing was started or stopped"));
        }
    }
    // The same as a `down` in each deployment: under its lock, and with a word
    // when it stops a DHIS2 that builds its database. Every one is asked and
    // locked before the first one stops, so a refusal stops nothing.
    let mut ready = Vec::new();
    for held in &holders {
        let (other, lock) = Project::find_locked(&held.dir)?;
        let args = DownArgs {
            volumes: false,
            yes: replace,
            extra: Vec::new(),
        };
        let running = docker::running_containers(&other).unwrap_or_default();
        let interrupted = half_built::before_down(ctx, &other, &args, &running)?;
        ready.push((held, other, lock, interrupted));
    }
    for (held, other, _lock, interrupted) in ready {
        note(
            ctx,
            &format!(
                "stopping {} ({}) to free its ports; `chap-devops -C {} up` starts it again",
                held.name(),
                held.dir.display(),
                held.dir.display()
            ),
        );
        docker::run_compose(&other, &["down".to_string()])?;
        if let Some(warning) = interrupted {
            crate::output::warn(&format!("{}: {warning}", held.name()));
        }
    }
    // What stopped them is what is asked again: a port something else took
    // in the meantime is the refusal it always was.
    let busy = ports::busy_claims(&claims, &own, &ports::is_busy);
    if !busy.is_empty() {
        let still: Vec<String> = busy.iter().map(|claim| claim.port.to_string()).collect();
        return Err(anyhow::anyhow!(
            "stopped {names}, and port {} is still in use; run `chap-devops up` again to see by what",
            still.join(", ")
        ));
    }
    Ok(())
}
