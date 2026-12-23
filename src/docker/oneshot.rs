//! One container that is not part of any deployment: `chap-devops chap` runs the
//! chap CLI in one, and asks docker a few questions before it does.

use super::{docker_capture, docker_run_capture, exit_code, image_ids, spawn_error, trace_command};
use crate::error::Result;
use crate::interrupt;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// The path of the docker socket, on the host and in a container.
///
/// Docker Desktop, Colima and OrbStack all answer a bind mount of this path
/// with their own socket, so it is the one path that works on every machine.
pub const DOCKER_SOCKET: &str = "/var/run/docker.sock";

/// Run `docker <args>` with this process's stdin, stdout and stderr, and give
/// back the exit code.
///
/// The Docker CLI's own hints ("What's next: ...") are turned off: the output
/// is the program's in the container, and chap-devops says what comes next itself.
pub fn run_plain(args: &[String]) -> Result<i32> {
    trace_command(args);
    let status = Command::new("docker")
        .args(args)
        .env("DOCKER_CLI_HINTS", "false")
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .status()
        .map_err(|e| spawn_error(&e))?;
    Ok(exit_code(status))
}

/// The options of `docker run` under `--offline`: it fails on an image that
/// this docker does not have, and does not pull it.
pub const NEVER_PULL: [&str; 2] = ["--pull", "never"];

/// How long to wait between two checks of a running container.
const POLL: Duration = Duration::from_millis(100);

/// [`run_plain`] for the container `name`, which also stops it when
/// chap-devops is asked to stop.
pub fn run_stoppable(args: &[String], name: &str) -> Result<i32> {
    trace_command(args);
    let mut child = Command::new("docker")
        .args(args)
        .env("DOCKER_CLI_HINTS", "false")
        .spawn()
        .map_err(|e| spawn_error(&e))?;
    wait_or_stop(&mut child, name, &mut || Duration::MAX)
}

/// Wait for the `docker run` of the container `name` to end, and give back its
/// exit code. `look` runs while it does, and says how long to wait until its
/// next run.
///
/// A Ctrl-C in a terminal reaches `docker run` too, but a signal sent to
/// chap-devops alone (`kill`, a process manager) does not. So on a request to
/// stop, chap-devops stops the container itself: again and again, because the
/// container may not be there yet at the first time.
pub fn wait_or_stop(
    child: &mut Child,
    name: &str,
    look: &mut dyn FnMut() -> Duration,
) -> Result<i32> {
    let mut looked: Option<(Instant, Duration)> = None;
    loop {
        if let Some(status) = child
            .try_wait()
            .map_err(|e| anyhow::anyhow!("waiting for docker: {e}"))?
        {
            return Ok(exit_code(status));
        }
        if interrupt::requested() {
            stop_container(name);
        } else if looked.is_none_or(|(at, wait)| at.elapsed() >= wait) {
            let wait = look();
            looked = Some((Instant::now(), wait));
        }
        std::thread::sleep(POLL);
    }
}

/// `docker stop <name>`, best-effort and silent: the program gets SIGTERM, and
/// `--rm` removes the container.
fn stop_container(name: &str) {
    crate::output::verbose(&format!("$ docker stop {name}"));
    let _ = Command::new("docker")
        .args(["stop", name])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// Whether this docker has `reference` already, so a run does not pull it.
pub fn image_is_local(reference: &str) -> bool {
    !image_ids(&[reference.to_string()]).is_empty()
}

/// The tags of `repository` that this docker has, as `docker image ls` lists
/// them. Empty when docker could not be asked.
pub fn local_tags(repository: &str) -> Vec<String> {
    let args = ["image", "ls", repository, "--format", "{{.Tag}}"].map(str::to_string);
    docker_capture(&args)
        .map(|text| parse_tags(&text))
        .unwrap_or_default()
}

/// The tags in `docker image ls --format {{.Tag}}` output, without `<none>`.
pub fn parse_tags(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|tag| !tag.is_empty() && *tag != "<none>")
        .map(str::to_string)
        .collect()
}

/// The group that owns the docker socket, as a container sees it.
///
/// The host's own answer can differ: Docker Desktop's socket is
/// `root:root` inside its VM whatever it is on the Mac. So the question goes
/// to a container that mounts the socket, the way the real run will.
pub fn socket_gid(probe_image: &str, offline: bool) -> Option<u32> {
    let mount = format!("{DOCKER_SOCKET}:{DOCKER_SOCKET}");
    let mut args = vec!["run", "--rm", "-v", &mount];
    if offline {
        args.extend(NEVER_PULL);
    }
    args.extend([probe_image, "stat", "-c", "%g", DOCKER_SOCKET]);
    let args: Vec<String> = args.into_iter().map(str::to_string).collect();
    docker_run_capture(&args)?.trim().parse().ok()
}

/// Whether a chapkit service answers `<url>/api/v1/info`, asked from a
/// container of `image` on `network`: a service name such as
/// `http://chapkit-ewars-model:8000` means something only there. The image has
/// to be on this machine: a pull here has no progress to show.
pub fn chapkit_answers(image: &str, network: Option<&str>, url: &str) -> bool {
    let mut args: Vec<String> = ["run", "--rm", "--platform", crate::compose::AMD64_PLATFORM]
        .into_iter()
        .chain(NEVER_PULL)
        .map(str::to_string)
        .collect();
    if let Some(network) = network {
        args.push("--network".to_string());
        args.push(network.to_string());
    }
    // The same host name as the run of chap, so the probe reaches what chap
    // reaches.
    args.push("--add-host".to_string());
    args.push(format!("{}:host-gateway", crate::components::HOST_GATEWAY));
    args.extend(
        [
            "--entrypoint",
            "curl",
            image,
            "-fsS",
            "-o",
            "/dev/null",
            "-m",
            "5",
        ]
        .map(str::to_string),
    );
    args.push(format!("{}/api/v1/info", url.trim_end_matches('/')));
    docker_run_capture(&args).is_some()
}

#[cfg(test)]
mod tests;
