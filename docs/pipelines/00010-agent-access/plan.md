# Plan 00010 — Agent access over MCP

The operator chose to ship 00010 as three PRs, in order. Each one is usable on its own.

1. **Review gate** (#50). An API key's publications wait in `awaiting_approval` until a member approves or cancels them in Web, per D1 and D4. An agent can already post this way through the REST API with a key.
2. **MCP server.** A stdio client package, `apps/mcp`, that calls the REST API with an organization's key. It is a client, not a fifth service, per the intent's constraint. Its create tool requires the agent's `Idempotency-Key`. D5 to D7.
3. **Activity log.** D2 and D3, including who created each publication, which the intent asks for.

## PR 1 — Review gate

- [x] Migration widening `publication_state_check` with `awaiting_approval`.
- [x] `PublicationState::AwaitingApproval`. A create picks the state from the caller's actor.
- [x] Edit and cancel accept `awaiting_approval`.
- [x] `POST …/approve`, refusing a key with 403 `forbidden` and any other state with 409 `state_conflict`.
- [x] Edit, retry, and resolve refuse a key with 403 `forbidden`, so a key cannot change text after approval or send a failed publication out again. Cancel refuses a key unless the publication is still waiting.
- [x] Web: the state's label and warning, and an Approve button beside Cancel. A waiting publication on a channel that cannot publish says so. The list refreshes while a draft waits and when the operator returns to the page, and Approve checks the deadline again when clicked.
- [x] README: a key's publications wait for approval.

### Verified

- `cargo test -p pipewhere-api --test publication_approval`: a key's publication waits, a key cannot approve, a member approves once, and a second approval conflicts. Any member role may approve. A key gets 403 and changes nothing when it edits a waiting, scheduled, or failed publication, retries a failed one, resolves an unknown outcome, or cancels a scheduled or preparing one. A key may cancel its waiting publication.
- `cargo test -p pipewhere-api --test publication_transitions`: the transition table now includes `awaiting_approval` and `approve`, for every state.
- `cargo test -p pipewhere-api --lib`: the schema lists the approve endpoint, the `forbidden` code, and the state.
- `cargo test -p pipewhere-worker`: the poller leaves an `awaiting_approval` publication whose time has passed untouched, with no attempt.
- `pnpm --filter @pipewhere/web test` and `typecheck`: the state's description before, at, and past its time and deadline, its approve and cancel offers, the late-approval warning, and when an approval is too late.
- `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --check`: clean.

### Failures outside this change

These were seen on the builder's machine, macOS on Darwin 27:

- `mastodon_publishing::an_instance_that_never_answers_the_connection_refuses` fails in its own setup, before any API call. The test expects the kernel to drop a connection silently once a listener's accept queue is full. This kernel resets it instead.
- `publication_runs::a_run_held_before_its_commit_continues_on_the_new_code` and `a_crash_after_the_instance_accepts_a_post_never_posts_again` failed at `send_run` in the full parallel run, which starts one Restate container per test. Each passes when run alone.

### Not verified

- Web in a browser. The Approve button and the waiting state's look were not exercised against a running stack.

## PR 2 — MCP server

- [x] `apps/mcp`: reads its four variables, and exchanges the key at Auth on every tool call, per D5.
- [x] Tools `list_channels`, `create_publication`, `list_publications`, and `get_publication`, answering with API's JSON, per D6.
- [x] Every tool refuses an argument it does not name, per D6.
- [x] `create_publication` requires the agent's `idempotency_key`. Refusals name API's code. A dropped connection, a 5xx, or an unreadable success says the outcome is unconfirmed and to call again with the same key. A request that never reached API says so, per D7.
- [x] README: how to add the server to Claude Code, and its tools. Its test commands join the Develop section.

### Verified

- `pnpm --filter @pipewhere/mcp test`: 18 tests pass.
- 4 of them test `readEnv`: every variable read, a missing one refused, a trailing slash dropped, and a URL without an `http` scheme refused.
- The other 14 share one real server, started once as a child process over stdio, with the SDK's client, against a fake Auth and API on a local port. Each test resets the fake's routes and request log. They cover:
  - the organization's path and the issued token on each request;
  - the key and body sent unchanged on a create and its repeat, and no `planned_at` when the agent leaves it out;
  - a create without a key, and a create with an unknown `plannedAt`, each reaching neither Auth nor API;
  - a key holding `€`, which fetch cannot send, reported as never sent rather than unconfirmed;
  - a 5xx, a dropped connection, and an unreadable 201 each reported as unconfirmed;
  - a refusal's code and status;
  - a fresh token for each call, and a key Auth refuses stopping the next call before API;
  - `get_publication` combining both reads, and stopping at a 404;
  - `list_publications` passing its cursor.
- Two mutations were caught: answering a 5xx as a refusal, and dropping the `Idempotency-Key` header.
- `pnpm --filter @pipewhere/mcp typecheck`: clean.
- Against the local Compose stack at `39f6078`, through the real server, a script used a throwaway organization with a key and a channel row inserted in PostgreSQL. It ran with the MCP code of `f5c21d9`, and again with that of `3cefdc8` and a new key. Both runs gave the answers below, except two. The second run's list held both runs' publications, and it did not repeat the revocation check:
  - The tools were listed, and `list_channels` returned the channel.
  - A create answered `awaiting_approval`. Its repeat with the same key returned the same publication id.
  - The same key with a different body answered `idempotency_key_reused (422)`. A short key answered `invalid_idempotency_key (400)`. An unknown channel answered `channel_not_found (422)`.
  - `get_publication` returned the publication with no attempts, an unknown id answered `not_found (404)`, and `list_publications` returned the one publication with a null cursor.
  - A wrong key answered Auth's `INVALID_API_KEY (401)`. At `f5c21d9`, after the key was revoked through Auth, the same running server's next call failed the same way.
- That API refuses a token issued before its key was revoked is API's own test, `a_disabled_expired_or_deleted_key_is_unauthorized_while_its_token_is_valid` in `apps/api/tests/access.rs`. Either that check or Auth's refusal to exchange the key stops the next call. The exchange runs first, so the agent sees Auth's refusal.

### Not verified

- A real agent. No MCP client other than the SDK's has run the server, so how an agent reads the tool descriptions and errors is untested. The operator connecting Claude Code to their own organization would test it.
- A create whose first call committed and whose answer was lost, retried against the real API. The fake covers the error message, and 00002's tests cover API returning the stored result.
- Windows.
