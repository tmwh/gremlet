# deploy

Everything needed to install and run Gremlet.

- `compose/`: the Docker Compose installation: `compose.yaml` and `.env.example` (`install.sh` follows). It builds the server image from the root `Dockerfile`.
- `docker/`: the Dockerfiles for the worker and the workspace base image. The platform server's Dockerfile is the one in the repository root (INS-12).
- `helm/`: the Kubernetes chart (P1).

Railway uses the root `Dockerfile` and `railway.toml`; see [docs/deploy/railway.md](../docs/deploy/railway.md).

## Docker Compose

```sh
cd deploy/compose
cp .env.example .env        # set POSTGRES_PASSWORD
docker compose up --build
curl http://localhost:8080/healthz
```

## Object storage

Compose uses a private named volume for objects, separate from the Postgres volume. A native server defaults to an `objects` directory in its working directory. Set `GREMLET_BLOB_DIRECTORY` (TOML: `blob_directory`) to choose another private directory writable by the server user. Back up the database and the object volume together.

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

WP-03 writes key version zero (plaintext); do not store sensitive data until the tenant encryption layer lands.
