## Decisions
One local process owns transitions, cancellation, SQLite and authentication. Clients speak versioned JSON over per-user IPC. Split health probes from login. Never infer a need for authentication from an outage. Dorm HTTP requires explicit network-scoped consent. Prefer the OS credential store and allow session-only use.
## Rollout
Work from bb8c300 on v2. Run offline fixtures first, then stop the old daemon before a controlled Windows teaching-zone cutover. Roll back by shutting down v2 and starting the existing v1 installation. Release independently by platform after soak, signing and campus verification.
