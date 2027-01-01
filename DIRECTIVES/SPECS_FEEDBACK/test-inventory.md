# Test inventory

## Confirmed behavior

Users can browse the tests for a product by function and task. They can see what each test does and what result to expect. Keep the engineering details accessible from the same inventory.

For example, a user who opens **Command line and shutdown** can find **Help and arguments** and **Timed close** together, even when the tests belong to different suites.

Show the test method, setup, action and expected result together. Let the user open a case to inspect its variants, scope decisions, implementation and run evidence.

## Case references

Give each case a short, stable reference such as `CLI-009`. Users can search for this reference and see it in the inventory, case description and run reports. Keep the internal case ID available in the engineering details.

## Open decision

How should AirStrike assign prefixes and numbers for each product?

See [Case families and variants](../SPECS/cases.md#case-families-and-variants), [User workspace](../SPECS/workspace.md) and [Run purpose and test selection](run-purpose.md).
