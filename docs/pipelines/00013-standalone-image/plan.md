# Plan 00013 — Pipewhere standalone, in one container

Built in one PR, for #62.

## Steps

1. `infra/standalone/Dockerfile`: Node 26 on Debian 13, Debian's `postgresql-client` for the setup, process-compose v1.124.0 checked against its release checksum, `tini`, and the four services copied from their images, per D1. Done.
2. `infra/standalone/process-compose.yaml`: the app's order and checks, per D2. Done.
3. `infra/standalone/start.sh`: the app's secrets and the infrastructure's addresses, per D3 and D4, then process-compose. `postgres-setup.sh` creates the database if missing, then runs the main stack's `setup.sql`. Done.
4. `infra/standalone/compose.yaml`: the `secrets` step, PostgreSQL, Restate, RustFS, and the app, per D3 and D4. Done.
5. README: how to run it, where its secrets live, and how to point it at managed services. Done.

## Verification

Run on the builder's machine, macOS on Apple silicon, so the image is `linux/arm64`. The amd64 checksum is pinned, but that build was not run.

- `docker compose -f infra/standalone/compose.yaml build app`: builds. The app image is 1.1 GB unpacked. Measured with `du` inside an earlier build that bundled PostgreSQL and Restate as well:
  - Auth's install: 363 MB. About 315 MB of it is Next.js, its SWC compiler, and sharp, which Auth never imports. Better Auth lists Next.js as an optional peer, and pnpm attaches it because Web installs it. `dedupePeerDependents: false` does not change that resolution.
  - Debian and Node: 290 MB.
  - process-compose: 42 MB. Web: 41 MB. API and Worker: 27 MB together.
- `process-compose up --dry-run` on the config: 8 processes validate.
- An end-to-end script against fresh volumes, with no environment set. Every check passed:
  - The app container reports healthy, through the image's health check of Web, Auth, and API. PostgreSQL and Restate report healthy, and RustFS runs.
  - The app's `/data/secrets.env` exists with mode 600. The shared PostgreSQL password exists.
  - Sign-up and organization creation through Auth.
  - A publication on a disconnected channel, created through API with the operator's token, ends `failed` with the reason "Pipewhere holds no access to this channel's account, so nothing was posted." That takes Worker's poller, Restate, and a run, per 00003 D3. The scheduler reports `stalled: false`.
  - Web answers.
  - After `docker compose restart`, the app is healthy again, the account signs in, and the publication is still there.
  - On `docker compose stop`, the app exits 0.
- The app started with a wrong `POSTGRES_PASSWORD`: the setup step fails with "password authentication failed", and the container exits non-zero.
- RustFS logged no warning about falling back to its default credentials.

## Not verified

- A browser session against the app. The script drove Auth and API directly.
- `linux/amd64`.
- A managed PostgreSQL or Restate. Restate Cloud would have to reach Worker at a public `WORKER_URL`.
- Connecting a real Mastodon or Threads account.
- Upgrading over existing volumes.
