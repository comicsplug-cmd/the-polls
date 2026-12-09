# Planning archive

These are the working documents the build was planned and handed over with. They
are kept for provenance, not as current guidance — **none of them describes the
code as it stands today.**

Current sources of truth, in order:

1. `README.md` — how to run it, and how to deploy it.
2. `docs/OPERATIONS.md` — production shape, alerts, backups, incident notes.
3. `docs/LAUNCH-CHECKLIST.md` — what must be signed off before paid polling.
4. `docs/AWS-DEPLOY.md` — the ECS path.

Order of authorship, oldest first:

| File | Status |
|---|---|
| `PLAN.md` | Superseded by `BUILD-PLAN.md`. |
| `BUILD-PLAN.md` | Superseded by `BUILD-PLAN-v2.md`. |
| `BUILD-PLAN-v2.md` | The plan the implementation followed. |
| `HANDOVER.md` | Superseded by `HANDOVER-v2.md`. |
| `HANDOVER-v2.md` | Last handover; still useful for the reasoning behind the payment model. |

They lived in the repository root, where a new reader could not tell which one
was current. Nothing in them is maintained; treat any statement about the code as
a hypothesis to check against `server/src` and `web/`.
