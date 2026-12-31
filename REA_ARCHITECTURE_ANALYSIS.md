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
