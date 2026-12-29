# Lurker case study

**Companion to the [Airstrike product specification](PRODUCT.md)**

One everyday question accounts for 365 planned assignments in Lurker's
installed CLI suite. Can a person create encrypted storage, use it, close it
and recover the same data? The operating system, encryption method, filesystem
and privilege mode change how the suite establishes that promise.

This case study separates observations about the existing suite from proposed
Airstrike behavior. The reference is the default eleven-host plan at Lurker
suite revision `0b3c406927ca23f94590b350661724b5bb8cdb8b`. Counts describe
that plan. The examples omit private inventory, credentials and host logs.

See the [Lurker directives](../DIRECTIVES/LURKER.md) for the proposed
Vault Lifecycle and Vault Key Management Spec Matrices.

## A human inventory of the suite

Think of one core journey, three ways to challenge it and two other product
areas. The following grouping gives each product procedure one primary home.
It is an analytical view across the existing seven CLI selection groups.

The platform prefixes are L for Linux, F for FreeBSD, N for NetBSD, O for
OpenBSD, Y for DragonFly BSD and M for macOS. Platform checks appear beside
the behavior they establish.

| Behavioral group | Procedures | Variants | Host assignments |
| --- | ---: | ---: | ---: |
| Vault lifecycle | 11 | 104 | 373 |
| Keys and access | 7 | 97 | 281 |
| Safe operations and resource management | 11 | 87 | 216 |
| Persistence and recovery | 5 | 29 | 68 |
| Individual file encryption | 11 | 18 | 176 |
| CLI and utilities | 3 | 37 | 407 |
| **Total** | **48** | **372** | **1,521** |

A procedure is a named test such as V01. A variant fixes its dimensions
except the host. An assignment binds a variant to a host. The plan contains
1,495 eligible assignments and 26 configured exclusions. B05 verifies or
installs the package and B06 checks release and restores the original
installation. Those two operations add 22 records across 11 hosts.

The OS families are Linux, macOS, FreeBSD, NetBSD, OpenBSD and DragonFly BSD.
Six distributions account for the six Linux hosts. The scope here is the
installed CLI using disposable files and directories. Desktop coverage,
physical-device qualification, build checks and tests of the harness itself
have separate scopes.

### 1. Vault lifecycle

| Behavior | Existing procedures |
| --- | --- |
| Use OS defaults, select a file vault with an inner filesystem, or encrypt a directory on a plain backing filesystem | S03, V01, V02 |
| Read known data without modifying the image and reject unsupported creation | V03, O05 |
| Verify Apple image authentication, HAMMER2 volume identity and FAT32 geometry | M01, Y02, Y08 |
| Check directory permissions, NTFS access rules and CryFS shared writable mapping limits | M03, N03, N05 |

The core workflow runs in three phases.

1. **Create and use.** Open and mount the vault. Verify the source, filesystem,
   mount identity and caller access. Write four files. Create, rename, move and
   delete other entries. Check that the protected data survived. Close.
2. **Reopen and change.** Check the original bytes. Append data, add a fifth
   file and close again.
3. **Reopen and verify.** Compare all five final hashes. Close and prove
   release of the resources acquired for this test.

S03 contributes 11 default assignments, V01 contributes 204 file-vault
assignments and V02 contributes 150 directory assignments. Keep the extra
proofs that distinguish them. For example, a successful explicit creation
does not prove the CLI selected the right defaults.

### 2. Keys and access

| Behavior | Existing procedures |
| --- | --- |
| Generate private keyfiles and passphrases. Preserve Unicode and spaces. Handle empty input and cancellation. | S08, R07 |
| Reject wrong secrets and changed keyfiles. Accept a byte-identical copy. | V04, R08 |
| Add a second LUKS key, remove the first and verify access to the original data with the surviving key. | L01 |
| Inspect the actual encryption profile, cipher, key derivation settings and GELI sector size. | V09, F01 |

### 3. Safe operations and resource management

| Behavior | Existing procedures |
| --- | --- |
| Reject accidental overwrites and invalid options. Allow authorized replacement of a closed file while protecting an active one. | V07, V08, L03 |
| Reject duplicate opens through aliases, arbitrate competing privilege modes and close only the selected tagged vault. | V05, L02, L06 |
| Preserve a busy mount and close it after release. Cover timed close and the Cryptomator process on FreeBSD. | V06, R04, F05 |
| Verify that filesystem helpers finish before the underlying device detaches. Check unsupported Apple image requests. | F02, M02 |

### 4. Persistence and recovery

| Behavior | Existing procedures |
| --- | --- |
| Verify committed SQLite rows and database integrity, atomically replaced preferences and an additional normal macOS reopen. | R01, R02, M05 |
| Stop an identified directory encryption worker after a committed write. Detect the abnormal exit, recover and verify saved bytes. | R03 |
| Refuse to open a CGD image with missing parameters. Restore the original parameter file and verify access. | N01 |

R03 covers worker loss. A machine crash, reboot or sudden power loss would
require separate evidence.

### 5. Individual file encryption

| Behavior | Existing procedures |
| --- | --- |
| Restore exact bytes with a passphrase, passphrase file or shared key across age, GnuPG and OpenSSL CMS. | E01, E03, E06 |
| Decrypt independently with each intended recipient's key or certificate and private key. | E02, E04, E07 |
| Combine public recipients and shared credentials. Verify each permitted way to decrypt. | E05, E08 |
| Protect existing output, exercise authorized replacement, reject truncation without partial plaintext and isolate missing external tools. | E09, E10, E11 |

### 6. CLI and utilities

| Behavior | Existing procedures |
| --- | --- |
| Check the action list, version, help, aliases, argument rules, diagnostics, exit codes and side effects across 25 actions. | S01, A01 |
| Exercise sessions, the age benchmark, key pairs, recipient changes, signatures, Scramble and Shred with disposable inputs. | A02 |

The three CLI procedures generate 407 assignments. A procedure count measures
the vocabulary a person has to learn. It says little about execution cost.

## What already exists

The suite already generates concrete variants. Its case key is
`host/id/backend/filesystem/role/source/privilege/frontend/credential/cipher/variant`.
The planner selects supported combinations, resolves prerequisites and freezes
recipes. The executor compares ordered observations and writes receipts.
Reports preserve the evidence and distinguish host operations from product
cases. These are useful foundations for Airstrike.

In the reference plan the 204 V01 assignments contain 31 distinct ordered
sequences of assertion IDs. Two sequences can also use the same IDs with
different expected values. First identify which differences express distinct
promises and which merely implement the same observation on another OS.
Preserve the former in the specification and isolate the latter in adapters.

### Read-only behavior as a profile

The OpenBSD VeraCrypt/ext4 reader illustrates how to avoid accumulating
special cases. V03 and O05 already share a recipe generator and executor.
V03 has 11 assertions. O05 has the same sequence plus
`reader-create-refused`. Each currently uses its own fixture.

The following **expected** matrix shows how Airstrike could describe selected
combinations. The cells express requirements before execution.

| Host | Method | Filesystem | Create | Open | Read | Write | Close |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Arch Linux | LUKS2 | ext4 | Allow | Allow | Allow | Allow | Allow |
| Arch Linux | LUKS2 | Btrfs | Allow | Allow | Allow | Allow | Allow |
| Arch Linux | VeraCrypt | ext4 | Allow | Allow | Allow | Allow | Allow |
| Arch Linux | VeraCrypt | Btrfs | Allow | Allow | Allow | Allow | Allow |
| macOS | Apple Encryption | APFS | Allow | Allow | Allow | Allow | Allow |
| OpenBSD | VeraCrypt | ext4 | Refuse | Allow | Allow | Refuse | Allow |

For the last row, check creation on an empty destination and prove that no
new target was published. Open a separately prepared image, verify native
read-only state, read the known bytes, try a write, verify refusal and prove
the image stayed unchanged. Close and verify release. Successful refusal is
positive evidence. Omitting the write attempt would miss an accidental grant
of write access.

The two starting states are essential. The existing reader needs no local
creation capability. A writable round trip still needs its own creation
result. Include additional independent existing-image coverage when its
compatibility value justifies maintaining a verified image.

## Two failures that shaped the reporting design

Both host reports transferred successfully. The product counts below exclude
the two package operations. Each host passed B05 and failed B06.

| Host | PASS | FAIL | ERROR | BLOCKED | NOT APPLICABLE | Worker progress | Dashboard summary |
| --- | ---: | ---: | ---: | ---: | ---: | --- | --- |
| NetBSD | 49 | 1 | 0 | 34 | 2 | 88/88 | 88/88 |
| openSUSE | 41 | 0 | 1 | 115 | 5 | 164/164 | 163/164 |

The worker counted every recorded outcome. The dashboard counted receipts
with PASS, FAIL, BLOCKED or NOT APPLICABLE and omitted ERROR. The apparent
missing openSUSE assignment had a recorded error. Airstrike would show
164/164 outcomes recorded and 41/157 applicable product assignments evaluated.
All 41 evaluated assignments passed. This gives 100% correctness among
evaluated assignments but only 26.1% evaluated coverage.

### NetBSD · a failed assertion followed by a cleanup defect

V01 created and opened a CGD/exFAT image and successfully wrote the payload.
The namespace check held a descriptor open while removing `child.bin`.
The step recorded `EBUSY` (16). The ReFUSE patch deliberately refuses this
operation to avoid aborting the mount. The test still required removal.

That exposes a specification decision. Does the product promise open-file
removal on this route, or does it promise safe refusal? Keep the failing
observation until the contract is decided. If refusal becomes the intended
behavior, verify that the file survives, the mount stays usable and removal
works after the descriptor closes.

Cleanup encountered a separate problem. The adapter constructed
`lurker close --method cgd -- IMAGE`. The validator accepted only the
three-element form `lurker close TARGET`. Replaying validation with the
archived worker confirmed rejection before dispatch. The cleanup record
marked an attempt, the fixture remained held, subsequent checks were blocked
and B06 could not verify release.

Record intent, validation, dispatch, process exit and verified release
separately. A failed removal deserves its own cell. Successful writing stays
visible. The cleanup defect is a second issue and the 34 blocked assignments
describe its impact. A recovery procedure needs to know whether a close
actually ran.

### openSUSE · an observer could not confirm exit

E06 reached OpenSSL CMS passphrase encryption. The CLI exited with code zero,
but the observer timed out confirming the terminal guardian's exit. The
framework reported `guardian-exit-unconfirmed` and retained process ownership
records. It could not validate the operation, so E06 received ERROR. The
unresolved resources blocked 115 product assignments and B06 failed its
release check.

Preserve the CLI exit, observer error, dependent blocks, host restoration
failure and verified collection as separate facts. The available evidence
establishes neither successful end-to-end encryption nor a product assertion
failure. A single red host label loses that distinction.

## Parallel execution on one host

The current coordinator runs hosts concurrently. A host has one executor,
one installed package and one active case at a time. The worker records one
current key. Storage qualification explicitly requires serial execution.

Different vault filenames do not establish isolation. The suite already uses
separate transaction directories with names such as `source/image` and
`mnt`. Each case has a private `resources.json`. The remaining issues involve
real resource ownership and how the suite observes the host.

| Constraint | Consequence for parallel execution |
| --- | --- |
| BSD native file creation holds an exclusive registry lock. | Concurrent creates can queue behind the same product lock. |
| Directory engines share a nonblocking mutation lock within a runtime. | A second operation can be refused even for a different engine. |
| Storage checks compare native inventory before and after a case. | A second case's legitimate active mount can look like a leak. |
| Login runtime and session paths are shared even with a private process home. | Separate working directories alone cannot isolate session changes. |
| Install, restore and recovery can affect every case. | Give them exclusive access and keep unresolved owners visible. |

### Identity and release

On privileged Linux, a default mapper name contains `lurker_`, a sanitized
basename and 12 hexadecimal characters derived from the resolved path's
SHA-256 digest. Explicit tags can change the name. Discovery also examines
device-mapper metadata, backing devices and mount information. On NetBSD the
suite can verify an image's device and inode through its vnode disk, CGD
mapping, partition and mount. Directory sessions can require both a mount
identity and a process start identity.

The user's optional session list selects visible rows. Removing a row can
hide a live session without releasing it. An executor needs its own ownership
record and native observations before cleanup. A prefix, a PID or an absent
dashboard entry is insufficient.

For example, the NetBSD fixture used `image → vnd0 → cgd0 → cgd0a → exFAT`.
Each link needs a live identity check. The next test could reuse these device
names for a different image. Keep the test's resource record separate from
the optional user list in `~/.lurker/session/` and the active runtime in
`~/.lurker/run/` or the platform's privileged runtime directory.

### Proposed progression

1. Keep one executor and package owner per host. Pilot two to four independent
   CLI argument cases at a time. The 25 A01 assignments took a combined
   66.3 seconds on openSUSE and 17.6 seconds on NetBSD in the reference run.
   Measure elapsed time and reliability against serial runs. Check temporary
   paths, terminal guardians, credentials and agent sockets before adding
   file cases.
2. Track multiple active case keys, resource reservations, capacity, process
   identities and cleanup outcomes. Preserve pause, cancellation and recovery
   semantics for every active case.
3. Pilot two independent Linux storage cases only after replacing per-case
   assumptions about an idle host with ownership checks and a final global
   comparison. Preserve source, device, mount and unrelated-session checks.
4. Validate by injecting a leaked resource and an interrupted worker. Prove
   the executor detects the leak, protects the other vault and blocks only
   work that cannot be shown safe. Retain serial execution where shared locks
   or native observations prevent reliable isolation.

This is a proposed experiment. The reference suite has no demonstrated
same-host parallel storage qualification.

## First migration experiment

Use existing evidence before changing the runner. Map S03, V01, V02, V03 and
O05 to named workflow steps and capability profiles. Preserve historical
case keys as traceable inputs. Split a broad Write column into data writes,
rename, move, removal and persistence when a user expands it.

Replay the two failure examples. A missing historical observation stays
unknown. Project only guarantees that the original evidence establishes.
Show how many checks a broken prerequisite prevents, then compare the
additional coverage and upkeep of an independent existing-image fixture.
Keeping the original dependency is an acceptable outcome.

Prove that a new supported combination using existing mechanisms requires a
declaration, a shared invariant reaches all intended configurations and an
unexpected write to a read-only image fails. Compare old and new verdicts
before retiring any duplicate procedures.

### Reference points in the Lurker repository

Paths are relative to the Lurker checkout at the revision above.

| Evidence | Location |
| --- | --- |
| Public case inventory and suite policy | `docs/qa/TEST_CASES.html`, `DIRECTIVES/TEST_SUITES/` |
| Planner, support combinations and worker | `tools/lurker-test-suites/src/lurker_lab/suites/planning/`, `suites/worker.py` |
| Reader overlap | `suites/bsd/bsd_reader_recipe.py`, `suites/bsd/bsd_reader_case.py` |
| Progress counting | `tools/lurker-test-suites/src/lurker_test_suites/history.py`, `suites/worker.py` |
| Namespace removal and cleanup validation | `suites/directories/namespace_directory.py`, `suites/storage/storage_cli_frontend.py`, `suites/cases.py` |
| Observer timeout and resource ownership | `suites/interfaces/terminal.py`, `suites/resources.py`, `suites/storage/storage_inventory.py` |
| Native locks, discovery and session tracking | `lurker/crates/lurker-core/src/` including `bsd.rs`, `folder.rs`, `linux.rs` and `tracking.rs` |
| NetBSD open-file removal guard | `lurker/native/netbsd/fuse-access.patch` |

Short paths beginning with `suites/` are relative to
`tools/lurker-test-suites/src/lurker_lab/`.
