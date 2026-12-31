#![cfg(target_os = "linux")]

use airstrike_sandbox::{Invocation, Outcome, run};
use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    time::Duration,
};
use tempfile::TempDir;
use tokio::{sync::watch, time};

fn tempdir() -> std::io::Result<TempDir> {
    tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()
}

fn command(tests: &TempDir, program: &str, args: &[&str]) -> Invocation {
    Invocation::new(
        tests.path().into(),
        None,
        program.into(),
        args.iter().map(|arg| arg.to_string()).collect(),
        Duration::from_secs(20),
    )
}

async fn execute(spec: &Invocation) -> Outcome {
    let (_tx, rx) = watch::channel(false);
    run(spec, rx).await.unwrap()
}

#[test]
fn refuse_links_under_package_root() {
    let tests = tempdir().unwrap();
    let product = tempdir().unwrap();
    let mut spec = command(&tests, "pytest", &[]);
    spec.product_dir = Some(product.path().into());
    spec.validate().unwrap();
    fs::create_dir(product.path().join("bin")).unwrap();
    symlink(tests.path(), product.path().join("bin/link")).unwrap();
    assert!(spec.validate().is_err());
}

#[tokio::test]
#[ignore = "requires a GNU/Linux worker with Bubblewrap and pytest"]
async fn native_products_can_resolve_the_system_compiler_runtime() {
    use std::os::unix::fs::MetadataExt;
    let tests = tempdir().unwrap();
    fs::write(
        tests.path().join("test_runtime.py"),
        r#"
import ctypes
import os
from pathlib import Path

def test_runtime():
    assert not Path("/etc/ld.so.conf").exists()
    assert not Path("/etc/shadow").exists()
    cache = Path("/etc/ld.so.cache")
    if os.getenv("TEST_SYSTEM_INDEX"):
        assert cache.is_file()
    if cache.exists():
        assert os.statvfs(cache).f_flag & os.ST_RDONLY
    ctypes.CDLL("libgcc_s.so.1")
"#,
    )
    .unwrap();
    let mut spec = command(&tests, "pytest", &["-q", "test_runtime.py"]);
    if fs::symlink_metadata("/etc/ld.so.cache")
        .is_ok_and(|m| m.is_file() && m.uid() == 0 && m.mode() & 0o777 == 0o644)
    {
        spec.env.insert("TEST_SYSTEM_INDEX".into(), "1".into());
    }
    let result = execute(&spec).await;
    assert_eq!(result.code, Some(0), "{result:?}");
}

#[tokio::test]
#[ignore = "requires bubblewrap and the worker's pytest installation"]
async fn pytest_sees_only_assigned_files_and_its_own_loopback() {
    let tests = tempdir().unwrap();
    let source = tempdir().unwrap();
    let build = tempdir().unwrap();
    let resource = tempdir().unwrap();
    fs::write(source.path().join("input"), "original").unwrap();
    fs::write(build.path().join("binary"), "prototype").unwrap();
    fs::write(
        tests.path().join("test_fixture.py"),
        r#"
import grp, os, pwd, socket
from pathlib import Path
import pytest

def test_fixture():
    assert os.getuid() == os.getgid() == 1000
    assert os.environ["HOME"] == "/tmp/home"
    user = pwd.getpwuid(os.getuid())
    assert user.pw_name == os.environ["USER"] == "runner"
    assert user.pw_dir == os.environ["HOME"]
    assert grp.getgrgid(user.pw_gid).gr_name == "runner"
    assert [u.pw_name for u in pwd.getpwall()] == ["runner"]
    assert [g.gr_name for g in grp.getgrall()] == ["runner"]
    for file in ["/etc/passwd", "/etc/group"]:
        with pytest.raises(OSError):
            Path(file).open("a")
    assert Path.cwd() == Path("/work")
    assert not any(Path(p).exists() for p in ("/home", "/root", "/run", "/sys", "/usr/local"))
    assert "NVM_BIN" not in os.environ
    assert [i[1] for i in socket.if_nameindex()] == ["lo"]
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
    assert Path("selection").read_text() == "one"
    for variable, name, expected in [
        ("AIRSTRIKE_SOURCE", "input", "original"),
        ("AIRSTRIKE_PRODUCT", "binary", "prototype"),
    ]:
        path = Path(os.environ[variable]) / name
        assert path.read_text() == expected
        with pytest.raises(OSError):
            path.write_text("mutated")
    Path("disposable").write_text("scratch")
    (Path(os.environ["AIRSTRIKE_RESOURCE"]) / "shared" / "result").write_text("ok")
    out = Path(os.environ["AIRSTRIKE_OUTPUT"])
    (out / "invalid").symlink_to("/source/input")
    os.mkfifo(out / "pipe")
    (out / "notes").write_text("diagnostic secret=example")
    print("private-literal")
"#,
    )
    .unwrap();
    let mut spec = command(&tests, "pytest", &["-s", "--junitxml=/output/junit.xml"]);
    spec.source_dir = Some(source.path().into());
    spec.product_dir = Some(build.path().into());
    spec.resources
        .insert("shared".into(), resource.path().into());
    spec.inputs.insert("selection".into(), "one".into());
    spec.outputs = vec![
        "junit.xml".into(),
        "notes".into(),
        "invalid".into(),
        "pipe".into(),
        "optional".into(),
    ];
    spec.redact.push("private-literal".into());
    let result = execute(&spec).await;
    assert_eq!(result.code, Some(0), "{result:?}");
    assert_eq!(
        result.issues,
        [
            "invalid: expected a regular file",
            "pipe: expected a regular file"
        ]
    );
    assert!(result.cleanup_error.is_none());
    assert!(result.files["junit.xml"].contains("test_fixture"));
    assert_eq!(result.files.len(), 2);
    assert!(!result.files["notes"].contains("example"));
    assert!(!result.stdout.contains("private-literal"));
    assert!(!tests.path().join("disposable").exists());
    assert!(!tests.path().join("selection").exists());
    assert_eq!(
        fs::read_to_string(resource.path().join("result")).unwrap(),
        "ok"
    );
}

#[tokio::test]
#[ignore = "requires bubblewrap and the worker's pytest installation"]
async fn keep_the_prefix_while_draining_both_pipes_and_mark_truncation() {
    let tests = tempdir().unwrap();
    fs::write(
        tests.path().join("test_output.py"),
        r#"
import sys
from pathlib import Path
def test_output():
    Path("/output/large").write_text("c" * 8192)
    print("a" * 655360)
    print("b" * 655360, file=sys.stderr)
    assert False
"#,
    )
    .unwrap();
    let mut spec = command(&tests, "pytest", &["-s", "-q"]);
    spec.max_bytes = 128;
    spec.outputs.push("large".into());
    let result = execute(&spec).await;
    assert_eq!(result.code, Some(1), "{result:?}");
    assert!(result.truncated);
    assert_eq!(result.stdout.len(), 128);
    assert_eq!(result.stderr.len(), 128);
    assert_eq!(result.files["large"], "c".repeat(128));
}

#[tokio::test]
#[ignore = "requires bubblewrap and the worker's pytest installation"]
async fn deadlines_preserve_partial_evidence_and_stop_detached_children() {
    let tests = tempdir().unwrap();
    let resource = tempdir().unwrap();
    fs::write(
        tests.path().join("test_slow.py"),
        r#"
from pathlib import Path
import subprocess, sys, time
def test_slow():
    subprocess.Popen([sys.executable, "-c", """
from pathlib import Path
import time
Path("/resource/shared/ready").touch()
while True:
    Path("/resource/shared/ticks").write_text(str(time.time_ns()))
    time.sleep(.01)
"""], start_new_session=True)
    Path("/output/first").write_text("failure")
    time.sleep(30)
"#,
    )
    .unwrap();
    let mut spec = command(&tests, "pytest", &["-s"]);
    spec.timeout = Duration::from_secs(2);
    spec.outputs.push("first".into());
    spec.resources
        .insert("shared".into(), resource.path().into());
    let result = time::timeout(Duration::from_secs(6), execute(&spec))
        .await
        .unwrap();
    assert!(result.timed_out && !result.cancelled, "{result:?}");
    assert_eq!(result.files["first"], "failure");
    let ticks = resource.path().join("ticks");
    let last = fs::read(&ticks).unwrap();
    time::sleep(Duration::from_millis(100)).await;
    assert_eq!(fs::read(ticks).unwrap(), last);
}

#[tokio::test]
#[ignore = "requires bubblewrap and the worker's pytest installation"]
async fn live_cancellation_or_loss_of_coordinator_stops_the_runner() {
    let tests = tempdir().unwrap();
    fs::write(
        tests.path().join("test_slow.py"),
        r#"
from pathlib import Path
import time
def test_slow():
    Path("/resource/shared/ready").touch()
    time.sleep(30)
"#,
    )
    .unwrap();
    for close in [false, true] {
        let resource = tempdir().unwrap();
        let mut spec = command(&tests, "pytest", &[]);
        spec.resources
            .insert("shared".into(), resource.path().into());
        let (tx, rx) = watch::channel(false);
        let task = tokio::spawn(async move { run(&spec, rx).await.unwrap() });
        time::timeout(Duration::from_secs(6), async {
            while !resource.path().join("ready").exists() {
                time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        if close {
            drop(tx);
        } else {
            tx.send(true).unwrap();
        }
        let result = time::timeout(Duration::from_secs(3), task)
            .await
            .unwrap()
            .unwrap();
        assert!(result.cancelled && !result.timed_out, "{result:?}");
    }
}

#[tokio::test]
#[ignore = "requires bubblewrap and Cargo with a native linker"]
async fn cargo_can_compile_offline_without_writing_to_the_test_snapshot() {
    let tests = tempdir().unwrap();
    fs::write(
        tests.path().join("Cargo.toml"),
        "[package]\nname='demo'\nversion='1.0.0'\nedition='2021'\n[lib]\npath='lib.rs'",
    )
    .unwrap();
    fs::write(
        tests.path().join("lib.rs"),
        "#[test] fn sum() { assert_eq!(2+2,4); }",
    )
    .unwrap();
    let result = execute(&command(&tests, "cargo", &["test", "--lib"])).await;
    assert_eq!(result.code, Some(0), "{result:?}");
    assert!(result.stdout.contains("test sum ... ok"));
    assert!(!tests.path().join("target").exists());
}

#[tokio::test]
#[ignore = "requires bubblewrap and Playwright Test"]
async fn playwright_test_finds_its_read_only_module() {
    let tests = tempdir().unwrap();
    fs::write(tests.path().join("demo.spec.js"), "const { test, expect } = require('@playwright/test'); test('sum', () => expect(2+2).toBe(4));").unwrap();
    let result = execute(&command(
        &tests,
        "playwright",
        &["test", "--workers=1", "--reporter=json"],
    ))
    .await;
    assert_eq!(result.code, Some(0), "{result:?}");
    assert!(result.stdout.contains("sum"));
    assert!(!tests.path().join("test-results").exists());
}

#[tokio::test]
#[ignore = "requires bubblewrap, Playwright Test and /usr/bin/chromium"]
async fn playwright_drives_a_private_browser() {
    let tests = tempdir().unwrap();
    fs::write(
        tests.path().join("page.spec.js"),
        r#"
const {test, expect} = require('@playwright/test');
test.use({launchOptions: {executablePath: '/usr/bin/chromium'}});
test('render', async ({page}) => {
    await page.setContent('<h1>Isolated</h1>');
    await expect(page.getByRole('heading')).toHaveText('Isolated');
});
"#,
    )
    .unwrap();
    let result = execute(&command(
        &tests,
        "playwright",
        &["test", "--workers=1", "--reporter=list"],
    ))
    .await;
    assert_eq!(result.code, Some(0), "{result:?}");
    assert!(result.stdout.contains("1 passed"));
}

#[tokio::test]
#[ignore = "requires bubblewrap, Playwright Test and /usr/bin/chromium"]
async fn an_opted_in_browser_failure_can_return_one_requested_image() {
    let tests = tempdir().unwrap();
    fs::write(
        tests.path().join("failure.spec.js"),
        r#"
const {test, expect} = require('@playwright/test');
test.use({launchOptions: {executablePath: '/usr/bin/chromium'}});
test.afterEach(async ({page}, info) => {
    if (info.status === 'failed') {
        const body = await page.screenshot({path: '/output/screenshot-1-1.png'});
        await info.attach('inline image', {body, contentType: 'image/png'});
    }
});
test('failure', async ({page}) => {
    await page.setContent('<h1>Observed</h1>');
    expect(await page.textContent('h1')).toBe('Expected');
});
"#,
    )
    .unwrap();
    let mut job = command(
        &tests,
        "playwright",
        &[
            "test",
            "--workers=1",
            "--test-list",
            "airstrike-list.txt",
            "--reporter=json",
        ],
    );
    job.inputs.insert(
        "airstrike-list.txt".into(),
        "[] › failure.spec.js › failure".into(),
    );
    job.env
        .insert("TEST_CAPTURE_SCREENSHOTS".into(), "1".into());
    job.outputs.push("screenshot-1-1.png".into());
    let result = execute(&job).await;
    assert_eq!(result.code, Some(1));
    assert!(result.issues.is_empty(), "{:?}", result.issues);
    assert!(!result.stdout.contains("iVBORw0KGgo"));
    assert!(result.stdout.contains("[redacted]"));
    let png =
        airstrike_sandbox::decode_screenshot(&result.files["screenshot-1-1.png"], job.max_bytes)
            .unwrap();
    assert!(png.starts_with(b"\x89PNG"));
    assert!(!tests.path().join("screenshot-1-1.png").exists());
}

#[tokio::test]
#[ignore = "requires bubblewrap and a worker's offline crates.io copy of anyhow"]
async fn cargo_resolves_an_offline_public_dependency() {
    let tests = tempdir().unwrap();
    fs::write(
        tests.path().join("Cargo.toml"),
        "[package]\nname='demo'\nversion='1.0.0'\nedition='2021'\n[lib]\npath='lib.rs'\n[dependencies]\nanyhow='1'\n",
    ).unwrap();
    fs::write(tests.path().join("lib.rs"), "").unwrap();
    let result = execute(&command(
        &tests,
        "cargo",
        &["metadata", "--offline", "--format-version=1"],
    ))
    .await;
    assert_eq!(result.code, Some(0), "{result:?}");
    assert!(
        result
            .stdout
            .contains("/tmp/cargo/registry/src/index.crates.io-")
    );
    assert!(!tests.path().join("Cargo.lock").exists());
}

#[tokio::test]
#[ignore = "requires bubblewrap and the worker's pytest installation"]
async fn runner_exit_and_task_abort_release_a_detached_childs_lock() {
    let tests = tempdir().unwrap();
    fs::write(
        tests.path().join("test_child.py"),
        r#"
from pathlib import Path
import os, subprocess, sys, time
def test_child():
    subprocess.Popen([sys.executable, "-c", """
import fcntl, time
from pathlib import Path
with open("/resource/shared/lock", "w") as lock:
    fcntl.flock(lock, fcntl.LOCK_EX)
    Path("/resource/shared/ready").touch()
    time.sleep(15)
"""], start_new_session=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    while not Path("/resource/shared/ready").exists():
        time.sleep(.01)
    if os.environ["TEST_MODE"] == "abort":
        time.sleep(15)
"#,
    )
    .unwrap();
    for mode in ["exit", "abort"] {
        let resource = tempdir().unwrap();
        let mut spec = command(&tests, "pytest", &[]);
        spec.resources
            .insert("shared".into(), resource.path().into());
        spec.env.insert("TEST_MODE".into(), mode.into());
        let (_tx, rx) = watch::channel(false);
        let task = tokio::spawn(async move { run(&spec, rx).await.unwrap() });
        time::timeout(Duration::from_secs(6), async {
            while !resource.path().join("ready").exists() {
                time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        let lock = fs::File::open(resource.path().join("lock")).unwrap();
        if mode == "abort" {
            assert!(lock.try_lock().is_err());
            task.abort();
            assert!(task.await.unwrap_err().is_cancelled());
        } else {
            let result = time::timeout(Duration::from_secs(3), task)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(result.code, Some(0), "{result:?}");
        }
        time::timeout(Duration::from_secs(3), async {
            while lock.try_lock().is_err() {
                time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
    }
}
