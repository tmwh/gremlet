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
