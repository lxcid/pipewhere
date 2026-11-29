# Spec 00008 — Threads delivery

## Decisions

### D1 — Tester access is enough to publish for the operator's own accounts

This answers the open question "Does owned-account access to Threads require full app review, or can development-mode tester access suffice?"

Tester access suffices. A Meta app that has not passed App Review can use `threads_basic` and `threads_content_publish` for the Threads accounts listed as its Threads Testers. A self-hosting operator creates their own Meta app, adds each account they post to as a tester, and accepts the invitation in that account's settings on threads.com. The README's "Connect a Threads account" gives the steps. It is the operator's way to learn what Meta access their deployment needs before connecting, as the intent asks.

No business verification is needed for this. An account that is not a tester cannot approve the app, and Meta answers error 1349245 until the invitation is accepted.

This was found in Meta's Threads API documentation on 2026-11-29. It has not been checked against a live Meta app yet. The operator checks it when they connect their first account.

Proposed: awaiting operator approval.

### D2 — A `threads_publish` whose outcome is unknown is never sent again

This answers the open question "If `threads_publish` is re-issued with an already-published `creation_id`, does it deduplicate, and can container status settle a timed-out publish?"

Neither is relied on.

- **Deduplication.** Meta does not document what a second `threads_publish` of one container does. So Pipewhere sends it once per attempt. A publish whose answer is lost leaves the publication `outcome_unknown`, per [publication contract D4](../00002-publication-contract/spec.md), and the operator checks the account. The same holds when Pipewhere stops during the commit, per [scheduling and recovery D8](../00003-scheduling-recovery/spec.md).
- **Settling by status.** A container's status can show `PUBLISHED`, but its documented fields do not include the post's id. A `Published` result needs that id, per [scheduling and recovery D18](../00003-scheduling-recovery/spec.md). A status that is not yet `PUBLISHED` cannot settle it either, because the publish may still be in flight. So the status does not settle a timed-out publish.

A person's retry makes a new attempt, with a new container. If the first post exists, the retry posts a second one. That is the case publication contract D4 counts as the failure that cannot be undone, so each ambiguous reason tells the operator to check the account before resolving the publication.

What would overturn this: Meta documenting that a repeated `threads_publish` answers the first post, or that a container's status gives the post's id.

Proposed: awaiting operator approval.

### D3 — An operator connects Threads through Meta's redirect, with an optional Meta app

Connecting follows the Mastodon flow from [provider delivery D3](../00004-provider-delivery/spec.md):

1. An owner or admin asks API for an authorization: `POST /v1/orgs/{organization_id}/channels/threads/authorizations`. API answers its id and an `authorize_url` at `https://threads.com/oauth/authorize`. The URL asks for `threads_basic,threads_content_publish`, with the authorization's id as `state`.
2. The operator approves Pipewhere at Threads. Threads sends the browser to Web's `/connect/threads` with `code` and `state`.
3. Web hands both to API: `POST /v1/orgs/{organization_id}/channels/threads`. API trades the code for an hour-long token, then that token for a 60-day one, and reads the profile's id and username.

The Meta app is optional. `THREADS_APP_ID` and `THREADS_APP_SECRET` configure it, and they are set together or not at all. Without them, both endpoints answer 503 `threads_not_configured`. Web shows that the deployment has no Meta app, so a Mastodon-only deployment keeps working. Worker holds no app, because publishing needs only the channel's token.

Meta accepts only an HTTPS redirect address, and not `localhost`. So `WEB_URL` must be an HTTPS address that Meta can name. A deployment at `http://localhost:3000` cannot connect Threads. The operator chose on 2026-11-29 to build this flow and test it on an HTTPS server, rather than build a manual way to paste a code.

Threads appends `#_` to its redirect. A browser keeps the fragment out of the query, and API drops a trailing `#_` from a code that carries it.

Errors reuse Mastodon's codes:

- `authorization_refused`: Threads answered 4xx to the code or the token.
- `instance_unavailable`: Threads could not be reached, or answered 5xx or a body Pipewhere cannot read.

Requests that carry the app's secret or a token in their query are logged without their URL.

Proposed: awaiting operator approval.

### D4 — A connection is bound to its organization, and reconnecting keeps the channel

These follow [provider delivery D2 and D4](../00004-provider-delivery/spec.md):

- `threads_authorization` records which organization started each connection. Finishing it deletes the row first, so a code works once, and only within an hour, in the organization that started it.
- A channel links an organization to a Threads profile, keyed by the profile's `user_id`. Connecting a profile the organization already links updates that channel's token and handle and sets it `active`, and answers 200. Its id and history stay. Otherwise API makes a channel and answers 201. Another organization linking the same profile gets its own channel.
- The handle is `@username`.
- The 60-day token is sealed under `CREDENTIALS_KEY` with the channel's id, per provider delivery D5, in `threads_channel`, with the time it expires.

Proposed: awaiting operator approval.

### D5 — The container is made in a preparing step before the commit

Binding: 00003's #33, and later pipelines that add a check of a channel before its commit.

The intent asks that "Container creation and processing happen before the commit", with `threads_publish` as the commit. So an adapter gets a second method, `prepare`, and a run calls it in the `preparing` state, before the commit claim of [scheduling and recovery D8](../00003-scheduling-recovery/spec.md):

- **`Ready`**: the step goes on to the commit claim, as before.
- **`Pending`**: the step answers `preparing`, and Worker takes another step.
- **`Refused`**: the attempt fails from `preparing`, with the reason. Nothing was posted.

Its default is `Ready`, so Mastodon's steps do not change. A publication past its deadline is not prepared, and the commit claim fails it as before. A cancel that lands during a preparation wins, because the refusal moves the publication only if it is still `preparing`.

Threads' preparation:

1. Looks for the container this attempt already made, in `threads_container`. A step can repeat after a crash, so it checks that container rather than make another.
2. Otherwise reads `threads_publishing_limit`. If the profile has used its 250 posts in 24 hours, it refuses with a reason that names the cap. Threads counts the profile's posts from every app, so organizations linking one profile share the cap, as the intent's constraint says.
3. Makes a `TEXT` container with the publication's body, and records it against the attempt.
4. Checks the container's status once a second, for up to 10 seconds:
   - `FINISHED`: records the container as ready, and answers `Pending`.
   - `IN_PROGRESS` past 10 seconds: refuses, and the operator retries.
   - `ERROR` or `EXPIRED`: refuses, with Threads' `error_message`.
   - Any other status: refuses, and says to check the account.

The next step finds the container ready, answers `Ready` without calling Threads, and commits.

**Why a finished container waits for another step.** Restate 1.7.13 asks an invocation that has been silent for a minute to suspend, as [provider delivery D8](../00004-provider-delivery/spec.md) explains. Each call before the commit has 10 seconds, so a preparation takes at most about 40 seconds. The commit takes up to 30 seconds, then up to 10 more for the post's address. Both together could pass a minute, so they run in separate steps.

Each step stays a `ctx.run` entry named `step`, per [scheduling and recovery D6](../00003-scheduling-recovery/spec.md). The wait between checks happens inside the step, so the journal holds no sleep entries.

**Every call before the commit refuses on failure**, including a timeout and a 5xx. None of them posts anything. A container made but never published expires after 24 hours. Threads' code 190 also sets the channel `access_revoked`, as in D6.

**[Scheduling and recovery D4](../00003-scheduling-recovery/spec.md)** fails a publication before its commit because of its channel only on the status read at the claim. The preparation keeps to it in two ways:

- **Pipewhere's own checks wait for the commit.** When Pipewhere holds no access for the channel, or its token does not open under `CREDENTIALS_KEY`, the preparation answers `Ready` without calling Threads. The commit then refuses after the claim, as Mastodon's does. For the same reason, the preparation does not check the token's expiry, per D7.
- **Threads' answers follow D4's rule for a provider call.** The preparation's calls are made for the commit, and the intent puts them before it. So a request Threads rejects fails with Threads' reason, and code 190 sets the channel `access_revoked`, as D4 allows for a failure that shows the channel itself is broken.
- **The cap check is a provider answer too.** It compares the counts Threads answers at that moment. Pipewhere keeps no record of the profile's posts, so the refusal reads Threads' state, not Pipewhere's.

When #33 adds D4's status check at the claim, a Threads publication has already called Threads in its preparation. A channel that cannot publish would then fail with Threads' reason instead of its status. #33 makes that check before the preparation calls Threads too, such as in the step's read of the unprepared publication.

A later pipeline is in violation if it:

- fails a publication in its preparation on a check of Pipewhere's own about the channel;
- adds a status check at the claim that a preparation runs ahead of, so a channel that cannot publish reaches the provider.

**Meta's 30 seconds.** Meta's guide recommends waiting about 30 seconds before publishing. Pipewhere waits for the container's status instead. A text container is usually `FINISHED` within 1 or 2 seconds.

Rejected: making the container inside the commit. A crash while making it would leave the publication `outcome_unknown`, though nothing was posted. It would also make the container part of the commit, which the intent rules out.

Tolerated:

- **A slow container fails the publication rather than waiting longer.**
  - Likelihood: text normally finishes within 2 seconds, well inside 10.
  - Impact: one failed publication, with a reason saying to retry.
  - Recoverability: the operator retries it.
  - Cost: waiting across steps would need a time limit kept per container.
- **A failure to read the cap fails the publication**, rather than publishing without the check. The reason gives the cause, and the operator retries.

What would overturn this:

- Media, which needs longer processing, per [intent 00005](../00005-media-capabilities/intent.md).
- A provider whose preparation must judge the channel from Pipewhere's own records before the commit. The binding part would then need a new rule for where that check falls.

Proposed: awaiting operator approval.

### D6 — How the Threads adapter maps `threads_publish`'s answer

The commit posts the ready container with `creation_id`, the channel's token as a bearer token, and a 30-second limit, per [scheduling and recovery D19](../00003-scheduling-recovery/spec.md). It maps the answer like [provider delivery D8](../00004-provider-delivery/spec.md):

| Answer | Result | Why |
| --- | --- | --- |
| 2xx with a post id | `Published` |  |
| 2xx without a post id, or a body Pipewhere cannot read | `Ambiguous` | A post may exist, and the answer cannot name it. |
| 4xx with error code 190 | `Refused`, and the channel becomes `access_revoked` | Threads answers 190 for a token that expired or was revoked. |
| Any other 4xx | `Refused`, with Threads' message | Meta answers 4xx for a request it did not act on. |
| 5xx | `Ambiguous` | Developers report a 500 for a post that was published. |
| No answer within 30 seconds | `Ambiguous` |  |
| No connection made | `Refused` | The request was never sent. |
| A connection lost after it was made | `Ambiguous` | The request may have arrived. |

After `Published`, the adapter reads the post's `permalink`, with a 10-second limit. A failure only leaves the post without an address, and API logs it. An address that is not http or https is dropped, per scheduling and recovery D18.

Threads' messages are cut to 300 characters, with U+0000 removed, as Mastodon's are.

Redirects are not followed, for provider delivery D8's reasons.

Not yet checked against Meta:

- Bearer tokens. Meta's examples send `access_token` in the query. The Graph API also accepts a bearer token, and Pipewhere uses one so tokens stay out of logged URLs. A live check confirms it.
- Which error Threads answers at the cap. D5 refuses before reaching it, so this matters only for a race with other posts.

What would overturn this: a 4xx from `threads_publish` for a post that was published.

Proposed: awaiting operator approval.

### D7 — A token's expiry is recorded, and refreshing it is #60

`threads_channel.token_expires_at` records when the token stops working: 60 days after connecting. #60, the second slice of this pipeline, reads it to refresh the token before then.

Pipewhere does not refuse an expired token itself. Threads answers code 190 for it, so the publication fails and the channel becomes `access_revoked`, per D6. The reason says to connect the account again. A check of its own would fail a publication before its commit on something other than the channel's status, which [scheduling and recovery D4](../00003-scheduling-recovery/spec.md) rules out. It would also add nothing that Threads' answer does not already give.

Until #60 lands, the operator connects the account again within 60 days. The intent's outcome that "A connected channel's access does not lapse while the channel stays connected" is met only once #60 lands.

Proposed: awaiting operator approval.
