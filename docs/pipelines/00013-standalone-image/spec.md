# Spec 00013 — Pipewhere standalone, in one container

## Decisions

### D1 — The image copies the four service images; its own Compose file builds them

Proposed: awaiting operator approval.

`infra/standalone/Dockerfile` copies API's and Worker's binaries, Auth's install, and Web's standalone build out of the images their own Dockerfiles build. Compose passes them in as named build contexts, so the build steps live in one place each. Restate's server binary comes from the image the main stack runs, `restatedev/restate:1.7.13`.

`infra/standalone/compose.yaml` builds it. It is separate from the main `compose.yaml` because Compose interpolates a whole file before building any service in it, and the main file requires every secret in `.env`. The image's point is that it needs none.

### D2 — process-compose runs the processes in Compose's order

Proposed: awaiting operator approval.

`infra/standalone/process-compose.yaml` mirrors the main `compose.yaml`'s `depends_on`, with the same conditions:

- PostgreSQL healthy, then its setup, then Auth's migrations, then API's.
- Restate and Worker healthy, then Worker's registration.
- API after its migrations, a healthy Auth, and the registration.

A one-off step that fails stops the container, as it stops `docker compose up`. A long-running process that exits is restarted. On stop, process-compose shuts processes down in reverse order, so PostgreSQL stops last. `tini` is the first process and starts it, so signals reach it and exited children are reaped. Everything runs as one unprivileged user.

### D3 — Each installation generates its own secrets once, into its volume

Proposed: awaiting operator approval.

Overturns: 00001 D7, for this image only. The main Compose stack still reads every secret from `.env`.

On first start, each secret missing from the environment is generated and written to `/data/secrets.env`, readable only by the image's user. Later starts read it back. A secret given in the environment wins.

This meets the condition 00001 D7 named for overturning it: a bring-up that generates the secrets itself, without a second copy. No installation shares a secret with another, which is the risk D7 guards against.

`CREDENTIALS_KEY` is among them. Losing the volume, or that file, means connecting every channel again, as the README says for `.env`.

### D4 — RustFS stays out until a service stores objects

Proposed: awaiting operator approval.

No service reads or writes objects yet. Media, in [intent 00005](../00005-media-capabilities/intent.md), adds RustFS to the image when it adds the first object.

### D5 — PostgreSQL 18 from PGDG, with its data under its major version

Proposed: awaiting operator approval.

The image installs `postgresql-18` from the PostgreSQL project's Debian repository, since Debian 13 packages version 17. The data lives at `/data/postgres/18`, so a later `pg_upgrade` can write the next major version beside it. The image does not upgrade a major version itself.
