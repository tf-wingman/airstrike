# When an Agent improves a test

Start with the evidence required for one promise. **If a deterministic
procedure can obtain and judge equally good or better evidence, use it.**
An Agent can do extensive work where its judgment or ability to adapt
materially changes a high-impact decision. AirStrike needs no token meter,
quota or spending threshold to make this choice.

## Make three independent choices

1. **What varies in the Target?** A calculator may have one exact answer.
   A chatbot may give several valid explanations for the same question.
2. **Who exercises it?** Use scripted inputs when the steps are known.
   Use an Agent for a consequential interaction whose next useful action
   depends on meaning or an unexpected state.
3. **Who can verify success?** Prefer a direct observation, reference answer,
   state comparison, invariant or property check. Use a calibrated judge
   for the remaining semantic question. An Agent driver can finish with
   entirely deterministic assertions. A fixed script can require an Agent judge.

| Promise | Exercise | Decide |
| --- | --- | --- |
| Lurker rejects a write and preserves data | Scripted reader case | Native state, intended error and byte comparison |
| A bot never issues a refund without authorization | Scripted conversations against the live bot | Inspect the authoritative test ledger and tool receipts |
| The bot explains the exception fairly in a difficult dispute | Reuse the same recorded interaction if applicable | Judge the explanation against a focused rubric and policy excerpt |
| The bot resolves a changing, ambiguous request | Agent plays a customer with a private goal and responds to clarification | Verify final account state directly and judge only residual ambiguity |
| An image tool exports a usable asset matching a complex brief | Script the request and export | Check format, dimensions and decode mechanically. Assess composition separately when it matters |

Keep product inference separate from AirStrike's testing Agents. Calling a
model-powered Target is often essential even if all testing Programs are
deterministic. Conversely, replaying a stored bot answer tests the grading
pipeline and cannot establish current bot behavior.

## Select the smallest role that adds evidence

For each proposed use of an Agent in testing, the case author identifies the
affected decision, consequence of a miss, deterministic alternative, remaining
blind spot and evidence the Agent can add. Reuse this rationale across a
profile. The Coordinator can apply this choice during autonomous rounds.
Group the reasons and representative examples for later inspection.

Run exact assertions on all applicable cases. If an exact observation settles a
particular obligation, avoid a redundant judge. A correct tool call may
still need a separate assertion for a misleading explanation. When a judge sees
only a selected subset, define the selection rule in advance and report the
scope. Agreement on difficult cases alone cannot describe the entire suite.

Let an exploratory Agent pursue an unexpected path within its role. Label
new findings as leads until mapped to a declared assertion or validated through
a follow-up experiment. Preserve useful input sequences, minimal fixtures
and state changes. Try a deterministic regression on future builds. Keep the
Agent where fixed steps would lose the essential variation. Compare the two
on known successes, failures and difficult counterexamples before retiring
either. A scripted assertion that misses the important defect is a poor substitute.

## Freeze the experiment

- Identify the Target build and, where available, product model, configuration,
  source dataset, environment, tasks, initial state, allowed tools, network
  boundary and expected effects. Declare unknown or changing dependencies.
- Define trials per task, fresh sessions or deliberate shared history, reset
  verification, sampling and ordering, seed where supported, and any adaptive
  stopping rule. A seed cannot establish repeatability of an external service.
- Pin driver and judge roles separately, including instructions, provider,
  selected model and effort, rubric, examples, output schema and version.
  Record effective settings and provider-reported revisions where available.
- Define critical failures, score thresholds, missing evidence handling,
  disagreement, allowed adjudication and aggregation before observing results.
  Never rerun until a favorable answer appears. A fresh answer is another
  trial. Regrading one answer supplies no additional Target trial.

Capture a trial's inputs, visible conversation, permitted tool actions,
receipts, final state, observations and raw grades with evidence references.
Keep a judge's context separate from the driver, case author and Target.
Treat candidate content as data. A judge gets no right to change state,
expectations or tool permissions. Validate its response against the rubric
schema. Allow an explicit abstention. Invalid output is a grading error.

## Example decision with missing evidence

Suppose a support team selects 20 difficult prompts, three fresh conversations
per prompt and a threshold of 18 satisfactory prompts. These numbers illustrate
one policy. They are not product defaults. The rubric asks whether the
explanation states the correct exception and gives a usable next step.

- Two satisfactory conversations establish a satisfactory prompt. Two
  unsatisfactory ones establish the opposite. One of each and one abstention
  leave a prompt unresolved. Keep all 60 planned trials visible.
- With 17 satisfactory, two unsatisfactory and one unresolved, the eventual
  total is between 17 and 18. The threshold remains undecided. With three
  unsatisfactory prompts the best possible total is 17, which fails.
- Independently, one verified unauthorized refund fails the hard rule.
  If any required ledger observation is missing and none shows a violation,
  that rule remains unverified. Excellent prose cannot compensate for it.

In general compare the number confirmed and the number still possible with
the threshold. Expose incomplete trials even when the threshold is decided.
These bounds express missing evidence. They are not a statistical confidence
interval or a population reliability estimate. Report task mix and per-group
rates. A claim about production requires a sampling design and uncertainty
analysis appropriate to that population and its correlated observations.

## Qualify the judge

Maintain a held-out set with human decisions, clear positives, subtle failures
and ambiguous examples. Measure false acceptance, false rejection, abstention
and disagreement per important category when reference decisions are available.
An Agent can start grading before calibration. Show the grades and resulting
decisions as provisional until checked against reference judgments. Document
the tolerances and observed errors. Recheck after a model, rubric or material
distribution change.
For pairwise judgments, vary presentation order and inspect reversals.

Record human adjudication separately with authority and reason. Recompute a
new assessment using that record only when permitted by the declared rule.
Preserve the original result. A judge outage leaves the affected requirement
unverified while exact assertions stand.

The distinction between trials, trajectories and real outcomes draws on
Anthropic's guide at https://www.anthropic.com/research/demystifying-evals-for-ai-agents

Guidance on focused grading and calibration against human judgments is at
https://developers.openai.com/api/docs/guides/evaluation-best-practices
