//! Disposable Linux namespaces for script steps and untrusted named commands.
//! Only the supervisor sees bubblewrap's status descriptor. An incomplete
//! startup must never count as the product declining a request.

use crate::CommandSpec;
use anyhow::Result;
use tokio::process::Command;

#[cfg(not(target_os = "linux"))]
pub(crate) fn available() -> bool {
    false
}

#[cfg(not(target_os = "linux"))]
pub(crate) struct Sandbox;

#[cfg(not(target_os = "linux"))]
impl Sandbox {
    pub(crate) fn verify(self, _: i32) -> bool {
        false
    }
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn prepare(_: Option<&CommandSpec>, _: u64) -> Result<(Command, Sandbox)> {
    anyhow::bail!("This worker does not provide Linux namespaces")
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn prepare_files(
    spec: Option<&CommandSpec>,
    timeout_ms: u64,
    _: &std::path::Path,
) -> Result<(Command, Sandbox)> {
    prepare(spec, timeout_ms)
}

#[cfg(target_os = "linux")]
pub(crate) use linux::{Sandbox, available, prepare, prepare_files};

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use crate::{MAX_INPUT_BYTES, process::executable};
    use anyhow::ensure;
    use std::{
        ffi::CStr,
        fs::{self, File, OpenOptions},
        io::{self, Read, Seek, Write},
        os::{
            fd::{AsRawFd, FromRawFd},
            unix::fs::{MetadataExt, OpenOptionsExt},
        },
        path::Path,
    };

    const BWRAP: &str = "/usr/bin/bwrap";
    const MAX_STATUS: u64 = 4096;

    pub(crate) fn available() -> bool {
        executable(Path::new(BWRAP)) && executable(Path::new("/usr/bin/sh"))
    }

    pub(crate) struct Sandbox(File);

    impl Sandbox {
        pub(crate) fn verify(mut self, exit_code: i32) -> bool {
            let mut status = String::new();
            if self.0.rewind().is_err()
                || self
                    .0
                    .take(MAX_STATUS + 1)
                    .read_to_string(&mut status)
                    .is_err()
                || status.len() as u64 > MAX_STATUS
            {
                return false;
            }
            let (mut started, mut finished) = (false, false);
            for line in status.lines() {
                let Ok(serde_json::Value::Object(event)) = serde_json::from_str(line) else {
                    return false;
                };
                if let Some(child) = event.get("child-pid") {
                    if started
                        || child.as_u64().is_none_or(|pid| pid == 0)
                        || event.contains_key("exit-code")
                    {
                        return false;
                    }
                    started = true;
                } else if let Some(code) = event.get("exit-code") {
                    if !started || finished || code.as_i64() != Some(i64::from(exit_code)) {
                        return false;
                    }
                    finished = true;
                }
            }
            finished && (0..=255).contains(&exit_code)
        }
    }

    // RLIMIT_NPROC counts every thread of the real UID on Linux. Allow a
    // small margin above current usage, including on a busy build host.
    // A dedicated account and a cgroup supply aggregate, cross-job limits.
    fn task_limit() -> io::Result<libc::rlim_t> {
        // SAFETY: getuid has no preconditions.
        let uid = unsafe { libc::getuid() };
        let mut tasks = 0;
        for proc in fs::read_dir("/proc")?.flatten() {
            if proc
                .file_name()
                .as_encoded_bytes()
                .iter()
                .all(u8::is_ascii_digit)
                && proc.metadata().is_ok_and(|meta| meta.uid() == uid)
                && let Ok(threads) = fs::read_dir(proc.path().join("task"))
            {
                tasks += threads.count() as libc::rlim_t;
            }
        }
        Ok(tasks + 64)
    }

    fn set_limits(command: &mut Command, timeout_ms: u64) -> io::Result<()> {
        let mut limits = [
            (
                libc::RLIMIT_CPU,
                timeout_ms.div_ceil(1000).max(1) as libc::rlim_t,
            ),
            (libc::RLIMIT_CORE, 0),
            (libc::RLIMIT_FSIZE, 32 * 1024 * 1024),
            (libc::RLIMIT_AS, 512 * 1024 * 1024),
            (libc::RLIMIT_NPROC, task_limit()?),
        ];
        for (resource, cap) in &mut limits {
            let mut inherited = libc::rlimit {
                rlim_cur: 0,
                rlim_max: 0,
            };
            // SAFETY: getrlimit writes into a live initialized value.
            if unsafe { libc::getrlimit(*resource, &mut inherited) } != 0 {
                return Err(io::Error::last_os_error());
            }
            *cap = (*cap).min(inherited.rlim_cur);
        }
        // SAFETY: after fork, perform only direct kernel operations on
        // captured values. Do no allocation, logging or synchronization.
        unsafe {
            command.pre_exec(move || {
                if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0 {
                    return Err(io::Error::last_os_error());
                }
                for (resource, cap) in limits {
                    let limit = libc::rlimit {
                        rlim_cur: cap,
                        rlim_max: cap,
                    };
                    if libc::setrlimit(resource, &limit) != 0 {
                        return Err(io::Error::last_os_error());
                    }
                }
                Ok(())
            });
        }
        Ok(())
    }

    fn descriptor(command: &mut Command, option: &str, file: File) -> Result<()> {
        ensure!(file.as_raw_fd() > 2, "Expected a private descriptor");
        command.arg(option).arg(file.as_raw_fd().to_string());
        // SAFETY: the closure owns this fd until exec. fcntl only changes
        // the child's copy. Bubblewrap consumes it before starting the case.
        unsafe {
            command.pre_exec(move || {
                if libc::fcntl(file.as_raw_fd(), libc::F_SETFD, 0) < 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
        Ok(())
    }

    fn handoff(command: &mut Command, spec: &CommandSpec, work: &Path) -> Result<()> {
        crate::handoff::validate(spec)?;
        let directory = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
            .open(work)?;
        let root = directory.metadata()?;
        // SAFETY: geteuid takes no arguments.
        let uid = unsafe { libc::geteuid() };
        ensure!(
            root.uid() == uid && root.mode() & 0o7777 == 0o700,
            "Expected private workspace"
        );
        let mut bind = |name: &CStr, publish: bool| -> Result<()> {
            // Pin a single inode relative to the private directory. O_PATH
            // avoids opening a device or waiting on a pipe before validation.
            // SAFETY: directory and the NUL-terminated name outlive openat.
            let fd = unsafe {
                libc::openat(
                    directory.as_raw_fd(),
                    name.as_ptr(),
                    libc::O_PATH | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                )
            };
            if fd < 0 {
                return Err(io::Error::last_os_error().into());
            }
            // SAFETY: openat returned a fresh descriptor that we own.
            let file = unsafe { File::from_raw_fd(fd) };
            let meta = file.metadata()?;
            ensure!(
                meta.is_file()
                    && meta.nlink() == 1
                    && meta.dev() == root.dev()
                    && meta.uid() == uid,
                "Expected a private regular file"
            );
            let mode = meta.mode() & 0o7777;
            let option = if publish {
                ensure!(
                    mode == 0o600 && meta.len() == 0,
                    "Expected an empty output file"
                );
                "--bind-fd"
            } else {
                ensure!(
                    mode == 0o400 && (1..=MAX_INPUT_BYTES as u64).contains(&meta.len()),
                    "Invalid staged input"
                );
                "--ro-bind-fd"
            };
            descriptor(command, option, file)?;
            command.arg(Path::new("/work").join(name.to_str()?));
            Ok(())
        };
        for name in &spec.inputs {
            let name = match name.as_str() {
                "build.bin" => c"build.bin",
                "fixture.bin" => c"fixture.bin",
                _ => anyhow::bail!("Unknown staged input"),
            };
            bind(name, false)?;
        }
        if spec.publish {
            bind(c"output.bin", true)?;
        }
        Ok(())
    }

    pub(crate) fn prepare(
        spec: Option<&CommandSpec>,
        timeout_ms: u64,
    ) -> Result<(Command, Sandbox)> {
        build(spec, timeout_ms, None)
    }

    pub(crate) fn prepare_files(
        spec: Option<&CommandSpec>,
        timeout_ms: u64,
        work: &Path,
    ) -> Result<(Command, Sandbox)> {
        build(spec, timeout_ms, Some(work))
    }

    fn build(
        spec: Option<&CommandSpec>,
        timeout_ms: u64,
        work: Option<&Path>,
    ) -> Result<(Command, Sandbox)> {
        ensure!(available(), "Linux sandbox unavailable");
        ensure!(
            spec.is_some_and(|spec| spec.publish || !spec.inputs.is_empty()) == work.is_some(),
            "Staging must match the enrolled command"
        );
        let mut command = Command::new(BWRAP);
        command
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", "/work")
            .env("TMPDIR", "/tmp")
            .env("LANG", "C")
            .args([
                "--unshare-all",
                "--unshare-user",
                "--disable-userns",
                "--cap-drop",
                "ALL",
                "--die-with-parent",
                "--new-session",
                "--proc",
                "/proc",
                "--dev",
                "/dev",
                "--size",
                "16777216",
                "--tmpfs",
                "/dev/shm",
                "--remount-ro",
                "/dev",
                "--ro-bind",
                "/usr/bin",
                "/usr/bin",
                "--ro-bind",
                "/usr/lib",
                "/usr/lib",
                "--ro-bind-try",
                "/usr/lib64",
                "/usr/lib64",
                "--symlink",
                "/usr/bin",
                "/bin",
                "--symlink",
                "/usr/lib",
                "/lib",
                "--symlink",
                "/usr/lib64",
                "/lib64",
                "--size",
                "33554432",
                "--tmpfs",
                "/tmp",
                "--size",
                "33554432",
                "--tmpfs",
                "/work",
                "--chdir",
                "/work",
            ]);
        let status = tempfile::tempfile()?;
        descriptor(&mut command, "--json-status-fd", status.try_clone()?)?;
        if let Some(spec) = spec {
            ensure!(
                !spec.trusted && executable(&spec.executable),
                "Expected a sandboxed executable"
            );
            if let Some(work) = work {
                handoff(&mut command, spec, work)?;
            }
            // Keep fixed values out of both the supervisor's environment
            // and its command line. Only the isolated application gets them.
            if !spec.env.is_empty() {
                let mut args = tempfile::tempfile()?;
                for (key, value) in &spec.env {
                    ensure!(
                        !key.is_empty() && !key.contains(['=', '\0']) && !value.contains('\0'),
                        "Invalid sandbox environment"
                    );
                    write!(args, "--setenv\0{key}\0{value}\0")?;
                }
                args.rewind()?;
                descriptor(&mut command, "--args", args)?;
            }
            let name = spec.executable.file_name().unwrap();
            let destination = Path::new("/airstrike").join(name);
            command
                .arg("--ro-bind")
                .arg(&spec.executable)
                .arg(&destination)
                .args(["--remount-ro", "/", "--"])
                .arg(destination)
                .args(&spec.args);
        } else {
            command.args(["--remount-ro", "/", "--", "/bin/sh", "-s"]);
        }
        set_limits(&mut command, timeout_ms)?;
        Ok((command, Sandbox(status)))
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::{
            os::unix::fs::{PermissionsExt, symlink},
            process::Stdio,
        };
        use tokio::io::AsyncWriteExt;

        fn stage(work: &Path, name: &str, data: &[u8], mode: u32) {
            let path = work.join(name);
            fs::write(&path, data).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
        }

        #[tokio::test]
        async fn handoff_exposes_only_declared_files_and_one_writable_output() {
            if !available() {
                return;
            }
            let work = crate::process::workspace().unwrap();
            let dir = work.path();
            stage(dir, "fixture.bin", b"fixture", 0o400);
            stage(dir, "build.bin", b"build", 0o400);
            stage(dir, "unrelated", b"private", 0o400);
            stage(dir, "output.bin", b"", 0o600);
            let spec = CommandSpec {
                executable: "/usr/bin/sh".into(),
                args: vec![
                    "-ec".into(),
                    r#"
                    test ! -e unrelated
                    test ! -e fixture.bin
                    test ! -w build.bin
                    if chmod 600 build.bin 2>/dev/null; then exit 1; fi
                    if rm build.bin 2>/dev/null; then exit 2; fi
                    touch scratch
                    cat build.bin >output.bin
                    printf fixture >>output.bin
                "#
                    .into(),
                ],
                inputs: vec!["build.bin".into()],
                publish: true,
                ..Default::default()
            };
            assert!(prepare(Some(&spec), 3000).is_err());
            assert!(prepare_files(None, 3000, dir).is_err());
            let (mut command, sandbox) = prepare_files(Some(&spec), 3000, dir).unwrap();
            let output = command.process_group(0).output().await.unwrap();
            assert!(output.status.success(), "{output:?}");
            assert!(sandbox.verify(0));
            assert_eq!(fs::read(dir.join("output.bin")).unwrap(), b"buildfixture");
            assert_eq!(fs::read(dir.join("build.bin")).unwrap(), b"build");
            assert!(!dir.join("scratch").exists());
        }

        #[test]
        fn invalid_names_links_sizes_and_permissions_never_reach_bubblewrap() {
            let work = crate::process::workspace().unwrap();
            let dir = work.path();
            let accepted = |inputs: &[&str], publish| {
                let spec = CommandSpec {
                    inputs: inputs.iter().map(|name| (*name).into()).collect(),
                    publish,
                    ..Default::default()
                };
                handoff(&mut Command::new(BWRAP), &spec, dir).is_ok()
            };
            stage(dir, "build.bin", b"build", 0o400);
            stage(dir, "output.bin", b"not empty", 0o600);
            assert!(accepted(&["build.bin"], false));
            assert!(!accepted(&["build.bin", "build.bin"], false));
            assert!(!accepted(&["./build.bin"], false));
            assert!(!accepted(&[], true));
            stage(dir, "output.bin", b"", 0o600);
            stage(dir, "fixture.bin", b"fixture", 0o400);
            assert!(accepted(&["fixture.bin", "build.bin"], false));
            assert!(!accepted(&["fixture.bin"], true));
            let fixture = dir.join("fixture.bin");
            fs::remove_file(&fixture).unwrap();
            symlink(dir.join("build.bin"), &fixture).unwrap();
            assert!(!accepted(&["fixture.bin"], false));
            fs::remove_file(&fixture).unwrap();
            fs::hard_link(dir.join("build.bin"), &fixture).unwrap();
            assert!(!accepted(&["build.bin"], false));
            fs::remove_file(&fixture).unwrap();
            stage(dir, "fixture.bin", b"writable", 0o600);
            assert!(!accepted(&["fixture.bin"], false));
            File::create(&fixture)
                .unwrap()
                .set_len(MAX_INPUT_BYTES as u64 + 1)
                .unwrap();
            fs::set_permissions(&fixture, fs::Permissions::from_mode(0o400)).unwrap();
            assert!(!accepted(&["fixture.bin"], false));
        }

        #[test]
        fn verification_requires_an_independent_start_and_matching_exit() {
            for (input, valid) in [
                ("", false),
                ("bad", false),
                (r#"{"child-pid":12}"#, false),
                (r#"{"exit-code":1}"#, false),
                ("{\"child-pid\":0}\n{\"exit-code\":1}", false),
                ("{\"child-pid\":12}\n{\"exit-code\":2}", false),
                (
                    "{\"child-pid\":12}\n{\"exit-code\":1}\n{\"exit-code\":1}",
                    false,
                ),
                ("{\"child-pid\":12}\n{\"exit-code\":1}", true),
            ] {
                let mut file = tempfile::tempfile().unwrap();
                file.write_all(input.as_bytes()).unwrap();
                assert_eq!(Sandbox(file).verify(1), valid, "{input}");
            }
        }

        #[tokio::test]
        async fn script_has_private_storage_without_host_environment_or_network() {
            if !available() {
                return;
            }
            let (mut command, sandbox) = prepare(None, 3000).unwrap();
            let mut child = command
                .process_group(0)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            child
                .stdin
                .take()
                .unwrap()
                .write_all(
                    br#"
                set -eu
                test "$PWD" = /work
                test "$HOME" = /work
                test -z "${USER-}"
                test ! -e /etc/passwd
                test ! -w /
                test ! -w /usr/bin
                touch /tmp/temporary /work/fixture /dev/shm/temporary
                grep -q 'NoNewPrivs:[[:space:]]*1' /proc/self/status
                grep -q 'CapEff:[[:space:]]*0000000000000000' /proc/self/status
                test "$(grep -c ':' /proc/net/dev)" = 1
                echo finished
                exit 7
            "#,
                )
                .await
                .unwrap();
            let result = child.wait_with_output().await.unwrap();
            assert_eq!(result.status.code(), Some(7), "{result:?}");
            assert_eq!(result.stdout, b"finished\n");
            assert!(sandbox.verify(7));
        }

        #[tokio::test]
        async fn a_failed_exec_cannot_satisfy_an_expected_refusal() {
            if !available() {
                return;
            }
            let temp = tempfile::tempdir().unwrap();
            let executable = temp.path().join("fixture");
            fs::write(&executable, "#!/missing/interpreter\n").unwrap();
            fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
            let spec = CommandSpec {
                executable,
                ..Default::default()
            };
            let (mut command, sandbox) = prepare(Some(&spec), 3000).unwrap();
            let output = command.process_group(0).output().await.unwrap();
            assert!(!output.status.success());
            assert!(!sandbox.verify(output.status.code().unwrap()));
        }

        #[tokio::test]
        async fn fixed_commands_get_literal_arguments_and_private_environment() {
            if !available() {
                return;
            }
            let spec = CommandSpec {
                executable: "/usr/bin/sh".into(),
                args: vec![
                    "-c".into(),
                    "printf '%s %s' \"$FIXTURE\" \"$1\"".into(),
                    "test".into(),
                    "$(id)".into(),
                ],
                env: [("FIXTURE".into(), "fixed value".into())].into(),
                trusted: false,
                ..Default::default()
            };
            let (mut command, sandbox) = prepare(Some(&spec), 3000).unwrap();
            assert!(!format!("{command:?}").contains("fixed value"));
            let output = command.process_group(0).output().await.unwrap();
            assert!(output.status.success(), "{output:?}");
            assert_eq!(output.stdout, b"fixed value $(id)");
            assert!(sandbox.verify(0));
        }
    }
}
