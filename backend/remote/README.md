# Run on an approved Linux host

Each collection or test command starts one `airstrike-worker` process through SSH.
The worker uses the [same sandbox](../sandbox/) as the local executor. It opens no
listening port. It receives the selected test tree and any authorized source and
package snapshots. Approve a host only for products it can receive.

## Set up a worker

1. Use an unprivileged account on a Linux test host. Provide private temporary
   storage, user namespaces, `/usr/bin/prlimit` and Bubblewrap with
   `--disable-userns` and `--tmp-overlay`. Install each selected native runner
   and its offline dependencies for this account.
2. Build the binary for that host from the same AirStrike revision as the server.
   Install it on the account's noninteractive SSH `PATH`, or use
   `$HOME/.local/share/airstrike/bin/airstrike-worker` with `user_install = true`
   when SSH opens in the account's home directory. Keep the login shell
   quiet on standard output. The worker uses this stream for its protocol.
   If `/usr/bin/bwrap` is absent, the private worker requires a trusted
   unprivileged `bwrap` binary next to it. Use mode `0700` for the directory
   and both executables. The worker keeps all isolation rules in force.

   ```sh
   cargo build --release -p airstrike-remote --bin airstrike-worker
   ```

3. On the controller, use an existing SSH alias with noninteractive key access
   and a verified host key. AirStrike refuses unknown host keys and disables
   SSH agent, display and port forwarding. The controller uses one of the two
   fixed worker paths. Routes are private to the controller.
4. Add the target and its route to `conf/airstrike.conf`. Replace both example
   names. List only runners and capabilities available on that host.

   ```toml
   [[targets]]
   id = "builder"
   build = "Linux builder"
   runners = ["pytest"]
   capabilities = ["linux"]
   resources = []

   [remote.builder]
   alias = "approved-ssh-alias"
   ```

5. Select the target for the product. Use **Runs** to start the selected cases.
   If a route or prerequisite is missing, inspect the blocked reason. The
   executor never substitutes a local run.

## Limits and recovery

- The controller must supply private, immutable snapshots. Each tree can contain
  up to 50,000 entries and 512 MiB. Use regular files with UTF-8 relative paths.
  Links, Git metadata and known credential paths stop the transfer. Keep secrets
  out of source, fixtures and packages. Path checks cannot detect arbitrary
  secrets inside files.
- Each worker uses a new temporary directory. Shared named resources require
  the local target. The runner sees private loopback and read-only source
  and package mounts. It cannot use the host's devices or network services.
- The invocation deadline includes upload. Worker upload also stops at five
  minutes. Each command can request up to eight output files and 16 MiB per
  stream or file. The encoded reply must fit in 128 MiB.
- Stop closes the input pipe. The worker cancels the sandbox and returns
  captured evidence after cleanup. If the reply is lost after dispatch, the
  executor marks cleanup unconfirmed. Inspect that host before a retry.

To test the transport on a development host with the Linux sandbox and pytest,
run the following command. It uses local pipes and requires no SSH connection.

```sh
cargo test -p airstrike-remote -- --include-ignored
```
