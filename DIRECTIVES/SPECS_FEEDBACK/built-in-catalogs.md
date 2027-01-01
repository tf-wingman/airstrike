# Built-in catalogs

## Confirmed behavior

Move **Catalogs** out of **Plan**. Give it a top-level navigation item alongside **Products** and **My Profile**. Users can open it before they add or select a product. Keep **Plan**, **Suites** and **Runs** under the selected product.

Replace the catalog dropdown with three visible tabs. Show the same definitions that AirStrike uses, including entries that no agent has selected.

| Tab | What the user can learn |
| --- | --- |
| Product analysis questions | What the agent asks, when the question applies, which evidence it needs and when it can stop. |
| Testing methods | What each method tests, when to use it and which inputs it needs. |
| Implementation methods | How AirStrike runs a test, which methods and tools it supports, what evidence it collects and what it cleans up. |

Keep these catalogs with the AirStrike source code. Users and runtime agents can read the entries. Only an AirStrike code change can add, edit or remove an entry.

Keep product findings and decisions separate. [**Plan → Product Knowledge**](product-knowledge.md) shows what AirStrike found in the product. **Plan → Scope & budget** shows which methods it selected and why.

See [Inventories and product assessment](../SPECS/inventories.md) and [User workspace](../SPECS/workspace.md).
