use super::{Invocation, Outcome, capture};
use anyhow::{Context, Result, ensure};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Stdio,
};
use tempfile::TempDir;
use tokio::{process::Command, sync::watch, time};

/// Run one invocation in a new Linux PID, mount, user and network namespace.
/// Sending true or dropping the last sender requests cancellation. Dropping
/// the future also terminates the supervisor. There is no unsandboxed fallback.
pub async fn run(spec: &Invocation, mut cancel: watch::Receiver<bool>) -> Result<Outcome> {
    ensure!(
        cfg!(target_os = "linux"),
        "this worker needs Linux isolation"
    );
    spec.validate()?;
    if *cancel.borrow() || cancel.has_changed().is_err() {
        return Ok(Outcome {
            cancelled: true,
            ..Outcome::default()
        });
    }
    let mut builder = tempfile::Builder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(fs::Permissions::from_mode(0o700));
    }
    let scratch = builder.prefix("airstrike-").tempdir()?;
    let output = scratch.path().join("out");
    fs::create_dir(&output)?;
    let mut command = isolate(spec, &scratch, &output)?;
    let deadline = time::sleep(spec.timeout);
    let mut child = command.spawn().context("cannot start isolated runner")?;
    let stdout = child.stdout.take().context("missing stdout pipe")?;
    let stderr = child.stderr.take().context("missing stderr pipe")?;
    let mut outcome = Outcome::default();
    let wait = async {
        tokio::select! {
            biased;
            status = child.wait() => return status,
            _ = cancel.wait_for(|stop| *stop) => outcome.cancelled = true,
            _ = deadline => outcome.timed_out = true,
        }
        // Reap the supervisor before inspecting evidence or releasing resources.
        // Its death ends PID 1 in the private namespace, including detached jobs.
        child.start_kill()?;
        child.wait().await
    };
    let (status, stdout, stderr) = tokio::join!(
        wait,
        capture::read(stdout, spec),
        capture::read(stderr, spec)
    );
    outcome.stdout = outcome.record("stdout", stdout);
    outcome.stderr = outcome.record("stderr", stderr);
    match status {
        Ok(status) => {
            outcome.code = status.code();
            outcome.collect(&output, spec).await;
            if scratch.close().is_err() {
                outcome.cleanup_error = Some("cannot remove private runner workspace".into());
            }
        }
        Err(_) => outcome.cleanup_error = Some("cannot confirm runner exit".into()),
    }
    Ok(outcome)
}

fn isolate(spec: &Invocation, scratch: &TempDir, output: &Path) -> Result<Command> {
    let mut cmd = Command::new("/usr/bin/prlimit");
    cmd.current_dir("/")
        .env_clear()
        .kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .args([
            "--core=0",
            "--nofile=1024",
            "--fsize=536870912",
            "--",
            "/usr/bin/bwrap",
        ])
        .args([
            "--unshare-all",
            "--unshare-user",
            "--disable-userns",
            "--die-with-parent",
            "--new-session",
            "--clearenv",
            "--cap-drop",
            "ALL",
            "--uid",
            "1000",
            "--gid",
            "1000",
            "--hostname",
            "airstrike",
        ])
        .args([
            "--ro-bind",
            "/usr",
            "/usr",
            "--symlink",
            "usr/bin",
            "/bin",
            "--symlink",
            "usr/lib",
            "/lib",
            "--symlink",
            "usr/lib64",
            "/lib64",
            "--proc",
            "/proc",
            "--remount-ro",
            "/proc",
            "--dev",
            "/dev",
            "--size",
            "536870912",
            "--tmpfs",
            "/tmp",
            "--dir",
            "/tmp/home",
            "--dir",
            "/resource",
            "--ro-bind-try",
            "/etc/fonts",
            "/etc/fonts",
        ])
        .arg("--overlay-src")
        .arg(&spec.test_dir)
        .args(["--tmp-overlay", "/work"])
        .arg("--bind")
        .arg(output)
        .arg("/output")
        .arg("--chdir")
        .arg(Path::new("/work").join(&spec.cwd));

    if let Some(source) = &spec.source_dir {
        cmd.arg("--ro-bind").arg(source).arg("/source").args([
            "--setenv",
            "AIRSTRIKE_SOURCE",
            "/source",
        ]);
    }
    if let Some(product) = &spec.product_dir {
        cmd.arg("--ro-bind").arg(product).arg("/product").args([
            "--setenv",
            "AIRSTRIKE_PRODUCT",
            "/product",
        ]);
    }
    for (id, dir) in &spec.resources {
        cmd.arg("--bind").arg(dir).arg(format!("/resource/{id}"));
    }
    for (name, text) in &spec.inputs {
        let file = scratch.path().join(format!("input-{name}"));
        fs::write(&file, text)?;
        cmd.arg("--ro-bind").arg(file).arg(format!("/work/{name}"));
    }

    for (key, value) in [
        ("HOME", "/tmp/home"),
        ("USER", "runner"),
        ("LANG", "C.UTF-8"),
        (
            "PATH",
            "/tools/python/bin:/tools/rust/bin:/tools/node/bin:/usr/bin:/bin",
        ),
        ("AIRSTRIKE_OUTPUT", "/output"),
        ("AIRSTRIKE_RESOURCE", "/resource"),
        ("PYTHONNOUSERSITE", "1"),
        ("PYTEST_DISABLE_PLUGIN_AUTOLOAD", "1"),
        ("CARGO_NET_OFFLINE", "true"),
        ("CARGO_HOME", "/tmp/cargo"),
        ("NODE_PATH", "/tools/node_modules"),
        ("NPM_CONFIG_OFFLINE", "true"),
    ] {
        cmd.args(["--setenv", key, value]);
    }
    for (key, value) in &spec.env {
        cmd.args(["--setenv", key, value]);
    }
    let entrypoint = tools(&mut cmd, &spec.program)?;
    cmd.args(["--remount-ro", "/", "--"])
        .args(entrypoint)
        .args(&spec.args);
    Ok(cmd)
}

fn bind_tool(cmd: &mut Command, source: PathBuf, destination: &str) -> Result<()> {
    ensure!(
        source.canonicalize()? == source,
        "a tool mount contains a link"
    );
    cmd.arg("--ro-bind").arg(source).arg(destination);
    Ok(())
}

// Keep Cargo's writable state ephemeral. Only a separately provisioned public
// index and the matching archive cache are eligible for read-only mounts.
fn public_registry(cmd: &mut Command, registry: &Path) -> Result<()> {
    let index = registry.join("index");
    if !index.try_exists()? {
        return Ok(());
    }
    ensure!(
        index.canonicalize()? == index,
        "registry path contains a link"
    );
    for entry in fs::read_dir(index)? {
        let name = entry?.file_name();
        let Some(name) = name.to_str() else { continue };
        if !name
            .strip_prefix("index.crates.io-")
            .is_some_and(|id| id.len() == 16 && id.bytes().all(|c| c.is_ascii_hexdigit()))
        {
            continue;
        }
        for category in ["index", "cache"] {
            let source = registry.join(category).join(name);
            if source.is_dir() {
                bind_tool(
                    cmd,
                    source,
                    &format!("/tmp/cargo/registry/{category}/{name}"),
                )?;
            }
        }
    }
    Ok(())
}

// The worker selects tool locations. No test profile can add host mounts.
fn tools(cmd: &mut Command, program: &str) -> Result<Vec<&'static str>> {
    let home = env::home_dir().context("worker home unavailable")?;
    let install = home.join(".local/share/airstrike/tools");
    let python = install.join("bin/pytest").is_file();
    if python {
        bind_tool(cmd, install.join("lib"), "/tools/python/lib")?;
        bind_tool(cmd, install.join("pyvenv.cfg"), "/tools/python/pyvenv.cfg")?;
        cmd.args([
            "--symlink",
            "/usr/bin/python3",
            "/tools/python/bin/python3",
            "--symlink",
            "python3",
            "/tools/python/bin/python",
        ]);
    }

    let rust = home
        .join(".rustup/toolchains")
        .join(format!("stable-{}-unknown-linux-gnu", env::consts::ARCH));
    let cargo = rust.join("bin/cargo").is_file();
    if cargo {
        bind_tool(cmd, rust.join("bin"), "/tools/rust/bin")?;
        bind_tool(cmd, rust.join("lib"), "/tools/rust/lib")?;
    }
    public_registry(cmd, &install.join("cargo/registry"))?;

    let modules = install.join("node_modules");
    let playwright = modules.join(".bin/playwright").is_file();
    if playwright {
        bind_tool(cmd, modules, "/tools/node_modules")?;
    }
    if let Some(bin) = env::var_os("NVM_BIN").map(PathBuf::from)
        && bin.starts_with(home.join(".nvm/versions/node"))
        && bin.join("node").is_file()
    {
        bind_tool(cmd, bin.join("node"), "/tools/node/bin/node")?;
    }

    Ok(match program {
        "pytest" if python => vec!["/tools/python/bin/python3", "-m", "pytest"],
        "cargo" if cargo => vec!["/tools/rust/bin/cargo"],
        "playwright" if playwright => vec!["/tools/node_modules/.bin/playwright"],
        "pytest" => vec!["/usr/bin/pytest"],
        "cargo" => vec!["/usr/bin/cargo"],
        "playwright" => vec!["/usr/bin/playwright"],
        _ => anyhow::bail!("unsupported native runner"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_registries_and_other_cargo_files_are_unavailable() {
        let dir = tempfile::tempdir().unwrap();
        let public = "index.crates.io-1234567890abcdef";
        for branch in ["index", "cache", "src"] {
            for name in [public, "index.crates.io-wrong", "private"] {
                fs::create_dir_all(dir.path().join(branch).join(name)).unwrap();
            }
        }
        let mut command = Command::new("bwrap");
        public_registry(&mut command, dir.path()).unwrap();
        let args = command.as_std().get_args().collect::<Vec<_>>();
        assert_eq!(args.len(), 6);
        assert_eq!(args[2], Path::new("/tmp/cargo/registry/index").join(public));
        assert_eq!(args[5], Path::new("/tmp/cargo/registry/cache").join(public));
    }
}
