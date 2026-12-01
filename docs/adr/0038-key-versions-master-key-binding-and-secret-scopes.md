# ADR-0038: Data key versions, the master key binding, and secret scopes

- Status: Proposed (WP-04)
- Date: 2026-12-01
- Architecture: sections 8.7 and 10.5. Builds on ADR-0020 and ADR-0025.

## Context

ADR-0020 decided envelope encryption: an operator-held master key wraps one data key per organization, which encrypts secret values and derives per-object keys. Building it (WP-04) needed answers it left open: where key versions live and how rotation keeps old ciphertexts readable, what a stored object looks like, how the server knows it was given the right master key, what a development install does without one, who may manage the secrets of each scope (SEC-1), which names a secret may have, and how a run receives the values without any operation returning them.

## Decision

1. **Key versions are rows.** `organization_key` holds every version of an organization's data key, wrapped under the master key, from version 1; it is insert-only. The newest version seals; every version opens. Version 0 means an object stored as plaintext before encryption. Rotation inserts the next version and re-seals the organization's secrets under it in the same transaction. Objects are immutable (conditional create, ADR-0025), so they keep the version they were written with. This replaces the single `organization.wrapped_data_key` column the architecture first named.
2. **Keys are derived, never reused.** HKDF-SHA256 derives a wrapping key and a public key id from the master key, and a secret-value key and a per-object key (over the object's SHA-256) from each data key. The cipher is XChaCha20-Poly1305 with a random 24-byte nonce, from the RustCrypto crates (`chacha20poly1305`, `hkdf`, `sha2`, `zeroize`). Associated data is length-prefixed: a label for the kind of ciphertext, the organization, the item (a secret's id, scope, scope id, and name; an object's hash), and the key version.
3. **A sealed object is self-describing.** `GRE1`, the key version as four big-endian bytes, the nonce, then the ciphertext and tag. The blob index's `key_version` must equal the header's, so a plaintext object is never mistaken for a sealed one or the reverse.
4. **The database is bound to one master key.** The master key comes from `GREMLET_MASTER_KEY` (32 bytes in base64) or the file `GREMLET_MASTER_KEY_FILE` names. A missing, unreadable, or malformed key stops the server with exit code 2 and a message that never repeats the key. The first start records the key's id in the instance table `master_key_check`; a start with another key stops with a clear error. Each wrapped data key also records the id of the key that wrapped it.
5. **A development install has no fallback.** Without a key, the server refuses to start, in development as in production. The development tools supply their own (the acceptance suite a fixed test key, Compose the key in `.env`).
6. **Who manages each scope.** Owners and admins set and delete organization and project secrets. A member manages only their own member secrets, and no one else sees their names. Any member who can see an issue manages its secrets. Names and metadata of organization, project, and issue secrets are listed to everyone who can see the scope. The registry has exactly three secret operations, `secret.set`, `secret.list`, and `secret.delete`, and none returns a value.
7. **Names and values.** A name is an environment variable name, up to 128 characters; `PATH`, `HOME`, and names starting with `GREMLET_` belong to the worker. A value is 1 byte to 64 KiB of text without NUL characters. A value of the wrong JSON type is refused without being echoed.
8. **Values leave only on the assignment path.** `resolve_for_attempt` in `gremlet-ops` is crate-private and outside the registry. Given an issue, it takes the issue's project and responsible member, returns one value per name with the issue's over the member's over the project's over the organization's (SEC-1), and marks each secret used. The run-assignment code calls it in the transaction that sends the `Assign` frame, so values are never written into the command outbox.

## Alternatives considered

- **One wrapped key column on the organization with a version number.** Rotation would overwrite the key that older objects need, forcing every object to be re-encrypted before the old key can go.
- **A key generated on first start when none is configured.** Convenient, but on a host with an ephemeral disk (a container platform without a volume) the next deploy loses the key and everything under it, silently. A configuration error at start is the safer failure.
- **A plaintext development mode.** It would make the production path the less tested one, and a configuration mistake would downgrade an installation without anyone noticing.
- **One `scope_id` column for every scope.** It cannot carry foreign keys, so a secret could name another organization's project or outlive a deleted issue.
- **A registry operation that resolves a run's secrets.** Every registry operation is reachable from the API and the MCP surfaces; a crate-private function is not.

## Consequences

- Losing the master key loses every secret and stored object; deploy/README.md says so next to backups.
- Rotating the master key is not built in M1. The recorded key ids make it a re-wrap over `organization_key` plus an update of `master_key_check`, without touching any ciphertext.
- Objects under an old key version stay readable indefinitely; lazy re-encryption arrives with the stores that need it.
- The change feed publishes an organization, project, or issue secret's name and metadata to the organization's audience. A member secret's change carries that member's own audience (`member:<member id>`), which the organization's stream leaves out, so no other member sees its name; the same audience carries a member's harness accounts (section 10.4). Until the feed serves per-member streams, these events reach no client.
