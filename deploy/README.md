# deploy

Everything needed to install and run Gremlet.

- `compose/`: the Docker Compose installation: `compose.yaml` and `.env.example` for building from source. It builds the server image from the root `Dockerfile`.
- `install.sh`: the installer for a release (the platform, or the `gremlet` worker CLI with `cli`). See [docs/deploy/install.md](../docs/deploy/install.md).
- `docker/`: the Dockerfiles for the worker and the workspace base image. The platform server's Dockerfile is the one in the repository root (INS-12).
- `helm/`: the Kubernetes chart (P1).

Railway uses the root `Dockerfile` and `railway.toml`; see [docs/deploy/railway.md](../docs/deploy/railway.md).

## Docker Compose

```sh
cd deploy/compose
cp .env.example .env        # set POSTGRES_PASSWORD and GREMLET_MASTER_KEY
docker compose up --build
curl http://localhost:8080/healthz
```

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
