# The platform contract

What the basable platform does with this repository, and the rules every
file under `k8s/`, `.basable/` and `.github/workflows/` must keep. The
platform's own statement of them is `get_system_prompt` for the project.

- **The platform deploys the `rendered-manifests` artifact the workflow
  uploads, and nothing else.** A push to `dev` deploys the preview
  environment, a push to `main` the live one. The repository ships exactly
  one workflow file; docs-only pushes start no run.
- **Not a nanoservice application.** No database, no API, no login: no
  Deployment, Service or HTTPRoute at all. What runs is a Job and a
  CronJob on the tool's image; what serves is the bucket.
- **A virtual-cluster environment, not a static one**, at the platform's
  smallest size (2 vCPU, 4 Gi, 10 Gi, 30 pods) with `objectStorage: {}` in
  both environments, because publishing writes to the bucket and only a
  cluster holds the bucket's key: the `object-storage` Secret in the
  `default` namespace (`AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY`,
  `AWS_ENDPOINT_URL_S3`, `AWS_REGION`, `S3_BUCKET`, `S3_PUBLIC_BUCKET`,
  `S3_PUBLIC_URL`, `S3_PRIVATE_URL`), read with `envFrom`. Never declared in
  `k8s/`, never asked of the user. Path-style addressing, which
  `object_store`'s S3 client does by default. The deploy that first declares
  storage waits until the key is in the cluster, so wave 0 is early enough
  for the Job.
- **The site is the `static` artifact**: `bazel build //site:dist`, uploaded
  with `index.html` at its root, served at `/` on the environment's
  hostnames from the public bucket under `site/<commit>/`, the only prefix
  the platform prunes. Limits: 16 MiB zipped, 64 MiB and 5,000 files
  unpacked; the site is about 3 MiB (MapLibre, the wasm, the page). The
  fonts, icons, looks and the regions archive are not in it: the Job
  uploads them beside the tiles, so one address serves everything a map
  needs.
- **The bucket's own contents are the tool's.** Nothing writes to a
  `site/` folder of the bucket but the platform; the tool writes `tiles/`,
  `fonts/`, `icons/`, `looks/` and `regions/` in the public bucket and
  `mirror/` in the private one. Under `regions/` it deletes only archives
  (`*.pmtiles`) that neither version of `regions/current.json` names. No
  ACL on any upload (the bucket decides what is public); no
  change to the buckets' policy, CORS or versioning (the platform owns
  them). Every public bucket answers a page on any origin for reads, with
  `Range` admitted and `ETag`, `Content-Range`, `Accept-Ranges` and
  `Content-Length` exposed, which is what a browser's range read of a cell
  needs; the private bucket answers presigned requests only.
- **Images are pinned by digest.** `k8s/job.yaml` and `k8s/cronjob.yaml`
  keep the literal image path with no tag; the workflow's Render step pins
  the digest of the image the run pushed, matched by name. Never `:latest`
  under `k8s/`; the lint step refuses it. The path is
  `registry.basable.com/<project>/basable-maps`, where `<project>` is the
  project's three-word name, a placeholder until the project exists.
- **The build is Bazel, the image rules_oci**: the workflow keeps the
  platform's template except the build-and-push step, which is
  `bazel run --config=ci //:push -- --tag <sha>` plus the digest read from
  `bazel-bin/tool/tool_image/index.json`. Never a Dockerfile.
- **Pod security is `restricted`**: non-root numeric user (65532, the
  distroless `nonroot`), no privilege escalation, all capabilities dropped,
  `RuntimeDefault` seccomp, a read-only root filesystem with an `emptyDir`
  of 2 GiB at `/tmp`. Memory request equals limit (1 Gi); CPU may burst
  (500m to 1000m). One pod at a time (`concurrencyPolicy: Forbid`).
- **`TENANT_DOMAIN_PLACEHOLDER`** is replaced by the platform with the
  environment's hostname; the tool reads it as `PUBLIC_HOSTNAME` to tell a
  preview from live.
- **A Job's plain name** makes a changed image re-run it: the platform
  replaces an immutable Job. A failed Job fails the deployment, so the
  deploy Job does nothing on live, where a publish is hours.
- **Logging** is stdout, one line per event, which the platform collects.
- **`.basable/verify.sh`** is what the platform's verify build runs: it
  must leave the tree built and tested and regenerate the lockfiles, which
  are committed.
