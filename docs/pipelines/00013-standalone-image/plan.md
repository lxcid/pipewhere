# Plan 00013 — Pipewhere standalone, in one container

Built in one PR, for #62.

## Steps

1. `infra/standalone/Dockerfile`: Node 26 on Debian 13, PostgreSQL 18 from PGDG, process-compose v1.124.0 checked against its release checksum, `tini`, Restate's server, and the four services copied from their images, per D1 and D5. Done.
2. `infra/standalone/process-compose.yaml`: the main stack's order and checks, per D2. Done.
3. `infra/standalone/start.sh`: secrets per D3, the PostgreSQL cluster on first start, then process-compose. `postgres-setup.sh` creates the database, then runs the main stack's `setup.sql`. Done.
4. `infra/standalone/compose.yaml`: builds the four service images and the one image, with one volume, per D1. Done.
5. README: how to run it, where its secrets and data live. Done.

## Verification

Run on the builder's machine, macOS on Apple silicon, so the image is `linux/arm64`. The amd64 checksum is pinned but that build was not run.

- `docker compose -f infra/standalone/compose.yaml build pipewhere`: builds. The image is 1.57 GB unpacked and about 355 MB gzipped, measured with `docker save | gzip -1`. OpenPost's published arm64 image is about 326 MB compressed. The largest parts, measured with `du` inside the image:
  - Auth's install: 363 MB. About 315 MB of it is Next.js, its SWC compiler, and sharp, which Auth never imports. Better Auth lists Next.js as an optional peer, and pnpm attaches it because Web installs it. `dedupePeerDependents: false` does not change that resolution.
  - Debian and Node: 290 MB.
  - Restate's server: 202 MB.
  - process-compose: 42 MB. Web: 41 MB. PostgreSQL: 26 MB. API and Worker: 27 MB together.
- `process-compose up --dry-run` on the config: 10 processes validate.
- An end-to-end script against a fresh volume, with no environment set. All 13 checks passed:
  - The container reports healthy, through the image's health check of Web, Auth, and API.
  - `/data/secrets.env` exists, with mode 600.
  - Sign-up and organization creation through Auth.
  - A publication on a disconnected channel, created through API with the operator's token, ends `failed` with the reason "Pipewhere holds no access to this channel's account, so nothing was posted." That takes Worker's poller, Restate, and a run, per 00003 D3. The scheduler reports `stalled: false`.
  - Web answers.
  - After `docker compose restart`, the container is healthy again, the account signs in, and the publication is still there.
  - On `docker compose stop`, PostgreSQL logs "database system is shut down", Restate reports a graceful shutdown, and the container exits 0.
- Starting the image on the same volume with a different `POSTGRES_PASSWORD`: the setup step fails with "password authentication failed", and the container exits 1.

## Not verified

- A browser session against the image. The script drove Auth and API directly. Web's pages are the same build the main stack runs.
- `linux/amd64`.
- Connecting a real Mastodon or Threads account from the image.
- Upgrading the image over an existing volume.
