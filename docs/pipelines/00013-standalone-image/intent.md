---
status: in-progress
---

# Intent 00013 — Pipewhere standalone, in one container

## Problem

Pipewhere runs as Compose services: PostgreSQL, RustFS, Restate, Auth, API, Worker, and Web, with four one-off steps between them. Before the first start, the operator writes an `.env` with six secrets, and the first build compiles two Rust services, which took over 30 minutes on the builder's machine.

Four of those services are Pipewhere's own application. A deployment that runs them as one unit needs one image and one set of settings for the app, beside the infrastructure it already knows how to run, or a managed PostgreSQL and Restate. OpenPost, a comparable open-source scheduler, ships its application as one container.

The operator asked on 2026-12-05 for a standalone image, supervised by process-compose, and chose on the same day to bundle only the application: PostgreSQL, Restate, and RustFS stay separate.

## Proposed outcome

One image runs Auth, API, Worker, and Web. A Compose file runs it beside PostgreSQL, Restate, and RustFS, and brings up a working Pipewhere at `localhost:3000` with no `.env`. Restarting keeps the data and the secrets.

This is true when, with no configuration:

- a new operator starts it with one command, signs up, and creates an organization;
- a publication runs through Worker and Restate to its outcome;
- the same account and data are there after a restart.

## Affected users and systems

Self-hosting operators; the Compose stack's services, packaged without change.

## Constraints

- Compose stays the reference deployment. The topology of [infrastructure D1](../00001-infrastructure/spec.md) does not change; this is packaging.
- process-compose supervises the app's processes. The operator chose it.
- PostgreSQL, Restate, and RustFS run as their own containers, not in the app's image. The operator chose this.
- Publishing the image to a registry, and a CI job that builds it, are out of scope.

## Open questions

None.
