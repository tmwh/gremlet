# Install Gremlet

This guide takes you from nothing to a signed-in instance on one Linux or macOS server, then shows how to put it behind TLS, how to upgrade, and how to install a worker and the desktop app. It follows INS-1, INS-3, INS-4, and INS-9.

You need Docker with Compose 2.20 or newer, `curl`, and about 2 GB of free disk and 1 GB of memory. Nothing else is installed on the host: the installer writes one directory (`~/gremlet` unless you choose another) and starts three containers.

## 1. Install the platform

```sh
curl -fsSL https://raw.githubusercontent.com/tmwh/gremlet/v0.0.1/deploy/install.sh | sh
```

It asks for one thing, the address people will use to reach the instance: a domain such as `gremlet.example.com`, a name or IP address on your network, a Tailscale name, or `localhost`. Give it ahead of time with `--address` (or `GREMLET_ADDRESS`) to run unattended: `curl -fsSL … | sh -s -- --address gremlet.example.com`. Other options: `--dir` (where it installs), `--port` (the host port of the server, default 8080), and `--version`.

Before it changes anything it checks that Docker and its daemon, Compose 2.20 or newer, `curl`, a free port, disk, and memory are there, and names everything that is missing. Then it:

1. Downloads `SHA256SUMS` from the release and checks it against its Sigstore bundle when `cosign` is installed. Without `cosign` it says so and checks only the checksums; set `GREMLET_REQUIRE_SIGNATURE=1` to refuse that.
2. Reads the server image's digest from the release (`gremlet-server.image.txt`, checked against `SHA256SUMS`), so the image you run is the one that was signed, not a tag that can move.
3. Writes `.env` (mode 0600) with a fresh Postgres password and master key, and `compose.yaml`, and runs `docker compose up --detach`.
4. Waits until `/healthz` answers, up to two minutes, and prints the address and the one-time setup code.

Open the address, enter the setup code, and create the first administrator and organization. The empty-instance checklist shows the worker install command, and [Your first hour in Gremlet](../getting-started.md) walks the rest of it: people, a project and a repository, a worker and its harness logins, models, teams, and the first run.

**Back up the master key now.** Copy `GREMLET_MASTER_KEY` from `~/gremlet/.env` to your password manager. Without it no backup of the database or the objects can be read, and it is not recoverable ([Master key](../../deploy/README.md#master-key)).

If the server does not answer in two minutes the installer prints the end of its log and stops. A missing or malformed setting is named there with the form it expects, for example ``GREMLET_PORT (or PORT, or `port` in the file): expected a port number from 1 to 65535``; the value itself is never printed. Fix `.env`, then run `docker compose up --detach` in the install directory. The settings can also be given in a TOML file with `--config`, with the same names in lowercase without the prefix, and the file and the environment report errors the same way.

## 2. TLS and the reverse proxy

The web app's session cookie is `Secure`, so people can sign in over `https` or on `localhost` and nowhere else; a plain `http://` address on a network does not keep a session. The installer therefore chooses https for every address except `localhost`:

| Address | What the installer sets up |
| - | - |
| `localhost` | Plain http on `127.0.0.1`. For a trial on one machine. |
| A public domain, such as `gremlet.example.com` | A Caddy container on ports 80 and 443 that gets and renews a certificate by itself. Point the domain's DNS at the server and open ports 80 and 443 first. |
| A name or IP address on your network (`gremlet.lan`, `192.168.1.20`) | The same Caddy container with a certificate from its own certificate authority. See **LAN only** below. |
| A Tailscale name (`machine.tailnet-name.ts.net`) | No proxy: Tailscale gives the https. See **Tailscale** below. |

In every case the server itself listens only on `127.0.0.1`, and the workers connect to the same address (`wss://<address>/worker/v1/connect`).

### Your own reverse proxy

To use a proxy you already run, install with `--address` set to the domain it serves, then stop the bundled one (`docker compose stop proxy`; or set `COMPOSE_PROFILES=` in `.env`) and forward to `127.0.0.1:8080` (or your `--port`). The proxy has to do four things:

- Terminate TLS and send `X-Forwarded-Proto: https` and `X-Forwarded-Host`; the platform builds the addresses it hands to workers from them.
- Pass WebSocket upgrades (the worker connection and the terminals) and keep them open for hours.
- Not buffer or time out Server-Sent Events (`/v1/…/stream`, `text/event-stream`).
- Allow large request bodies, because workers upload session and workspace checkpoints over HTTPS.

Caddy does all of that by default:

```
gremlet.example.com {
    reverse_proxy 127.0.0.1:8080
}
```

With nginx, send the headers and turn buffering off:

```
location / {
    proxy_pass http://127.0.0.1:8080;
    proxy_http_version 1.1;
    proxy_set_header Host $host;
    proxy_set_header X-Forwarded-Proto $scheme;
    proxy_set_header X-Forwarded-Host $host;
    proxy_set_header Upgrade $http_upgrade;
    proxy_set_header Connection $connection_upgrade;
    proxy_buffering off;
    proxy_read_timeout 1d;
    client_max_body_size 0;
}
```

(`$connection_upgrade` comes from a `map $http_upgrade $connection_upgrade { default upgrade; '' close; }` block in the `http` section.)

### Tailscale

Install with the machine's Tailscale name as the address, then give it https once:

```sh
tailscale serve --bg --https=443 http://127.0.0.1:8080
```

The installer prints this command with your port. The instance is then reachable only from your tailnet, at `https://<name>.<tailnet>.ts.net`, with a certificate Tailscale manages. Workers join the same tailnet, or run on the server itself.

### LAN only

Install with the server's name or IP address on your network. Caddy issues the certificate from its own authority, so each browser and each worker machine has to trust that authority once. Copy its root certificate out of the proxy and install it as a trusted root on those machines:

```sh
cd ~/gremlet
docker compose cp proxy:/data/caddy/pki/authorities/local/root.crt ./gremlet-local-root.crt
```

Nothing leaves your network, and no domain or internet access is needed.

## 3. Upgrade

Run the installer again in the same directory with the new version:

```sh
curl -fsSL https://raw.githubusercontent.com/tmwh/gremlet/v0.0.2/deploy/install.sh | sh -s -- --version v0.0.2
```

It finds `.env`, keeps every secret in it, replaces only the image, pulls, and restarts. The server applies the new version's database migrations when it starts, and the work stored in the database carries on. Take a backup of the database and the object volume first. Every migration is reversible within one minor version, but no command reverts them yet, so to go back to the previous version restore the backup. The platform accepts workers one minor version behind (architecture section 4.3): upgrade the platform first, then the workers.

## 4. Install a worker (the CLI)

On each machine that should run work:

```sh
curl -fsSL https://raw.githubusercontent.com/tmwh/gremlet/v0.0.1/deploy/install.sh | sh -s -- cli
gremlet worker pair
```

`cli` picks the archive for the machine (Linux x86-64 or arm64, GNU libc 2.39 or newer, otherwise the static musl build; macOS Apple Silicon or Intel), checks it against the signed `SHA256SUMS`, and puts `gremlet` in `~/.local/bin` (`--dir` changes it). `gremlet worker pair` prints a code that you approve in the web app.

The worker's key is tied to the instance you paired with. If `worker.json` in the state directory is changed to name another address or instance, `gremlet worker run` refuses to start; put the file back, or run `gremlet worker forget` and pair again, which is also what moving the instance to a new address needs — pair every worker again rather than editing `worker.json`: a platform that moves to a new address refuses every worker paired with the old one until the worker is paired again. A worker paired with an earlier version ties its key the first time this version starts it.

On a personal computer, agents run as your own user. Two things such a run can still do, unless it runs in a container: on Linux, where the key is a file of your user (`worker.key`, mode 0600), it can read the key and act as this worker; and on any system it can stop or pause the worker through its control socket. On macOS the key is in the Keychain, and only the running worker signs with it.

## 5. Install the desktop app (macOS)

The desktop app embeds the worker. The first builds are unsigned, so macOS blocks them until you take one step.

1. Download `Gremlet-aarch64-unsigned.app.zip` and `SHA256SUMS` from the release, check the file (`shasum -a 256 -c` on its line of `SHA256SUMS`), unzip it, and move `Gremlet.app` to `/Applications`.
2. Clear the quarantine mark macOS put on the download:

   ```sh
   xattr -dr com.apple.quarantine /Applications/Gremlet.app
   ```

3. Open Gremlet, enter your instance's address, and sign in. "This computer" in the app pairs the Mac as your personal worker.

The app is built for Apple Silicon; there is no Intel build yet.

## 6. Connect GitHub (optional)

Skip this unless teams will clone and push through GitHub. It needs the address people open the instance at, set on the server:

1. In `~/gremlet/.env` add `GREMLET_PUBLIC_URL=https://gremlet.example.com` (your address, with `https://` when you set up TLS in step 2). The compose file passes it to the server.
2. Run `docker compose up --detach` in `~/gremlet` to restart the server.
3. Sign in as an administrator and open Settings → GitHub to create the App and install it. Install it as the GitHub account itself or as an owner of the GitHub organization, and finish in the same browser you started from, still signed in to Gremlet: the installation is connected only then. What the App may do, and what to do with an App created before it asked to read organization members, is in [GitHub App](../../deploy/README.md#github-app).

Leave `GREMLET_GITHUB_URL` and `GREMLET_GITHUB_API_URL` unset for github.com. For GitHub Enterprise Server set both in `.env`, to its web address and its API (usually `https://<host>/api/v3`); the server refuses to start when only one is set. What each setting does is in [GitHub App](../../deploy/README.md#github-app).

## Where things are

| What | Where |
| - | - |
| Settings, secrets | `~/gremlet/.env` (private, mode 0600) |
| Compose file | `~/gremlet/compose.yaml` |
| Database, objects | the Docker volumes `gremlet_pgdata` and `gremlet_objects` |
| Logs | `docker compose logs server` in the install directory |

For another way to run the same image, see [Railway](railway.md); for every setting the server reads, [deploy/README.md](../../deploy/README.md#settings).
