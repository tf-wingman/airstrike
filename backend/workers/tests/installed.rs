//! Opt-in OpenSSH interoperability test. Only the namespace sees keys or a daemon.
#![cfg(target_os = "linux")]

use std::{fs, path::Path, time::Duration};

use airstrike_model::Task;
use airstrike_workers::{Invocation, OutcomeState, SshConfig, Worker, WorkerProfile};
use serde_json::json;
use tokio::{
    process::Command,
    time::{sleep, timeout},
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

// This script runs only after isolation. The client and daemon see synthetic
// account files and no system SSH configuration. All writes go to tmpfs.
const SETUP: &str = r#"
umask 077
test "$(id -u)" = 17311
test "$(grep -c : /proc/net/dev)" = 1
grep -q '^ *lo:' /proc/net/dev
echo 'runner:x:17311:17311::/state/home:/bin/sh' > /etc/passwd
echo 'runner:x:17311:' > /etc/group
mkdir home
ssh-keygen -q -t ed25519 -N '' -f host
ssh-keygen -q -t ed25519 -N '' -f client
cat > check <<'EOF'
test "$SSH_ORIGINAL_COMMAND" = '/worker --config /state/operator serve' || exit 1
exec /worker --config /state/operator serve
EOF
printf 'restrict,command="/bin/sh /state/check" %s\n' "$(cat client.pub)" > authorized
cat > server.conf <<EOF
ListenAddress 127.0.0.1
LogLevel ERROR
Port 21334
PidFile /state/server.pid
HostKey /state/host
AuthorizedKeysFile /state/authorized
AuthenticationMethods publickey
PasswordAuthentication no
KbdInteractiveAuthentication no
DisableForwarding yes
PermitTTY no
EOF
exec /offline-worker-test --exact installed_openssh --ignored --nocapture
"#;

#[tokio::test]
#[ignore = "requires Linux user namespaces, bubblewrap and installed OpenSSH client and server"]
async fn installed_openssh() {
    let test = std::env::current_exe().unwrap();
    if test != Path::new("/offline-worker-test") {
        let status = Command::new("/usr/bin/bwrap")
            .env_clear()
            .args(["--unshare-all", "--unshare-user", "--disable-userns"])
            .args(["--uid", "17311", "--gid", "17311", "--cap-drop", "ALL"])
            .args(["--die-with-parent", "--new-session", "--clearenv"])
            .args(["--setenv", "PATH", "/usr/bin:/bin"])
            .args(["--setenv", "HOME", "/state/home"])
            .args(["--ro-bind", "/usr/bin", "/usr/bin"])
            .args(["--ro-bind", "/usr/lib", "/usr/lib"])
            .args(["--ro-bind-try", "/usr/lib64", "/usr/lib64"])
            .args(["--ro-bind", "/usr/sbin/sshd", "/usr/sbin/sshd"])
            .args(["--symlink", "/usr/bin", "/bin"])
            .args(["--symlink", "/usr/lib", "/lib"])
            .args(["--symlink", "/usr/lib64", "/lib64"])
            .args(["--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp"])
            .args(["--tmpfs", "/etc", "--tmpfs", "/state", "--chdir", "/state"])
            .arg("--ro-bind")
            .arg(test)
            .arg("/offline-worker-test")
            .arg("--ro-bind")
            .arg(env!("CARGO_BIN_EXE_airstrike-worker"))
            .arg("/worker")
            .args(["--remount-ro", "/", "--", "/bin/sh", "-ec", SETUP])
            .status()
            .await
            .expect("Install bubblewrap");
        assert!(status.success());
        return;
    }

    assert_eq!(std::env::current_dir().unwrap(), Path::new("/state"));
    let target_id = Uuid::new_v4();
    fs::write(
        "operator",
        json!({
            "target_id":target_id, "data_dir":"/state/remote",
            "profile":{"identity":"loopback","redact":["private-fixture"]}
        })
        .to_string(),
    )
    .unwrap();
    let mut daemon = Command::new("/usr/sbin/sshd")
        .args(["-D", "-e", "-f", "/state/server.conf"])
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    timeout(Duration::from_secs(5), async {
        while !Path::new("server.pid").exists() {
            assert!(daemon.try_wait().unwrap().is_none(), "sshd exited");
            sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("sshd startup");

    let profile = WorkerProfile {
        identity: "loopback".into(),
        ssh: Some(SshConfig {
            host: "127.0.0.1".into(),
            port: 21334,
            user: "runner".into(),
            identity_file: "/state/client".into(),
            known_hosts: "/state/pins".into(),
            worker_path: Some("/worker".into()),
            config_path: Some("/state/operator".into()),
        }),
        ..Default::default()
    };
    let pin = |key| {
        let public = fs::read_to_string(key).unwrap();
        fs::write("pins", format!("[127.0.0.1]:21334 {public}")).unwrap();
    };
    pin("client.pub");
    let worker = Worker::new(profile.clone(), "/state/server".into()).unwrap();
    assert!(
        worker.probe().await.is_err(),
        "accepted an incorrect host key"
    );
    pin("host.pub");
    assert_eq!(worker.probe().await.unwrap().identity, "loopback");
    let req = Invocation {
        target_id,
        attempt_id: Uuid::new_v4(),
        step_id: "check".into(),
        task: Task::Echo {
            text: "ready private-fixture".into(),
            delay_ms: 0,
        },
        timeout_ms: 5000,
        inputs: vec![],
    };
    let result = worker
        .invoke(req.clone(), CancellationToken::new(), None)
        .await;
    assert_eq!(result.state, OutcomeState::Completed, "{result:?}");
    assert_eq!(result.exit_code, Some(0));
    assert_eq!(result.stdout, "ready [redacted]");

    // A separate coordinator journal forces lookup over a new SSH session.
    let fresh = Worker::new(profile, "/state/fresh".into()).unwrap();
    assert_eq!(fresh.receipt(&req).await.unwrap(), Some(result));
    daemon.kill().await.unwrap();
}
