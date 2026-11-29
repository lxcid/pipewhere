# Plan 00008 — Threads delivery

The operator chose on 2026-11-29 to ship 00008 as two PRs:

1. **Connect and publish text** (#59). An operator connects a Threads account and publishes text to it. D1 to D7.
2. **Token refresh** (#60). Worker refreshes each token before its 60 days end, so a connected channel's access does not lapse. This is the intent's outcome that slice 1 leaves open.

## PR 1 — Connect and publish text

- [x] Migration: `threads_authorization`, `threads_channel` with the sealed token and its expiry, and `threads_container` by attempt. The `tauth` id prefix.
- [x] API: `Threads` client with Meta's addresses, or a local one for tests. Optional `THREADS_APP_ID` and `THREADS_APP_SECRET`, set together.
- [x] API: `POST …/channels/threads/authorizations` and `POST …/channels/threads`, answering `threads_not_configured` without an app. D3 and D4.
- [x] Run steps: `Adapter::prepare`, called in `preparing` before the commit claim, with `attempt_id` on `Commit`. D5.
- [x] `ThreadsAdapter`: the cap check, the container and its status in `prepare`, and `threads_publish` and the permalink in `commit`. D5 and D6.
- [x] Worker: `Providers` hands each step to the channel's provider's adapter.
- [x] Web: Connect Threads on the Channels card, and `/connect/threads`. The Mastodon page and this one share `FinishConnection`.
- [x] Web: the Publications card names the channel's account and provider: in the composer's channel picker, while publishing, when the outcome is unknown, and when a waiting publication's access is revoked. The last three used to name Mastodon.
- [x] `.env.example` and `compose.yaml`: the optional Meta app.
- [x] README: Connect a Threads account, with the Meta app, testers, the HTTPS requirement, the 60 days, and the cap.

### Verified

- `cargo test -p pipewhere-api --test threads_channels`, 6 tests, against a fake Threads in `tests/support/threads.rs`:
  - connecting makes an active channel named `@stan`, with the long-lived token sealed and expiring in 60 days;
  - connecting again reconnects the channel and answers 200, and another organization gets its own channel;
  - an authorization works once, and only in its organization;
  - a code Threads refuses connects nothing;
  - a code ending in `#_` connects;
  - without a Meta app, both endpoints answer 503 `threads_not_configured`.
- `cargo test -p pipewhere-api --test threads_publishing`, 15 tests, taking the steps Worker takes:
  - one step prepares and the next publishes, with the post's id and permalink;
  - a container that is processing for 2 checks still publishes;
  - a repeated preparing step checks the container it made, and makes no second one;
  - a profile at 250 posts fails with a reason naming the cap, and makes no container;
  - a container in `ERROR` fails before any publish;
  - a container still `IN_PROGRESS` after 10 seconds fails before any publish;
  - a token Threads stops accepting, at the commit or before preparing, fails and revokes the channel;
  - a 4xx publish fails with Threads' message;
  - a 5xx publish is `outcome_unknown`, and a later step does not publish again;
  - a publish with no answer within the limit is `outcome_unknown`;
  - a token sealed under another key: the preparation answers `Ready`, and the commit refuses after the claim, with no container and the channel still active (D5's reading of 00003 D4);
  - Threads unreachable while preparing fails, and posts nothing;
  - Threads unreachable at the commit fails, and posts nothing;
  - a container Threads refuses fails with its message, and nothing is published;
  - a publish answered 200 without an id is `outcome_unknown`;
  - a permalink that is not http or https is dropped, and the post keeps its id.
- `cargo test -p pipewhere-api --test publication_runs`: 4 new tests for the prepare stage. A pending preparation waits for the next step. A refused one fails the attempt without a commit. A publication past its deadline fails without preparing. A cancel during a preparation wins over its refusal.
- `cargo test -p pipewhere-api --lib`: the schema lists both endpoints and the `threads_not_configured` code.
- `cargo test --workspace`: every suite passes, including Worker's against Restate. Worker's upgrade test, `a_run_held_before_its_commit_continues_on_the_new_code`, now holds the run at the preparation's read of the channel. That read is the first to take the channel's lock since the commit claim stopped being first.
- `pnpm --filter @pipewhere/web typecheck` and `test`: clean, 43 tests. The outcome-unknown test checks that the state names the account it was given.
- `pnpm exec oxfmt` on the files this change touches. `pnpm fmt:check` still reports three specs from other pipelines, which `main` also fails.
- `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --check`: clean.

### Not verified

- Anything against Meta. No Meta app exists yet, and connecting needs Web on HTTPS. The operator hosts Pipewhere on an HTTPS server next and checks then:
  - D1: a tester account can approve the app and publish;
  - that the Graph API accepts a bearer token, per D6;
  - the authorize and Graph addresses, `threads.com` and `graph.threads.com`;
  - the answers the fake copies from Meta's documentation.
- Web in a browser, by the builder. Review rendered the Channels card, the no-app message, the publication states and the composer against a local API with seeded channels. The `/connect/threads` round trip was not exercised.
- `Providers` has no test of its own. It is a two-way match on the provider, and each adapter's tests call that adapter directly.
