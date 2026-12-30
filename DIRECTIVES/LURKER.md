# Lurker Spec Matrices

These are proposed working examples for the Lurker Target. They use the
product at revision `0b3c406927ca`. The [case study](../SPECS/LURKER.md)
records the existing suite's counts. The tables below describe what to ask
AirStrike to test. They make no claim about runs or results.

Start with **Vault Lifecycle** and **Vault Key Management**. Both use OS
and encryption method. Only the first needs a filesystem column. Use
disposable file vaults for these examples. Keep live declarations and
fixture material in the Target workspace.

The user or Coordinator can tick a requirement (☑) or leave it out of
the matrix's scope (☐). A dash (—) marks an inapplicable operation.
A tick can require a specific refusal.

## Vault Lifecycle

| OS | Encryption method | FS | Create | Open | Read | Write | Close |
| --- | --- | --- | :---: | :---: | :---: | :---: | :---: |
| Linux | LUKS2 | ext4 | ☑ | ☑ | ☑ | ☑ | ☑ |
| Linux | LUKS2 | Btrfs | ☑ | ☑ | ☑ | ☑ | ☑ |
| FreeBSD | GELI | UFS2 | ☑ | ☑ | ☑ | ☑ | ☑ |
| OpenBSD | VeraCrypt | ext4 | ☑ | ☑ | ☑ | ☑ | ☑ |

Generate configurations from the selected values and platform constraints.
Keep the encryption method (for example, LUKS2) separate from an optional
cipher parameter (for example, AES). Choose a compatible Host at execution
time. Another eligible Linux Host leaves the number of configurations unchanged.

For a writable vault, create it, open it, write known bytes, close it,
reopen it and compare the bytes. Read and Write exercise the mounted
filesystem. The Case Author decides step order and repetition.

### OpenBSD reader

The OpenBSD row covers a compatible VeraCrypt/ext4 image. All five operations
are ticked. Expand the cells to see why two require refusal.

| Initial state | Operation | Expected behavior | Required evidence |
| --- | --- | --- | --- |
| Empty destination | Create | Refuse unsupported creation | Intended reason and absence of a newly published object |
| Verified existing image | Open | Allow a read-only session | Identity of the image and native access mode |
| Open session | Read | Return known data | Observed bytes match the independent fixture |
| Open session | Write | Refuse and preserve data | Attempt reached the write, correct refusal and unchanged data |
| Open session | Close | Release this session | Native session identity is gone |

Use two cases. The first has a fresh destination. The second starts from a
verified image supplied by the Executor. A correct creation refusal produces
no image. Making the second case depend on the first would prevent testing the
very use the product supports.

Within the second case, order read before write. Both need the session created
by open. A failed byte comparison need not block close. A failed open blocks
session operations. A wrong credential that prevents opening supplies no evidence
for refusal of a write. A successful forbidden write fails even if cleanup
restores the original image. Executor cleanup must still run after a failed
product close.

## Vault Key Management

| OS | Encryption method | Credential | Create Key | Add Key | Test Key | Replace Key | Remove Key |
| --- | --- | --- | :---: | :---: | :---: | :---: | :---: |
| Linux | LUKS1 | Passphrase | ☑ | ☑ | ☑ | ☑ | ☑ |
| Linux | LUKS2 | Keyfile | ☑ | ☑ | ☑ | ☑ | ☑ |
| Linux | VeraCrypt | Passphrase | ☑ | — | ☑ | ☑ | — |
| FreeBSD | GELI | Keyfile | ☑ | ☑ | ☑ | ☑ | ☑ |
| NetBSD | CGD | Passphrase | ☑ | — | — | ☑ | — |
| OpenBSD | softraid CRYPTO | Passphrase | ☑ | — | — | ☑ | — |
| macOS | Apple disk image | Passphrase | ☑ | — | — | ☑ | — |

These sample rows show a subset of credential choices. Bind each column
to the actual operation and its observable behavior.

| Matrix operation | Lurker command or API | What to verify |
| --- | --- | --- |
| Create Key | `generatePassphrase` or `generateKeyFile` | Generate a credential independently of vault creation or enrollment. A new keyfile is private and contains 32 bytes |
| Add Key | `addKey` | The additional credential and original credential each grant access |
| Test Key | `testKey` | Authenticate without opening a session |
| Replace Key | `changeKey` | The replacement grants access to the same data and the retired credential no longer does |
| Remove Key (Delete Key) | `removeKey` | Remove the selected slot while preserving access through a surviving credential |

Use Linux privileged mode for LUKS slot management. Apple disk images
support passphrase replacement. Apple's separate Test Key operation applies
to APFS devices. Keep that distinction if device testing enters scope.

<a id="expand-one-variant-by-initial-key-state"></a>

### Expand one configuration by initial key state

For Linux LUKS2, add **Initial key state** when it changes the expected
outcome. The following is a focused selection of the same matrix. Two of the rows
leave some applicable operations unticked.

| Initial key state | Add Key | Replace Key | Remove Key | Expected behavior |
| --- | :---: | :---: | :---: | --- |
| One usable slot, spare capacity | ☑ | ☑ | ☑ | Allow addition and replacement. Refuse removal of the last usable slot |
| Two usable slots, spare capacity | ☐ | ☐ | ☑ | Authenticate with the surviving credential and remove the other slot |
| All slots occupied | ☑ | ☑ | ☐ | Refuse addition and replacement because neither has a spare slot |

Restore the declared starting state before each independent operation.
Adding a credential first would invalidate the last-slot refusal test.
Check continued access and unchanged data after a refusal. Keep credential
contents out of the matrix, logs and reports.

### Product references

Paths are relative to the Lurker checkout.

- `lurker/crates/lurker-core/src/actions/catalog.rs` lists operations and methods.
- `lurker/crates/lurker-desktop/src/navigation.rs` gives the visible action names and platform filters.
- `lurker/crates/lurker-core/src/keyslots.rs` and `lurker/crates/lurker-core/src/actions/luks.rs` define LUKS slot checks and replacement.
- `lurker/crates/lurker-core/src/actions/freebsd.rs` and `lurker/crates/lurker-core/src/actions/apple.rs` distinguish GELI and Apple operations.
- `DIRECTIVES/SPECS/CATALOGS/VAULTS.md` and `DIRECTIVES/SPECS/CATALOGS/FILESYSTEMS.md` describe platform and filesystem constraints.
