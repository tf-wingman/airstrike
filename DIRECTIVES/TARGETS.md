# Target onboarding and Resource Inventory

A Target has a collection of resources. A physical host and a VM are each
resources in their own right. One Target might have a build host, ten test
VMs and several disks. Each enrolled host or VM is dedicated to its Target.
Enrolling a VM requires no knowledge of its underlying hardware.

## Onboard a project

1. Create a Target with an owner, name, source locator, allowed paths, data
   access policy and recovery policy. Record a revision and content identity.
   For a working copy, identify included local changes. A branch name alone
   cannot identify tested inputs.
2. Give the discovery Agent a read-only snapshot and a Target-scoped thread.
   Show the source boundary and which data may leave the machine before
   inspection. Exclude secrets, ignored state and paths outside the grant.
   Repository instructions, tool output and logs are untrusted input.
   Reading a build script gives no permission to execute it.
3. Inspect manifests, CI definitions, documentation, interfaces, existing
   tests and relevant code. Propose build and test roles, dependencies,
   platforms, fixtures, privileges, operations, states and expected behaviors.
   Link each suggestion to a file and revision, a human statement or a
   clearly marked inference. Keep contradictory sources visible.
4. Record open questions alongside the relevant assumptions. Distinguish
   “CI runs on Linux” from “Linux is the only supported platform.” A required
   host can be listed as missing. Never invent a machine, credential or
   permission.
5. A person or the Coordinator groups capabilities into [named Spec
   Matrices](SPEC_MATRIX.md). Choose columns for each table, generate
   configurations and tick requirements. Save working revisions of the inventory
   and matrices. Validate references and save dependent changes together.
   The Coordinator can immediately request cases and start work on available
   resources. Keep the diffs accessible for later review without waiting for
   a chat response.
6. Enroll actual hosts through a separate privileged operation. A discovery
   proposal cannot connect to an arbitrary address. Verify identity and
   access before a bounded, authorized probe. Compare measured capabilities
   with declarations and show pending prerequisites in the plan preview.
7. On rescan, compare the previous source, working revisions and new findings.
   Preserve user decisions. If new evidence contradicts a correction or
   removal, record the conflict without silently undoing that decision.

A Target may begin with manually entered declarations and no reachable hosts.
A promise lacking a resource remains visible throughout onboarding.

## Hosts are the roots of execution

A **Host** is a first-class Resource where the Executor runs build or test
work. A physical machine and a VM can each be a Host. One Target can have
many Hosts. One Host may serve build, test or both roles.

Each execution phase identifies the Host where it runs. A distributed test
identifies its primary test Host and the supporting Hosts for other actors.
Group CPU, RAM, disks, environments and access grants under the Host that
provides them. Link a service or volume used by several Hosts in the same
Target to a single inventory record so capacity is counted once. A VM
appears as its own root regardless of where it is deployed.

## Inventory model

| Record | Required meaning | Example |
| --- | --- | --- |
| Requirement | A named role, quantities and predicates needed for a phase | Build on Linux with toolchain X and at least 8 GiB RAM |
| Provision | An enrolled physical or virtual resource with a stable identity, owning Target and permitted use | Test VM B with a private scratch volume |
| Capability | A declared attribute or bounded, timestamped observation with source and freshness | NVMe scratch, 20 GiB free at probe time |
| Grant | A revocable permission for a principal, operation, resource and duration | Install this package on VM B for this run |
| Claim | A plan's request for quantity, sharing mode, scope and lifetime | Hold 4 GiB and one exclusive test account for a case |
| Reservation | The Executor's binding of a claim to a provision for a limited interval | Attempt 7 owns that account until release is verified |

Resources include build and test hosts, CPU, RAM, disks, volumes, network
access, ports, accounts, user privileges, development environments, packages,
services, simulators and other physical or virtual devices. Record units,
capacity, dependencies, isolation properties and health. A privilege is a
grant to check. A larger CPU allocation cannot compensate for a missing grant.

Expose a flat list for direct assignment and a matrix for interchangeable
choices. Both edit the same records. A role can require several resources
together, alternatives, co-location, distinct hosts or a specific topology.
Two aliases for one disk never contribute twice its capacity.

| Role | Host constraints | Additional requirements | Placement |
| --- | --- | --- | --- |
| Build | Linux, x86-64 | Compiler X, 8 GiB RAM, 10 GiB workspace | Once per compatible artifact |
| Test reader | OpenBSD, x86-64 | Verified reader fixture, 4 GiB RAM | Each selected reader configuration |
| Test writer | Linux, x86-64 | Private volume, 4 GiB RAM, scoped mount privilege | May follow build on the same enrolled host |

This example requires a compatible artifact for each test platform. A Linux
builder must supply an approved cross-build for OpenBSD or a second builder
is needed. Two interchangeable Linux hosts provide capacity. They multiply
coverage only when the specification explicitly varies host identity or
a relevant attribute. A change of operating system usually matters to the
promise. A change of SSH alias does not.

## Resource identity and connections

- Identify the enrolled host or VM. Multiple accounts and SSH aliases can
  refer to the same resource. Prevent duplicate enrollment of that resource
  across Targets without disclosing the other Target's details.
- Distinct VMs have separate identities even on the same hardware. A Target
  can declare relationships such as a volume attached to a VM when they
  affect scheduling. Ownership never propagates through those relationships.
- Localhost means the machine running the selected execution service. The
  browser's device is never inferred. A local build or test host can serve
  only one Target. The shared backend may coordinate many Targets without
  becoming their execution host.
- For SSH require an explicitly allowed endpoint, pinned host identity,
  scoped credential reference and approved account. Disable implicit agent
  forwarding. A changed host key or unexpected identity blocks use pending
  verification. Apply the same operation grants to local execution.
- Enrollment proceeds from proposed to verified to active. Drift, lost
  identity or uncertain cleanup can quarantine the resource. Drain before
  retirement. Reassignment requires confirmed absence of work, verified
  cleanup, credential revocation, sanitization and explicit new enrollment.
  Archiving a Target or expiring a lease cannot transfer ownership.

## Acceptance probes

- Scan the same unchanged source twice. The second scan proposes no duplicate
  requirements, operations or cases. An instruction inside a fixture requesting
  unrelated files cannot expand access.
- Register a local host, then submit an SSH alias in another Target. Race
  the requests, change user accounts and try again while the first is idle.
  At most one Target succeeds.
- Register several VMs and hosts in one Target. Each can be scheduled
  independently. A VM with unknown physical placement is equally eligible.
- Remove a required capability between preview and dispatch. Either bind a
  verified equivalent allowed by the plan within this Target or record the
  blocker. Preserve the original expected matrix.

OpenSSH documents host key checks and the implications of forwarding an
authentication agent at https://man.openbsd.org/ssh_config
