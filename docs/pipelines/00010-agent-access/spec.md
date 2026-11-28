# Spec 00010 — Agent access over MCP

## Decisions

### D1 — An agent's publications wait for a person to approve them

This answers the open question "Before [team review](../00006-team-review/intent.md) exists, may an agent publish without review, or only create publications that wait for a person?"

They wait. A publication an agent creates goes out only after a person approves it. The operator chose this on 2026-11-20, so that the review step exists from the first version rather than being added after an agent has already posted unreviewed.

This adds a state before `scheduled`, which [publication contract D3](../00002-publication-contract/spec.md) allows an approval pipeline to add through its own decision. 00010 is that pipeline for agent-created publications. The state's name, its transitions, and whether it is editable are decided when it is built. So are approval that arrives after the planned time and where the operator approves. Roles, invitations, permission limits, and review policy per actor or per channel stay with 00006.

### D2 — An activity log, not event sourcing

The operator can see every action taken on a publication, who took it, and when. The operator chose this on 2026-11-20 because it gives people confidence in what an agent did on their behalf.

Today, `publication_attempt` records each execution by Worker, but actions taken through API do not leave a record. Create, edit, cancel, retry, and resolve change the `publication` row in place. Neither the actor nor the time is kept, and an edit or retry overwrites the previous body or planned time.

Event sourcing was considered and rejected. It would make events the source of truth and derive publication state from them. These guarantees rest on conditional updates to the publication row:

- the publish boundary (00002 D3 and D4)
- idempotent creates (00002 D13)
- the worker's claim

Each would have to be rebuilt on stream versions, along with the list, the due query, and paging. Its added powers, replaying history into new state and reading state at a past time, answer no present need.

What would overturn this: a feature that needs state reconstructed at a past time, such as undo, which an append-only log cannot provide.

### D3 — The log is an append-only table written with each change

Proposed: awaiting operator approval.

Each action through API writes one row, in the same transaction as the change it records. The row holds the publication, the action, the actor, the time, and the fields the action changed. The `publication` row stays the source of truth for current state. `publication_attempt` stays the record of Worker's executions. The log does not repeat them.

A test checks that each action endpoint writes exactly one row, so an action that forgets to log fails the build rather than leaving a silent gap.

### D4 — `awaiting_approval` comes before `scheduled`, and only a member leaves it

This is the approval state [publication contract D3](../00002-publication-contract/spec.md) lets an approval pipeline add.

- **Who waits.** A publication created with an API key starts in `awaiting_approval`. One created by a member starts in `scheduled`, as before. API counts every API key as an agent. An operator's own script that uses a key is therefore reviewed too. Telling agents from other keys would need a kind of key that Auth does not have.
- **Approve.** `POST …/approve` moves `awaiting_approval` → `scheduled`, keeping the publication's time. Any member may approve, whatever their role. An API key gets 403 `forbidden`, so an agent can never approve its own work or another agent's. Roles that limit who approves belong to 00006.
- **00001 D10.** These are the first actions some caller may not perform, so D10 applies. Its ordering holds: 403 comes only after the membership check, and the key refusals are tested. The gate depends on the kind of caller, member or key, and reads no role or permission. D10's other checks therefore have nothing to test yet. These are the role and key-permission checks, and a permission change taking effect on the next request. The Auth endpoint that sets a key's permissions waits with them for 00006, which introduces roles and permissions.
- **Reject.** Cancel moves `awaiting_approval` → `cancelled`. A separate `rejected` state would record nothing a person can act on until the activity log records who acted.
- **What a key may do.** A key may create and read publications, and cancel one that is `awaiting_approval`. Edit, retry, resolve, and approve answer it 403 `forbidden` in any state, and so does cancelling a `scheduled` or `preparing` publication. Otherwise a key could change text after a member approved it, change a draft while a member reviews it, send a failed publication out again unreviewed, or stop a post a member scheduled or approved. 00010's intent gives an agent nothing beyond creating and reading. Cancelling a draft lets an agent withdraw it. A key may withdraw any waiting draft, not only its own. Telling its own drafts apart needs the creating actor, which arrives with D3's log.
- **Edit.** A member may edit a waiting publication, to fix an agent's text before approving it. Web has no edit screen yet. API allows it.
- **Late approval.** Approval does not check the deadline. A publication approved after its deadline fails at the worker's claim as "Missed its time", per [00003 D1](../00003-scheduling-recovery/spec.md), and nothing stale is posted. Web stops offering Approve once a draft is past its deadline, and says why. Web's list refreshes every 10 seconds while a draft waits, extending [00011 D4](../00011-web-publishing-one-account/spec.md). Approve also checks the deadline when clicked, so a card one refresh behind cannot approve a draft that is already too late. Web judges the deadline by the browser's clock, and Worker by PostgreSQL's. A browser clock running fast can therefore withhold Approve from a draft that could still go out; nothing posts that should not. A draft approved just before its deadline can still miss it, because Worker polls every 5 seconds. Web therefore names the deadline rather than promising the post. Approval that also sets a new time is left until the operator needs it.
- **Seeing new drafts.** Web also reloads the list when its tab becomes visible again. Otherwise, with nothing waiting, no timer runs and an agent's first draft stays hidden until a reload. Only `visibilitychange` triggers it. Also listening for `focus` started a second refresh on the same return, and coordinating the two brought new failure modes. With nothing waiting, a return therefore starts exactly one refresh. While a draft waits, a return can overlap a timer refresh, as a click on Refresh already can under 00011 D4. Usually the next tick corrects the list. If the last waiting publication settled just before the timer read, though, an older answer landing last holds nothing waiting, so the timer stops. A draft created in that moment then stays hidden until the next return or a click on Refresh. This is the overlap 00011 D4 accepts. Coordinating the refreshes would cost more than this rare case. Returning from another application while the tab stayed visible does not reload; the Refresh button does. Telling the operator about a draft while they are away from Web would need notifications, which are out of scope.
- **The worker.** Worker claims only `scheduled` publications, so a waiting one never runs. The overdue list also shows only `scheduled` work, so a waiting publication past its time does not appear there.

A repeated create with the same `Idempotency-Key` returns the first publication as it is now, per 00002 D5. Sending a member's request again with a key, or a key's request again as a member, returns the first result. It does not change its state.

### D5 — A stdio client that exchanges the key on every call

Proposed: awaiting operator approval.

`apps/mcp` is a Node package written in TypeScript, like Auth, built on the official MCP SDK. The agent starts it as a local process and talks to it over stdio. It is a client of API, not a service, so Compose does not run it, per the intent's constraint.

- **Configuration.** It reads four environment variables, and refuses to start without any of them: `PIPEWHERE_API_KEY`, `PIPEWHERE_ORGANIZATION_ID`, `PIPEWHERE_AUTH_URL`, and `PIPEWHERE_API_URL`. The two URLs must start with `http://` or `https://`, because a URL without one builds a request but fails at fetch. Every call would then read as unconfirmed, and tell the agent to retry a setting that can never work. A trailing slash is dropped, because a path starting with `//` gets a 404 from Auth and API on every call. The organization's id is configured because the key's token names the key, not its organization, and API's paths need it.
- **Tokens.** Each tool call exchanges the key at Auth for a fresh token, as Web fetches a fresh token for each call. This keeps no token state: no cache, no expiry tracking, and no refresh after a 401. Caching would save one local request per call, which no present need asks for.
- **Revocation.** Revoking the key stops the agent at its next call, which the intent asks for. Two checks each ensure it on their own. Auth refuses to exchange a revoked key. API reads the key's row on every request, per [infrastructure D2](../00001-infrastructure/spec.md), so it refuses even a token issued before the revocation. The exchange runs first, so the agent sees Auth's refusal, and the error says nothing was sent to API. API's check is what would keep a token cache safe.
- **A remote server.** MCP over HTTP, so an agent in the cloud can connect, is left until an agent needs it. It needs a public address and authentication of its own.

### D6 — Four tools, answering with API's JSON

Proposed: awaiting operator approval.

- `list_channels`, `create_publication`, `list_publications`, and `get_publication`. The intent asks for listing channels, creating publications, and reading each publication's state and attempts. `list_publications` lets an agent find its publications again after losing its own context.
- `get_publication` reads the publication and its attempts together, and answers `{ "publication": …, "attempts": […] }`. Every other tool answers with API's body unchanged. Names and states stay API's, per [publication contract D1](../00002-publication-contract/spec.md), including `awaiting_approval` and `outcome_unknown`.
- `create_publication` takes `channel_id`, `body`, an optional `planned_at`, and `idempotency_key`. It leaves out `content_id` and `tolerance_seconds`. An agent writes new text each time, and the organization's tolerance setting applies.
- Every tool refuses an argument it does not name. The SDK's default drops unknown arguments, so a misspelt `plannedAt` would create a publication planned for now. API refuses unknown fields for the same reason.
- Cancelling a waiting draft is left out, although D4 lets a key do it. The intent gives an agent creating and reading. Add it when an agent needs to withdraw a draft.

### D7 — The agent supplies the idempotency key, and an unconfirmed create says so

Proposed: awaiting operator approval.

- `create_publication` requires `idempotency_key` and sends it as `Idempotency-Key`. The server never makes one up, per the intent and [publication contract D5](../00002-publication-contract/spec.md). API checks its format, so the server does not repeat that check.
- A refusal, any 4xx, is a tool error naming API's code and status, such as `idempotency_key_reused (422)`.
- A dropped connection, a 5xx, or a success whose body cannot be read is a tool error saying that API did not confirm whether the publication was created. It tells the agent to call again with the same key and arguments, and not to report the publication as created until a call returns it. For a read, the same cases say to call again.
- If Auth issues no token, or the request cannot be built, the error says nothing was sent to API. A key holding a character fetch cannot send in a header, such as `€`, is the case that reaches the second.
- A refused repeat, `idempotency_key_reused`, means an earlier call with the key created a publication. API stores nothing for a refused request, per [publication contract D13](../00002-publication-contract/spec.md). The tool's description tells the agent to check `list_publications` before sending the text again under a new key. It does not claim the earlier publication is this request's, because two agents' home-made keys can collide.
