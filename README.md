# pipewhere

## Run it locally

You need Docker with Compose v2.

1. Create your configuration. Every secret must be set; none has a default.

   ```sh
   cp .env.example .env
   for name in POSTGRES_PASSWORD AUTH_DB_PASSWORD API_DB_PASSWORD BETTER_AUTH_SECRET RUSTFS_ACCESS_KEY RUSTFS_SECRET_KEY; do
     sed -i.bak "s|^$name=\$|$name=$(openssl rand -hex 24)|" .env
   done
   sed -i.bak "s|^CREDENTIALS_KEY=\$|CREDENTIALS_KEY=$(openssl rand -hex 32)|" .env
   rm .env.bak
   ```

   `CREDENTIALS_KEY` encrypts the access Pipewhere stores for each channel. API and Worker both read it. Back it up with your database. If it is lost or changed, Pipewhere cannot read what it stored. Publications to every channel fail until each one is connected again.

   An `.env` made before Mastodon channels existed lacks `CREDENTIALS_KEY` and `API_URL`, and Compose refuses to start without them. Add each one only if it is missing, so a key already in use is never replaced:

   ```sh
   grep -q '^CREDENTIALS_KEY=.' .env || echo "CREDENTIALS_KEY=$(openssl rand -hex 32)" >> .env
   grep -q '^API_URL=.' .env || echo "API_URL=http://localhost:3002" >> .env
   ```

2. Start everything:

   ```sh
   docker compose up -d --build
   ```

3. Open <http://localhost:3000>, create an account, and create an organization.

   Compose publishes Web, Auth, and API on `127.0.0.1` only. If another server listens on port 3000, 3001, or 3002 on `::1`, such as a Node dev server, Compose does not report it, and `localhost` may reach that server instead. Stop it first.

4. On the organization's page, connect a Mastodon account: enter its instance's address, such as `mastodon.social`, and approve Pipewhere at the instance. Pipewhere registers itself with the instance, so there is no app to create first. A Threads account needs a Meta app and an HTTPS address first; see [Connect a Threads account](#connect-a-threads-account).

To add someone to an organization, invite their email address on its page, and send them the invitation's link yourself. Pipewhere sends no email. Whoever opens the link joins as a member after signing in with the invited address, so send it only to them. It expires after 48 hours. Once they have joined, confirm with them outside Pipewhere that it was them, then change their role if they need more.

Each member has one of three roles:

- A **member** writes, schedules, edits, cancels, retries, resolves, and approves publications.
- An **admin** also connects channels, changes the organization's settings, invites people, changes roles, removes members, and renames the organization.
- An **owner** also manages API keys, and is the only role that can make someone an owner. An organization always keeps an owner.

Compose starts PostgreSQL, RustFS, and Restate, then Auth, Worker, API, and Web. Before them, three one-off steps run in order and exit:

- `postgres-setup` creates the `auth` and `pipewhere` schemas and the two database roles.
- `auth-migrate` applies Auth's migrations and grants API's role the columns it may read.
- `api-migrate` applies API's migrations.

Once Restate and Worker are healthy, a fourth step, `worker-register`, registers Worker's handlers with Restate, so Restate picks up changed handlers. API starts only after it succeeds, so a failed registration stops `docker compose up`, and `docker compose logs worker-register` shows why.

To rebuild Worker alone, name the registration step too. Compose starts a named service's dependencies, not the services that depend on it, so `docker compose up -d --build worker` alone leaves Restate with Worker's old handlers:

```sh
docker compose up -d --build worker worker-register
```

Web listens on port 3000, Auth on port 3001, and API on port 3002, all on `127.0.0.1`.

Worker runs each publication when its time comes:

- Every 5 seconds it looks in PostgreSQL for `scheduled` publications whose planned time has passed, and sends up to 100 of them to Restate, oldest first. A failed tick is logged, and the next one tries again.
- It posts to a connected Mastodon or Threads account.
- If the instance or Threads no longer accepts Pipewhere's access, the publication fails and the channel shows its access as revoked. Connect the account again, then retry.

`GET /v1/orgs/{organization_id}/scheduler` shows `last_completed_at` (null until the first successful tick) and `stalled`. A tick counts only when its query and every send succeed, including when no work is due. No completion for 60 seconds means stalled. This is the installation's scheduler status, available to any member or key of the named organization. It does not prove that Restate can execute accepted work; use the overdue publication list as well. Web's publications card warns while the scheduler is stalled.

API serves its OpenAPI schema at `http://localhost:3002/openapi.json`.

To call API, open an organization in Web and create a key. Web shows the key once. The organization's id is the last part of the page's URL. Exchange the key at Auth for an access token, then name the organization in API's path:

```sh
KEY=... # the key Web showed
ORGANIZATION_ID=... # from the URL, starting org_
TOKEN=$(curl -s -X POST -H "x-api-key: $KEY" http://localhost:3001/api-key/token | sed 's/.*"token":"\([^"]*\)".*/\1/')
curl -H "authorization: Bearer $TOKEN" http://localhost:3002/v1/orgs/$ORGANIZATION_ID
```

A token expires after 15 minutes. Exchange the key again for a new one.

A publication created with a key waits as `awaiting_approval`. It goes out only after a member approves it on the organization's page in Web. Cancelling it there rejects it. A key may create and read publications, and cancel one that still awaits approval. It cannot approve, edit, retry, or resolve them, or cancel one a member scheduled or approved.

Stop the stack with `docker compose down`. Your data stays in Docker volumes; `docker compose down --volumes` deletes it.

## Run it standalone

The standalone setup, in `infra/standalone`, runs Auth, API, Worker, and Web in one container, beside PostgreSQL, Restate, and RustFS in their own. It needs no `.env`:

```sh
docker compose -f infra/standalone/compose.yaml up -d --build
```

Then open <http://localhost:3000>. It uses the same ports as the stack above, so stop one before starting the other.

- **Secrets.** On first start, a one-off step generates PostgreSQL's password and RustFS's keys into a shared volume, and the app generates its own secrets into its volume, in `/data/secrets.env`. To set one of the app's yourself, pass it in the environment, and it wins over the saved value. Back up the app's volume: without it, Pipewhere cannot read the access it stored for your channels.
- **Managed services.** The app finds PostgreSQL and Restate through `POSTGRES_HOST`, `POSTGRES_PORT`, `POSTGRES_USER`, `POSTGRES_PASSWORD`, `POSTGRES_DB`, `RESTATE_INGRESS_URL`, `RESTATE_ADMIN_URL`, and `WORKER_URL`, the address at which Restate reaches Worker. Set them to use a managed PostgreSQL or Restate instead of the containers.
- **What runs inside.** process-compose starts Auth, API, Worker, and Web in the order the main stack uses. A failed setup step stops the container, and `docker compose -f infra/standalone/compose.yaml logs app` shows why.
- **Threads.** Set `THREADS_APP_ID`, `THREADS_APP_SECRET`, and an HTTPS `WEB_URL` and `AUTH_URL` in the environment, as the next section explains.
- **Removing it.** `docker compose -f infra/standalone/compose.yaml down --volumes` deletes its data and secrets.

## Connect a Threads account

Threads has no way for Pipewhere to register itself, so you create a Meta app and give its id and secret to Pipewhere. Until Meta reviews the app, it can post only for the Threads accounts you add to it as testers. That is enough for your own accounts.

Meta sends the browser back to Web only at an HTTPS address that is not `localhost`. So `WEB_URL` must be such an address, such as a server you host Pipewhere on. A stack at `http://localhost:3000` cannot connect Threads.

1. At <https://developers.facebook.com/apps>, create an app with the use case for the Threads API.
2. In the use case's permissions, add `threads_basic` and `threads_content_publish`.
3. In the use case's settings, add `<WEB_URL>/connect/threads` as a redirect callback URL, with your `WEB_URL`, such as `https://app.example.com/connect/threads`.
4. Under App roles, then Roles, add each account you will post to as a Threads Tester. Then, signed in to that account on threads.com, accept the invitation under Settings, Account, Website permissions.
5. Set `THREADS_APP_ID` and `THREADS_APP_SECRET` in `.env` to the Threads app id and secret from the use case's settings, then run `docker compose up -d`.
6. On the organization's page, choose Connect Threads and approve Pipewhere at Threads.

Without the two settings, Connect Threads says the deployment has no Meta app. An account that is not a tester cannot approve the app.

A connected account's access lasts 60 days. Pipewhere does not renew it yet ([#60](https://github.com/lxcid/pipewhere/issues/60)), so connect the account again within 60 days. After that, its publications fail and the channel shows its access as revoked.

Threads allows each account 250 posts in 24 hours, counted across every app and organization that posts for it. A publication past that fails, and its reason names the cap.

## Connect an agent

`apps/mcp` is an MCP server that your agent starts on your machine and talks to over stdio. It calls API with an organization's key, like any other client, so the stack must be running. Run `pnpm install` once, create a key as above, then add the server to your agent. For Claude Code:

```sh
claude mcp add pipewhere \
  -e PIPEWHERE_API_KEY=... \
  -e PIPEWHERE_ORGANIZATION_ID=org_... \
  -e PIPEWHERE_AUTH_URL=http://localhost:3001 \
  -e PIPEWHERE_API_URL=http://localhost:3002 \
  -- node "$PWD/apps/mcp/src/server.ts"
```

Run it from this checkout, so `$PWD` names it. The server runs on the Node version pinned in `.prototools`, which runs its TypeScript directly. Claude Code adds it for this checkout only. To use it from every project, add `-s user` after `claude mcp add`. The agent gets four tools:

- `list_channels`: the organization's channels and whether each can publish.
- `create_publication`: one post to one channel, now or at a set time. It waits for a member's approval in Web, like any publication made with a key. The agent must send its own `idempotency_key`, and the same one when it repeats the call, so a retry never creates a second publication.
- `list_publications` and `get_publication`: each publication's state, and its attempts with the reason any attempt failed.

Revoking the key in Web stops the agent at its next call, because API checks the key on every request.

## Change Worker

An invocation in flight resumes on the new code when Worker's registration is forced, which every start of the stack does. This is safe only while a run's journal keeps its shape, so:

- You may change what a step does. Restate replays the steps it has recorded, and the next step runs on the new code.
- You may not add another kind of journal entry, such as a sleep or a call, rename the `step` entry, or change its return type. Doing so needs Restate's versioned deployments, or a drain that waits for runs in flight to end, per [00003 D6](docs/pipelines/00003-scheduling-recovery/spec.md).

## Develop

Install dependencies with `pnpm install`. Node and pnpm versions are pinned in `.prototools`, and Rust's in `rust-toolchain.toml`.

Auth's, API's, and Worker's tests run against a disposable PostgreSQL server and need `psql` on your path. API's and Worker's tests also start Auth with Node, so run `pnpm install` first. Worker's tests start Restate's image with Docker, one container per test:

```sh
pnpm --filter @pipewhere/auth test:db   # starts the server on port 5433
pnpm --filter @pipewhere/auth test
pnpm --filter @pipewhere/auth typecheck
pnpm --filter @pipewhere/web typecheck
pnpm --filter @pipewhere/mcp test
pnpm --filter @pipewhere/mcp typecheck
cargo test -p pipewhere-api
cargo test -p pipewhere-worker
cargo clippy --workspace --all-targets -- -D warnings
```

Rerun API's tests whenever Auth's migrations or Better Auth's version change. API reads Better Auth's tables and verifies its tokens, so an upgrade can break API without breaking Auth.

Stop the test server with `docker stop pipewhere-test-postgres`.

## License

Source available under the [Elastic License 2.0](LICENSE).
