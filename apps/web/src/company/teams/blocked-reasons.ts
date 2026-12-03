import type { components } from "@gremlet/api-client";
import { msg } from "@lingui/core/macro";

type Schemas = components["schemas"];

// The scheduler's words for why a run would not start, in one place so that the queue and the
// team header cannot describe the same reason in two different ways.
export const blockedLabels = {
  no_worker: msg`No eligible worker`,
  worker_offline: msg`Worker offline`,
  account_missing: msg`No eligible account`,
  account_limited: msg`Account limit reached`,
  capacity: msg`No worker capacity`,
  disk_pressure: msg`Worker is short on disk space`,
  workspace_limit: msg`Workspace limit reached`,
  checkout_busy: msg`Waiting for the shared checkout`,
  checkout_dirty: msg`Checkout has uncommitted changes`,
  checkout_unfinished: msg`Checkout has an unfinished git operation`,
  harness_missing: msg`No worker offers the team's harness`,
  host_runtime_shared: msg`Shared worker without containers · pair a personal worker`,
  container_runtime_missing: msg`No shared worker runs containers · pair a personal worker`,
  container_login_unsupported: msg`oh-my-pi needs an organization key in a container`,
  provider_key_missing: msg`The lead model’s provider needs an organization key`,
  provider_login_only: msg`The lead model’s provider works only with a worker’s login`,
  login_provider_mismatch: msg`A model’s provider is not the worker’s oh-my-pi login`,
  backoff: msg`Trying again after a failed start`,
  model_denied: msg`The model the run would use is one the organization denies`,
} satisfies Record<Schemas["RunBlockedReason"], ReturnType<typeof msg>>;
