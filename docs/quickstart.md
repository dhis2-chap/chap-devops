# Quickstart

## 0. Check the machine

After installing, run:

```sh
chap-devops doctor
```

```text
ok    docker cli           docker 29.8.2
ok    docker daemon        Docker Engine 29.8.2
ok    docker compose       v5.5.1
ok    os and arch          macos/aarch64
ok    disk space           583.7 GB free on /srv
ok    leftovers            no volumes left by removed deployments
ok    network ghcr.io      reachable (HTTP 401)
ok    network marketplace  reachable (HTTP 200)
ok    network releases     reachable, newest chap-core is v2.9.0
ok    github api           reachable, 60 of 60 requests left this hour (no token; set GITHUB_TOKEN for 5000)
ok    chap-devops          v0.128.0, aarch64-apple-darwin, release archive

11 checks: 11 ok, 0 warn, 0 fail
```

There is one line per check: Docker, Compose, the CPU architecture, free disk,
and the hosts Chap pulls from. A check that is not `ok` has a second line that
tells you what to do. Inside a deployment directory, `doctor` also checks the
deployment. On an Apple silicon Mac, the architecture check is then a `warn`:
it names the services that run under emulation. See [Doctor](./doctor.md).

## 1. Write the deployment directory

```sh
chap-devops init mychap --models chapkit_simple_multistep_model
```

```text
created a deployment in /srv/mychap
components: chap-core
chap-core: v2.9.0, API on http://localhost:8700
enabled chapkit_simple_multistep_model v0.1.5 at http://localhost:8700/v2/services/chapkit-simple-multistep-model/run/
network: only this machine can connect; for other machines, set `CHAP_BIND_ADDRESS=0.0.0.0` in `.env`, then run `chap-devops up`
run `cd /srv/mychap && chap-devops up` to start the deployment
```

`init` writes the compose files, `.env` and the state in `.chap-devops/`, and starts
nothing. With `-v`, it also names each file it wrote.

The `network` line says who can connect. `--host 0.0.0.0` lets other machines
connect from the start; see [Who can connect](./ports.md#who-can-connect).

Model services publish no host port. chap-core reaches them over the compose
network, and you reach them through chap-core at the URL on the `enabled`
line. That route accepts only GET (and HEAD) requests, for example
`/api/v1/info`. For anything else, `chap-devops models expose ID` publishes a port of
the model's own (step 5).

`chap-devops init mychap --with ogs` adds Open Geo Service beside chap-core, and
`--with ogs,s3` adds the object store with it. `--with dhis2` adds a demo or
development DHIS2 and a PostgreSQL of its own; its first start takes minutes
rather than seconds, and [DHIS2](./dhis2.md) says why and what else to know
first. See [Components](./components.md).

`--models chapkit_simple_multistep_model` enables Simple Multistep on its
`stable` channel, and `--models a,b` takes a list of marketplace ids. Without
`--models`, `init` enables no model and says `no models are enabled; run
\`chap-devops models enable ID\` to add one`. `--interactive` opens the terminal
UI instead of reading `--models`.

A model the marketplace does not list yet is added from its repository or
image: `chap-devops models add https://github.com/my-org/chapkit_dengue_model` (see
[Models outside the marketplace](./models.md#models-outside-the-marketplace)).

chap-core itself is pinned to the newest release, `v2.9.0` in the run above,
and `init` takes the `compose.ghcr.yml` that release publishes as the base
of the deployment. `--chap-tag` picks another tag; see [Updating](./updating.md).

The deployment above has no authentication: anything that can reach the port can
use the API. `chap-devops init mychap --models chapkit_simple_multistep_model --api-token` generates a token
and protects the API with it. `chap-devops auth enable` does the same to a deployment
that already exists. See [Authentication](./auth.md).

## 2. Start it

```sh
cd mychap
chap-devops up
```

```text
...
 Container mychap-dabd2e-chapkit-simple-multistep-model-1 Started
started chap, chapkit-simple-multistep-model, postgres, redis, worker
  chap-core  http://localhost:8700/docs
when the models are registered, run `chap-devops models configs sync` to give chap-core configured models; `chap-devops up --wait` does this itself
```

The first `up` on a machine pulls the images: about 6 GB to download and
about 20 GB on disk. The chap-worker image alone is 3 GB. On a slow line this
can take close to an hour (47 minutes in one test run). Compose shows
the pull progress while it works. A second deployment uses the same images and
starts in seconds.

`up` renders the compose files from `.chap-devops/` first, then checks that every
host port Chap is about to publish is free, then calls
`docker compose up -d`. The lines after that name the services it started and
give a link to each page a browser can open. A recreated container counts as
started. A page loads only when its service answers. With `-v`, a hint also names the
services it left alone.

`up` returns when compose has started the containers, not when chap-core
answers. `chap-devops up --wait` returns only once chap-core, every model, OGS and
DHIS2 answer. It also gives the models their configured models (step 3).

Every command that operates on a deployment finds its directory the way git
finds `.git`: from the current directory (or `-C DIR`) upwards to the nearest
`.chap-devops/`, so `chap-devops up` works from any subdirectory of the deployment.

## 3. Check it

```sh
chap-devops status
```

```text
chap-core   up   http://localhost:8700   2.9.0   auth: off

MODEL                           STATE                       REACH          LAST PING
chapkit-simple-multistep-model  registered, not configured  via chap-core  1s ago

1 model registered
chapkit-simple-multistep-model: chap-core has no configured model for it, so nothing can run it; run `chap-devops models configs sync`
```

`registered, not configured` is the normal state after a plain `chap-devops up`.
chap-core v2.4.0 and later makes no configured model when a model registers. A
backtest and the Modeling App need one. Make them:

```sh
chap-devops models configs sync
```

```text
chapkit_simple_multistep_model: created configured model monthly_climate
chapkit_simple_multistep_model: created configured model monthly_selfhistory
```

`chap-devops up --wait` does the same step for you. See
[Configured models](./models.md#configured-models). Now `chap-devops status` shows
the model as `registered`:

```text
chap-core   up   http://localhost:8700   2.9.0   auth: off

MODEL                           STATE       REACH          LAST PING
chapkit-simple-multistep-model  registered  via chap-core  7s ago

1 model registered
```

With `-v`, `status` also gives the route through chap-core and the next
command to try:

```text
hint: models without a host port are reachable through chap-core at http://localhost:8700/v2/services/<id>/run/
hint: run `chap-devops models test --all` to check it can run
```

A model can also be `running, not registered` or `not running`, and then
`status` names the command that fixes it. A model that started a moment ago
is `running, not registered` until it is ready (step 5 shows this).

On a deployment whose containers do not exist at all, `status` skips the table
and says so:

```text
Chap is not running; start it with `chap-devops up`
```

[Status and output](./status.md) explains every column and every state.

## 4. Add a model

```sh
chap-devops models
```

At a terminal, this opens the terminal UI. It shows the catalogue as one table,
with a one-line summary of the selected row under it. `space` enables or disables, `p` publishes a host port,
`v` switches channel, and `s` saves. `Enter` or `i` shows the full entry, and
`q` quits. Nothing is written until you save. See
[The terminal UI](./models.md#the-terminal-ui).

The same thing without the terminal UI:

```sh
chap-devops models search arima
chap-devops models info auto_arima_chapkit
chap-devops models enable auto_arima_chapkit --channel stable
```

`enable` changes only the files:

```text
enabled auto_arima_chapkit v1.0.4 at http://localhost:8700/v2/services/auto-arima-chapkit/run/
run `chap-devops up` to apply
```

The STATUS column of `search` tells you how ready a model is. No model in the
marketplace is `production` yet. Simple Multistep is `limited data`: it shows
promise, but needs careful evaluation. Auto-ARIMA is `experimental`. Read
`chap-devops models info` before you enable a model for real work.

Start the model:

```sh
chap-devops up
chap-devops status
```

`up` says `started auto-arima-chapkit`. Right after it, the new
model is not registered yet, and `status` exits with 1:

```text
chap-core   up   http://localhost:8700   2.9.0   auth: off

MODEL                           STATE                    REACH          LAST PING
auto-arima-chapkit              running, not registered  via chap-core  -
chapkit-simple-multistep-model  registered               via chap-core  1s ago

1 of 2 models is not registered.
auto-arima-chapkit: started under two minutes ago and registers once it is ready; run `chap-devops status` again in a minute
```

In the test run, the model registered within 10 seconds. Then it is
`registered, not configured`, as in step 3. Give it its configured models:

```sh
chap-devops models configs sync
```

```text
auto_arima_chapkit: created configured model monthly
chapkit_simple_multistep_model: chap-core has a configured model of it already
```

`chap-devops status` now shows both models as `registered`:

```text
chap-core   up   http://localhost:8700   2.9.0   auth: off

MODEL                           STATE       REACH          LAST PING
auto-arima-chapkit              registered  via chap-core  4s ago
chapkit-simple-multistep-model  registered  via chap-core  6s ago

all 2 models registered
```

If you run `chap-devops models configs sync` before the model registers, it says so
and tells you to run it again later.

`chap-devops models list` shows the whole catalogue and what this deployment
enabled:

```text
ID                                SERVICE                           NAME                  STATUS        REVIEW    STABLE  LATEST  PORT
chap_mstl_arima                   chap-mstl-arima                   MSTL + AutoARIMA      testing       verified  0.2.0   0.2.0   -
chapkit_simple_multistep_model    chapkit-simple-multistep-model    Simple Multistep      limited data  verified  0.1.5   0.1.5   via chap-core
chapkit_timestral_tsfm            chapkit-timestral-tsfm            Timestral             limited data  verified  0.1.0   0.1.0   -
auto_arima_chapkit                auto-arima-chapkit                Auto-ARIMA            experimental  verified  1.0.4   1.0.4   via chap-core
deep_auto_regressive              deep-auto-regressive              Deep Auto Regressive  experimental  verified  0.1.0   0.1.0   -
chapkit_ghr_model                 chapkit-ghr-model                 GHRmodel              experimental  verified  0.1.9   0.1.9   -
chapkit_rwanda_malaria_bym_model  chapkit-rwanda-malaria-bym-model  Rwanda Malaria BYM    not for use   verified  0.1.6   0.1.6   -

7 listed, 2 enabled in this deployment
```

## 5. Reach a model from your own machine

Model services publish no host port of their own. Either go through chap-core,
which accepts only GET (and HEAD) requests:

```sh
curl http://localhost:8700/v2/services/chapkit-simple-multistep-model/run/api/v1/info
```

or give the model a port:

```sh
chap-devops models expose chapkit-simple-multistep-model
```

```text
exposed chapkit-simple-multistep-model on http://localhost:5001
run `chap-devops up` to apply
```

```sh
chap-devops up
```

`up` recreates the model container to publish the port. The model needs up to
a minute before it answers on `http://localhost:5001` and registers again.
Until then, `chap-devops status` shows it as `running, not registered`:

```text
1 of 2 models is not registered.
chapkit-simple-multistep-model: started under two minutes ago and registers once it is ready; run `chap-devops status` again in a minute
```

See [Ports](./ports.md).

## 6. Back it up

```sh
chap-devops backup create
```

```text
wrote /srv/mychap/chap-devops-backup-mychap-20261012-094057.tar.gz (19.0 KB gzipped, 195.6 KB of data)
```

One `tar.gz` in the deployment directory holds the deployment files, a `pg_dump`
of the chap-core database and one tar per model data volume. The time in the
file name is UTC. The archive holds `.env` with the database password, so keep
it private. `chap-devops backup restore ARCHIVE` puts it back. See
[Backup and restore](./backup.md).

## 7. Move the pins forward

```sh
chap-devops update --dry-run    # the plan, writing nothing
chap-devops update              # move the pins, pull the images
chap-devops restart             # apply them to the services that are running
```

When nothing is newer, `update` gives one row per pin and one closing line:

```text
  auto_arima_chapkit              v1.0.4 (sha-49ee939)  unchanged
  chapkit_simple_multistep_model  v0.1.5 (sha-409ec80)  unchanged
  chap-core                       v2.9.0  unchanged, the newest release
already up to date
```

`restart` then shows the compose progress, and its last line is
`nothing needed a restart: every container matches its files`.

`chap-devops update` never touches a container. When a pin moved, its closing line
says what moved and which running services are now behind it, and
`chap-devops restart` recreates exactly those. On a deployment that is not running
there is nothing to restart; with `-v`, a hint says that `chap-devops up` starts it
with the new versions. See [Updating](./updating.md).
