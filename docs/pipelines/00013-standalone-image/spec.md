# Spec 00013 — Pipewhere standalone, in one container

## Decisions

### D1 — The app image copies the four service images; its own Compose file builds them

Proposed: awaiting operator approval.

`infra/standalone/Dockerfile` copies API's and Worker's binaries, Auth's install, and Web's standalone build out of the images their own Dockerfiles build. Compose passes them in as named build contexts, so each build step lives in one place.

`infra/standalone/compose.yaml` builds it and runs it beside PostgreSQL, Restate, and RustFS, with the images and versions the main stack uses. It is separate from the main `compose.yaml` because Compose interpolates a whole file before building any service in it, and the main file requires every secret in `.env`.

### D2 — process-compose runs the app's processes in Compose's order

Proposed: awaiting operator approval.

`infra/standalone/process-compose.yaml` mirrors the main `compose.yaml`'s `depends_on` for the app:

- the database setup, then Auth's migrations, then API's;
- Worker healthy, then its registration with Restate;
- API after its migrations, a healthy Auth, and the registration.

Compose starts the app container only once PostgreSQL and Restate are healthy, so process-compose does not wait for them.

A one-off step that fails stops the container, as it stops `docker compose up`. A long-running process that exits is restarted. On stop, process-compose shuts processes down in reverse order. `tini` is the first process and starts it, so signals reach it and exited children are reaped. The app runs as an unprivileged user.

### D3 — Secrets are generated once, without an `.env`

Proposed: awaiting operator approval.

Overturns: 00001 D7, for the standalone deployment only. The main Compose stack still reads every secret from `.env`.

There are two kinds:

- **Shared with infrastructure.** PostgreSQL's superuser password, and RustFS's access and secret keys. A one-off `secrets` step generates each into a shared volume before those containers start. PostgreSQL and RustFS read them through their images' `_FILE` settings. Those images run as their own users, so the files are readable by every container that mounts the volume. Only PostgreSQL, RustFS, and the app do.
- **The app's own.** The two database roles' passwords, `BETTER_AUTH_SECRET`, and `CREDENTIALS_KEY`. The app generates each on first start into `/data/secrets.env` in its own volume, readable only by its user.

A value given in the environment wins over a generated one.

This meets the condition 00001 D7 named for overturning it: a bring-up that generates the secrets itself, without a second copy. No installation shares a secret with another, which is the risk D7 guards against. OpenPost does the same when its secrets are not set.

Losing the app's volume loses `CREDENTIALS_KEY`, which means connecting every channel again, as the README says for `.env`.

### D4 — PostgreSQL, Restate, and RustFS run as their own containers

The operator chose this on 2026-12-05.

The app reads where they are from `POSTGRES_HOST`, `POSTGRES_PORT`, `POSTGRES_USER`, `POSTGRES_DB`, `RESTATE_INGRESS_URL`, `RESTATE_ADMIN_URL`, and `WORKER_URL`. The defaults name the containers in `infra/standalone/compose.yaml`, so a managed PostgreSQL or Restate can replace them by setting these. The app creates its database if it is missing, then runs the main stack's `setup.sql` as the superuser it is given.

RustFS runs, but nothing reads or writes objects until media, in [intent 00005](../00005-media-capabilities/intent.md).
