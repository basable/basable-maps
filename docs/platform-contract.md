# The platform contract

What the basable platform does with this repository, and the rules every
file under `k8s/`, `.basable/` and `.github/workflows/` must keep. The
platform's own statement of them is `get_system_prompt` for the project.

- **The platform deploys the `rendered-manifests` artifact the workflow
  uploads, and nothing else.** It never reads `k8s/` from the repository.
  A push to `dev` deploys the preview environment, a push to `main` the
  live one. The deployment waits on the newest workflow run for the commit,
  so the repository ships exactly ONE workflow file.
- **A docs-only push deploys nothing.** The workflow ignores `docs/**` and
  the platform creates no deployment for a push whose every changed path is
  under `docs/`; that is how plan commits stay free.
- **A nanoservice application and a publisher, in one environment.** The
  API is one Deployment (`k8s/app/`) over one CNPG Postgres
  (`k8s/postgres/`), with its migrations as a Job (`k8s/dbmate/`), a
  Service and an HTTPRoute for `/api/`. The publishing tool stays what it
  was: a Job on every deploy (`k8s/job.yaml`) and a nightly CronJob
  (`k8s/cronjob.yaml`) that publishes once a month. The tiles are still served by the bucket and by no
  process; the API draws images from them. No login.
- **The route sends `/api/...` to the app with the prefix on it**, and a
  Connect router knows a procedure by its bare path. The app therefore
  answers its Connect services under `/api/` and at the root
  (`api/src/lib.rs`, `connect_routes`), and the picture by its address at
  `/api/static.png`. Run as the scaffold renders it, every Connect call
  through the route would be "method not found": seen on a laptop on
  2026-12-25, not yet on a deployment, and worth the platform's own look.
- **The app reads the buckets' key whole** (`envFrom: object-storage`):
  `render` reads the tiles from the public bucket, `print` writes each
  print's PNG under `prints/` there and reports it at
  `$S3_PUBLIC_URL/prints/<id>.png`. The image carries the renderer's font
  faces and icons at `/render-assets`. The root filesystem is read-only,
  with a small `emptyDir` at `/tmp`.
- **A virtual-cluster environment** at the platform's smallest size (2
  vCPU, 4 Gi, 10 Gi, 30 pods) with `objectStorage: {}` in both
  environments: the platform creates that environment's two S3-compatible
  buckets, a private and a public one, and writes their key into the
  `object-storage` Secret in the `default` namespace (`AWS_ACCESS_KEY_ID`,
  `AWS_SECRET_ACCESS_KEY`, `AWS_ENDPOINT_URL_S3`, `AWS_REGION`,
  `AWS_DEFAULT_REGION`, `S3_BUCKET` for the private bucket,
  `S3_PUBLIC_BUCKET`, and the browser-facing `S3_PUBLIC_URL` and
  `S3_PRIVATE_URL`), read with `envFrom`. Never declared in `k8s/`, never
  asked of the user. Path-style addressing, which `object_store`'s S3
  client does by default. The deploy that first declares storage waits
  until the key is in the cluster, so wave 0 is early enough for the Job.
  Files and blobs go to the buckets, never on a pod's filesystem or in a
  PVC. The block's removal deletes the buckets only when they are empty or
  an earlier deploy carried `forceDestroy: true`.
- **Images are pinned by digest.** Three images, each a literal path with
  no tag under `k8s/`: the app's in `k8s/app/deployment.yaml`
  (`registry.basable.com/<project>/basable-maps`), the migrations' in
  `k8s/dbmate/job.yaml` (`...-dbmate`), the publishing tool's in
  `k8s/job.yaml` and `k8s/cronjob.yaml` (`...-tool`). The workflow's Render
  step pins each to the digest of the image the run pushed, matched by
  NAME. Never `:latest` under `k8s/`; the lint step refuses it. `<project>`
  is the project's three-word name, `abandon-above-tray` since the project
  was created on 2026-12-26 (README.md, "Before the first publish").
- **Apply waves.** `basable.com/apply-wave` (an integer in quotes, lower
  first, negative allowed) gates a wave on the previous wave's Deployments
  and StatefulSets being ready, its Jobs completed, and any custom resource
  that reports a `Ready` condition (a CNPG `Cluster`) being Ready; a failed
  Job fails the deployment. This tree: the network rules, the CNPG operator
  and the Cluster (-2); the migrations and the publish Job, with the
  CronJob's own object (0); the app, its Service and the HTTPRoute (1). The
  publish Job shares the migrations' wave on purpose: what the app reads,
  the schema and the bucket's files, is in place before the app rolls. The
  app's rollout waits for both Jobs, so on preview it waits for the cut of
  the Netherlands whenever the tool's image changed; on live the deploy Job
  does nothing, since a publish there is hours.
- **The site is the `static` artifact**, not a workload: `bazel build
  //site:dist`, uploaded with `index.html` at its root beside the rendered
  manifests, served at `/` on the environment's hostnames from the public
  bucket under `site/<commit>/`, the only prefix the platform prunes (it
  keeps the current commit's site and the one before it). It switches the
  moment the upload lands, before the manifests are applied, and while a
  preview sleeps. A directory's path answers that directory's `index.html`;
  a path that names no file answers the root `index.html`. The platform
  sets the security headers. Limits: 16 MiB zipped, 64 MiB and 5,000 files
  unpacked; the site is about 3 MiB (MapLibre, the wasm, the page). The
  fonts, icons, looks and the regions archive are not in it: the Job
  uploads them beside the tiles, so one address serves everything a map
  needs. The HTTPRoute never claims `/`: a rule for it would take the site
  away from the bucket.
- **The bucket's own contents are the tool's and the API's.** Nothing
  writes to a `site/` folder of the bucket but the platform; the tool
  writes `tiles/`, `fonts/`, `icons/`, `looks/` and `regions/` in the
  public bucket and `mirror/` in the private one, and under `regions/` it
  deletes only archives (`*.pmtiles`) that neither version of
  `regions/current.json` names; the `print` nanoservice writes each
  print's PNG under `prints/` in the public bucket and deletes it when the
  print expires. The `render` nanoservice only reads. No ACL on any upload (the
  bucket decides what is public); no change to the buckets' policy, CORS or
  versioning (the platform owns them). Every object in the public bucket
  is at `$S3_PUBLIC_URL/<key>`, and live's also at
  `https://tiles.maps.basable.com/<key>` once that name is attached to its
  bucket (README.md, step 5). Every public bucket answers a page on any
  origin for reads, with `Range` admitted and `ETag`, `Content-Range`,
  `Accept-Ranges` and `Content-Length` exposed, which is what a browser's
  range read of a cell needs; the private bucket answers presigned requests
  only.
- **A Secret read through `secretKeyRef` must exist when the pod starts**:
  `CreateContainerConfigError` is terminal for the health gate. The wave
  layout guarantees it (the Cluster is Ready before wave 0, and CNPG writes
  `app-postgres-app` during bootstrap).
- **`TENANT_DOMAIN_PLACEHOLDER`** is replaced by the platform with the
  environment's hostname: the HTTPRoute's hostname (its parent is
  `basable-gateway/tenant-gateway`, section `https`), the app's
  `PUBLIC_BASE_URL`, and the tool's `PUBLIC_HOSTNAME`, by which it tells a
  preview from live.
- **Pod security is `restricted`**: non-root numeric user (65532, the
  distroless `nonroot`), no privilege escalation, all capabilities dropped,
  `RuntimeDefault` seccomp, as every manifest here does. The Job and the
  CronJob also run on a read-only root filesystem with an `emptyDir` of
  2 GiB at `/tmp`, one pod at a time (`concurrencyPolicy: Forbid`). PVCs
  omit `storageClassName` (the one exception: `docs/operations.md`,
  Database); Services are ClusterIP.
- **Pods reach each other only where a NetworkPolicy allows it**, also
  inside one namespace: `k8s/network.yaml` (wave -2) has a policy per
  workload for every connection the rendered pods make, the caller's egress
  and the answerer's ingress. A pod you add, or a new connection, gets its
  rules there on both sides. Open without a policy: visitors through the
  HTTPRoute, DNS, the cluster's API, traces and metrics, the internet on
  443, and the CloudNativePG operator to the database. A peer is a
  `podSelector` or `namespaceSelector` of this environment; an `ipBlock` or
  a rule without a peer is refused and fails the deployment. The publish
  Job and the CronJob have no policy: they talk to no other pod, only to
  the buckets and the builds host on 443.
- **A Job's plain name** makes a changed image re-run it: the platform
  replaces an immutable Job. A failed Job fails the deployment, so the
  deploy Job does nothing on live, where a publish is hours.
- **The build is Bazel, the images rules_oci**: the workflow keeps the
  platform's template except the build-and-push step, which is
  `bazel run --config=ci //:push -- --tag <sha>` plus the digest of each
  image read from its `index.json` (`bazel-bin/app/app_image`,
  `bazel-bin/db/app/dbmate_image`, `bazel-bin/tool/tool_image`). Never a
  Dockerfile. `docs/ci.md` has the workflow's reasons.
- **Logging** is stdout, one line per event, which the platform collects.
- **`.basable/verify.sh`** is what the platform's verify build runs: it
  must leave the tree built and tested and regenerate the lockfiles, which
  are committed.

## The budget

Sizing is `.basable/config.yaml`, per environment, at the free-tier
maximum for the organisation's first month; above it, a payment method is
required. The environment's namespace quota counts every pod that is not
finished, beside the vCluster control plane, which has an allowance of its
own. For the project's pods it allows:

| | Allowed | What counts |
|---|---|---|
| CPU requests | 2000m | the sum of `requests.cpu` |
| CPU limits | 3000m | the sum of `limits.cpu`: the environment's CPU times 1.5 as burst |
| Memory | 4096Mi | the sum of `limits.memory`; memory does not burst, so request equals limit |
| Storage | 10Gi | volume claims; an `emptyDir` is not one |
| Pods | 30 | |

What each pod asks for:

| Pod | When | CPU request | CPU limit | Memory |
|---|---|---|---|---|
| CNPG operator (`k8s/cnpg/`, the release's own numbers) | always | 100m | 100m | 200Mi (requests 100Mi) |
| Postgres, 1 instance (`k8s/postgres/cluster.yaml`) | always | 250m | 500m | 512Mi |
| app, 1 replica (`k8s/app/deployment.yaml`) | always | 300m | 1000m | 1536Mi |
| app, the rolling update's surge pod | wave 1 of a deploy | 300m | 1000m | 1536Mi |
| dbmate Job (`k8s/dbmate/job.yaml`) | wave 0 of a deploy | 50m | 250m | 64Mi |
| publish Job (`k8s/job.yaml`) | wave 0 of a deploy | 500m | 1000m | 1024Mi |
| publish-monthly (`k8s/cronjob.yaml`) | every night at 03:00 UTC, for a minute; when it publishes (once a month), minutes on preview and hours on live | 500m | 1000m | 1024Mi |

What runs together:

| State | CPU requests | CPU limits | Memory | Fits |
|---|---|---|---|---|
| Steady: operator, Postgres, app | 650m | 1600m | 2248Mi | yes |
| A deploy's wave 0: steady, dbmate, publish | 1200m | 2850m | 3336Mi | yes |
| A deploy's wave 1: steady, the surge pod | 950m | 2600m | 3784Mi | yes |
| The monthly publish: steady, publish-monthly | 1150m | 2600m | 3272Mi | yes |
| A deploy's wave 0 during the monthly publish | 1700m | 3850m | 4360Mi | no: 850m and 264Mi over |
| A deploy's wave 1 during the monthly publish | 1450m | 3600m | 4808Mi | no: 600m and 712Mi over |

Storage is Postgres' 5Gi claim of the 10Gi. Pods are three when nothing is
happening and seven at most.

What this sizing gave up, and what to do when the environment grows:

- **One app replica, not the scaffold's two.** Two pods of 1536Mi leave no
  room for a publishing Job. A rolling update keeps the old pod until the
  new one is ready (`maxSurge: 1`, `maxUnavailable: 0`), so a deploy does
  not interrupt the API; a crashed pod does, until it restarts.
- **Postgres at a 500m CPU limit, not the scaffold's 1000m.** With 1000m a
  deploy's wave 0 would stand at 3350m. The database holds the prints' rows
  and the frameworks' own tables.
- **A deploy does not fit while the monthly publish runs.** The two
  publishing pods alone take 2000m of the 3000m and 2048Mi of the 4096Mi.
  The quota refuses the pod that would cross it: the deploy's publish Job
  gets no pod until the monthly run ends, and the deploy fails if that Job's
  two-hour deadline passes first. On preview the monthly run is minutes. On
  live it is hours, from 03:00 UTC on the first night the builds host has
  a build of a new month (the 2nd, as a rule), and again on the nights
  after it if it failed: promote before it or after it. The other nights
  the pod is there for a minute. This is how the quota is expected to behave, not
  something a deploy has shown yet.
- Raising the environment to 3000m and 6Gi in `.basable/config.yaml` fits
  every state above, a deploy during the monthly publish included (4500m
  of CPU limits and 6144Mi allowed). A second app replica asks for 4850m
  of CPU limits and 6344Mi in its worst state, so 4000m and 8Gi.
