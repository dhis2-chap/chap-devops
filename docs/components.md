# Components

A **component** is a piece a deployment is made of: a service, or a small group
of services, that `chap-devops sync` renders one compose file for. chap-core is a
component like the others and is on unless you turn it off; the rest are opt-in.

| Component | What it is | On by default |
| --- | --- | --- |
| `chap-core` | Chap itself: chap-core, its worker, Valkey and PostgreSQL, plus the model overlays on top. | yes |
| `ogs` | [Open Geo Service](https://github.com/dhis2/open-geo-service), beside chap-core, reachable inside the deployment at `http://ogs:9000`. | no |
| `s3` | [RustFS](https://github.com/rustfs/rustfs), an S3-compatible object store for OGS to keep its objects in. | no |
| `dhis2` | A demo or development [DHIS2](https://dhis2.org) and its own PostgreSQL, for a deployment that wants one beside Chap. See [DHIS2](./dhis2.md). | no |

```sh
chap-devops components list
```

```text
COMPONENT  STATE    REACH                  WHAT IT IS
chap-core  enabled  http://localhost:8700  Chap itself: chap-core, its worker, Valkey and PostgreSQL
ogs        enabled  http://localhost:8790  Open Geo Service: climate data, reachable at http://ogs:9000
s3         off      -                      RustFS, an S3-compatible object store OGS will keep objects in
dhis2      enabled  http://localhost:8780  DHIS2 and its own database, for a deployment that wants one
```

## Turning one on and off

At creation time:

```sh
chap-devops init mychap --with ogs          # chap-core and OGS
chap-devops init mychap --with ogs,s3       # both, plus the object store
chap-devops init mychap --with ogs,s3 --ogs-port 9010 --s3-port 9002
chap-devops init mychap --with ogs --ogs-port none --ogs-read-only
chap-devops init mychap --with dhis2 --dhis2-port 18080 --dhis2-seed none
chap-devops init mychap --with dhis2 --dhis2-tag 2.41   # another DHIS2 version
chap-devops init mychap --with dhis2 --dhis2-image dhis2/core-dev --dhis2-tag master   # the next, unreleased
```

`--ogs-port`, `--s3-port` and `--dhis2-port` take a port number or `none`,
`--ogs-read-only` starts the instance refusing every write over HTTP, and
`--dhis2-seed` says what the DHIS2 database is restored from the first time it is
created. Each one needs its component: a setting for something `--with` did not
ask for is refused rather than quietly dropped. There is no `--ogs-read-write` to
match,
so a `--force` over a directory whose `ogs/geoservice.yaml` already says
`authentication: {enabled: true}` has no init-side way back - `chap-devops components enable ogs
--read-write` is the route, and the file is the operator's either way. `init`
records the read mode that the file has. If the file does not take
`--ogs-read-only` or an `--ogs-*` value, `init` warns and names what to edit. See
[Read-only instances](#read-only-instances).

Afterwards, in the deployment directory:

```sh
chap-devops components enable ogs           # publishes it on 8790
chap-devops components enable ogs --port 9010
chap-devops components enable ogs --port none  # no host port; see below
chap-devops components enable s3            # internal only
chap-devops components enable dhis2         # publishes it on 8780
chap-devops components enable dhis2 --tag 2.43   # and picks its version
chap-devops components disable ogs
chap-devops components disable ogs --purge  # and its data
```

Both commands edit `.chap-devops/components.yaml` and then run `chap-devops sync`, so the
compose files on disk always match. `chap-devops up` applies them. `disable` also
stops and removes the containers of the component it is taking away, while
compose still has the definition to name them by, and says so in a line of
its output - so the host port it published is free straight away.

Enabling a component that is already on is how its settings change: `--port`
moves the host port it publishes, `--port none` takes it away, and nothing else
is touched. `--port none` reads the same on every component that takes a port, so
there is one flag to remember rather than a verb per component. `dhis2` has two
settings that are not `--port`: the seed and the image. `--tag` and `--image`
change the image (see
[Changing the DHIS2 version](./dhis2.md#changing-the-dhis2-version)). `--seed SPEC`
changes the seed (`default`, `none`, a URL or a path); it applies only to a
new `dhis2_db` (see [The seed](./dhis2.md#the-seed)).

### What `enable` tells you

Every run says what it did and what to do next. A problem comes as a
`warning:` line on stderr. With `-v`, the files it wrote and the background
come as `hint:` lines (see [Levels](./status.md#levels)). Turning OGS on for
the first time is the noisiest of them:

```text
$ chap-devops -v components enable ogs
enabled ogs on http://localhost:8790
warning: port 8790 is already in use on this machine (needed by ogs); free it, or run `chap-devops components enable ogs --port 8791`
hint: wrote ogs/geoservice.yaml; it is yours to edit, and chap-devops changes only its `authentication`, `storage` and `plugins_dir` keys
hint: OGS keeps its datasets in its data folder; `chap-devops components enable s3` keeps them in an S3 bucket instead
hint: the OGS data source variables are now in `.env`, commented out: ERA5-Land daily needs CDS_API_KEY, ERA5-Land monthly needs EDH_API_KEY, and WorldPop and CHIRPS3 need none. `chap-devops auth show` reports which are set
hint: wrote compose.ogs.yml
hint: wrote .env
run `chap-devops up` to apply
```

Without `-v`, the same run prints the first line, the warning and the last
line.

The port line is the same probe `chap-devops init` makes, and a warning for the same
reason: nothing is being started here, the listener is often something you are
about to stop, and `chap-devops up` is where a taken port becomes a refusal. A port
one of this deployment's own running services already publishes is not a
conflict. See [Component ports](./ports.md#component-ports).

The data source line appears on the run that appends the credential block to
`.env`, because until then the only sign of it was `written .env` and which
dataset needs which key is the one thing the variable names do not say. See
[Data source credentials](#data-source-credentials).

The other two are the soft dependency between OGS and the store, in both
directions. Enabling `s3` on a deployment with no OGS says so, because nothing
else in a chap-devops deployment writes to it:

```text
hint: the object store is for OGS to keep its objects in, and this deployment has no OGS; `chap-devops components enable ogs` adds one, and nothing else here writes to the store
```

and turning `s3` on or off while OGS is on is a warning, because it changes where
OGS keeps its datasets ([The object store](#the-object-store)):

```text
warning: OGS keeps its datasets in its data folder again from its next start; the datasets in the bucket stay there, and `chap-devops components enable s3` uses them again
```

Neither is a refusal. A store with nothing to put in it and an OGS with no
store are both states an operator may well be passing through on purpose.

Turning `dhis2` on says three more things, because none of them is visible
from the compose file:

```text
$ chap-devops -v components enable dhis2
enabled dhis2 on http://localhost:8780
hint: wrote dhis2/dhis.conf; it is yours to edit, and chap-devops never rewrites it
hint: the first `chap-devops up` restores https://databases.dhis2.org/climate/laos/2.42/laos.sql.gz into `dhis2_db`, once, on the database it creates; after that only `chap-devops components disable dhis2 --purge` makes it happen again; the restore empties the data values that analytics cannot read as a number, and `chap-devops logs dhis2-db` lists them
hint: the first `chap-devops up` takes minutes before DHIS2 answers - it migrates its schema on the way up - and `chap-devops logs dhis2` is where that shows
the Modeling App reaches chap-core through a DHIS2 route; once DHIS2 answers, `chap-devops dhis2 connect` sets it, generates analytics and installs the apps
hint: wrote compose.dhis2.yml
hint: wrote .env
run `chap-devops up` to apply
```

The first is the restore happening **once**, on a data directory PostgreSQL has
just created, which is the half that decides whether changing the seed later does
anything. The second is the first start taking minutes rather than seconds, which
is the half that decides whether the first `chap-devops status` reads as a broken
deployment. The third comes only on a deployment with chap-core: the Modeling App
needs a DHIS2 route to chap-core, and `chap-devops dhis2 connect` adds it (see
[Connecting the Modeling App to Chap](./dhis2.md#connecting-the-modeling-app-to-chap)).
See [DHIS2](./dhis2.md).

### The data volume

`disable` keeps the component's data, exactly as it keeps a disabled model's,
and names the volume it kept:

```text
$ chap-devops -v components disable ogs
disabled ogs
kept volume mychap-1ab2c3_ogs_data; remove it with `chap-devops components disable ogs --purge` or `docker volume rm mychap-1ab2c3_ogs_data`
hint: the ogs/ directory is left alone; it is yours
hint: removed compose.ogs.yml
hint: `chap-devops status` shows what runs now
```

`ogs` keeps `ogs_data`, `s3` keeps `s3_data`, and `dhis2` keeps `dhis2_home`,
`dhis2_db` and `dhis2_dump`, each prefixed with the compose project name. A
component is not limited to one volume, so every one it declares is named on a
line of its own - `dhis2_dump` included, which is a download cache rather than
data but is still a name someone would otherwise have to find by hand. Naming
them is the whole point: the compose file that declared the volume has just been
removed, so `chap-devops down --volumes` no longer reaches it. A volume docker does
not have - the component was never started - is not named, since nothing was
kept. `--purge` removes them
with the component, after the containers, and
reports `removed volume <name>` or `volume <name> not found` per volume, and a warning for
a volume that docker did not remove; `--json` carries
`purged` and `kept_volumes`. `--purge` works on a component that is already
off, so a volume that was forgotten can still be removed by name.

`chap-devops components disable chap-core --purge` is refused: chap-core's volumes -
the database and its own data - are declared by upstream's compose file, which
this CLI renders but does not author, so there is no one volume `--purge` could
mean. `chap-devops down --volumes` removes every volume of the deployment, and is the
honest way to ask for that.

`chap-devops doctor` reports a component volume whose component is off as a leftover;
see [Doctor](./doctor.md).

### Re-initialising with `--force`

`chap-devops init --force` over an existing deployment sets the component set from
the flags it is given, exactly as `--models` sets the model set: `--with` and
`--without` (or `--only`) are the whole answer, and a component the directory had but the new
run does not ask for is going. It is reset-from-flags, not a merge, so the way
to keep a component across a `--force` is to name it again.

Each one that goes gets its own warning before anything is written:

```text
warning: this directory had the ogs component and this run does not ask for it, so compose.ogs.yml is removed and its data volume is left behind; re-run with `--with ogs` to keep it
warning: this directory had the s3 component and this run does not ask for it, so compose.s3.yml is removed and its data volume is left behind; re-run with `--with s3` to keep it
```

So `chap-devops init . --force --with ogs` keeps OGS and drops the store, and
`chap-devops init . --force --with ogs,s3` keeps both. A component named in
`--without` is not warned about: you said so.

chap-core goes in the same way when `--only` does not name it. Then the line
names the `--only` list that keeps it. The chap-core image tag in `.env` and the
compose file of that release stay, and `chap-devops components enable chap-core`
uses them again. A chap-core elsewhere goes when the run does not repeat
`--chap-core-url`:

```text
warning: this directory had the chap-core component and this run does not ask for it, so compose.yml and compose.chap-devops.yml are removed and its data volumes are left behind; re-run with `--only ogs,chap-core` to keep it
warning: this directory used the chap-core at http://10.0.0.9:8000 and this run does not ask for it; re-run with `--chap-core-url http://10.0.0.9:8000` to keep it
```

What a dropped component loses is its compose file and its containers, which
are stopped and removed while the compose file that names them is still on disk
- a service whose definition has just been deleted cannot be stopped by name
afterwards, and one left running would hold its host port against a deployment
that no longer asks for it. What it keeps is its data volume, on the same terms
[`disable` keeps one](#the-data-volume): nothing declares it any more, so
`chap-devops down --volumes` no longer reaches it and `docker volume rm <name>` or
`chap-devops components disable <name> --purge` is what removes it. The `ogs/`
directory is yours and is never touched.

`.env` is kept as it always is, so the database password, the API token and any
OGS credentials survive a `--force` whatever happens to the components.

## The files

```text
mychap/
  .chap-devops/
    components.yaml      intent: which components are on, and their settings
  compose.ogs.yml        artifact: the ogs service and its data volume
  compose.s3.yml         artifact: the object store, its health check and the
                         one-shot that creates the bucket
  compose.dhis2.yml      artifact: DHIS2, its own PostgreSQL, two one-shots and
                         three volumes
  ogs/
    geoservice.yaml the OGS instance configuration - yours, written once
    plugins/             optional dataset plugins - yours, mounted if present
  dhis2/
    dhis.conf            the DHIS2 instance configuration - yours, written once,
                         and DHIS2 does not start without it
```

`.chap-devops/components.yaml` is intent, like `project.yaml` and `models.yaml`:

```yaml
chap-core:
  enabled: true
ogs:
  enabled: true
  port: 8790
  base_url: null
  read_only: false
  image_tag: main
s3:
  enabled: true
  port: null
dhis2:
  enabled: true
  port: 8780
  image_tag: '2.42'
  image: dhis2/core
  seed: default
  connected_at: null
```

Every field has a default, so a missing field, or a missing file, loads as
"chap-core on, nothing else".

Three keys in there are records rather than intent:

- `ogs.read_only` mirrors the `authentication` line of `ogs/geoservice.yaml`,
  because OGS reads that file and not this one.
- `dhis2.connected_at` notes when `chap-devops dhis2 connect` last finished. Its
  only job is to stop `chap-devops up` and `chap-devops status` asking for a connect
  that has already happened. It is not evidence:
  [`connected_at`, and what it is
  not](./dhis2.md#connected_at-and-what-it-is-not) names the command that does
  ask DHIS2.
- `dhis2.database` notes what the DHIS2 database was made from. `chap-devops up`
  writes it when it creates the database; see [The record of the
  seed](./dhis2.md#the-record-of-the-seed).

The component compose files sit in the `-f` list between `compose.chap-devops.yml`
and `compose.marketplace.yml`:

```sh
docker compose -f compose.yml -f compose.chap-devops.yml -f compose.ogs.yml \
  -f compose.s3.yml -f compose.dhis2.yml -f compose.marketplace.yml up -d
```

## Reaching a component from a browser

`chap-devops components list` says where each component answers. `chap-devops open NAME`
takes you there:

```sh
chap-devops open dhis2
chap-devops open ogs
chap-devops open chap-core
chap-devops open              # what is there to open, and at which address
```

```text
opening the DHIS2 user interface at http://localhost:18080
```

Before that line, chap-devops sends one request to that address, with a
three-second limit. Any HTTP answer counts, an error answer too. With `-v`, a hint gives the result:

```text
hint: dhis2 answered at that address; `chap-devops status` reports the rest of this deployment
```

A container that is up and not serving yet gives the warning `the dhis2
container is running and did not answer yet` instead.

The address is not always the component's origin, because the origin is not
always the useful page:

| Component | What `chap-devops open` opens | Why |
| --- | --- | --- |
| `chap-core` | `/docs` on the API port | The API answers JSON everywhere else; `/docs` is its interactive documentation, and the one page on that port a person reads. |
| `ogs` | the root of its host port | OGS serves a web interface there as well as its API. |
| `dhis2` | the root of its host port | That is the DHIS2 login page, and the whole of its UI hangs off it. |
| `s3` | nothing | The object store speaks the S3 API and serves no web interface; a browser aimed at it gets an XML error document. |

A chap-core or a DHIS2 that runs elsewhere is opened at its recorded URL: `/docs`
for chap-core, the root for DHIS2. chap-devops asks docker nothing about it, and
the list says `external`.

The address of this deployment's chap-core follows `CHAP_API_PORT` and `CHAP_ROOT_PATH` in `.env`, so a
deployment served under a path prefix opens `/master/docs` rather than `/docs`:
the prefix moves every route chap-core serves. See
[How the API port is set](./ports.md#how-the-api-port-is-set) and
[What `.env` holds](./concepts.md#what-env-holds). In a deployment with an API
token, the page opens without it, but its requests need it.
`chap-devops auth show --reveal` prints the token to paste into the page's Authorize
button; see [Authentication](./auth.md).

With no name it lists every component and what each one opens, which is both the
answer to "what is there" and a reminder of the addresses. A second table lists
each enabled model that publishes a host port:

```text
COMPONENT  OPENS                       WHAT IT IS
chap-core  http://localhost:8700/docs  chap-core's API documentation
ogs        http://localhost:8790       the OGS web interface
s3         -                           an S3 API; no web interface to open
dhis2      -                           not a component of this deployment

MODEL                           OPENS                       WHAT IT IS
chapkit_simple_multistep_model  http://localhost:5001/docs  the model's API documentation

3 of them can be opened: run `chap-devops open NAME`
```

### What it refuses, and what it only warns about

Three answers open nothing, and each names what is true instead:

```text
error: ogs is not a component of this deployment, so there is nothing to open; run `chap-devops components enable ogs` to add it
error: ogs publishes no host port, so there is nothing to open from this machine: it is reached at http://ogs:9000 inside the deployment; run `chap-devops components enable ogs --port N` to publish one
error: the object store speaks the S3 API and serves no web interface, so there is nothing a browser can open; run `chap-devops components enable s3 --port N` to publish it for an S3 client of your own, and `chap-devops status` says whether it is running
```

A component with no host port is reached somewhere else rather than nowhere: see
[Component ports](./ports.md#component-ports). The one exception is an OGS
instance with no host port and a recorded `--base-url` - the public origin it
builds its links from - which *is* an address a browser can be pointed at, so
that is what `chap-devops open ogs` opens, with a line saying it is the proxy and not a
port on this machine. See
[Behind a reverse proxy](#behind-a-reverse-proxy).

A component that is enabled but **not running** is a warning rather than a
refusal, and the page is opened anyway:

```text
opening chap-core's API documentation at http://localhost:8700/docs
warning: no chap container is running, so the page will not load yet; run `chap-devops up` to start this deployment
```

The container is what decides that, exactly as it does for `chap-devops status` and
`chap-devops doctor`. Three things follow from asking docker rather than the port:

- A component whose container is up gets one request to its address, with a
  three-second limit. The closing line says `answered at that address` or
  `did not answer yet`. `chap-devops status` is the full check.
- A component with no container gets the warning above. It is a warning and
  not a refusal because the browser reloads: the tab is already at the right address
  when `chap-devops up` has finished, and DHIS2 in particular takes minutes to answer
  after its container starts.
- A machine where docker cannot be asked at all - no CLI, no daemon - gets
  `docker could not be asked whether dhis2 is running, so this is the address and
  not a promise`, and the page is still opened. Refusing on a probe that could
  not be made would refuse everywhere docker is missing, which is not an answer
  about the component.

### On a server with no browser

The URL is handed to `open` on macOS, `start` on Windows and `xdg-open`
elsewhere, spawned and not waited for. A machine with none of them - a server
over ssh, which is where `chap-devops` mostly runs - is told the address rather than
that something failed, and the exit code stays 0:

```text
the DHIS2 user interface is at http://localhost:18080
```

With `-v`, a hint names the opener that is missing:

```text
hint: there is no `xdg-open` on this machine to open it with, so the address above is the whole of it
```

`--no-browser` asks for that answer on a machine that does have an opener: the
address and the notes, and no browser window. A script or an AI agent working
for someone at another screen wants this, because a window appearing on the
machine the command runs on helps nobody:

```text
$ chap-devops open ogs --no-browser
the OGS web interface is at http://localhost:8790
```

`chap-devops open NAME --json` carries `url`, `page`, `opened`, `no_browser`, `running`
and the notes, and `messages` with every closing line and its level. That is
the shape to read from a script, and it never opens a
browser: `no_browser` is always `true` under `--json`. `chap-devops open --json` carries
the listing under `components`.

### From the terminal UI

`o` on the components page of `chap-devops models` does the same thing for the row under the
cursor, and `Open the web interface` in the palette does it by name. It opens what
this deployment publishes **now**, so a component enabled in this session, or one
whose port was changed and not yet saved, is said in the footer rather than
opened: nothing is running behind an address `chap-devops sync` has not written yet.
The terminal UI reads no `.env`, so `CHAP_ROOT_PATH` is `chap-devops open`'s to honour and
not the page's. See [The components page](./models.md#the-components-page).

## OGS

The `ogs` component runs `ghcr.io/dhis2/open-geo-service` at the moving `main`
tag. The newest OGS release, `0.2.0` (also tagged `0.2` and `latest`), is older than
the authentication and the S3 storage of OGS. It ignores both settings without a
message: a read-only instance accepts changes from everyone, and the S3 store stays
empty. Do not pin that release for an instance that uses one of them. `up`,
`sync` and `doctor` warn when `.env` pins such a version number.

To stay on one build, set `OGS_IMAGE_TAG` in `.env` to `main@sha256:<digest>`,
or to a build of your own. `chap-devops update` reports whether a pin is in force. The image is multi-arch, so no `platform:` pin is needed and an arm64
host runs it natively - unlike chap-core and most model images, which run as
amd64. It ships its own `HEALTHCHECK`, so the compose file declares none.

OGS serves a web interface as well as an API, so it is published on a host port
by default (8790). chap-core reaches it inside the deployment at
`http://ogs:9000`, on the compose default network, which is what makes OGS
usable as a data source for Chap: OGS's own example configuration carries a
commented-out `chirps-to-chap` workflow trigger for exactly that, and the file
scaffolded here leaves it out, so adding it is yours.

There is no `depends_on` between OGS and chap-core. They are independent
services and either one is useful without the other.

### `ogs/geoservice.yaml`

Each OGS instance is configured for one country or region. `chap-devops` scaffolds
that file when the component is first enabled. From that moment it is yours:
chap-devops changes only its `authentication`, `storage` and `plugins_dir` keys, and leaves every
other line as you wrote it. The first line of the file says the same. It is
mounted read-only at
`/app/geoservice.yaml`, which is where `GEOSERVICE_CONFIG` points.

Without any flags it holds example values for Laos, the country of the DHIS2
demo database, and a note saying so. `chap-devops doctor` warns while that note is there, so an instance is
never deployed as the wrong country by accident; edit the file and delete the
note.

The three flags fill it in directly, on `init` and on `components enable` alike:

```sh
chap-devops init mychap --with ogs \
  --ogs-name Malawi --ogs-country MWI --ogs-bbox 32.6,-17.2,35.9,-9.3
```

```yaml
id: malawi-geoservice
name: Malawi Geo Service

extent:
  name: Malawi
  bbox: [32.6, -17.2, 35.9, -9.3]   # xmin, ymin, xmax, ymax
  country_code: MWI

data_dir: /app/data
```

A western or southern extent starts with a minus sign, and `--ogs-bbox` takes
it without the `=`:

```sh
chap-devops components enable ogs --ogs-bbox -13.5,6.9,-10.1,10.0
```

OGS's own documentation describes every other field, including the scheduler
and the workflow triggers: see the
[instance guide](https://open-geo-service.dhis2.org/setup/instance-guide/).

### Schedules

OGS can sync a dataset again on a schedule. The file only turns the scheduler
on:

```yaml
scheduler:
  enabled: true
```

Make the schedules in the Schedule tab of a dataset in the OGS web UI, or with
`POST /schedules/sync`. OGS keeps them in `schedules.json` in its data volume,
so `chap-devops backup` keeps them too. A read-only instance refuses changes to them.

An older OGS read a `dataset_sync:` list under `scheduler:`. The current OGS
refuses that list, and does not start; see
[`scheduler.dataset_sync is no longer supported`](troubleshooting.md#schedulerdataset_sync-is-no-longer-supported).

### Compute limits

Three variables in `.env` limit what OGS does at the same time. chap-devops passes
each one only when `.env` sets it; else OGS uses its own default:

| Variable | Default | What it limits |
| --- | --- | --- |
| `GEOSERVICE_MAX_CONCURRENT_JOBS` | 2 | Ingestion, sync, export and openEO jobs that run at the same time. The others wait in the queue. |
| `DASK_NUM_WORKERS` | half the cores | The threads of every dask computation. |
| `TOKIO_WORKER_THREADS` | one per core | The threads that read and write the data store. |

On a machine with 8 GB of memory or less, set
`GEOSERVICE_MAX_CONCURRENT_JOBS=1`. Then run `chap-devops restart ogs`.

### Data source credentials

Three of the data sources OGS can ingest need an account. WorldPop and CHIRPS3
need nothing, so a deployment that only wants those needs none of this.

| Source | Variables | Datasets |
| --- | --- | --- |
| [Copernicus Climate Data Store](https://cds.climate.copernicus.eu/) | `CDS_API_KEY` | ERA5-Land daily, ERA5-Heat, ESA CCI land cover |
| [DestinE Earth Data Hub](https://earthdatahub.destine.eu/) | `EDH_API_KEY` | ERA5-Land monthly, the ERA5-Land daily normals, the Copernicus DEM |
| [Copernicus Data Space Ecosystem](https://dataspace.copernicus.eu/) | `CDSE_S3_ACCESS_KEY`, `CDSE_S3_SECRET_KEY` | CLMS NDVI |
| WorldPop, CHIRPS3 | none | population, precipitation |

Each dataset reads one account. The OGS docs give the steps to get each key in
[Data source credentials](https://open-geo-service.dhis2.org/setup/credentials/),
and describe the datasets in
[ERA5-Land datasets](https://open-geo-service.dhis2.org/datasets/sources/era5/)
and [built-in data sources](https://open-geo-service.dhis2.org/datasets/sources/).
For the Climate Data Store, also accept the licence of each dataset on its
website before you ingest it.

`chap-devops` writes the four variables as commented placeholders into `.env`
when the `ogs` component is enabled. It appends the section to a `.env` that
does not have it, and it never rewrites the file, as with the image pins:

```ini
# OGS data sources (optional): ERA5-Land daily, ERA5-Heat and land cover need
# CDS_API_KEY; ERA5-Land monthly and normals need EDH_API_KEY; CLMS NDVI
# needs CDSE_S3_*. WorldPop and CHIRPS3 need none.
# CDS_API_KEY=
# EDH_API_KEY=
# CDSE_S3_ACCESS_KEY=
# CDSE_S3_SECRET_KEY=
```

Uncomment the ones you have, fill them in, and run `chap-devops up`. A container
reads `.env` when compose creates it, so a running OGS does not see a credential
that you added after it started.

`compose.ogs.yml` passes all four, as `${VAR:-}`. OGS reads each one from its
variable only, and treats an empty value as unset. So a deployment that sets
none of them behaves as one whose compose file does not name them. An ingestion
that needs a key that is not set fails with OGS's own message, for example
`CDS_API_KEY is not set. ... Then set CDS_API_KEY in .env and restart Open Geo Service.`

`chap-devops auth show` reports which of them `.env` sets, never their values:

```text
OGS data sources
  CDS_API_KEY         set
  EDH_API_KEY         unset
  CDSE_S3_ACCESS_KEY  unset
  CDSE_S3_SECRET_KEY  unset
```

No value is shown, whatever `--reveal` asks for. These are accounts with
Copernicus and the Earth Data Hub, not this deployment's own secrets, so there is
nothing to paste into a client here. `chap-devops doctor` says
`ERA5-Land: credentials unset (WorldPop and CHIRPS3 work without them)` on its
`components` line, as information. It is not a warning: a deployment with no
credentials is a working deployment.

### Behind a reverse proxy

A public instance normally sits behind a proxy that terminates TLS, and then two
things change. The host port should not be published at all, so the proxy is the
only way in, and OGS has to be told its public origin - otherwise it builds its
STAC and openEO links from the request it received, which names the internal
address:

```sh
chap-devops components enable ogs --port none --base-url https://ogs.example.org
chap-devops init mychap --with ogs --ogs-base-url https://ogs.example.org   # at creation
```

The overlay then `expose`s the container port and publishes nothing:

```yaml
services:
  ogs:
    expose:
      - "9000"
    environment:
      GEOSERVICE_BASE_URL: ${GEOSERVICE_BASE_URL:-https://ogs.example.org}
```

It is rendered as a `${VAR:-default}`, like the image pin, so the recorded value
is the default and a `GEOSERVICE_BASE_URL` line in `.env` still moves it
without a sync. The URL has to be absolute, with a scheme: OGS refuses a
schemeless value, logs a warning and goes back to composing links from the
request, which is the setting quietly not working.

`chap-devops status` then shows where the instance actually is:

```text
ogs  up  internal (proxy: https://ogs.example.org)
```

`--port 9010` publishes it again, and the address is then the address: it is
where this machine reaches it, whatever the proxy is called. `--base-url ""`
clears the setting.

The command names the change on its own line: `set the ogs base URL to URL`,
or `removed the ogs base URL`. A run that gives the value that is already
recorded changes nothing, and says so: `ogs was already enabled on
http://localhost:8790; nothing changed`.

Point the proxy at the container on the compose network. Give it an
**allowlist** of the open routes rather than a denylist, so a route added in a
later OGS release is not permitted by default, and add request timeouts,
body-size limits and per-IP rate limiting: read-only protects integrity, not
availability.

### Read-only instances

A read-only OGS lets anyone browse the catalogue, the data and the map, and
refuses every change and every computation. This is how a public instance runs.
OGS does this when authentication is on and no token is configured, so
`chap-devops` writes one line into `ogs/geoservice.yaml`:

```yaml
authentication: {enabled: true}
```

```sh
chap-devops components enable ogs --read-only
chap-devops restart ogs
chap-devops components enable ogs --read-write   # and back again
```

`--read-only` adds or changes that one `authentication` line, and leaves every
other byte of the file alone: your comments, your extent and your scheduler.
`--read-write` sets it to `{enabled: false}`. A file without the key is already
writable, so `--read-write` adds nothing to it. The value is also recorded in
`components.yaml`, and `chap-devops status` prints `read-only` next to the OGS
line:

```text
ogs  up  http://localhost:8790   read-only
```

The old `read_only: true` key does not work any more: OGS refuses to start with
it. `chap-devops doctor` fails its `components` line while the file has it,
and names the command above.

If you wrote an `authentication` value of your own, with tokens or an OIDC
provider, `chap-devops` does not change it, because the tokens would be lost. The
command warns and names the setting:

```text
warning: ogs/geoservice.yaml has an authentication value of your own, so chap-devops did not change it; set `enabled: true` in it
```

OGS reads the file once, when it starts, so the instance has to be recreated.
The instance config is a bind mount, which compose does not compare, so
`chap-devops restart` checks the file itself. If the file changed after the
`ogs` container was created, it recreates that one service and leaves chap-core
and the models alone. When `ogs` is already on, `chap-devops components enable`
says so in its closing lines:

```text
ogs is now read-only
run `chap-devops restart ogs` to apply
```

A second run with the same flag says `ogs is already read-only` and changes
nothing. Until the restart, `chap-devops status` warns while
`ogs/geoservice.yaml` is newer than the `ogs` container:

```text
warning: `ogs/geoservice.yaml` changed after the ogs container started, so ogs may still use the old settings; run `chap-devops restart ogs` to apply it
```

Check it after every deploy. A write without a token must answer `401`:

```sh
curl -s -o /dev/null -w '%{http_code}\n' -X POST http://localhost:8790/ingestions \
  -H 'Content-Type: application/json' -d '{"dataset_id": "chirps3_precipitation_daily"}'
```

A read-only instance has no way to ingest without a credential. To ingest,
give yourself an operator token: replace the line with a block of your own, put
the secret in `.env`, and send it as `Authorization: Bearer <secret>`.

```yaml
authentication:
  tokens:
    - id: operator
      token_env: GEOSERVICE_OPERATOR_TOKEN
      tier: operator
```

OGS refuses to start when the variable is unset or the secret is shorter than 32
characters; `openssl rand -hex 32` makes one. Add `GEOSERVICE_OPERATOR_TOKEN` to
the `environment` of the `ogs` service in a `compose.override.yml`, because
`compose.ogs.yml` passes only the variables it names. From then on, `chap-devops`
leaves the block alone. See
[Authentication](https://open-geo-service.dhis2.org/security/authentication/)
in the OGS docs.

### Dataset plugins

OGS loads extra datasets, processes and workflows from a plugin directory. Put
them in `ogs/plugins/`, in the folders OGS reads: `rasters/`, `vectors/` and
`tables/` for data sources, `processes/` and `workflows/` for calculations, and
`exports/` for exports.

```text
mychap/
  ogs/
    geoservice.yaml
    plugins/
      rasters/
        enacts_rainfall.yaml
        enacts.py
```

A `datasets/` or `features/` folder is the layout from before `rasters/` and
`vectors/`, and OGS refuses to start with it. `chap-devops doctor` fails its
`components` line while one of them is in `ogs/plugins/`. Move the templates and
modules in `datasets/` to `rasters/`, and those in `features/` to `vectors/`.
See
[Raster plugins](https://open-geo-service.dhis2.org/plugins/rasters/)
for the template fields.

The directory existing is the whole declaration. `chap-devops sync` then renders the
mount

```yaml
    volumes:
      - ./ogs/geoservice.yaml:/app/geoservice.yaml:ro
      - ./ogs/plugins:/app/plugins:ro
```

and adds `plugins_dir: /app/plugins` to `ogs/geoservice.yaml` if the file
does not already name one - a mount OGS is not pointed at is a mount it never
looks in. A `plugins_dir` you set yourself is never moved. `chap-devops doctor`
reports the file count on its `components` line, as information.

The mount is conditional because compose refuses to start a service whose bind
source does not exist, so a project without plugins must not carry the line.
Nothing creates the directory for you, and `chap-devops` never writes into it: the
plugins are yours, and a plugin with dependencies the image does not have needs
an image of its own.

### Adding a plugin to a running deployment

Run `chap-devops up`, not `chap-devops restart`. `chap-devops up` is the only wrapper that
re-renders the compose files before it calls Docker; `chap-devops restart`,
`chap-devops logs`, `chap-devops docker ps` and the rest run against the files exactly as
they are on disk. So on a deployment where `ogs` was enabled before
`ogs/plugins/` existed, `compose.ogs.yml` carries no plugin mount, and a
`chap-devops restart` finds a container that already matches that file: nothing
happens at all - no error, no mount, no plugin.

```sh
mkdir -p ogs/plugins/rasters
cp enacts_rainfall.yaml enacts.py ogs/plugins/rasters/
chap-devops up      # syncs first, so the mount is rendered and then ogs is recreated
```

`chap-devops sync` followed by `chap-devops restart` is the same thing in two steps: once
the mount is in the file, the running container no longer matches it and compose
recreates it.

**This is the one place where `chap-devops restart ogs` is the wrong reach.** That
belongs to [`ogs/geoservice.yaml`](#read-only-instances), and for the
opposite reason: that file is a bind mount, so an edit to it is already visible
inside the container and there is nothing to re-render - the only problem is
that OGS read the old text at startup, which recreating that one service fixes. A directory that did not exist at render time is the
other case entirely: the compose file itself is out of date, and no amount of
recreating mounts a directory it does not mention.

`chap-devops doctor` is the safety net, because its `compose files` line is
`chap-devops sync --check`:

```text
warn  compose files   out of date with .chap-devops/ (2 to write, 5 unchanged, 0 to remove)
      run `chap-devops sync`, or `chap-devops up`, which syncs first
```

Two files to write, because the mount in `compose.ogs.yml` and the `plugins_dir`
key in `ogs/geoservice.yaml` are rendered by the same sync.

## The object store

OGS keeps `catalog/`, its datasets, in its data folder. With the `s3` component
on, it keeps them in a bucket instead. `chap-devops sync` then writes one line
into `ogs/geoservice.yaml`:

```yaml
storage: {backend: s3, bucket: ogs, endpoint: "http://s3:9000", region: us-east-1, access_key_id: "${S3_ACCESS_KEY}", secret_access_key: "${S3_SECRET_KEY}"}
```

OGS fills in the two `${...}` from its environment, and `compose.ogs.yml` passes
`S3_ACCESS_KEY` and `S3_SECRET_KEY` to it. The OGS service also waits for
`s3-init`, so the bucket is there before OGS writes to it. Only `catalog/` moves:
the state database, `tmp/` and the download cache stay in the `ogs_data` volume.

When `s3` is turned off, the next sync sets `storage: {backend: local}`, and OGS
uses its data folder again. A `storage` value of your own, other than this one,
is yours, and `chap-devops` does not change it.

Nothing is copied in either direction. The datasets that OGS wrote before the
change stay where they are, and OGS does not show them after the change. Both
commands say so:

```text
warning: OGS keeps its datasets in the S3 bucket from its next start; the datasets already in its data folder are not copied there
warning: OGS keeps its datasets in its data folder again from its next start; the datasets in the bucket stay there, and `chap-devops components enable s3` uses them again
```

So decide on the store before the first ingestion.

If `ogs/geoservice.yaml` has a `storage` value of your own, `chap-devops` does
not change it, and OGS does not use the store. `components enable s3` and
`components enable ogs` then give the line to put there:

```text
warning: `ogs/geoservice.yaml` has a `storage` value of your own, so OGS does not use the S3 store; to use the store, replace the value with `storage: {backend: s3, bucket: ogs, ...}`
```

After an update, a newer OGS can refuse the bucket of the older one; see
[`this data_dir's records are not those server ... left`](./troubleshooting.md#this-data_dirs-records-are-not-those-server--left-in-chap-devops-logs-ogs).

OGS also keeps a writer lease in the bucket, so that only one process writes to
it. OGS releases the lease when it stops, but only while the store answers. So
`chap-devops components disable s3` stops OGS together with the store, and says
so:

```text
ogs was stopped too, so it released its lease in the bucket; `chap-devops up` starts it again
```

An OGS that did not stop normally, for example after a power loss, keeps the
lease. The next OGS then refuses to start; see
[`holds the writer lease and has not released it`](troubleshooting.md#holds-the-writer-lease-and-has-not-released-it-in-chap-devops-logs-ogs).

The store itself is RustFS. `chap-devops` generates `S3_ACCESS_KEY` and
`S3_SECRET_KEY` (32 hex characters each) into `.env` once, and never rewrites
them: the data volume is created with them, and changing them later locks the
store's own contents away. The compose file substitutes them into the image's
own `RUSTFS_ACCESS_KEY` and `RUSTFS_SECRET_KEY`, so the credentials live in
`.env` and nowhere else.

A one-shot `s3-init` service creates the `ogs` bucket once the store is healthy.
It runs the same RustFS image and signs the request with `curl --aws-sigv4`, so
nothing extra is pulled: the image is Alpine-based and ships both curl and wget,
which is what the `s3` health check uses on `GET /health` as well. Creating a
bucket that already exists answers 200, so every later `chap-devops up` runs the
one-shot again and changes nothing.

The store publishes no host port: OGS reaches it at `http://s3:9000` on the
compose default network. `chap-devops components enable s3 --port 9002` publishes one
for an S3 client of your own. A published port is for a client and not for a
browser: RustFS serves no web interface, so `chap-devops open s3` says that rather than
opening an XML error document. See
[Reaching a component from a browser](#reaching-a-component-from-a-browser).

## DHIS2

The `dhis2` component is a demo or development DHIS2 and a PostgreSQL of its own,
published on 8780 by default, for a deployment that wants one beside Chap. Chap
is often deployed with DHIS2 and not always, so this is one way to get one rather
than something a deployment needs.

It is the largest component here - four services, three volumes, a mandatory
instance config and a seeded database - and it has the most settings that the terminal
UI and the `--port` flag do not cover. It has a chapter of its own:

- **[DHIS2](./dhis2.md)**, which covers why it brings its own PostgreSQL,
  `dhis2/dhis.conf` and what DHIS2 will not start without, the seed dump and the
  one chance a deployment gets to apply it, the first start taking minutes, the
  4 to 5 GB the analytics populate phase wants, and why moving the image tag
  starts with `chap-devops backup`.

One thing to read before deploying it:
[connecting the Modeling App to Chap](./dhis2.md#connecting-the-modeling-app-to-chap)
is a step of its own. The app reaches chap-core through a DHIS2 Route with
`code: "chap"`, `chap-devops up` does not create it, and a seeded instance carries a
`chap` route from the demo dump that points at somebody else's server - so it
looks configured and is not. `chap-devops dhis2 connect` is the command that settles
all of it.

## Standalone OGS

`--only` names the whole component set, and chap-core is in it only when you
name it:

```sh
chap-devops init climate --only ogs,s3      # OGS and its object store, no Chap
chap-devops init dhis --only dhis2          # a DHIS2 on its own
```

`--only ogs,s3` is `--with ogs,s3 --without chap-core` in one flag, and it
cannot be combined with either of them. `--only none` is no component at all:
a directory to add components to later, or, with `--models`, model services on
their own. The same set spelled out:

```sh
chap-devops init climate --with ogs,s3 --without chap-core
```

Neither `compose.yml` nor `compose.chap-devops.yml` is rendered, and the `-f` list is
just the component files and the (empty) marketplace umbrella. `chap-devops status`
leaves out the chap-core line and counts components rather than models in its
closing line; a deployment with nothing running is told that nothing in it is
running, never that Chap is not, because there is no Chap here to be running.
`chap-devops doctor` judges the deployment by its components alone.

`init` asks GitHub nothing about chap-core for such a deployment: no release is
looked up and no `compose.ghcr.yml` is downloaded. The commands that only
chap-core can answer (`chap-devops jobs`, `chap-devops api` without `--url`,
`chap-devops models test --backtest`, `chap-devops auth enable` and `rotate`, and
`chap-devops update --chap-tag` or `--pin-chap-core`) refuse with one line naming
`chap-devops components enable chap-core`. `chap-devops update` on its own still pulls
the components' images. `chap-devops backup create` has no database to dump and
says so on its `database` line. Turning chap-core on later renders
`compose.yml` from the copy built into chap-devops and says so;
`chap-devops update` then gets the one of the tag, and
`chap-devops update --pin-chap-core` moves the tag to the newest release.

## Model services without chap-core

A model service does not need chap-core to run. With chap-core in the
deployment it registers there and is reached through it; without chap-core it
runs on its own and is reached on a host port of its own:

```sh
chap-devops init multistep --only none --models chapkit_simple_multistep_model
cd multistep
chap-devops up
curl http://localhost:5001/health
open http://localhost:5001/docs
```

What changes for a model when the deployment has no chap-core:

- **Its overlay registers nowhere.** `SERVICEKIT_ORCHESTRATOR_URL` and the
  registration key are left out, and servicekit skips registration when the URL
  is unset. The overlay also stops waiting for `chap` in `depends_on`. See
  [What an overlay contains](./models.md#what-an-overlay-contains).
- **It gets a host port by default,** the lowest free one from 5001 up, because
  nothing else in the deployment can reach it. `--port N` picks one.
  `chap-devops models unexpose` refuses here, because nothing outside the
  deployment could then reach the model.
- **`chap-devops status` asks the model itself.** Each row is judged by its container
  and then by `GET /health` on its host port: `up`, `running, not answering` or
  `not running`. `chap-devops doctor` counts the same rows.
- **The chap-core commands refuse**: `chap-devops models test --backtest` and
  `chap-devops jobs` need chap-core, so they name
  `chap-devops components enable chap-core`. `chap-devops models test` without
  `--backtest` works.

It works in both directions on an existing deployment. `chap-devops components disable
chap-core` under enabled models keeps them, publishes a host port for each one
that had none, and says where each one now answers. `chap-devops components enable
chap-core` puts the orchestrator URL back, and the models register on the next
`chap-devops up`; the host ports they were given stay until you
`chap-devops models unexpose` them.

`init` enables no model unless `--models` names one, with or without
chap-core. Name the ones you want with `--models ID,...`.

## A chap-core elsewhere

A deployment can use a chap-core it does not run: one started from a chap-core
checkout on this machine, another compose project, or a server. Its model
services then register there, and the chap-core commands talk to it.

```sh
chap-devops init models --chap-core-url http://localhost:8000 --models chapkit_simple_multistep_model
chap-devops components enable chap-core --url http://localhost:8000     # on an existing one
chap-devops components enable chap-core --url http://localhost:8000 --models-host host.docker.internal
```

`.chap-devops/components.yaml` records it as its own block, and `chap-devops components
list` shows chap-core as `external`, at that URL:

```yaml
chap-core:
  enabled: false
chap-core-external:
  url: http://localhost:8000
  models_host: localhost
```

- **The overlays register there.** `SERVICEKIT_ORCHESTRATOR_URL` is the URL
  with a loopback host (`localhost`, `127.0.0.1`) turned into
  `host.docker.internal`, because inside a container the loopback is the
  container. Each overlay maps that name to the host gateway, which Docker
  Desktop does anyway and Linux needs.
- **chap-core calls the models back at `models_host` and their host port**,
  through `SERVICEKIT_HOST` and `SERVICEKIT_PORT`. Where the app listens in
  its container depends on the image, and chap-devops reads that off the image's
  command when it enables the model:
  - An image that starts uvicorn with `--port 8000` (every marketplace model
    but one) listens on 8000, so the host port maps to 8000. servicekit 3,
    which these images have, checks 8000 before it registers.
  - An image whose command names no port reads `PORT` (the Simple Multistep
    model), so chap-devops sets `PORT` to the host port and maps that port on
    both sides.

  Every model gets a host port,
  as in any deployment without chap-core of its own. `localhost` is right for a
  chap-core process on this machine; a chap-core in a container needs
  `--models-host host.docker.internal`, and one on another machine the name it
  reaches this one by. `init` and `components enable` pick
  `host.docker.internal` themselves when a running container publishes the
  URL's port, and say so. `chap-devops status` checks the way back through chap-core's
  proxy and shows a model it cannot reach as `registered, unreachable`.
- **`chap-devops status`, `jobs`, `api` and `models test` use that URL** in place of
  `http://localhost:<API port>`. `chap-devops status` shows only the version that
  chap-core reports. If chap-core does not answer, the error line says that
  this deployment does not run it, so start it there, or set another URL with
  `chap-devops components enable chap-core --url URL`.

It is one or the other: `components enable chap-core --url` is refused while
this deployment runs its own chap-core (disable that first, which stops it),
`components enable chap-core` without `--url` forgets the external one and runs
chap-devops's own again, and `components disable chap-core` forgets it too.

## What the other commands say

- **`chap-devops up`** checks the components' host ports in its preflight, alongside
  the API port, and names the command that moves each one.
- **`chap-devops status`** prints one line per enabled component under the chap-core
  line, each judged by its container first, exactly as `chap-devops doctor` does: a
  component with no container reads `not running`, and one that has a container
  is then asked whatever it answers - OGS its `/health` endpoint, and only while
  that container is up. That gate is what keeps a stopped OGS from being reported `up` because
  another process answered on its host port: OGS defaults to 8790, so two
  deployments on one machine collide there, which is the clash the `up`
  preflight and `chap-devops doctor` already warn about. An OGS instance with no host
  port cannot be asked from out here at all, so its container is the whole
  answer, and the line says `internal (proxy: <base_url>)` and `read-only`
  where those apply. An OGS
  instance that answered also reports what it holds, `3 datasets` and
  `212.0 MB data`. The rows come from `.chap-devops/components.yaml` rather than from
  docker, so they are printed with nothing running too, each reading
  `not running` beside the address it will answer on. `--json` carries the rows
  under `components`, with `read_only`, `health_url`, `datasets` and
  `data_bytes`. A `dhis2` row is judged the same way and then asked one thing,
  `/api/ping`: a DHIS2 container can be up and the instance entirely broken, with
  Tomcat serving pages while every `/api/*` request answers 404, so a row whose
  ping goes unanswered reads `starting` rather than `up`. It carries no version,
  because no component row does and DHIS2 gives its own only to a logged-in
  session. See [`chap-devops status`](./status.md).
- **`chap-devops doctor`** adds a `components` line - which components are on, whether
  the OGS config is present and still the example, whether any data source
  credential is set, how many plugin files there are and, while the instance is
  up, what it holds - plus a port line per published component and an image line
  per component image. Those last facts ride on the warning about an unedited
  config as much as on an `ok` line: a deployment that has just enabled `ogs`
  still has the example config, and that is the run in which a missing ERA5-Land
  key is most worth reading. For `dhis2` the same line reports whether
  `dhis2/dhis.conf` is there - a `fail` when it is not, because DHIS2 throws on
  startup without it - and which seed this deployment is set to, including the
  case where the setting is `default` and chap-devops knows no dump for the pinned
  minor line, which is the one to read before a first `chap-devops up` brings up an
  empty DHIS2. A deployment with `dhis2` enabled also gets a `memory` line among
  the machine checks, measured as what docker says it can give a container
  rather than as the host's memory. The `deployment files` line names the component
  directories it does not count, since these facts are what covers them.
- **`chap-devops auth show`** adds an `OGS data sources` block, set or unset, never the values. The two DHIS2
  secrets are not in it: they are this deployment's own, in `.env`, and
  `DHIS2_ENCRYPTION_PASSWORD` is one the database was created with rather than
  something to paste anywhere.
- **`chap-devops update`** reports each component's image. `ogs` and `s3` follow moving
  tags, so there is no pin to move, only a pull: `docker compose pull` takes
  whatever the tag points at today. An active `OGS_IMAGE_TAG` or `S3_IMAGE_TAG`
  line in `.env` is your own pin, and is reported as such. With `ogs` on its
  moving tag and data in the object store, `update` warns and names
  `chap-devops backup create`, because a newer OGS can [refuse the datasets of an
  older one](./troubleshooting.md#this-data_dirs-records-are-not-those-server--left-in-chap-devops-logs-ogs).
  `dhis2` is pinned to a
  minor line, which means the same tag is a newer patch release tomorrow: a pull
  moves it without anything on the screen changing, and a newer DHIS2 migrates
  `dhis2_db` irreversibly on the next `chap-devops up`. A run that would re-pull it
  while that volume is already on the machine warns and names `chap-devops backup
  create` first; see
  [Changing the DHIS2 version](./dhis2.md#changing-the-dhis2-version). When the
  pull brings an image the machine did not have, the closing line names the
  component and `chap-devops restart` is what puts it in service.
- **`chap-devops backup`** archives each component volume that holds state: `ogs_data`,
  `s3_data` and `dhis2_home`. The DHIS2 database is a `pg_dump` without the
  analytics tables, not a copy of `dhis2_db`; see
  [Backing it up](./dhis2.md#backing-it-up). `dhis2_dump` is left
  out on purpose - it is a download cache the one-shot refills - so no archive
  carries the seed dump. See [Backup and restore](./backup.md).
- **The terminal UI** (`chap-devops models`) has a components page beside the models one: `Tab` moves
  between them, the rows are the ones `chap-devops components list` prints, and
  `space`, `p` and `P` do there what they do for a model. `o` opens the row's web
  interface, the same page `chap-devops open` opens, and says in the footer when there
  is none. One `s` saves both pages. The settings it deliberately does not edit are named in each
  component's `i` overlay rather than hidden: OGS's `--base-url` and
  `--read-only`, because they write to `ogs/geoservice.yaml`, which is
  yours; and DHIS2's seed, which `chap-devops components enable dhis2 --seed SPEC`
  changes. `v` on the `dhis2` row
  picks the DHIS2 version. See
  [The components page](./models.md#the-components-page).
