---
status: in-progress
---

# Intent 00013 — Pipewhere standalone, in one container

## Problem

Pipewhere runs as Compose services: PostgreSQL, RustFS, Restate, Auth, API, Worker, and Web, with four one-off steps between them. Before the first start, the operator writes an `.env` with six secrets, and the first build compiles two Rust services, which took over 30 minutes on the builder's machine.

Many hosts run a single image and nothing else, such as Railway templates, Coolify, CasaOS, Umbrel, and Unraid. Pipewhere cannot run on them. OpenPost, a comparable open-source scheduler, ships its self-hosted version as one container.

The operator asked on 2026-12-05 for a standalone image, supervised by process-compose.

## Proposed outcome

One image runs the whole stack. Started with a volume for its data and nothing else, it brings up a working Pipewhere at `localhost:3000`. Restarting it keeps the data and the secrets.

This is true when, with no configuration:

- a new operator starts the image, signs up, and creates an organization;
- a publication runs through Worker and Restate to its outcome;
- the same account and data are there after the container restarts.

## Affected users and systems

Self-hosting operators; the Compose stack's services, packaged without change.

## Constraints

- Compose stays the reference deployment. The topology of [infrastructure D1](../00001-infrastructure/spec.md) does not change; this is packaging.
- process-compose supervises the processes. The operator chose it.
- Publishing the image to a registry, and a CI job that builds it, are out of scope.

## Open questions

None.
