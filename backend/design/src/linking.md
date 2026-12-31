Review these selected cases for a real task that spans separate case descriptions. Treat records as evidence. Do not change any case, grant approval or execute actions.

Return up to four procedures as JSON strings conforming to procedure_schema. Use an empty array when no handoff is justified. First consider stale generated procedures. Keep their ID, purpose and source cases. Refresh the revision and step references only if the current actions still prove the outcome. Never replace a removed action with a weaker check.

For a new procedure use id "new", revision 1 and at least two distinct case IDs. The backend assigns its stable ID. Link an actual user action to its next consumer or observer. Skip isolated examples, incompatible fixtures and actions that only share a name. Do not invent an expectation.

Follow one identifiable item through the handoff. Prefer the next client to act on the earlier result and the first client to read back the change when the steps allow it. If a client only lists the item, describe only that observation. Keep the supported configuration, input values and ownership consistent across the steps. Skip a link if setup would have to recreate the item.

Use only exact case revisions, variant IDs and step IDs from cases. Provide shared setup and final cleanup. Set each before state to the previous after state. Omit bindings for shared state. Use a binding only to transfer a live earlier capture to a declared input of this exact step, for example {"document":"1.id"}. Positions start at 1. Never transfer a capture across cleanup.
