# deploy

Everything needed to install and run Gremlet.

- `compose/`: the Docker Compose installation: `compose.yaml` and `.env.example` for building from source. It builds the server image from the root `Dockerfile`.
- `install.sh`: the installer for a release (the platform, or the `gremlet` worker CLI with `cli`). See [docs/deploy/install.md](../docs/deploy/install.md).
- `docker/`: the Dockerfiles for the worker and the workspace base image. The platform server's Dockerfile is the one in the repository root (INS-12).

Railway uses the root `Dockerfile` and `railway.toml`; see [docs/deploy/railway.md](../docs/deploy/railway.md).

## Docker Compose

```sh
cd deploy/compose
cp .env.example .env        # set POSTGRES_PASSWORD and GREMLET_MASTER_KEY
docker compose up --build
curl http://localhost:8080/healthz
```

## Settings

The server reads its settings from four places, each overriding the one before it: the defaults, then the container host's `PORT` and `DATABASE_URL`, then one TOML file given with `--config`, then `GREMLET_*` environment variables. Every setting has the same name in all of them: `host` and `database_url` in the file are `GREMLET_HOST` and `GREMLET_DATABASE_URL` in the environment, and `PORT` and `DATABASE_URL` are the two names the environment also carries without the prefix. An unknown key in the file, an unknown `GREMLET_*` variable, or a value of the wrong shape stops the server at startup with a message that names the setting and the form it expects, and never repeats a value (INS-3).

| Setting                                                              | Default   | Meaning                                                                                                                   |
| -------------------------------------------------------------------- | --------- | ------------------------------------------------------------------------------------------------------------------------- |
| `GREMLET_HOST`                                                       | `0.0.0.0` | The address to listen on. HTTP, Server-Sent Events and the worker WebSocket share it.                                     |
| `PORT` (`GREMLET_PORT`)                                              | `8080`    | The port. The container host may set `PORT` itself.                                                                       |
| `GREMLET_ROLES`                                                      | all three | Any of `api`, `gateway`, `orchestrator`, comma-separated, or `all`. One process may run several; an empty set is refused. |
| `DATABASE_URL` (`GREMLET_DATABASE_URL`)                              | none      | `postgres://user:password@host:port/database`. Required.                                                                  |
| `GREMLET_DATABASE_MAX_CONNECTIONS`                                   | `10`      | The pool's connection limit.                                                                                              |
| `GREMLET_DATABASE_MIGRATE`                                           | `true`    | Apply pending migrations at startup. Turn it off when a separate job migrates.                                            |
| `GREMLET_LOG_FORMAT`                                                 | `json`    | `json` for a log collector, `text` for reading by eye.                                                                    |
| `GREMLET_LOG_LEVEL`                                                  | `info`    | A `tracing` filter, such as `info` or `gremlet=debug,info`.                                                               |
| `GREMLET_MASTER_KEY`, `GREMLET_MASTER_KEY_FILE`                      | none      | The master key, or a file holding it. One of the two is required ([Master key](#master-key)).                             |
| `GREMLET_BLOB_BACKEND`                                               | `local`   | `local` keeps stored objects in a directory, `s3` in a bucket ([Object storage](#object-storage)).                        |
| `GREMLET_BLOB_DIRECTORY`                                             | `objects` | Where the `local` backend keeps stored objects: a directory relative to where the server runs, or an absolute path.       |
| `GREMLET_S3_*`                                                       | none      | The bucket and its credentials ([Object storage](#object-storage)).                                                       |
| `GREMLET_TERMINAL_IDLE_MINUTES`                                      | `30`      | A workspace terminal nothing goes through for this many minutes is closed.                                                |
| `GREMLET_TERMINAL_GRACE_SECONDS`                                     | `60`      | How long a terminal whose connection dropped waits for a reattach before it is closed.                                    |
| `GREMLET_TERMINAL_LIMIT_PER_MEMBER`                                  | `3`       | Open workspace terminals per member.                                                                                      |
| `GREMLET_TERMINAL_LIMIT_PER_WORKER`                                  | `10`      | Open workspace terminals per worker.                                                                                      |
| `GREMLET_DRIVE_QUOTA_MIB`                                            | none      | What each organization's Drives may hold ([Drive quota](#drive-quota)).                                                   |
| `GREMLET_PUBLIC_URL`, `GREMLET_GITHUB_URL`, `GREMLET_GITHUB_API_URL` | none      | Where the instance is reached and which GitHub its App lives on ([GitHub App](#github-app)).                              |

## Master key

Every secret and every stored object (session chunks, attachments, checkpoints) is encrypted under one master key that you hold (architecture section 10.5). The server does not start without it, in development as in production: a missing, unreadable, or malformed key stops it with exit code 2 and a message that names the setting but never repeats the key.

Make the key once, before the first start:

```sh
openssl rand -base64 32
```

Give it to the server in one of two ways (not both):

| Setting                                             | Meaning                                                                                                                 |
| --------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------- |
| `GREMLET_MASTER_KEY` (TOML: `master_key`)           | The key itself: 32 random bytes in base64. Compose passes it from `.env`.                                               |
| `GREMLET_MASTER_KEY_FILE` (TOML: `master_key_file`) | A file holding the key, for example a Docker or Kubernetes secret mounted read-only. Surrounding whitespace is ignored. |

The first start binds the database to the key. A later start with a different key stops with an error instead of failing on the first secret it cannot open, so a mistyped key cannot damage anything.

**Back it up.** Store the key outside the server, in your password manager or secret store, next to the record of where the database and object backups are. **Losing the key loses every secret and every stored session, and no backup of the database or the objects can bring them back.** A backup of the database and objects is useless without the key, and the key is all an attacker needs to read such a backup, so keep them apart. Keep `.env` at mode `0600` (`chmod 600 .env`).

Rotating the master key is not available yet. Each organization's data key can be rotated: a new version seals new data and every older version keeps opening what it sealed.

## Object storage

Compose uses a private named volume for objects, separate from the Postgres volume. A native server defaults to an `objects` directory in its working directory. Set `GREMLET_BLOB_DIRECTORY` (TOML: `blob_directory`) to choose another private directory writable by the server user. Back up the database and the object volume together, and keep the master key backed up separately.

To use an existing S3-compatible bucket instead, configure the server process:

| Environment variable                                                                   | Meaning                                                                                                                                                        |
| -------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `GREMLET_BLOB_BACKEND=s3`                                                              | Use S3 rather than the default `local` backend.                                                                                                                |
| `GREMLET_S3_BUCKET`                                                                    | Bucket name. The server does not create the bucket.                                                                                                            |
| `GREMLET_S3_REGION`                                                                    | Signing region. Defaults to `us-east-1`.                                                                                                                       |
| `GREMLET_S3_ENDPOINT`                                                                  | Optional custom base URL. It must not contain credentials.                                                                                                     |
| `GREMLET_S3_ACCESS_KEY_ID`, `GREMLET_S3_SECRET_ACCESS_KEY`, `GREMLET_S3_SESSION_TOKEN` | Optional explicit credentials. Set both key variables, with an optional session token, or configure the server's AWS environment or workload identity instead. |
| `GREMLET_S3_ALLOW_HTTP=true`                                                           | Allow an HTTP endpoint for isolated development or tests. Otherwise use HTTPS.                                                                                 |

For TOML, use the same names in lowercase without the `GREMLET_` prefix. Do not put credentials in a tracked file or a worker's environment. The bucket must support conditional object creation (`If-None-Match: *`). The server's credentials need to put and read objects. A worker accesses only the platform's authenticated blob endpoints.

Objects are encrypted under the organization's data key before they reach the backend (see [Master key](#master-key)); objects written as plaintext by earlier versions stay readable.

## Drive quota

Drives keep every version of every file in object storage, so they grow with use. `GREMLET_DRIVE_QUOTA_MIB` (TOML: `drive_quota_mib`) limits what each organization's Drives hold, in MiB, counting the content of the versions each Drive keeps once in that Drive: a file written ten times with different content counts ten times, content kept in several versions or files of one Drive counts once, the same content in two Drives counts twice, and deleting a file frees nothing, because its versions stay restorable. A restore therefore always fits. Unset, there is no limit; it must be at least 1 when set. A write past it is refused with `drive_full`, which tells an owner or admin how much is used and what the quota is, and a member what the quota is; raise the quota and restart the server to let writes continue. The compose files do not pass this variable; add it to the server's `environment` in `compose.yaml` to set it there.

## GitHub App

An instance can connect to GitHub so teams clone and push through a GitHub App (architecture section 14.2). The App is created from Settings → GitHub by an instance administrator. Three settings tell the server where GitHub and the instance are:

| Setting                                           | Meaning                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| ------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `GREMLET_PUBLIC_URL` (TOML: `public_url`)         | The address people open the instance at, such as `https://gremlet.example.com`. GitHub sends the browser back to it while the App is created and installed, and sends webhooks to it. There is no default: without it the settings page cannot create the App. Set it when you connect GitHub; an instance that does not use GitHub does not need it. It must be an `http://` or `https://` URL that GitHub's side and your browser can both reach. |
| `GREMLET_GITHUB_URL` (TOML: `github_url`)         | The GitHub the App lives on. Defaults to `https://github.com`. Set it only for GitHub Enterprise Server, to its web address.                                                                                                                                                                                                                                                                                                                        |
| `GREMLET_GITHUB_API_URL` (TOML: `github_api_url`) | That GitHub's API. Defaults to `https://api.github.com`. For GitHub Enterprise Server it is usually `https://<host>/api/v3`.                                                                                                                                                                                                                                                                                                                        |

`GREMLET_GITHUB_URL` and `GREMLET_GITHUB_API_URL` are set together or not at all; one without the other stops the server with exit code 2 ("github_url and github_api_url are set together or not at all"), and a value that is not an `http://` or `https://` URL is named the same way.

Both compose files pass the three settings to the server, empty when you leave them unset, and an empty value reads as not set. Put them in `.env` next to `compose.yaml` and restart with `docker compose up --detach`.

### What the App may do

The App asks GitHub for these permissions when it is created:

| Permission              | Access     | What it is for                                                                          |
| ----------------------- | ---------- | --------------------------------------------------------------------------------------- |
| Contents                | Read/write | Clone and push the repositories a team works on.                                        |
| Pull requests           | Read/write | Open, update and merge the pull requests agents own.                                    |
| Checks, commit statuses | Read-only  | Show CI on those pull requests.                                                         |
| Issues                  | Read-only  | Read the comments on pull requests.                                                     |
| Actions                 | Read-only  | Read the logs of failed CI jobs.                                                        |
| Metadata                | Read-only  | Required by GitHub for every App.                                                       |
| Organization members    | Read-only  | Check that the person connecting an installation owns the GitHub organization it is on. |

An installation is connected to the Gremlet organization whose administrator started it only when the person finishing it on GitHub is the account itself, for a personal account, or an owner of the GitHub organization, and the browser comes back still signed in to Gremlet as that administrator. Someone who can only see one of the account's repositories cannot connect it.

**An App created before the members permission.** Connecting an organization's installation then fails with "the GitHub App cannot read who owns …". To fix it once:

1. On GitHub, open the App's settings (the App's page, then App settings), go to Permissions & events, set Organization permissions → Members to Read-only, and save.
2. GitHub asks each installation to accept the new permission. An owner of the organization accepts it under the organization's Settings → GitHub Apps, on the App's entry.
3. Connect the installation again from Settings → GitHub.

A personal account's installation does not need this permission.
