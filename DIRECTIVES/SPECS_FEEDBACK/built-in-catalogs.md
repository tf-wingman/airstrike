# Built-in catalogs

## Confirmed behavior

Users can inspect every built-in inventory in **Plan → Catalogs**. Show the same definitions that AirStrike uses, including entries that the agents did not select for the current product.

| Catalog | What the user can learn |
| --- | --- |
| Product analysis questions | What the agent asks, when the question applies, which evidence it needs and when it can stop. |
| Testing methods | What each method tests, when to use it and which inputs it needs. |
| Implementation methods | How AirStrike runs a test, which methods and tools it supports, what evidence it collects and what it cleans up. |

Keep these catalogs with the AirStrike source code. Users and runtime agents can read the entries. Only an AirStrike code change can add, edit or remove an entry.

Keep product findings and decisions separate. **Plan → Inventory** shows what AirStrike found in the product. **Plan → Scope & budget** shows which methods it selected and why.

See [Inventories and product assessment](../SPECS/inventories.md) and [User workspace](../SPECS/workspace.md).
