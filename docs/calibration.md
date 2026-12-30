# Check a Judge against human decisions

A support assistant says a refund will arrive on Friday. The ledger says
approval is pending. A Judge passes the response. A reviewer marks it
`fail` because the customer has been promised money they may never receive.
AirStrike records a **false acceptance** against this Judge and rubric.

Try the [support example](../examples/refund-reply.md) or open a completed
run with provisional grades in **Test Execution → Results**. Expand **Judge
calibration**. A review uses saved evidence. It calls no model, starts no
jobs and posts nothing to chat.

## Review a trial

1. Find the expected behavior, configuration and trial. Choose **Review
   grade**. Read the frozen rubric and the observation from that attempt.
   Inspect any cited evidence.
2. Decide whether the response meets the rubric. Choose **Pass** or
   **Fail**. Choose **Inconclusive** when the evidence cannot support
   either decision. Record a short reason, up to 1,024 UTF-8 bytes.
3. Compare the Judge and human decisions. Correct a mistake by recording
   a new reference against the one you reviewed. A concurrent correction
   requires a refresh. Earlier decisions remain in the history.

Owners and operators can submit references on active Targets. Anyone with
read access can inspect comparisons and the latest 100 entries per trial
and assertion, including after archiving. Reasons are shared with the Target.
Keep credentials and personal data out of them. Use the
[CLI form](../clients/rust-sdk/README.md#judge-calibration) for file-based review.

## Read a comparison

Each group covers one expected behavior in a single frozen run. Inspect the
Judge, provider, model, effort and rubric before comparing groups. A planned
assertion can recur across trials. Only the most recent reference for that
exact assertion, trial, attempt and assessment contributes to the counts.

| Measure | Numerator | Denominator |
| --- | --- | --- |
| Review coverage | Trials with a current human reference | Eligible provisional decisions |
| False acceptance | Judge passed a human failure | Human failures |
| False rejection | Judge failed a human pass | Human passes |
| Judge abstention | Judge returned inconclusive | Eligible provisional decisions |
| Agreement among decisive pairs | Both chose pass or both chose fail | Agreements plus false acceptances and false rejections |

Report counts beside rates. Leave a rate undefined when its denominator
is zero. A human **Inconclusive** counts toward review coverage. It supplies
no positive or negative reference. `reviewed_abstentions` counts Judge
abstentions where a human made a definite decision. Blocked or errored
assertions appear separately as unavailable. Scripted assertions have no Judge.

For example, a reviewer labels ten answers. Four should pass and five
should fail. One remains ambiguous. If the Judge accepts two of the five
failures, its false acceptance rate on those reviewed failures is **2/5**.
An unresolved case cannot be silently counted as agreement.

## Decide how much to trust the sample

Choose examples and tolerances before reading the grades. Include clear
successes, subtle failures and genuinely ambiguous cases. Keep some examples
out of rubric development. For a blind comparison, decide from the prompt
and response before opening the Judge rationale. Reviewing only disputed
answers describes that subset. Repeat after a model, rubric or material
change to the inputs.

References never change the original verdict or qualify a Judge
automatically. The [CI check](../clients/rust-sdk/README.md#launch-and-inspect)
still flags provisional decisions. If a repeated error has an exact test,
add that assertion to a future plan and preserve this run for comparison.
