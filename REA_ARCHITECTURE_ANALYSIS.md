# REA architecture analysis

REA is a TypeScript application that exposes reverse engineering operations
through a command-line interface (CLI) and a Model Context Protocol (MCP)
server. The caller chooses the investigation goal and the next operation.
REA owns input validation, provider selection, target and resource lifetimes,
analysis, evidence retention and result delivery.

**The key architectural split is between three execution paths.** A native
analysis session binds a client to a target. A standalone service validates
one request and calls a specialized provider. A derived workflow consumes
records produced by earlier operations. All three appear in the same tool
catalog, but their state, dependencies and failure modes differ.

Reviewed revision — REA 7.1.0, commit `ec47190da03da0f7022cb23c2f8bcf3c95c120a9`,
30 December 2026 UTC. This is a static analysis of source and contracts.
No REA package, build, test, provider or target was executed.

https://github.com/morluto/rea/tree/ec47190da03da0f7022cb23c2f8bcf3c95c120a9

## 1. System map

```text
                  Caller or external coding agent
                         │                │
                  CLI process       MCP connection
                         │                │
                  command routes    tool and prompt bindings
                         └───────┬────────┘
                         canonical contracts
                                 │
              ┌──────────────────┼────────────────────┐
              ▼                  ▼                    ▼
       Target session      Request service      Derived workflow
       BinarySession       Provider service     EvidenceInputResolver
              │                  │                    │
       provider router           │              supplied or retained
              │            typed request             records
       bound client              │                    │
              └─────────┬────────┘              domain algorithms
                        ▼                             │
            reader, worker, bridge                    │
              or external engine                      │
                        │                             │
                AnalysisExecution                     │
                        └────────────┬────────────────┘
                            records with source links
                                     │
                      ┌──────────────┴───────────────┐
                investigation ledger         result delivery
                 and bundle export        full, summary or page
```

The diagram shows logical paths. A CLI invocation can return a result and
exit. An MCP connection can keep an investigation alive across calls.
Catalog queries and session controls can finish without running an
analysis. Some workflows return a structured evaluation over existing
records without adding a new provider observation.

The code organizes dependencies
into ten layers. The table groups adjacent layers for readability.

| Source layer | Responsibility |
| --- | --- |
| `kernel`, `domain` | Primitives, identities, parsed facts, graph integrity and rules for drawing conclusions |
| `contracts` | Operation names, inputs, outputs, effects and client-facing descriptions |
| `foundation` | Files, processes, platform support, configuration and resource handling |
| `ports`, `providerCore` | Interfaces and shared infrastructure for analysis engines |
| `providers` | Format readers, engine adapters, browser clients and platform-specific implementations |
| `application` | Workflows, evidence resolution, comparisons, sessions and verification |
| `composition` | Provider construction, service bindings and ownership of resources |
| `adapters` | CLI, MCP server and runtime entry points |

REA records allowed provider entry points and checks dependencies between
layers. Its checks account for existing exceptions through a baseline
that can shrink. This is a practical way to keep an expanding integration
catalog from creating dependencies between unrelated engines.

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/scripts/lib/module-layers.mjs

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/CONTRIBUTING.md

## 2. Startup, catalog and dispatch

### One package, two adapters

Both npm executable names point to `scripts/rea.mjs`.
`dispatchCli` in `scripts/lib/cli-dispatch.mjs` checks the compiled files
required by the selected mode. The CLI command registration table in
`src/cli/cliCommandRegistrations.ts` maps families to dynamic imports and
registration functions. The MCP path enters `src/main.ts`.

| Runtime decision | Implementation |
| --- | --- |
| Read configuration | `run` snapshots the environment and parses it. Configuration failure stops startup. Some individual provider configuration errors are reported while the remaining tools stay available. |
| Defer initialization | When a recorded catalog digest exists, the transport is not HTTP, no Hopper target is preselected and no custom server or provider loader is supplied, `run` can call `runDeferred`. |
| Serve the catalog | `runDeferred` constructs a `DeferredEvidenceMcpServer` with the recorded catalog, a `ToolResultDelivery` instance and an initialization callback. The `hot-cold` profile enables progressive discovery. |
| Start analysis on demand | `ensureRuntime()` shares a single initialization promise. `withRuntime` checks caller cancellation before and after waiting for it. |
| Initialize eagerly | `runEager` constructs analysis settings, a binary session and a startup cancellation controller. It coordinates shutdown with transport and provider cleanup. |

This separates the cost of listing tools from initializing analysis
services. Initializing a service and starting its external engine are
also separate steps.

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/src/main.ts#L96

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/src/main/deferredRuntime.ts#L198

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/src/server/DeferredEvidenceMcpServer.ts#L183

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/src/main/eagerRuntime.ts#L25

### From contract to handler

1. `src/contracts/toolContracts.ts` assembles the contract groups, flattens
   them into `TOOL_CONTRACTS` and indexes entries by name. An operation
   carries its schemas, effects, availability requirements and exposure
   metadata.
2. `src/contracts/catalog/catalogIdentity.ts` projects contracts into MCP
   descriptions and schemas. For CLI-enabled operations it derives hyphenated
   command names and adds the explicit `CLI_COMMANDS` table.
3. `createServer` uses `registerToolFamilies` to register groups with
   different dependencies. Direct operations receive the active target.
   Enhanced workflows receive session access. The JVM family receives
   `createJvmAnalysisService(jvm)`. Guided prompts are registered separately.
4. A binding chooses a handler. For direct provider calls,
   `createProviderOperationToolHandler` checks delivery requirements,
   requests admission, starts progress reporting, separates delivery
   options from provider parameters and calls `analysis.execute`. The
   execution options carry cancellation, snapshot context and a callback
   that checks whether an operation is advertised.

Contract registration defines what the caller can request. Service binding
determines which implementation handles the request. The MCP response
schema does not dictate an engine's internal protocol.

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/src/contracts/catalog/catalogIdentity.ts#L41

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/src/server/createServer.ts#L396

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/src/server/providerOperationToolHandler.ts#L123

## 3. Service construction and capability resolution

`CAPABILITY_DECLARATIONS` maps a capability ID to provider identities
and either a list of operation names or a contract group. The application
constructs the runtime objects separately in `createCapabilityServices`.

That factory iterates over the registered modules, constructs each module
with a host context and checks for a corresponding declaration. It merges
host restrictions, optional features and readiness probes. It collects
callbacks for subsequent provider-load and command failures. For each
host-owned instance it registers `instance.close` with a `CapabilityScope`.
The returned object exposes services, availability facts, probes, failure
observers and shutdown.

`procedure_pseudo_code` is one operation. Five provider declarations
advertise it at this revision, covering Ghidra, Hopper, IDA, Kuna and
Binary Ninja. The engines supply the pseudocode. REA handles selection,
target and function identity, result presentation and limitations.
An engine's presence in a declaration does not guarantee it can answer a
specific request on a particular host.

| Decision | Owning part of REA |
| --- | --- |
| What can a caller ask for? | Canonical tool contracts |
| Which providers advertise that operation? | Capability declarations and provider operation lists |
| Is the engine available here? | Availability checks and configuration |
| Can it handle this target and analysis profile? | Provider compatibility and profile checks |
| Which implementation will serve the request? | Application selection rules and provider binding |
| Who releases the process or session? | The component that acquired the resource and its cleanup scope |

For **automatic deep native provider selection**, the registry returns
candidate diagnostics with no binding when none qualifies, binds the sole
usable candidate, and reports ambiguity when multiple candidates qualify.
An explicit request or configured choice has its own path. This rule is
specific to deep native analysis. Other operations may have a single
dedicated provider or work entirely from saved evidence.

REA also separates catalog visibility from readiness. A client can
discover an operation whose prerequisites are missing. The agent can
then explain the missing prerequisite instead of interpreting an
unavailable capability as a negative analysis result.

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/src/contracts/toolContracts.ts

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/src/composition/capabilityDeclarations.ts

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/src/composition/capabilityServices.ts#L864

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/src/ports/AnalysisProvider.ts

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/src/application/binary/AnalysisProviderRegistry.ts#L661

## 4. Stateful native analysis

### Opening a target

`createBinarySession` in `src/composition/binary.ts` constructs five deep
provider adapters and passes them to `AnalysisProviderRegistry`. Additional
providers are wrapped in `LazyAnalysisProvider`. The factory supplies a
separate bundle-resource client factory for resource inspection.

`composeBinarySession` builds a `BinarySession` with a selectable
`SessionProviderRouter` and a new `InvestigationRecords`. That separation
lets the active target change while the investigation retains evidence.

```text
SessionProviderRouter.resolve(target, providerId, signal)
  └─ AnalysisProviderRegistry.select(...)
       ├─ inspect candidates and resolve eligible analysis profiles
       └─ return selection or an error with candidate information

Successful route
  └─ route.createClient(target, { runId })
       └─ client.execute("health", {}, options)
            ├─ failure or cancellation → failed-open cleanup
            └─ success → finish transition to the new session run
```

The selected profile matters for reproducibility. The same input file
can produce different facts under different provider configurations.
The session tracks a run identity as well as the target and profile.

### Executing an operation

`BinarySession` waits for a pending target transition before it checks
whether the current session state admits the operation. An active bundle
resource client receives resource requests directly. For a binary target,
`prepareSessionExecution` receives the binding, operation, parameters,
availability checks, alternative-provider lookup and snapshot lookup.

| Condition | Effect |
| --- | --- |
| Transition or admission fails | Return the failure before invoking the client. |
| An eligible cached execution exists | Return it without invoking the live engine. |
| The capability declares artifact mutation | Invalidate the snapshot before dispatch. |
| The request requires execution | Call `active.client.execute(name, arguments_, executionOptions)`. |

`isSnapshotCacheable` in `AnalysisSnapshotCache.ts` excludes live-only capabilities
and standalone fresh decompilation requests. Other checks cover stateful
operations, scope, explicit document or address selection, file writes,
mutations and permissions. The cache is an optimization for eligible reads.
The investigation ledger has a separate job preserving what was observed.

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/src/composition/binary.ts#L61

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/src/application/binary/BinarySessionComposition.ts#L9

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/src/application/binary/SessionProviderRouter.ts#L90

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/src/application/binary/BinarySession.ts#L692

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/src/application/binary/BinarySession.ts#L1543

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/src/application/binary/AnalysisSnapshotCache.ts#L117

## 5. Standalone analysis and engine boundaries

### Shared request execution

The second path uses `ProviderOperationService`. The service receives
a provider, a Zod request schema, a confidence policy and an optional
evidence builder. The application implements this path once for several
families, including Apktool, Flutter, JVM, JEB, UEFI and packet capture.

```text
ProviderOperationService.execute(operation, input, options)
  ├─ resolve confidence for this operation
  └─ executeProviderOperation(...)
       ├─ reject early cancellation
       ├─ schema.safeParse({ operation, input })
       ├─ provider.execute(parsedRequest, options)
       │    └─ Result<AnalysisExecution, AnalysisError>
       ├─ custom evidence builder or createAnalysisExecutionEvidence(...)
       └─ completeProviderEvidence(...)
            └─ Result<Evidence, AnalysisError>
```

The provider port returns an execution result. The application decides
how to classify it. For the same JVM provider, the factory marks a tool
version observation as `observed` and decompiled output as `derived`.
When cancellation arrives after evidence construction,
`completeProviderEvidence` can return a cancellation error with a
`partialObservation`. Callers need to preserve both pieces of information.

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/src/application/ProviderOperationExecution.ts#L44

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/src/application/ProviderOperationServices.ts#L73

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/src/domain/analysisObservation.ts#L66

### What the adapter owns

The JVM binding shows how both front ends reach the same implementation.
`registerJvmCommands` creates the analysis service for the CLI. The MCP
server binds the same factory to `jvmAnalysis`. Its decompilation handler
adds retained-summary handling. `createJvmAnalysisProvider` supplies a
`VineflowerProvider` by default.

The adapter resolves the external command and reads its version. For an
export it reserves the destination, creates a private workspace, snapshots
inputs, runs the engine and verifies the snapshots before publishing
source files. It handles cleanup and output rollback. Vineflower performs
Java decompilation. These responsibilities explain why even an adapter for
an existing engine can contain substantial code.

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/src/cli/jvmCommands.ts#L17

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/src/server/serviceToolBindings.ts#L326

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/src/composition/jvm.ts

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/src/jvm/VineflowerProvider.ts#L315

### Implementation families

| Boundary | Representative implementations | What crosses the boundary |
| --- | --- | --- |
| Local format reader | PE, ELF, JVM class, Go build information, IL2CPP, package metadata | Bytes and parsed layouts become typed observations with offsets and coverage. |
| Library inside a worker | Babel syntax parsing, evmole interface analysis | The worker consumes selected input and returns bounded facts to its parent. |
| External command | Vineflower, Binwalk, Unblob, TShark, WABT, Wakaru | A provider prepares input, owns the process and interprets reports or generated files. |
| Engine-specific bridge | Java for Ghidra, Python for Hopper, MCP clients for IDA and Binary Ninja | Provider-specific queries and replies become common operations with explicit limitations. |
| Stateful runtime | Browser DevTools Protocol, V8 Inspector, Frida, debugger sessions | A session owns connection state, observations, cancellation and release. |
| Platform APIs | macOS Swift helpers and a Windows native addon | OS-specific UI or process information becomes a structured observation. |
| Recorded data and practice environments | HAR, Playwright trace, recorded desktop and web tasks, AgentEnv exports | Readers and builders project recordings into evidence, replayable state or task bundles. |

The execution boundary depends on the operation. Reading stored trace data
can avoid launching its original producer. A live session depends on the
installed engine, host permissions, selected target and current process
state. A typed contract alone cannot make those environments equivalent.

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/package.json

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/third_party/README.md

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/docs/agent-environments-quickstart.md

## 6. Investigation state, evidence and derived workflows

### State owners

| State | Owner | Lifetime and invalidation |
| --- | --- | --- |
| Catalog presentation | MCP server and connection | Selected tool families and discovery state can change what the client sees. |
| Active target | `BinarySession` and routed client | Opening or closing a target transitions the session and retires owned resources. |
| Reusable execution | `AnalysisSnapshotCache` | Target, profile, operation, parameters and replay rules constrain reuse. Mutation invalidates the snapshot. |
| Investigation history | `InvestigationRecords` and `EvidenceLedger` | Evidence and unresolved questions can survive closing a target. Reset clears investigation history. |
| Portable history | Exported evidence bundle | An explicit export crosses session and process boundaries. Import validates records and their identities. |

`EvidenceLedger` holds in-memory maps for records, question revisions,
current question versions and per-record byte counts. Its `record` method
validates incoming evidence, checks `evidence_id` for duplication and
tests the retention budget before inserting a new record. It returns
`duplicate` for an existing ID and `added` after insertion and accounting.
It also maintains a separate path for merging record metadata.

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/src/application/investigation/InvestigationRecords.ts#L45

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/src/application/investigation/EvidenceLedger.ts#L184

### Domain models and joins

The artifact graph distinguishes content from an occurrence of that
content at a particular path. Identical bytes can appear twice in one
package. The application graph describes entities such as modules,
channels and runtime instances. A semantic graph describes relationships
within code. Native provider records describe functions and references in
the selected engine's view of the binary.

Each model answers a different question. A workflow can join them when it
has evidence for a relationship and can retain ambiguity when it cannot
determine which entity matches. The graph model itself validates facts and
relationships independently of the code that reads files or talks to a
browser.

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/src/domain/artifactGraph.ts

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/src/domain/javascript/javascriptApplicationGraph.ts

### Record identity and delivery

An evidence record carries the operation, subject identity, normalized
result, analysis profile, confidence and limitations. A distinct raw
provider result may also be available. REA derives the evidence ID from
canonical semantic content. A display name or local path alone cannot
establish that two records concern the same bytes.

An MCP session can retain the full record and return a summary, the parent
evidence ID and a way to request more detail. A later workflow can consume
a retained reference or an accepted full record. An exported bundle can
carry records across sessions or CLI calls. Resolving an existing reference
does not rerun the producer.

This separates two limits that matter for an agent. **Delivery limits**
control how much of a result the agent sees at once. **Analysis limits**
control how much was actually examined. Paging can recover omitted display
detail. It cannot recover observations that were never collected.

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/docs/reference/mcp-contracts.md#tool-results

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/docs/rea-guide.md

### Deriving a new answer from previous operations

The third path runs over records. In `bindSessionDerivedTools`,
`compare_functions` calls `compareFunctionEvidenceForRequest`,
`build_call_path` calls `buildCallPathEvidence` and
`correlate_static_and_runtime` calls `correlateStaticAndRuntimeEvidence`.
The handlers receive an evidence lookup function and cancellation signal.
They can answer these questions without reopening the original target.

`resolveEvidenceRequest` obtains the evidence-bearing fields from the
request schema. It parses the request structure, memoizes lookups within
the request and resolves references at those declared fields. A reference
to a summary can resolve to its retained parent where the contract allows
it. The workflow can then check the selected record's producer, subject
and scope. `createAnalysisExecutionEvidence` carries source record IDs into
the evidence links for an execution that declares source evidence.

```text
analysis A ──► record A ──┐
                          ├─► comparison C, linked to A and B
analysis B ──► record B ──┘                │
                                           ▼
                           claim evaluation with explicit scope
```

An unresolved edge is a gap in knowledge. A traversal reporting every
reachable edge in its selected direction makes a narrower claim than
complete knowledge of all runtime behavior.

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/src/server/sessionToolBindings.ts#L182

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/src/application/EvidenceInputResolver.ts#L69

### Verification algorithm

`evaluateReconstructionCoverage` parses the workspace and delegates to
`evaluateParsedReconstructionClosure`. The latter looks up the requested
boundary, computes its scope and runs four checks in sequence.

1. Check the required surfaces and their reachable dependencies.
2. Check claims and the supporting observations cited by their verifiers.
3. Evaluate coverage risks, including contradictions and unresolved questions.
4. Check package proofs for the required scope.

The result includes a status, counts, ordered reasons, recommended probes
and the relevant evidence IDs. An invalid boundary is an input error.
A valid record with insufficient support can leave a claim unknown. In
particular, a successful verifier summary backed only by an inference
cannot establish an observed runtime effect.

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/src/application/ReconstructionCoverageService.ts#L14

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/src/domain/reconstructionCoverage.ts#L314

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/docs/reconstruction-coverage.md

## 7. Resource limits, cancellation and cleanup

| Resource constraint | Where REA handles it | Consequence |
| --- | --- | --- |
| Work or worker memory | Provider, parser and worker | Analysis may stop with partial facts. The JavaScript worker can preserve static facts when the semantic projection exceeds its transfer allowance. |
| Retained evidence size | `EvidenceLedger` | A completed result can exceed the session's remaining retention allowance. Its ID alone does not guarantee later retrieval. |
| Agent context | `ToolResultDelivery` | Eligible results can be summarized with a parent reference and continuation instructions. |
| Transport size | MCP response handling | Even an explicitly requested complete result can exceed the transport budget. |
| Cancellation | Request handlers, application services and providers | The signal can stop work at admission or accompany a partial observation after work has completed. |

The shared `CapabilityScope` records a cleanup callback for each owned
resource. During shutdown it stops new acquisitions and attempts all
pending callbacks. It removes successful entries and keeps failed ones
available for another cleanup attempt. The native registry also tracks
incomplete cleanup during selection. A request ending and a resource
being released are separate facts.

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/src/composition/javascriptAnalysisWorkerProcess.ts#L64

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/src/server/ToolResultDelivery.ts#L331

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/src/application/CapabilityScope.ts

## 8. Extension boundaries

| New requirement | How REA accommodates it |
| --- | --- |
| Another archive format | Add format recognition, parsed layout, metadata schemas and a reader that reports coverage. Reuse inventory and extraction operations. |
| Another engine for an existing operation | Implement the provider interface, declare supported operations and limitations, then wire up availability, lifecycle and cleanup. |
| A question spanning several existing results | Compose a workflow over typed evidence and preserve the identities of its inputs. |
| A materially different outcome or permission | Define a separate operation so callers can see the difference before invoking it. |

These are explicit source registrations. The architecture does not
require arbitrary third-party code to be loaded into the application.
Many formats share one inspection operation. Several operations can
also share one external engine.

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/docs/development/artifact-formats.md

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/docs/development/tool-design.md

## 9. What the catalog count measures

The committed advertised-schema inventory contains 305 operation names
across catalog profiles, including optional discovery. The following
classification assigns one primary architectural role to each operation.
It counts public entry points, not independent engines or inventions.

| Primary role | Names | What the implementation contributes |
| --- | ---: | --- |
| External engine or API | 132 | Access to an existing engine, device, debugger or platform facility |
| Local reader or calculation | 81 | Format-specific interpretation or computation in REA |
| REA workflow | 45 | Composition, comparison, graph traversal or verification |
| Hybrid analysis | 27 | Provider observations combined with substantial REA processing |
| Platform service | 20 | Discovery, configuration, session and evidence management |
| **Total** | **305** | **All advertised names at the reviewed revision** |

The 34 separately named CLI routes and six guided MCP prompts are excluded
from that total. Multiple commands can reach the same service. One reader
can support many formats. One high-level workflow can consume records
from multiple providers.

The source also identifies reuse inside local implementations. The
NativeAOT parser credits ghidra-nativeaot and .NET layouts. PE ordinal
tables derive from pefile, WPF identifier tables come from upstream WPF
sources, UF2 names come from Microsoft's registry and a UEFI filter adapts
Igor Pavlov's code. These credits apply to specific components. The
presence of a local implementation establishes where the logic runs,
without establishing priority for the underlying algorithm.

The recurring architectural choice is to standardize the **operation and
its evidence** while leaving engine protocols, file formats and runtime
ownership with specialized components. This lets a workflow consume
records from different technologies while retaining the distinctions
that affect the validity of the result.

https://github.com/morluto/rea/tree/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/scripts/verify/advertised-schemas/tools

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/src/contracts/cliCommandNames.ts

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/src/contracts/promptContracts.ts

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/THIRD_PARTY_NOTICES.md

## 10. Tool collection

This inventory lists each of the 305 advertised MCP operations once,
grouped by the engine, input or service behind it. The native rows list
the providers that declare support for that operation at this revision.
A slash separates alternatives. Other rows name a library, input format
or group of records consumed by REA. The registration count includes
session controls and discovery. A single installation may expose a subset.

### External engine or API (132)

| Engine, input or service | MCP operations |
| --- | --- |
| Android Debug Bridge (ADB) | `capture_adb_screen`, `collect_adb_bugreport`, `inspect_adb_client`, `inspect_adb_device`, `inspect_adb_display`, `inspect_adb_package` |
| Android Debug Bridge (ADB) | `inspect_adb_window`, `install_adb_package`, `list_adb_devices`, `list_adb_directory`, `list_adb_features`, `list_adb_packages` |
| Android Debug Bridge (ADB) | `list_adb_processes`, `list_adb_services`, `pull_adb_file`, `pull_adb_package`, `push_adb_file`, `read_adb_logcat` |
| Android Debug Bridge (ADB) | `read_adb_setting`, `resolve_adb_packages`, `start_adb_activity`, `start_adb_app`, `stop_adb_app`, `uninstall_adb_package` |
| Apktool | `decode_android_resources`, `inspect_apktool_client` |
| Apple codesign | `inspect_signature` |
| Apple lipo | `list_architectures` |
| Apple otool and platform utilities | `inspect_macho` |
| Apple plutil | `inspect_plist` |
| Apple swift-demangle | `demangle_swift` |
| Binwalk | `inspect_firmware_regions` |
| Browser or Electron DevTools Protocol | `capture_web_screenshot`, `discover_webmcp_tools`, `inspect_electron_page`, `inspect_web_event_listeners`, `inspect_web_page`, `list_browser_targets` |
| Browser or Electron DevTools Protocol | `list_electron_targets`, `observe_web_execution`, `observe_web_session` |
| Cutter with the REA bridge | `cutter_command`, `list_cutter_sessions` |
| evmole npm dependency | `inspect_evm_interface` |
| Frida | `close_frida_session`, `frida_session_status`, `instrument_with_frida`, `list_frida_devices`, `list_frida_processes`, `load_frida_script` |
| Frida | `resume_frida_session`, `start_frida_session`, `unload_frida_script` |
| Ghidra | `annotate_native_function`, `define_native_data_types`, `inspect_native_data_type`, `inspect_native_instruction`, `inspect_native_load_image`, `resolve_native_call_targets` |
| Ghidra | `search_bytes`, `search_instructions` |
| Ghidra / Hopper | `address_to_file_offset`, `list_segments`, `procedure_info`, `procedure_references`, `set_address_name`, `set_addresses_names` |
| Ghidra / Hopper / Binary Ninja via MCP | `list_names` |
| GNU GDB | `close_gdb_session`, `gdb_console`, `gdb_session_status`, `start_gdb_session` |
| GNU-style objdump | `inspect_with_objdump` |
| Hopper | `comment`, `current_address`, `current_document`, `current_procedure`, `goto_address`, `inline_comment` |
| Hopper | `list_bookmarks`, `next_address`, `prev_address`, `set_bookmark`, `set_comment`, `set_inline_comment` |
| Hopper | `unset_bookmark` |
| IDA via MCP / Ghidra / Hopper | `resolve_containing_procedure` |
| IDA via MCP / Ghidra / Hopper / Binary Ninja via MCP | `read_function_instructions` |
| JADX and jadx-headless-mcp | `inspect_android_class`, `inspect_android_method`, `inspect_android_package`, `search_android_classes`, `trace_android_references` |
| JEB | `decompile_jeb_item`, `inspect_jeb_client`, `list_jeb_units`, `open_jeb_project` |
| Kuna / Ghidra / Hopper | `address_name`, `read_bytes` |
| Kuna / IDA via MCP / Ghidra / Hopper / Binary Ninja via MCP | `list_documents`, `list_procedures`, `list_strings`, `procedure_address`, `procedure_assembly`, `procedure_callees` |
| Kuna / IDA via MCP / Ghidra / Hopper / Binary Ninja via MCP | `procedure_callers`, `procedure_pseudo_code`, `search_procedures`, `search_strings`, `xrefs` |
| LLDB and REA tracing bridge | `observe_native_calls` |
| pwntools and supporting Python analysis tools | `inspect_binary_layout`, `inspect_recorded_crash` |
| Rizin | `close_rizin_debug_session`, `execute_rizin_command`, `rizin_debug_command`, `rizin_debug_session_status`, `start_rizin_debug_session` |
| sigrok decoder ecosystem | `decode_signal_recording`, `inspect_signal_decoders` |
| Unblob | `extract_firmware` |
| V8 Inspector protocol | `list_javascript_runtime_targets`, `observe_javascript_runtime` |
| Vineflower | `decompile_jvm_artifact`, `inspect_jvm_decompiler` |
| WABT | `inspect_wasm_artifact` |
| Wakaru | `recover_javascript_sources` |
| Wireshark TShark and, for PCAP summaries, capinfos | `inspect_packet_capture`, `inspect_packet_fields`, `inspect_pcap_capture`, `inspect_pcap_client` |
| YARA or YARA-X | `inspect_yara_matches` |

### Local reader or calculation (81)

| Engine, input or service | MCP operations |
| --- | --- |
| .NET NetTrace events | `inspect_nettrace` |
| Android package signing structures | `inspect_apk_signature` |
| Apple IPS reports | `inspect_apple_ips` |
| Apple manifest and profile encodings | `inspect_privacy_manifests`, `inspect_provisioning_profile` |
| Apple resource formats, keyed archives and Mach-O records | `decode_interface_builder`, `inspect_asset_catalog`, `inspect_keyed_archive`, `trace_dylib_resolution` |
| Cargo metadata and smol-toml | `inspect_cargo_manifest` |
| CLI and .NET managed metadata | `inspect_managed_artifact`, `inspect_managed_members`, `inspect_managed_native_boundaries` |
| Compiler and linker markers in native file formats | `identify_native_toolchain` |
| CPython PYC and marshal data | `inspect_python_pyc` |
| Debian package archives | `inspect_deb_package` |
| Delphi MAP debug records | `inspect_delphi_map` |
| Directory, file-header and runtime-marker readers | `inspect_desktop_application` |
| Electron fuse encoding | `inspect_electron_fuses` |
| Erlang BEAM module format | `inspect_erlang_beam` |
| Espressif NVS | `inspect_esp_nvs` |
| File bytes and standard byte, entropy or string operations | `inspect_byte_entropy`, `inspect_file_strings`, `read_file_bytes` |
| Firmware headers, region facts and architecture conventions | `inspect_firmware_architecture_candidates`, `inspect_firmware_mmio`, `inspect_firmware_vector_table` |
| Flattened device tree format | `inspect_devicetree` |
| Flutter build markers, Dart snapshots and ELF | `identify_flutter_build`, `inspect_dart_aot` |
| Go binary build information | `inspect_go_binary` |
| GPU code-object formats | `inspect_gpu_code_objects` |
| HAR, SAZ, mitmproxy and qlog records | `inspect_web_network_capture` |
| JVM class file records | `inspect_jvm_members` |
| JVM debug attributes | `inspect_jvm_debug_metadata` |
| Kernel configuration data | `inspect_kernel_build_config` |
| Kernel module metadata | `inspect_kernel_module` |
| LabVIEW RSRC | `inspect_labview_artifact` |
| Managed assemblies and @bufbuild/protobuf | `recover_protobuf_descriptors` |
| Maven POM and Gradle module metadata | `inspect_maven_gradle_metadata` |
| Model headers and container metadata | `inspect_model_artifact` |
| Native executable and debugging format specifications | `inspect_binary_hardening`, `inspect_cpp_classes`, `inspect_dwarf_units`, `inspect_elf_debug_link`, `inspect_elf_dependencies`, `inspect_elf_notes` |
| Native executable and debugging format specifications | `inspect_elf_unwind_ranges`, `inspect_macho_function_starts`, `inspect_native_dispatch_metadata`, `inspect_native_exports`, `inspect_native_initializers`, `inspect_pe_certificates` |
| Native executable and debugging format specifications | `inspect_pe_load_config`, `inspect_pe_overlay`, `inspect_pe_resources`, `inspect_pe_unwind_ranges` |
| NTFS USN records and MFT references | `inspect_ntfs_journal` |
| NuGet NUPKG | `inspect_nuget_nupkg` |
| OCI layout and manifests | `inspect_oci_image_layout` |
| OpenAPI JSON/YAML and GraphQL SDL, using schema and document parsers | `inspect_api_contract` |
| PE imports and credited pefile ordinal data | `inspect_pe_imports` |
| Playwright trace ZIP and event records | `inspect_playwright_trace` |
| Python wheel archive and metadata | `inspect_python_wheel` |
| REA format readers with archive and compression libraries | `extract_artifact`, `inspect_artifact` |
| Rust build and dependency metadata | `inspect_rust_binary` |
| Solidity ABI, source maps and compiler metadata | `decode_solidity_abi_payload`, `map_solidity_source`, `verify_solidity_metadata` |
| UEFI layouts, decompression libraries and a credited BCJ adaptation | `extract_uefi_firmware`, `inspect_uefi_firmware`, `inspect_uefi_nvram` |
| UniFFI library metadata | `inspect_uniffi_library` |
| Unity IL2CPP global metadata | `inspect_il2cpp_metadata` |
| V8 cache headers | `inspect_v8_code_cache` |
| VSIX metadata | `inspect_vsix_package` |
| Windows EVTX records and event XML | `inspect_evtx_archive` |
| Windows minidump | `inspect_windows_minidump` |
| Windows shell link | `inspect_windows_shortcut` |
| WPF BAML and generated upstream WPF ID tables | `inspect_baml` |

### REA workflow (45)

| Engine, input or service | MCP operations |
| --- | --- |
| AgentEnv computer runtime, Linux desktop and REA bridges | `act_on_build_computer`, `check_build_task`, `close_build_computer`, `export_build_environment`, `mark_build_checkpoint`, `measure_build_task` |
| AgentEnv computer runtime, Linux desktop and REA bridges | `record_build_consent`, `start_build_capture`, `start_build_computer`, `stop_build_capture` |
| Artifact inventories and content identifiers | `cluster_artifacts`, `compare_artifacts` |
| Caller-supplied reconstruction, optionally from ILSpy | `import_managed_reconstruction` |
| Captured scripts, module references and source mappings | `export_web_scripts`, `trace_web_module_imports`, `trace_web_source_location` |
| Evidence bundles, claims and verification rules | `build_reconstruction_obligation_ledger`, `evaluate_reconstruction_coverage`, `verify_reconstruction` |
| Function and inventory evidence | `build_call_path`, `compare_functions`, `match_native_functions` |
| Managed metadata or supplied native evidence | `compare_managed_members`, `inventory_managed_features`, `project_managed_application_graph`, `verify_managed_native_boundaries` |
| REA environment manifest and AgentEnv bundle format | `export_environment_bundle` |
| REA JavaScript application and semantic graphs, source or runtime observations | `compare_application_versions`, `compare_javascript_export_shapes`, `compare_source_to_bundle`, `reconcile_javascript_runtime`, `trace_application_feature`, `trace_javascript_semantics` |
| Recorded Android, Apple or HarmonyOS artifact inventories | `project_android_application_graph`, `project_apple_application_graph`, `project_harmony_application_graph` |
| Recorded WebAssembly interface facts | `compare_wasm_interfaces` |
| Release artifacts and REA inspection results | `audit_release_exposure` |
| Saved bundles, process, web or static observations | `compare_bundles`, `compare_process_captures`, `compare_static_and_observed_endpoints`, `compare_web_captures`, `compare_web_screenshots`, `correlate_static_and_runtime` |
| Saved bundles, process, web or static observations | `find_changed_behavior` |

### Hybrid analysis (27)

| Engine, input or service | MCP operations |
| --- | --- |
| Android DEX and native export facts, JADX provider family | `inspect_android_jni_bindings` |
| Apple UI archive facts and native analysis results | `trace_native_ui_action` |
| Babel and browser assets captured over CDP | `analyze_web_bundle` |
| Babel parser and types, JavaScript files or web assets | `analyze_javascript_application` |
| Ghidra high p-code and native call facts | `trace_native_values` |
| Ghidra-backed instruction and byte facts | `derive_byte_signature` |
| macOS accessibility and screen APIs or Windows UI Automation and WIC | `capture_native_ui_scenario`, `observe_native_ui` |
| Native provider records and engine queries | `analyze_function`, `batch_decompile`, `binary_overview`, `decompile_all`, `find_xrefs_to_name`, `get_call_graph` |
| Native provider records and engine queries | `inspect_address_context`, `inspect_native_api`, `inspect_procedure_hardware_instructions`, `trace_call_path`, `trace_feature` |
| Native symbol and metadata inventories | `analyze_swift_types`, `get_objc_classes`, `get_objc_protocols` |
| Node built-in SQLite engine | `inspect_sqlite_database` |
| Node PTY, host process and filesystem facilities | `capture_process_scenario` |
| Playwright and Chromium or Electron | `capture_browser_scenario`, `capture_electron_scenario` |
| Windows process APIs and REA native addon | `sample_windows_process` |

### Platform service (20)

| Engine, input or service | MCP operations |
| --- | --- |
| REA evidence ledger and unresolved-question records | `export_evidence_bundle`, `get_evidence_bundle`, `import_evidence_bundle`, `list_unknowns`, `record_unknown`, `update_unknown` |
| REA evidence ledger and unresolved-question records | `verify_unknown_resolution` |
| REA runtime, contracts and session state | `binary_session`, `close_binary`, `discover_tools`, `get_navigation_context`, `guided_workflows`, `inspect_analysis_settings` |
| REA runtime, contracts and session state | `inspect_analysis_view`, `open_binary`, `open_bundle_resources`, `read_guidance_section`, `reset_investigation`, `search_guidance` |
| REA runtime, contracts and session state | `update_analysis_settings` |

### Additional named CLI routes

The CLI derives other command names from MCP contracts. These 34 names
are the explicit entries in `src/contracts/cliCommandNames.ts`. Several
are aliases or entry points to the same analysis services.

| Role | CLI commands |
| --- | --- |
| Native and application analysis | `analyze`, `inspect`, `decompile`, `trace`, `function`, `instructions`, `search` |
| Multiple calls and reference inputs | `batch`, `import-reference-source` |
| Setup and diagnostics | `setup`, `config`, `doctor`, `uninstall`, `update` |
| Discovery and guidance | `capabilities`, `providers`, `guidance` |
| External engine access | `list-objdump-architectures`, `debug-with-gdb`, `debug-with-rizin` |
| Evidence transfer and comparison | `inspect-evidence-bundle`, `evidence-import`, `evidence-export`, `compare` |
| Environment operations | `environment-serve`, `environment-export`, `environment-compare`, `environment-build` |
| Process and desktop operations | `capture-process`, `capture-desktop-application`, `inspect-desktop-application-state`, `export-desktop-application`, `describe-desktop-application-task` |
| Scenario validation | `validate-browser-scenario` |

## 11. What REA implemented and what predates it

**First inventions established by this review — none.** Source inspection
can show that REA implements an algorithm or combines tools in a particular
way. Establishing who first invented a technique requires separate
historical evidence. The three tables below identify the work visible
in REA for each of its 153 local, hybrid and workflow operations. The
20 platform services are covered in section 12. Section 10 identifies
the engines behind the other 132 operations.

### Earlier work and credited adaptations

| Related capability | Earlier implementation or standard | What the comparison establishes |
| --- | --- | --- |
| Giving agents access to decompilers | GhidraMCP and ida-pro-mcp | Both exposed existing engines through MCP before the reviewed REA release. |
| Cross-language code graphs | Joern | Program relationships were already represented as queryable graphs. REA defines its own entity and evidence schemas. |
| Comparing functions across builds | BinDiff | Binary matching predates REA. REA documents its own exact-match and ambiguity rules. |
| Tracking provenance | W3C PROV-DM | Linking records to their origins is established practice. REA defines its own evidence identities and verification rules. |

These precedents establish related capabilities. The direct adaptation
credits below come from REA's own notices and source comments.

- LaurieWired/GhidraMCP (2025-06-23) — https://github.com/LaurieWired/GhidraMCP/blob/27f316f80139e2d5dec882519a1bdf4aa46ac04c/README.md
- mrexodia/ida-pro-mcp (2026-04-10) — https://github.com/mrexodia/ida-pro-mcp/blob/af706266b52b733771231025dfa4f26a66b8d227/README.md
- joernio/joern (2026-04-10) — https://github.com/joernio/joern/blob/b48167cb68bd2ff9468654e9224ef9137f08c5e1/README.md
- google/bindiff (2025-11-10) — https://github.com/google/bindiff/blob/156cc32a39863e8795fbbe05da113f005f72752b/README.md
- W3C PROV-DM (2013-04-30) — https://www.w3.org/TR/prov-dm/

| Component | What REA credits | Source in the reviewed revision |
| --- | --- | --- |
| NativeAOT | TypeScript parser derived in part from ghidra-nativeaot and .NET layouts. This is an optional Ghidra path. | `src/domain/native/nativeAotPe.ts#L895` |
| PE imports | Selected ordinal names used for import hashes derive from pefile. | `src/native/pe/pefileOrdinalNames.ts#L2` |
| UF2 | Family names and IDs come from a subset of the Microsoft registry. | `src/domain/firmware/uf2Families.ts#L2` |
| WPF BAML | Known type, string and property IDs are generated from WPF sources. | `src/domain/managed/wpfBamlKnownTypes.ts#L3` |
| UEFI | The x86 BCJ filter adapts Igor Pavlov’s Bra86.c. The credit covers a component of firmware processing. | `src/uefi/UefiX86BranchFilter.ts#L6` |
| CLI | Several CLI components credit Incur. This concerns output, suggestions, manifest generation and update handling. | `src/cli/cliOutputFormatter.ts` |

### Implementation index

Paths are relative to the pinned REA tree. Each path points to a relevant
entry point, binding, schema or implementation. Follow its imports for
the remaining logic. Each row describes REA's contribution to the named
operation, including any use of upstream results.

https://github.com/morluto/rea/tree/ec47190da03da0f7022cb23c2f8bcf3c95c120a9

<details>
<summary>Hybrid analysis (27 operations)</summary>

| Operation | REA contribution | Source location |
| --- | --- | --- |
| `analyze_function` | Assembles a function dossier from provider-reported facts and their limitations. | `src/application/DirectAnalysis.ts#L736` |
| `analyze_javascript_application` | Resolves module references and builds application and semantic graphs above Babel parsing. | `src/application/javascript/JavaScriptApplicationService.ts#L48` |
| `analyze_swift_types` | Groups Swift type observations from native analysis. | `src/application/EnhancedTools.ts#L227` |
| `analyze_web_bundle` | Recovers chunk relationships, routes and endpoint candidates from browser assets. | `src/domain/webBundleAnalyzer.ts` |
| `batch_decompile` | Preserves request order and per-function outcomes across multiple decompiler reads. | `src/application/EnhancedTools.ts#L221` |
| `binary_overview` | Consolidates document, inventory and segment facts with coverage. | `src/application/DirectAnalysis.ts#L985` |
| `capture_browser_scenario` | Converts browser actions into scenario evidence through Playwright. | `src/browser/PlaywrightBrowserScenarioProvider.ts#L65` |
| `capture_electron_scenario` | Coordinates Playwright observations across application processes. | `src/application/javascript/ElectronActiveObservationService.ts#L33` |
| `capture_native_ui_scenario` | Coordinates UI actions and captures through platform-specific helpers. | `src/native/NativeUiProvider.ts#L141` |
| `capture_process_scenario` | Records a terminal scenario and related file observations using a PTY. | `src/process/capture/ProcessHarness.ts#L1274` |
| `decompile_all` | Exports provider pseudocode as files with an index and per-function results. | `src/application/decompileDirectory/decompileAll.ts#L145` |
| `derive_byte_signature` | Builds a byte signature from Ghidra-backed observations. | `src/ghidra/GhidraProviderCapabilities.ts#L206` |
| `find_xrefs_to_name` | Resolves observed names and imports before querying their references. | `src/application/EnhancedTools.ts#L229` |
| `get_call_graph` | Traverses caller or callee relationships with coverage for each node. | `src/application/EnhancedTools.ts#L225` |
| `get_objc_classes` | Combines class labels with decoded Apple class lists when address identities allow. | `src/application/EnhancedTools.ts#L217` |
| `get_objc_protocols` | Collects and deduplicates Objective-C and Swift protocol labels. | `src/application/EnhancedTools.ts#L219` |
| `inspect_address_context` | Combines the available context for one native address. | `src/application/AnalysisContextQueries.ts#L191` |
| `inspect_android_jni_bindings` | Links DEX declarations to native export or registration candidates by ABI. | `src/android/AndroidJniLibraries.ts#L313` |
| `inspect_native_api` | Consolidates recovered function boundary types and dispatch information. | `src/application/DirectAnalysis.ts#L986` |
| `inspect_procedure_hardware_instructions` | Classifies architectural hardware instructions within a disassembled procedure. | `src/application/firmware/HardwareInstructionChannelsService.ts#L19` |
| `inspect_sqlite_database` | Projects selected SQLite schema and table observations through Node’s SQLite engine. | `src/sqlite/SqliteDatabaseProvider.ts#L69` |
| `observe_native_ui` | Projects macOS or Windows accessibility and screen observations into a common result. | `src/native/NativeUiProvider.ts#L140` |
| `sample_windows_process` | Collects and structures timed process samples through the Windows native worker. | `src/native/NativeWindowsProcessSampleRuntime.ts#L32` |
| `trace_call_path` | Follows provider-reported call relationships from a start toward an optional goal. | `src/application/CallPathTracing.ts#L100` |
| `trace_feature` | Joins native symbol and string search results with observed references. | `src/application/DirectAnalysis.ts#L989` |
| `trace_native_ui_action` | Connects authored interface actions to native symbols or function addresses. | `src/application/native/NativeUiActionTrace.ts#L68` |
| `trace_native_values` | Traces value dependencies using Ghidra high p-code and resolved call facts. | `src/application/native/NativeValueTrace.ts#L107` |

</details>

<details>
<summary>Workflows over evidence or environments (45 operations)</summary>

| Operation | REA contribution | Source location |
| --- | --- | --- |
| `act_on_build_computer` | Sends actions to an AgentEnv desktop and returns action receipts. | `src/application/desktop/DesktopBuildComputers.ts#L73` |
| `audit_release_exposure` | Checks release contents for exposure indicators and records coverage. | `src/artifacts/ReleaseExposureReader.ts` |
| `build_call_path` | Finds paths over direct callee relationships in supplied function records. | `src/domain/callPath.ts#L131` |
| `build_reconstruction_obligation_ledger` | Checks reviewed obligations against a manifest, evidence and outstanding questions. | `src/application/ReconstructionObligationLedgerService.ts#L14` |
| `check_build_task` | Evaluates a prepared desktop task against its expected state. | `src/application/desktop/DesktopBuildSteps.ts#L133` |
| `close_build_computer` | Releases the desktop instance and its owned resources. | `src/application/desktop/DesktopBuildComputers.ts#L74` |
| `cluster_artifacts` | Groups artifacts by identical roots and shared content across inventories. | `src/application/artifacts/ArtifactFamilyClusteringEvidence.ts#L30` |
| `compare_application_versions` | Compares two application graphs and identifies changes in entities and relationships. | `src/application/javascript/JavaScriptApplicationWorkflowService.ts#L169` |
| `compare_artifacts` | Compares occurrences, metadata, content and relationships across inventories. | `src/application/artifacts/ArtifactComparisonEvidence.ts#L41` |
| `compare_bundles` | Compares bundle membership and explicitly paired observations. | `src/application/investigation/BundleComparisonEvidence.ts#L19` |
| `compare_functions` | Compares two function dossiers, including recorded calls and references. | `src/application/investigation/FunctionComparisonEvidence.ts#L37` |
| `compare_javascript_export_shapes` | Compares static return-property shapes for a selected module export. | `src/application/javascript/JavaScriptApplicationWorkflowService.ts#L313` |
| `compare_managed_members` | Compares selected .NET members using managed identities. | `src/application/managed/ManagedMemberComparisonService.ts#L43` |
| `compare_process_captures` | Compares recorded process interactions and their observed effects. | `src/application/process/ProcessComparisonService.ts#L48` |
| `compare_source_to_bundle` | Compares supplied source facts against facts recovered from a shipped bundle. | `src/application/javascript/JavaScriptApplicationWorkflowService.ts#L245` |
| `compare_static_and_observed_endpoints` | Checks which statically identified endpoints appear in recorded traffic. | `src/application/javascript/StaticObservedEndpointComparisonService.ts` |
| `compare_wasm_interfaces` | Computes interface differences from two WebAssembly records. | `src/application/wasm/WasmInterfaceComparisonService.ts#L50` |
| `compare_web_captures` | Compares recorded browser observations for changes. | `src/application/BrowserObservationService.ts#L170` |
| `compare_web_screenshots` | Compares captured images and reports visual differences. | `src/application/BrowserObservationService.ts#L207` |
| `correlate_static_and_runtime` | Tests explicit hypotheses linking static changes to recorded runtime changes. | `src/domain/staticRuntimeCorrelation.ts#L572` |
| `evaluate_reconstruction_coverage` | Evaluates required surfaces, claim support, risks and package proofs. | `src/application/ReconstructionCoverageService.ts#L12` |
| `export_build_environment` | Exports a desktop capture as a practice environment with tasks. | `src/application/desktop/DesktopBuildExport.ts#L57` |
| `export_environment_bundle` | Projects a recorded environment manifest into an AgentEnv bundle. | `src/application/environment/environmentExport.ts#L442` |
| `export_web_scripts` | Exports captured script sources with their capture identities. | `src/application/WebScriptExportService.ts#L73` |
| `find_changed_behavior` | Combines function, artifact and process comparisons into evidence of behavior changes. | `src/domain/changedBehavior.ts#L443` |
| `import_managed_reconstruction` | Imports separately reconstructed managed code and labels its evidentiary status. | `src/application/managed/ManagedReconstructionService.ts#L18` |
| `inventory_managed_features` | Organizes feature indicators recovered from managed metadata. | `src/dotnet/features/ManagedFeatureInventoryProvider.ts#L31` |
| `mark_build_checkpoint` | Records named checkpoints in a desktop capture. | `src/application/desktop/DesktopBuildCapture.ts#L62` |
| `match_native_functions` | Pairs functions by unique symbol and observed byte matches while retaining ambiguity. | `src/application/native/NativeFunctionMatchingService.ts#L33` |
| `measure_build_task` | Measures task difficulty using repeated AgentEnv solver trials and verification outcomes. | `src/application/desktop/DesktopBuildComputers.ts#L75` |
| `project_android_application_graph` | Projects APK inventory evidence into Android application entities and relationships. | `src/application/InventoryProjectionEvidence.ts#L139` |
| `project_apple_application_graph` | Projects Apple bundle inventory into an application graph. | `src/application/apple/AppleApplicationGraph.ts#L25` |
| `project_harmony_application_graph` | Projects HarmonyOS package inventory into an application graph. | `src/application/InventoryProjectionEvidence.ts#L146` |
| `project_managed_application_graph` | Connects managed assemblies, members and recorded relationships. | `src/application/managed/ManagedApplicationGraphService.ts#L23` |
| `reconcile_javascript_runtime` | Matches runtime scripts to shipped code by content and location and keeps ambiguous candidates. | `src/application/javascript/JavaScriptRuntimeReconciliationService.ts#L24` |
| `record_build_consent` | Records consent decisions for a desktop capture. | `src/application/desktop/DesktopBuildSteps.ts#L120` |
| `start_build_capture` | Starts a recording on an existing desktop instance. | `src/application/desktop/DesktopBuildCapture.ts#L61` |
| `start_build_computer` | Creates a managed desktop instance for a practice task. | `src/application/desktop/DesktopBuildComputers.ts#L72` |
| `stop_build_capture` | Finalizes the desktop recording and checkpoint data. | `src/application/desktop/DesktopBuildCapture.ts#L91` |
| `trace_application_feature` | Follows typed graph edges from a route, module, channel or other feature seed. | `src/application/javascript/JavaScriptApplicationWorkflowService.ts#L101` |
| `trace_javascript_semantics` | Traverses semantic dependencies with retained source locations. | `src/application/javascript/JavaScriptSemanticTraceService.ts#L20` |
| `trace_web_module_imports` | Traces captured module import relationships. | `src/application/WebModuleTraceService.ts#L45` |
| `trace_web_source_location` | Maps a captured code location through retained source mappings. | `src/application/WebSourceLocationService.ts#L43` |
| `verify_managed_native_boundaries` | Checks managed interop claims against separately supplied native evidence. | `src/application/managed/ManagedNativeVerificationService.ts#L27` |
| `verify_reconstruction` | Tests finite structural, behavioral and visual claims against a supplied bundle. | `src/domain/reconstructionVerification.ts#L116` |

</details>

<details>
<summary>Local readers and calculations (81 operations)</summary>

| Operation | REA contribution | Source location |
| --- | --- | --- |
| `decode_interface_builder` | Decodes compiled Apple interface archives and their connections. | `src/artifacts/apple/InterfaceBuilderAnalysis.ts` |
| `decode_solidity_abi_payload` | Interprets payload fields under the supplied Solidity ABI. | `src/evm/SolidityAbiPayloadProvider.ts#L35` |
| `extract_artifact` | Materializes selected archive members from the artifact inventory. | `src/artifacts/ArtifactProvider.ts#L506` |
| `extract_uefi_firmware` | Extracts selected objects from parsed firmware volumes. | `src/domain/uefi/uefiFirmwareAnalysis.ts#L262` |
| `identify_flutter_build` | Identifies Flutter builds from observed snapshot and per-architecture metadata. | `src/flutter/FlutterBuildProvider.ts#L141` |
| `identify_native_toolchain` | Classifies compiler and linker indicators in native images. | `src/native/toolchain/NativeToolchainProvider.ts#L28` |
| `inspect_api_contract` | Resolves OpenAPI declarations and GraphQL schema or operation facts. | `src/domain/apiContract/apiContract.ts#L7` |
| `inspect_apk_signature` | Reads package signing structures from an APK. | `src/apkSignature/ApkSignatureProvider.ts#L82` |
| `inspect_apple_ips` | Parses crash and process records from Apple IPS reports. | `src/native/apple/AppleIpsProvider.ts#L45` |
| `inspect_artifact` | Identifies formats, content and path occurrences and records incomplete traversal. | `src/artifacts/ArtifactProvider.ts#L167` |
| `inspect_asset_catalog` | Inventories compiled Apple asset catalog and rendition metadata. | `src/artifacts/apple/AppleAssetCatalogAnalysis.ts#L71` |
| `inspect_baml` | Decodes compiled WPF records using generated upstream identifier tables. | `src/dotnet/baml/BamlProvider.ts#L26` |
| `inspect_binary_hardening` | Derives hardening indicators from executable metadata. | `src/native/hardening/BinaryHardeningProvider.ts#L34` |
| `inspect_byte_entropy` | Calculates bounded byte entropy over selected file regions. | `src/application/binaryDiagnostics/ByteEntropyService.ts#L27` |
| `inspect_cargo_manifest` | Interprets package declarations in Cargo manifests using TOML parsing. | `src/domain/cargoManifest/cargoManifest.ts#L29` |
| `inspect_cpp_classes` | Recovers C++ class metadata from native artifacts. | `src/native/cpp/CppClassesProvider.ts#L36` |
| `inspect_dart_aot` | Reads supported Dart AOT snapshot layouts from one APK architecture. | `src/flutter/FlutterBuildProvider.ts#L748` |
| `inspect_deb_package` | Decodes Debian package structure and control metadata. | `src/deb/DebPackageParser.ts#L107` |
| `inspect_delphi_map` | Parses Delphi linker map records. | `src/application/binaryDiagnostics/DelphiMapService.ts#L40` |
| `inspect_desktop_application` | Ranks desktop runtime candidates and applicable next inspections from file markers. | `src/application/artifacts/DesktopApplicationService.ts#L26` |
| `inspect_devicetree` | Decodes flattened device tree nodes and properties. | `src/application/binaryDiagnostics/DevicetreeService.ts#L14` |
| `inspect_dwarf_units` | Reads compilation-unit metadata from DWARF sections. | `src/native/dwarf/DwarfUnitsProvider.ts#L39` |
| `inspect_electron_fuses` | Reads embedded runtime feature switches from the fuse encoding. | `src/application/electron/ElectronFuseService.ts#L14` |
| `inspect_elf_debug_link` | Extracts ELF debug companion link metadata. | `src/native/elf/ElfDebugLinkProvider.ts#L42` |
| `inspect_elf_dependencies` | Reads ELF dynamic dependency records. | `src/native/elf/ElfDependenciesProvider.ts#L23` |
| `inspect_elf_notes` | Decodes ELF note records. | `src/native/elf/ElfNotesProvider.ts#L25` |
| `inspect_elf_unwind_ranges` | Derives function ranges from ELF unwind tables. | `src/native/elf/ElfUnwindRangesProvider.ts#L27` |
| `inspect_erlang_beam` | Reads compiled Erlang BEAM chunks. | `src/erlang/BeamProvider.ts#L22` |
| `inspect_esp_nvs` | Interprets records from an Espressif nonvolatile storage image. | `src/firmware/espNvs/EspNvsProvider.ts#L25` |
| `inspect_evtx_archive` | Decodes archived Windows event records and event XML. | `src/application/evtxArchive/EvtxArchiveService.ts` |
| `inspect_file_strings` | Collects strings with bounded file locations. | `src/application/binaryDiagnostics/FileStringsService.ts#L24` |
| `inspect_firmware_architecture_candidates` | Ranks architecture candidates using observed firmware characteristics. | `src/firmware/architectureCandidates/FirmwareArchitectureCandidatesProvider.ts#L25` |
| `inspect_firmware_mmio` | Reports candidate memory-mapped I/O observations. | `src/application/binaryDiagnostics/FirmwareMmioService.ts#L26` |
| `inspect_firmware_vector_table` | Interprets firmware vector table entries. | `src/firmware/vectorTable/FirmwareVectorTableProvider.ts#L34` |
| `inspect_go_binary` | Extracts Go build and module information. | `src/go/GoBinaryProvider.ts#L44` |
| `inspect_gpu_code_objects` | Inventories code objects and their GPU metadata. | `src/gpu/GpuCodeObjectsProvider.ts#L70` |
| `inspect_il2cpp_metadata` | Parses Unity IL2CPP global metadata and optional binary associations. | `src/il2cpp/Il2cppMetadataProvider.ts#L80` |
| `inspect_jvm_debug_metadata` | Recovers source filenames, line mappings and local slots from JVM debug attributes. | `src/artifacts/JvmDebugArtifactReader.ts#L205` |
| `inspect_jvm_members` | Reads JVM fields, methods, interfaces and member references. | `src/artifacts/ArtifactProvider.ts#L394` |
| `inspect_kernel_build_config` | Extracts embedded kernel configuration data. | `src/native/elf/KernelBuildConfigProvider.ts#L26` |
| `inspect_kernel_module` | Decodes native kernel module metadata. | `src/native/elf/KernelModuleParser.ts#L1465` |
| `inspect_keyed_archive` | Decodes object references from Foundation keyed archives. | `src/artifacts/apple/KeyedArchiveReader.ts#L83` |
| `inspect_labview_artifact` | Inventories resources in LabVIEW RSRC data. | `src/labview/LabviewArtifactProvider.ts#L46` |
| `inspect_macho_function_starts` | Reads Mach-O function starts and data-in-code entries. | `src/native/apple/MachoFunctionStartsProvider.ts#L33` |
| `inspect_managed_artifact` | Reads managed assembly and image metadata locally. | `src/dotnet/ManagedStaticProvider.ts#L234` |
| `inspect_managed_members` | Selects managed members and reports their metadata. | `src/dotnet/ManagedStaticProvider.ts#L105` |
| `inspect_managed_native_boundaries` | Identifies managed declarations that cross into native code. | `src/dotnet/ManagedStaticProvider.ts` |
| `inspect_maven_gradle_metadata` | Interprets Maven POM and Gradle module dependency metadata. | `src/java/MavenGradleMetadataProvider.ts#L32` |
| `inspect_model_artifact` | Inventories model headers and container metadata. | `src/model/ModelArtifactProvider.ts#L74` |
| `inspect_native_dispatch_metadata` | Decodes Objective-C and Swift dispatch metadata from a Mach-O slice. | `src/native/NativeMacOSProvider.ts#L408` |
| `inspect_native_exports` | Reads native export records and their locations. | `src/native/exports/NativeExportsProvider.ts#L37` |
| `inspect_native_initializers` | Identifies image initialization entries from executable structures. | `src/native/initializers/NativeInitializersProvider.ts#L31` |
| `inspect_nettrace` | Interprets recorded .NET runtime events. | `src/application/netTrace/NetTraceService.ts` |
| `inspect_ntfs_journal` | Joins USN changes with supplied MFT references while retaining unresolved identities. | `src/application/ntfs/NtfsJournalService.ts#L35` |
| `inspect_nuget_nupkg` | Reads NuGet package metadata and archive contents. | `src/application/nuget/NugetNupkgService.ts#L16` |
| `inspect_oci_image_layout` | Interprets OCI manifests, layers and referenced content. | `src/oci/OciImageLayoutProvider.ts#L46` |
| `inspect_pe_certificates` | Reads PE certificate table entries. | `src/native/pe/PeCertificatesProvider.ts#L31` |
| `inspect_pe_imports` | Interprets PE imports and uses credited pefile ordinal names for import hashing. | `src/native/pe/PeImportsProvider.ts#L29` |
| `inspect_pe_load_config` | Parses PE load configuration fields. | `src/native/pe/PeLoadConfigProvider.ts#L28` |
| `inspect_pe_overlay` | Identifies bytes beyond mapped PE structures. | `src/native/pe/PeOverlayProvider.ts#L17` |
| `inspect_pe_resources` | Reads the PE resource hierarchy. | `src/native/pe/PeResourcesProvider.ts#L46` |
| `inspect_pe_unwind_ranges` | Derives PE function ranges from unwind records. | `src/native/pe/PeUnwindRangesProvider.ts#L27` |
| `inspect_playwright_trace` | Reconstructs actions and associated events from an offline Playwright trace ZIP. | `src/domain/playwrightTrace/playwrightTrace.ts#L12` |
| `inspect_privacy_manifests` | Extracts declared privacy metadata from Apple manifests. | `src/application/binaryDiagnostics/PrivacyManifestService.ts#L15` |
| `inspect_provisioning_profile` | Interprets Apple provisioning profile metadata. | `src/native/apple/ProvisioningProfileProvider.ts#L51` |
| `inspect_python_pyc` | Decodes supported CPython bytecode container and marshal structures. | `src/python/PythonPycProvider.ts#L28` |
| `inspect_python_wheel` | Inspects wheel archive and distribution metadata. | `src/python/PythonWheelProvider.ts#L28` |
| `inspect_rust_binary` | Reads embedded Rust build and dependency information. | `src/rust/RustBinaryProvider.ts#L58` |
| `inspect_uefi_firmware` | Inventories UEFI volumes, files and sections with decompression support. | `src/uefi/UefiAnalysisProvider.ts#L228` |
| `inspect_uefi_nvram` | Reads UEFI variable-store records. | `src/uefi/UefiAnalysisProvider.ts#L447` |
| `inspect_uniffi_library` | Identifies UniFFI binding metadata in native libraries. | `src/native/uniffi/UniffiLibraryProvider.ts#L25` |
| `inspect_v8_code_cache` | Interprets V8 code cache metadata. | `src/v8/V8CodeCacheProvider.ts#L24` |
| `inspect_vsix_package` | Resolves extension metadata and entry points from VSIX archives. | `src/vsix/VsixPackageProvider.ts#L39` |
| `inspect_web_network_capture` | Normalizes saved HAR, SAZ, mitmproxy and qlog observations. | `src/application/WebNetworkCaptureService.ts#L29` |
| `inspect_windows_minidump` | Reads selected streams and diagnostic facts from a Windows minidump. | `src/native/minidump/WindowsMinidumpProvider.ts#L25` |
| `inspect_windows_shortcut` | Decodes Windows shell link fields and target metadata. | `src/native/windows/WindowsShortcutProvider.ts#L34` |
| `map_solidity_source` | Associates compiler source-map entries with Solidity source locations. | `src/evm/SoliditySourceMapProvider.ts#L52` |
| `read_file_bytes` | Returns a bounded file range with its location. | `src/application/binaryDiagnostics/FileBytesService.ts#L17` |
| `recover_protobuf_descriptors` | Locates embedded protocol descriptors in managed code and decodes them with protobuf support. | `src/dotnet/protobuf/ProtobufDescriptorsProvider.ts#L96` |
| `trace_dylib_resolution` | Models dynamic library resolution for Mach-O load commands. | `src/artifacts/apple/DylibResolutionReader.ts#L38` |
| `verify_solidity_metadata` | Checks the association between Solidity metadata and an artifact. | `src/evm/SolidityMetadataBindingProvider.ts#L23` |

</details>

The most reusable outputs in this index are the typed graphs, normalized
observations and verification results. Different providers can supply
observations to the same workflow when their identity, scope and evidence
requirements match.

## 12. How agents and tools work together

**REA coordinates tool calls and investigation records.** The reviewed
catalog exposes no general agent scheduler, agent-to-agent messaging
service or automatic delegation mechanism. An external agent chooses the
next action. A separate client can continue the investigation using a
transferred evidence bundle.

### Agent-facing platform tools

These are the 20 platform operations counted in section 9. The last column
identifies a corresponding binding, service or state owner.

| MCP operation | What the agent uses it for | Source location |
| --- | --- | --- |
| `binary_session` | Reports the active session, catalog identity and capability status. | `src/server/sessionStatusTool.ts#L39` |
| `close_binary` | Releases the active analysis target while retaining the investigation. | `src/server/sessionLifecycle.ts#L44` |
| `discover_tools` | Finds and optionally loads matching operations in the progressive catalog. | `src/server/toolCatalogSearch.ts` |
| `export_evidence_bundle` | Writes a portable bundle of the investigation records. | `src/application/EvidenceBundleFiles.ts#L290` |
| `get_evidence_bundle` | Returns the investigation records to the caller. | `src/server/sessionToolBindings.ts#L155` |
| `get_navigation_context` | Reports available document and procedure context for follow-up queries. | `src/application/AnalysisContextQueries.ts#L81` |
| `guided_workflows` | Retrieves guidance for the workflows available in the current tool scope. | `src/application/GuidedWorkflowAccess.ts#L19` |
| `import_evidence_bundle` | Validates and merges supplied records for further analysis. | `src/application/investigation/EvidenceLedger.ts#L297` |
| `inspect_analysis_settings` | Reads active settings and supported controls. | `src/application/AnalysisSettings.ts#L59` |
| `inspect_analysis_view` | Projects or pages retained results using the parent record identity. | `src/application/analysisView/AnalysisViewService.ts#L260` |
| `list_unknowns` | Returns outstanding questions or filtered question records. | `src/application/investigation/EvidenceLedger.ts#L858` |
| `open_binary` | Resolves a target and provider and establishes an active analysis session. | `src/application/binary/AnalysisProviderRegistry.ts#L388` |
| `open_bundle_resources` | Switches to the resource reader for a supported application bundle. | `src/application/DirectAnalysis.ts#L452` |
| `read_guidance_section` | Fetches one section identified by the guidance search. | `src/application/GuidanceAccess.ts#L430` |
| `record_unknown` | Creates a tracked question and its initial evidence links. | `src/application/investigation/EvidenceLedger.ts#L594` |
| `reset_investigation` | Clears retained investigation records and removes their completion suggestions. | `src/application/binary/BinarySession.ts#L963` |
| `search_guidance` | Finds relevant sections of the installed REA documentation. | `src/application/GuidanceAccess.ts#L420` |
| `update_analysis_settings` | Changes supported analysis settings for subsequent calls. | `src/application/AnalysisSettings.ts#L103` |
| `update_unknown` | Revises a question only when the supplied revision matches the current one. | `src/application/investigation/EvidenceLedger.ts#L725` |
| `verify_unknown_resolution` | Checks the evidence supporting the proposed resolution of a tracked question. | `src/application/investigation/EvidenceLedger.ts#L890` |

### Guidance and client integration

The CLI's `setup` route can register the MCP server with selected clients
and install the `reverse-engineer-anything` skill. The skill supplies
instructions. The MCP server supplies typed operations, guidance search
and the following six prompt templates.

| MCP prompt | Purpose |
| --- | --- |
| `investigate_feature` | Choose starting observations for a feature and follow relevant relationships. |
| `compare_application_versions` | Compare two versions with optional static and runtime follow-up. |
| `verify_reconstruction` | Check specific reconstruction claims against retained results. |
| `trace_crash` | Connect a reported crash to relevant recorded or static facts. |
| `audit_residual_unknowns` | Review open questions and the proof for proposed answers. |
| `prepare_bounded_process_capture` | Plan what to observe and which limits to apply before a process capture. |

REA filters prompts by the enabled tool families. Prompt completion can
suggest session identifiers for supported arguments. The caller still
chooses which operations to run. A prompt and a tool can share a name,
as with `verify_reconstruction`. Rendering the prompt gives instructions.
Calling the tool evaluates evidence.

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/docs/getting-started/installation.md#skill-destinations

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/docs/getting-started/mcp-prompts.md#prompt-inventory

### What connects one engine to another

| Component | Concrete responsibility | Source |
| --- | --- | --- |
| Contract index | Gives both front ends a canonical operation name and request and result types. | `src/contracts/toolContracts.ts` |
| Capability declarations | Records which implementations advertise an operation or group. | `src/composition/capabilityDeclarations.ts` |
| Service factory | Constructs adapters, collects availability probes and registers resource owners. | `src/composition/capabilityServices.ts` |
| Provider registry and router | Selects a compatible native provider, binds a profile and routes supported calls. | `src/application/binary/SessionProviderRouter.ts` |
| Request service | Validates input and assigns an evidence confidence policy to the provider's output. | `src/application/ProviderOperationExecution.ts` |
| Evidence builder | Records the subject, provider and source evidence IDs for a normalized result. | `src/domain/analysisObservation.ts` |
| Ledger | Deduplicates results and preserves evidence and question revisions across calls. | `src/application/investigation/EvidenceLedger.ts` |
| Input resolver | Replaces declared references with the exact retained inputs required by a consumer. | `src/application/EvidenceInputResolver.ts` |
| Derived workflow bindings | Supply compatible comparison and correlation tools with a session evidence lookup. | `src/server/sessionToolBindings.ts` |
| Result delivery | Fits a result into client response limits and exposes a path back to retained detail. | `src/server/ToolResultDelivery.ts` |
| Batch CLI | Runs an ordered list of calls in one local session and streams a result for each call. | `src/cli/batchCommands.ts` |

### Concrete producer and consumer relationships

The following are supported compositions. They require compatible inputs,
and the caller selects the records and the claim to evaluate.

| Producer | Consumer | What crosses the boundary |
| --- | --- | --- |
| `list_procedures` on two builds | `match_native_functions` | Two inventories with symbol and location identities. The matcher can use additional observed bytes to distinguish candidates. |
| `analyze_function` on two selected functions | `compare_functions` | Two full dossiers or accepted references to their retained records. |
| Several `analyze_function` results | `build_call_path` | Explicit callee relationships and canonical addresses used to search for a path. |
| `inspect_artifact` | `project_android_application_graph`, `project_apple_application_graph` or `project_harmony_application_graph` | A supported nested inventory, including the identities of the relevant package entries. |
| `analyze_javascript_application` and `observe_javascript_runtime` | `reconcile_javascript_runtime` | Static assets and runtime script observations, matched by content and location where possible. |
| `compare_functions`, `compare_artifacts` and `compare_process_captures` | `find_changed_behavior` | Selected differences and their supporting source records. |
| Static and runtime comparisons | `correlate_static_and_runtime` | Explicit hypotheses paired with the observations that could support or contradict them. |
| `export_evidence_bundle` in one investigation | `import_evidence_bundle` in another | Portable records, their identities and linked provenance. The recipient does not acquire the sender's running provider process. |

### Sharing work across agents

An agent can collect two function dossiers and export the investigation.
A second agent with access to that bundle can import it, compare the two
records and record a question about an unresolved difference. To return
the findings, it can export the updated records. The person or system
coordinating the agents must arrange the transfer and choose who does
which task. A bare evidence ID works only where its record is available.

Standard client registration uses a dedicated stdio process. The optional
HTTP server accepts **one client at a time** per server instance. The
provider state and active target can survive a change of HTTP client.
A new HTTP session therefore does not imply an independent workspace.
`measure_build_task` is a separate feature that runs solver trials for
exported practice tasks through AgentEnv.

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/docs/reference/mcp-contracts.md#transports

https://github.com/morluto/rea/blob/ec47190da03da0f7022cb23c2f8bcf3c95c120a9/src/contracts/desktopBuildMeasureContract.ts#L36
