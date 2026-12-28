# Web, desktop and terminal clients

Provide one product through three clients. The web app uses React and
TypeScript with client-side rendering. The desktop and terminal applications
use Rust. All three support the same Target operations, authority checks,
evidence identities and durable conversations. Layout and navigation can
differ. A user can begin a review on the desktop, approve it in the terminal
and follow the resulting run on the web.

## First screen and everyday work

Open on authorized Targets with their latest comparable build, outstanding
decisions, open incidents and current activity. Within a Target, make its
name, source revision and active role persistent. Lead with changes since
the last comparable run. Put direct failures, unverified promises, changed
expectations and unsafe resources before detailed case lists.

A useful first screen might say “NetBSD has one contradiction and
34 blocked assignments. Cleanup needs a decision.” Opening the incident
shows the first failed observation, the cleanup error and its affected
assignments. Opening the promise shows its contract and prior comparable
evidence. Keep those paths distinct.

| Workspace | Actions and review information |
| --- | --- |
| Target | Register a source, manage membership and access, inspect revisions, start discovery, rescan, archive and review retention |
| Chat | Choose a Target Agent, stream replies and tool progress, inspect source citations, review proposed edits, answer permission requests and interrupt |
| Resources | Switch list or matrix, declare local and SSH hosts and physical or virtual resources, see identity verification, grants, capacity, freshness, conflicts, leases and quarantine |
| Spec Matrix | Edit actions, behaviors, profiles, dimensions, exceptions and fixtures. Pivot by subject, state and environment. Resolve gaps or defer explicitly |
| Cases | Follow an obligation to reusable cases, ask an authoring Agent for coverage, compare revisions, inspect evidence requirements and review unmapped behavior |
| Plan | Compare scope, exclusions, dependencies, new Agent roles, required privileges, resource demand, stopping rules and unresolved prerequisites before acceptance |
| Runs | Start, pause, resume, cancel, reconnect, collect and rerun. Distinguish pending placement, product execution, cleanup and evidence transfer |
| Results | Show verdicts beside expectations, expand causes, inspect observations, compare versions, replay recorded decisions and export authorized reports |
| Agents | Inspect the Program Tree, provider health, roles, threads, permissions and recent actions. Discover available models and reasoning settings, configure each Agent, suspend or revoke |
| Deterministic Programs | Filter core, shipped defaults and Target revisions. Inspect contracts, compare, clone, validate, activate, restore or retire where permitted |
| Incidents | See impact, previous remedies, Solver actions, authorization requests, verification and proposed deterministic improvements |

## Interaction rules

- Changing Target closes current streams and clears or partitions cached data,
  pending approvals, drafts and selections. Recheck membership on reconnect
  and deep links. Never apply an old action to the new context.
- Attach a chat to an explicit Target, role and subject such as a cell or
  incident. Display the [resolved provider configuration](AGENT_RUNTIME.md).
  Show planned effects and cited evidence beside proposed changes.
  Accepting a suggestion and granting a privileged operation are separate
  commands. Make stale, denied and unavailable states actionable.
- Give the [Program classes](PROGRAMS.md) distinct actions. Core shows its
  release and configuration contract. A shipped extension offers “Clone
  into this Target.” Editing a clone shows its origin and active bindings.
  Explain why changing a parser can affect evidence while changing the
  report layout cannot alter the verdict.
- Begin with grouped rules and differences. Fetch slices and server-computed
  totals for large matrices. A page of rows cannot stand in for the full
  denominator. Preserve filters, scope and unit in links and exports.
  In the terminal, offer row summaries and keyboard drill-down for wide
  matrices. Provide accessible names, focus order and text alongside color.
- Keep read-only inspection available when a provider is offline. Mark stale
  data after a backend disconnect. Reconcile before retrying any mutation.
  One client's disconnect cannot stop an accepted run.

## Service contract

Use an authenticated versioned request API and a resumable event stream.
The server supplies capabilities and allowed commands. Always enforce them
again on the server, including for Agent tools. A client never sends raw
provider credentials or an arbitrary shell command to a general executor.

| Exchange | Required contract |
| --- | --- |
| Read a matrix | Target, revision or run, filters, grouping and cursor. Return immutable view identity, scoped totals and next cursor |
| Propose or accept changes | Target, base revisions, structured change set or digest and request key. Return accepted revision IDs, review requirements or a conflict diff |
| Start or control work | Target, plan digest or run, expected state and request key. Return durable operation ID and resulting state |
| Answer an approval | Target, request ID, exact effect digest, decision and authority. Expired or changed requests cannot be reused |
| Subscribe | Authorized Target stream plus last sequence. Deduplicate events, detect gaps and refresh a consistent snapshot when history is unavailable |
| Read evidence | Target, authorized object version and intended use. Return a scoped read or redacted derivative with integrity metadata |

Include a stable error code, safe explanation, correlation ID and available
next actions. Differentiate stale state, unsupported capability, forbidden
action, unavailable resource and uncertain delivery. Avoid disclosing whether
an inaccessible Target or object exists.

## Static web delivery

Build static assets with no rendering server requirement. Configure the
backend origin at deployment without embedding secrets. Keep all Target
data behind authenticated service requests. Support direct navigation and
refresh through hash routes or an explicit SPA fallback for application
routes. Preserve genuine missing asset and API errors.

For a future AWS deployment, a private S3 bucket behind CloudFront with
origin access control is a suitable option. Use an S3 bucket origin for that
configuration. S3 website endpoints lack HTTPS support. Restrict API origins
and session handling to the deployed clients. The static site has no direct
access to SSH, PostgreSQL, provider ports or evidence buckets.

AWS describes the website endpoint limitation at
https://docs.aws.amazon.com/AmazonS3/latest/userguide/WebsiteEndpoints.html

CloudFront origin requirements are at
https://docs.aws.amazon.com/AmazonCloudFront/latest/DeveloperGuide/private-content-restricting-access-to-s3.html
