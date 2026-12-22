//! `chap-devops models dev`: a model from its checkout, with a stand-in `uv`.
//! Unix only: the stand-in is a shell script.

#![cfg(unix)]

use crate::common::*;
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const PORT: u16 = 18796;

/// A checkout with a chapkit app, next to the deployment.
fn model(sandbox: &Sandbox) -> PathBuf {
    let dir = sandbox.home.path().join("model");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.py"), "import chapkit\napp = chapkit.x()\n").unwrap();
    dir
}

/// A `uv` whose install step ends with `install_exit`, and whose model writes
/// its environment to `uv.env` and runs until there is a file `stop`.
fn fake_uv(sandbox: &Sandbox, install_exit: i32) -> PathBuf {
    let bin = sandbox.home.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let uv = bin.join("uv");
    let at = sandbox.home.path().display();
    std::fs::write(
        &uv,
        format!(
            "#!/bin/sh\n\
             [ \"$2\" = python ] && exit {install_exit}\n\
             echo \"$*\" > '{at}/uv.args'\n\
             env > '{at}/uv.tmp' && mv '{at}/uv.tmp' '{at}/uv.env'\n\
             while [ ! -f '{at}/stop' ]; do sleep 0.1; done\n"
        ),
    )
    .unwrap();
    std::fs::set_permissions(&uv, std::fs::Permissions::from_mode(0o755)).unwrap();
    bin
}

fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let started = Instant::now();
    while !done() {
        assert!(started.elapsed() < Duration::from_secs(30), "no {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Answer `/api/v1/info` on `PORT`, as the model does once it is up.
fn answer_as_the_model() {
    let listener = std::net::TcpListener::bind(("127.0.0.1", PORT)).expect("the port of the model");
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let _ = stream.read(&mut [0; 2048]);
            let body = format!(r#"{{"id":"{HOST_RUN_MODEL}","version":"1.0.1"}}"#);
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
                 Connection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
}

fn deployment(sandbox: &Sandbox, chap_core: u16) -> PathBuf {
    let port = chap_core.to_string();
    sandbox
        .init(&["--models", "none", "--api-port", &port, "--api-token"])
        .assert()
        .success();
    sandbox.project()
}

#[test]
fn models_dev_registers_the_model_and_makes_its_configured_model() {
    let sandbox = Sandbox::new();
    let chap_core = host_model_chap_core_server(&format!("http://host.docker.internal:{PORT}"));
    let dir = deployment(&sandbox, chap_core);
    model(&sandbox);
    let bin = fake_uv(&sandbox, 0);
    let home = sandbox.home.path().to_path_buf();

    let run = std::thread::scope(|scope| {
        let run = scope.spawn(|| {
            chap_with_docker(
                &sandbox,
                &dir,
                &bin,
                &[
                    "--json",
                    "models",
                    "dev",
                    "../model",
                    "--port",
                    &PORT.to_string(),
                ],
            )
            .timeout(Duration::from_secs(60))
            .output()
            .expect("the run")
        });
        wait_for("model", || home.join("uv.env").is_file());
        answer_as_the_model();
        let api = format!("http://127.0.0.1:{chap_core}/v1/crud/configured-models");
        wait_for("configured model", || {
            let mut stream = std::net::TcpStream::connect(("127.0.0.1", chap_core)).unwrap();
            let _ = write!(
                stream,
                "GET /v1/crud/configured-models HTTP/1.1\r\nHost: {api}\r\nConnection: close\r\n\r\n"
            );
            let mut answer = String::new();
            let _ = stream.read_to_string(&mut answer);
            answer.contains(HOST_RUN_MODEL)
        });
        // The report of the step comes right after the post.
        std::thread::sleep(Duration::from_millis(500));
        std::fs::write(home.join("stop"), "").unwrap();
        run.join().unwrap()
    });

    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(run.status.success(), "{stderr}");
    assert!(
        stderr.contains("my-host-model 1.0.1 is ready in chap-core"),
        "{stderr}"
    );
    // The checkout is no git repository.
    assert!(
        stderr.contains("not a git checkout with a commit"),
        "{stderr}"
    );
    let report: serde_json::Value = serde_json::from_slice(&run.stdout).expect("only JSON");
    assert_eq!(report["service_id"], HOST_RUN_MODEL);
    assert_eq!(report["registered"], true);

    let args = read(&home.join("uv.args"));
    assert_eq!(
        args.trim(),
        format!("run uvicorn main:app --host 0.0.0.0 --port {PORT}")
    );
    let env = read(&home.join("uv.env"));
    for line in [
        format!("SERVICEKIT_ORCHESTRATOR_URL=http://localhost:{chap_core}/v2/services/$register"),
        "SERVICEKIT_HOST=host.docker.internal".to_string(),
        format!("SERVICEKIT_PORT={PORT}"),
    ] {
        assert!(env.lines().any(|l| l == line), "{line} is not in\n{env}");
    }
    let key = read(&dir.join(".env"))
        .lines()
        .find(|line| line.starts_with("SERVICEKIT_REGISTRATION_KEY="))
        .expect("a key")
        .to_string();
    assert!(env.lines().any(|l| l == key), "the key is not passed on");
    assert!(!stderr.contains(key.split_once('=').unwrap().1));
}

fn refused(sandbox: &Sandbox, dir: &Path, bin: &Path, args: &[&str], message: &str) {
    chap_with_docker(sandbox, dir, bin, args)
        .assert()
        .failure()
        .stderr(predicates::str::contains(message));
}

#[test]
fn models_dev_says_what_to_do_when_it_cannot_start() {
    let sandbox = Sandbox::new();
    let dir = deployment(&sandbox, fresh_chap_core_server());
    model(&sandbox);
    let bin = fake_uv(&sandbox, 1);
    let dev = ["models", "dev", "../model"];
    refused(&sandbox, &dir, &bin, &dev, "UV_PYTHON=3.13");
    refused(
        &sandbox,
        &dir,
        &bin,
        &["models", "dev", "../x"],
        "does not exist",
    );
    let taken = std::net::TcpListener::bind(("0.0.0.0", 0)).unwrap();
    let port = taken.local_addr().unwrap().port().to_string();
    refused(
        &sandbox,
        &dir,
        &bin,
        &["models", "dev", "../model", "--port", &port],
        "is already in use on this machine",
    );

    // Only the directory of the binary itself is on PATH, so no `uv`.
    chap_in(&sandbox, &dir, &dev)
        .env("PATH", sandbox.home.path())
        .assert()
        .failure()
        .stderr(predicates::str::contains("`uv` was not found on PATH"));

    let quiet = Sandbox::new();
    let dir = deployment(&quiet, 18795);
    model(&quiet);
    refused(
        &quiet,
        &dir,
        &bin,
        &dev,
        "run `chap-devops up --wait` first",
    );
}

/// chap-core records the last commit, so scores of other code need a warning.
#[test]
fn models_dev_warns_about_changes_that_are_not_committed() {
    let sandbox = Sandbox::new();
    let dir = deployment(&sandbox, fresh_chap_core_server());
    let model = model(&sandbox);
    let git = |args: &[&str]| {
        let done = std::process::Command::new("git")
            .arg("-C")
            .arg(&model)
            .args(["-c", "user.name=t", "-c", "user.email=t@example.org"])
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .output()
            .expect("git");
        assert!(done.status.success(), "{done:?}");
    };
    git(&["init", "-q"]);
    git(&["add", "."]);
    git(&["commit", "-qm", "first"]);
    // The install fails, so the run ends right after the warnings.
    let bin = fake_uv(&sandbox, 1);
    let stderr = || {
        let out = chap_with_docker(&sandbox, &dir, &bin, &["models", "dev", "../model"])
            .output()
            .unwrap();
        String::from_utf8(out.stderr).unwrap()
    };
    let clean = stderr();
    assert!(!clean.contains("not committed"), "{clean}");
    std::fs::write(model.join("predict.py"), "").unwrap();
    let dirty = stderr();
    assert!(
        dirty.contains("changes that are not committed") && dirty.contains("raise `version`"),
        "{dirty}"
    );
}
