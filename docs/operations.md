# Operations

## Secrets

- **Database**: CNPG mints the `app-postgres-app` Secret (`username`,
  `password`, `uri`) when it bootstraps the cluster; the migration Job and
  the app read `uri`. Nobody generates a password; rotation is CNPG's.
- **User-supplied secrets** (a provider's API key, a webhook's
  verification secret, anything under `externalSystems`): each lives in the
  `app-secrets` Secret in the `default` namespace of each environment's
  cluster, and the app reads it with its own non-optional `secretKeyRef` in
  `k8s/app/deployment.yaml` (never `envFrom`); the deploy waits at its
  secrets step until the key exists, so a missing one is never silent. The
  reference is added by whoever fills the code that reads the secret (the
  provider in `provider.rs`, a webhook's `verify`), who names the key in the
  chat so the user can add it. The user adds the value in the editor (the
  environment's Secrets action, or Add secrets on a deploy waiting at its
  secrets step); preview and live hold separate values, and the platform
  stores none of them. Never put a value in the repository, a manifest or a
  workflow.
- **Webhooks**: a declared webhook is a raw route under `/api/webhooks/`
  whose `verify` refuses every delivery until the provider's own scheme is
  implemented there (a signature, a token, a certificate, an API lookup);
  the scaffold assumes nothing about it.

## Database

One CNPG cluster, 1 instance(s), 5Gi. The PVC is the only
copy until the cluster backs up to the environment's private bucket: declare
`objectStorage` for the environment in `.basable/config.yaml`, then add a
`backup.barmanObjectStore` (destination
`s3://OBJECT_STORAGE_BUCKET_PLACEHOLDER/cnpg/<cluster>`, endpoint
`OBJECT_STORAGE_ENDPOINT_PLACEHOLDER`, both filled in by the deploy per
environment; credentials from the `object-storage` Secret; a
`retentionPolicy`) and a `ScheduledBackup` to `k8s/postgres/cluster.yaml`.
Base backups and the WAL archive then go to the bucket.

HA is several instances on as many servers, within a paid quota: in
`k8s/postgres/cluster.yaml`, `instances: 3` with
`affinity.podAntiAffinityType: required` (CNPG's default only prefers separate
servers, and instances sharing one fail with it) and, with backups on,
`storage.storageClass: single-replica`: the instances are each other's copies,
so each volume is stored once. Keep the default class, by naming none, for a
single instance.

With `single-replica`, a server lost for good takes its instance's only copy
with it, and CNPG waits for that volume rather than replace it. While the
primary is Ready on another server,
`kubectl cnpg destroy <cluster> <instance>` (CNPG's kubectl plugin) removes
the lost instance with its volumes and CNPG copies a new one from the primary.
Never run it on the primary.

Preview sleep stops the pods; the PVC and the CNPG Secrets survive.

## Logs and health

JSON logs to stdout (`kubectl logs`). `/readyz` is false until every pool
answers and the migration ledger holds every embedded version; `/healthz` is
liveness. `/metrics` exposes the effect counters
(`externaleffect_attempts_total{operation,verdict}` and friends).
