//! Ctrl-C at a known moment of a run: the stand-in presses it when a request
//! arrives, and the whole process group gets it, as from a terminal.

use super::*;
use std::os::unix::process::CommandExt;
use std::process::Stdio;
use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
pub(crate) struct CtrlC(Arc<Mutex<Option<u32>>>);

impl CtrlC {
    /// Send SIGINT to the group of the run, once.
    pub(crate) fn press(&self) {
        if let Some(group) = self.0.lock().expect("the lock").take() {
            std::process::Command::new("kill")
                .args(["-INT", "--", &format!("-{group}")])
                .status()
                .expect("kill runs");
        }
    }

    /// `chap-devops ARGS` in its own process group: the exit code, stdout and
    /// stderr.
    pub(crate) fn run(
        &self,
        sandbox: &Sandbox,
        cwd: &Path,
        args: &[&str],
    ) -> (Option<i32>, String, String) {
        self.run_with(sandbox, cwd, args, None)
    }

    /// [`CtrlC::run`] with the directory of a fake docker first in PATH.
    pub(crate) fn run_with(
        &self,
        sandbox: &Sandbox,
        cwd: &Path,
        args: &[&str],
        bin: Option<&Path>,
    ) -> (Option<i32>, String, String) {
        let mut cmd = std::process::Command::new(assert_cmd::cargo::cargo_bin("chap-devops"));
        cmd.env("CHAP_DEVOPS_CACHE_DIR", sandbox.cache.path())
            .env("CHAP_DEVOPS_DATA_DIR", sandbox.cache.path().join("data"))
            .env("CHAP_DEVOPS_NO_DOCKER_PROBE", "1")
            .current_dir(cwd)
            .arg("--offline")
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0);
        if let Some(bin) = bin {
            let path = std::env::var("PATH").unwrap_or_default();
            cmd.env("PATH", format!("{}:{path}", bin.display()));
        }
        // Held until the group is known, so a request cannot come first.
        let mut group = self.0.lock().expect("the lock");
        let child = cmd.spawn().expect("the command starts");
        *group = Some(child.id());
        drop(group);
        let out = child.wait_with_output().expect("the command ends");
        let text = |bytes| String::from_utf8(bytes).expect("text");
        (out.status.code(), text(out.stdout), text(out.stderr))
    }
}
