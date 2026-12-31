# AirStrike product specification

## Testing scope

AirStrike is an agentic software testing framework for any software product or project. Every project requires a runnable or deployed target. Source-only testing is out of scope.

- **Black-box testing** exercises a URL, deployed instance, binary or application through its exposed interfaces.
- **White-box testing** uses the source code alongside the runnable or deployed target to design and conduct tests.

A project can use both modes.

## Testing method inventory

AirStrike maintains a defined inventory of supported software testing methods. Agents analyze the target and any available source code to determine which methods apply and select which to use. Users can activate additional methods from the inventory.

Neither agents nor users can add methods through AirStrike. Developers introduce new methods through project pull requests so support can expand incrementally.

### Feature Testing

Feature Testing is AirStrike’s first supported method. Its Spec Matrix describes each feature across four dimensions.

| Dimension | Meaning |
|---|---|
| Host | Where the test runs |
| Resource | What the test operates on |
| Operation | The action performed |
| Expected outcome | The observable result that establishes whether the operation behaved correctly |

For the same feature, each host and resource combination can have its own operations and expected outcome for each operation.
