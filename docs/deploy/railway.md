# Deploying the platform on Railway

Railway runs the Gremlet platform server from the Dockerfile in the repository root (INS-12, D53). This guide is for an operator who wants an instance reachable on the internet without managing a server. It covers the platform only: **workers do not run on Railway.** They run on your own computers and servers and connect to the platform over its public address (see "Limits" below).

## What you get

One Railway project with two services:

- **Postgres**, Railway's managed database. Gremlet needs nothing else that keeps state (PRD section 10).
- **gremlet**, the platform server built from this repository. It serves the web app, the REST API, Server-Sent Events, and the worker WebSocket on one port.

The repository's `railway.toml` tells Railway to build the root `Dockerfile`, to check `/healthz` before switching traffic to a new deployment, and to restart the server when it exits with an error.

## Steps

The required settings are `PORT` (set by Railway), `DATABASE_URL` (from the
Postgres service), and `GREMLET_MASTER_KEY` (set by the operator).

1. **Create the project from the repository.** In Railway, choose New Project, then Deploy from GitHub repo, and pick your fork of `gremlet` (or the repository itself). Railway finds `railway.toml` and builds the `Dockerfile`. The first build takes several minutes, because it compiles the server in release mode; later builds reuse the cached dependency layer.

2. **Add Postgres.** In the same project, choose New, then Database, then PostgreSQL. Railway creates the database and exposes its connection string as `DATABASE_URL` on that service.

3. **Give the server the database.** Open the gremlet service, then Variables, and add a reference to the database's URL:

   ```
   DATABASE_URL=${{Postgres.DATABASE_URL}}
   ```

   `Postgres` is the name of the database service; use yours if you renamed it. The reference uses Railway's private network, so the database needs no public address.

   Then add the master key every secret and stored object is encrypted under. Make it once on your own computer with `openssl rand -base64 32` and add it as a variable:

   ```
   GREMLET_MASTER_KEY=<the 44 characters openssl printed>
   ```

   The server does not start without it. Save the same key in your password manager before the first deploy: **losing it loses every secret and stored session**, and Railway's backups cannot restore them. Never change it afterwards; a different key stops the server at start ([Master key](../../deploy/README.md#master-key)).

4. **Optional settings.** Every other setting has a default. The ones an operator may want on Railway:

   | Variable | Default | Meaning |
   | - | - | - |
   | `GREMLET_LOG_FORMAT` | `json` | `json` for Railway's log search, `text` for reading by eye. |
   | `GREMLET_LOG_LEVEL` | `info` | A tracing filter, for example `gremlet=debug,info`. |
   | `GREMLET_DATABASE_MAX_CONNECTIONS` | `10` | The size of the server's connection pool. |
   | `GREMLET_TERMINAL_IDLE_MINUTES` | `30` | A workspace terminal nothing goes through for this long is closed. |
   | `GREMLET_TERMINAL_GRACE_SECONDS` | `60` | How long a workspace terminal whose connection dropped waits for a reattach. |
   | `GREMLET_TERMINAL_LIMIT_PER_MEMBER` | `3` | Open workspace terminals per person. |
   | `GREMLET_TERMINAL_LIMIT_PER_WORKER` | `10` | Open workspace terminals per worker. |

   Do not set `PORT`: Railway sets it, and the server listens on it. An unknown `GREMLET_*` variable stops the server with an error that names it, so a typo cannot go unnoticed.

5. **Storage for files.** Choose persistent storage for objects (ADR-0025):

   - a Railway volume mounted at `/var/lib/gremlet`, the server's working directory. The single-replica local backend defaults to its `objects` subdirectory; or
   - an S3-compatible bucket, configured as described in [Object storage](../../deploy/README.md#object-storage). Multiple replicas need shared object storage.

6. **Make it public.** Open the gremlet service, then Settings, then Networking, and generate a Railway domain or add your own. Railway terminates TLS in front of the server. This address is the one people open in a browser and the one workers connect to (`wss://<your-domain>/worker/v1/connect`).

7. **Deploy and check.** Deploy the service. In the logs you see `database migrations applied` and `listening`; Railway marks the deployment healthy once `https://<your-domain>/healthz` answers `{"status":"ok"}`. Opening the domain shows the web app.

## How the server meets Railway's contract

- It listens on `0.0.0.0` and on `PORT` when it is set (8080 otherwise).
- It reads the database from `DATABASE_URL` (`postgres://` or `postgresql://`). `GREMLET_DATABASE_URL` overrides it when both are set.
- It applies database migrations at start, before it accepts requests, and waits up to 30 seconds for the database to come up. Migrations are reversible and run in one process, which is right for one replica. Before running several replicas, set `GREMLET_DATABASE_MIGRATE=false` and migrate from a one-off command, so replicas never race.
- `/healthz` answers 200 while the database answers and 503 otherwise.
- HTTP, SSE, and the worker WebSocket share the one port, so the single Railway domain covers all of them. Long-lived SSE and WebSocket connections pass through Railway's proxy.

## Limits

- **Workers do not run on Railway.** A worker drives agent CLIs in workspaces on a machine you control: a laptop, a desktop, or a server with Docker. Install the worker there and pair it with the platform; it opens one outbound connection to your Railway domain. Nothing on Railway needs to reach the worker.
- **One replica.** Until object storage on S3 and the multi-replica bus are configured (architecture section 2.5), run the gremlet service with one replica.
- **Backups** are Railway's Postgres backups plus the object storage you chose (INS-5), and your own copy of the master key.
- Do not create the Railway resources from Gremlet itself: deploying is the operator's step.
