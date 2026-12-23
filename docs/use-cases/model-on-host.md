# Your model from its checkout, with Chap

For developing a chapkit model: chap-devops runs chap-core in Docker, and you run
the model from its own checkout on this machine. You do not build an image. The
model registers with chap-core, like any deployed model.

## What you need

- Docker and chap-devops, for chap-core.
- [uv](https://docs.astral.sh/uv/), which installs Python and the packages of
  the model.
- For a model with R scripts, [R](https://cran.r-project.org) and the R packages
  of the model. uv does not install them.
- A checkout of the model with at least one git commit. chap-core stores a model
  only with a git revision.

If you do not have a model yet, `chap-devops models new` makes one. See
[A new model of your own](./new-model.md).

## Step 1: start chap-core

```sh
chap-devops init mychap --models none
cd mychap
chap-devops up --wait
```

It worked when the last lines say `ready in ...` and show chap-core as `up`.

## Step 2: run the model

In the `mychap` folder, give the path of the model's checkout:

```sh
chap-devops models dev ../my-model
```

The command stays in the foreground and shows the logs of the model. The first
run installs the packages, which can take some minutes. It worked when a line
says that the model is ready:

```text
installing the dependencies of /home/me/my-model with uv
starting main:app of /home/me/my-model on http://localhost:5001; the logs follow, and Ctrl-C stops it
...
created configured models in chap-core for my-model (default)
my-model 1.0.0 is ready in chap-core; run `chap-devops models test my-model --backtest` in another terminal to test it
```

The Modeling App can use the model from now on, until you stop it.

## Step 3: test it

In another terminal, in the `mychap` folder, use the id from the `is ready`
line:

```sh
chap-devops models test my-model --backtest
```

It worked when the last line says `1 of 1 model passes`.

`chap-devops status` lists the model as `unmanaged`, because the deployment did
not start it. That is expected.

## Step 4: change the model

| What you changed | What to do |
| --- | --- |
| An R or Python script that the model runs for each job | Nothing to try it: the next job uses the new script. Commit before you keep the scores. |
| `main.py`, or other code of the service | Press Ctrl-C and run `models dev` again. With `--reload`, the model starts again by itself. |
| You made a git commit | Raise `version` in `main.py`, then run `models dev` again. |

chap-core stores each version of a model once, with its git commit. Changes that
you do not commit keep the version and the commit, so you can try them at once.
But chap-core then records the last commit with each backtest, also when other
code made the scores, and nothing in Chap tells those backtests apart. `models
dev` warns at the start if there are such changes; it does not see the ones you
make later. Before you compare or share scores, commit, raise `version`, and run
the backtest again.

After a commit with the same version, `models dev` warns, and
chap-core refuses to run the model:

```text
warning: my-model: chap-core stores its model template 1.0.0 from another git revision and refuses to run it; set a new version in the model, then start it again
```

## Stop it

Press Ctrl-C. The model removes its registration, and `chap-devops status` does
not list it any more. chap-core keeps the results of its jobs.

## Options

| Option | What it does |
| --- | --- |
| `DIR` | The checkout. The default is the current directory; then give the deployment with `-C ../mychap`. |
| `--port PORT` | The port of the model on this machine. The default is a free one. |
| `--reload` | Starts the model again when its Python code changes, and makes the configured model of a new version. |
| `--app MODULE:APP` | The app to serve. The default is the `app` in `main.py`, at the top of the checkout or in its one package. |

`models dev` is for chapkit models. For a model in the MLproject format, use
`chap-devops chapkit mlproject run`; see
[An MLproject model, with no image to build](./mlproject-model.md).

If a package does not build in the first step, uv probably took a newer Python
than the model supports. The `Dockerfile` of the model shows the right one. Set
it with `UV_PYTHON=3.13 chap-devops models dev ../my-model`. Other messages are
in [Troubleshooting](../troubleshooting.md).

## Without `models dev`

To start the model from an IDE or a debugger, set the same environment by hand.
`models dev` sets these variables, waits for the registration, and runs
`chap-devops models configs sync`.

In the model's checkout, start the model on a port of its own. Tell it where
chap-core is and where chap-core can call it back:

```sh
export SERVICEKIT_ORCHESTRATOR_URL='http://localhost:8700/v2/services/$register'
export SERVICEKIT_HOST=host.docker.internal
export SERVICEKIT_PORT=8001
export GIT_REVISION=$(git rev-parse HEAD)
uv run uvicorn main:app --host 0.0.0.0 --port 8001
```

`main:app` is the app in a `main.py` at the top of the checkout, which is the
layout chapkit models use; a model whose `main.py` is inside a package runs as
`PACKAGE.main:app` instead. The first `uv run` in a checkout makes its `.venv`
and installs the dependencies of the model.

- `SERVICEKIT_ORCHESTRATOR_URL` is where the model registers. It runs on this
  machine, so `localhost` and the API port reach chap-core. The single quotes
  keep the shell from reading `$register` as a variable.
- `SERVICEKIT_HOST` and `SERVICEKIT_PORT` are the address the model registers
  itself under, which is where chap-core calls it. chap-core runs in a
  container, where `localhost` is the container itself; `host.docker.internal`
  is this machine. The chap-core compose file maps that name for the chap-core
  containers on Linux too.
- `GIT_REVISION` is the commit the model reports as its `git_revision`.
  chap-core v2.4.0 stores the model template only for a service that reports
  a revision. Without it, the model registers, but chap-core has no template
  for it. `chap-devops status` warns: `` SERVICE_ID: it reports no git revision, so
  chap-core stores no model template for it; set `GIT_REVISION` where it
  runs, then start it again ``. `chap-devops models configs sync` fails with
  `answered HTTP 409 Conflict` and gives the same way out. The chap-core log
  (`chap-devops logs chap`) says `is stored from revision None, but its source now
  reports revision None`, or `its source reports no git revision` from chap-core
  v2.6.0.
- `--host 0.0.0.0` makes the model listen on more than the loopback, which is
  what a call from a container arrives on.

It worked when `chap-devops status` lists the model's service id with a recent LAST
PING. For the minimalist example in `~/dev/chap-models`, the status is:

```text
chap-core   up   http://localhost:8700   2.9.0   auth: off

MODEL                          STATE      REACH                             LAST PING
chapkit-minimalist-example-py  unmanaged  http://host.docker.internal:8001  7s ago

no models enabled here; the unmanaged one above registered from outside this deployment
```

Its state is `unmanaged`, because this deployment did not start it; that is
expected.

chap-core stores one template for each model version, with the revision it
had at the first registration. Changes you do not commit keep the revision, so
hot reload needs nothing more. If you commit and export `GIT_REVISION` again,
the revision changes. chap-core then refuses the backtest with `is stored from
revision '...', but its source now reports revision '...'`. The backtest row
shows the start of that reason, and `chap-devops jobs logs JOB_ID` shows all of it.
`chap-devops status` warns: `SERVICE_ID: chap-core stores its model template VERSION
from another git revision and refuses to run it; set a new version in the
model, then start it again`. To continue:

1. Set a new `version` in the `MLServiceInfo` in `main.py`.
2. Start the model again.
3. Run `chap-devops models configs sync SERVICE_ID` again.

The configured model from before belongs to the old version, and chap-core
does not run it. Without step 3, `chap-devops status` warns: `` SERVICE_ID: chap-core
has configured models of it of other versions only, not of VERSION; run
`chap-devops models configs sync SERVICE_ID` ``. The backtest skips with `chap-core
has no configured model for SERVICE_ID VERSION`.

### The configured model

The model level of `chap-devops models test` (`chapkit test` in a container) is for
models that chap-devops runs. For this model, `chap-devops models test SERVICE_ID` skips,
names `--backtest`, and exits with status 1:

```text
testing 1 model (model level; add --backtest to go through chap-core)
chapkit-minimalist-example-py    skip    0s   chap-devops does not run it, so there is no container to test it in
  run `chap-devops models test chapkit-minimalist-example-py --backtest` to test it through chap-core

0 pass, 1 skipped
warning: no model was tested, because every one was skipped; the line under each row says why
```

A backtest uses a configured model: a template with a set of option values.
chap-core v2.4.0 and later makes no configured model from a registered service,
so make one. Replace `SERVICE_ID` with the id that `chap-devops status` shows:

```sh
chap-devops models configs sync SERVICE_ID
chap-devops models test SERVICE_ID --backtest
```

`chap-devops models configs sync` stores the template of the service and makes one
configured model, `default`, with the defaults of the service. chap-core names
it `SERVICE_ID`:

```text
SERVICE_ID: created configured model default
```

If the model has options, or reads covariates that it does not declare, make
the configured model through the API instead (this example uses `jq`):

```sh
TEMPLATE_ID=$(chap-devops api GET /v1/crud/model-templates | jq '.[] | select(.name == "SERVICE_ID") | .id')
chap-devops api POST /v1/crud/configured-models --data "{\"name\": \"dev\", \"modelTemplateId\": $TEMPLATE_ID, \"additionalContinuousCovariates\": [\"rainfall\", \"mean_temperature\"]}"
```

chap-core names that configured model `SERVICE_ID:dev`. Add the options as
`"userOptionValues"`. If the template id is empty, chap-core has no template
for the model; make sure that `GIT_REVISION` was set when the model started.
The backtest uses the configured model `SERVICE_ID` if there is one, and else
`SERVICE_ID:dev`. To test `dev` when both exist, add `--config dev`. The line
under the backtest row names the configured model that the backtest used.

It worked when the backtest passes and prints its scores:

```text
testing 1 model (through chap-core: a dataset, a backtest and its scores)
chapkit-minimalist-example-py    pass      13s   crps 16.7  mae 16.7  rmse 18.0
  configured model: default (id 15)

1 of 1 model passes
```

The scores change from run to run, because the sample data is random. Add
`--seed N` to get the same data each time.

Without the configured model, the backtest skips with `chap-core has no
configured model for SERVICE_ID VERSION`, and names `chap-devops models configs
sync`. The backtest uses only a configured model of the version that the model
registered with.

### A registration key

`models dev` reads the key itself. By hand, if the deployment has a registration
key (`chap-devops auth show` says `Registration key    on`), export `SERVICEKIT_REGISTRATION_KEY` before you
start the model. Its value is the line of that name in the deployment's `.env`:

```sh
export $(grep '^SERVICEKIT_REGISTRATION_KEY=' /path/to/mychap/.env)
```

Without the key, chap-core answers `401 Unauthorized`. The model log shows
`registration.attempt_failed` five times, then `registration.failed`, and the
model does not try again until you start it again. `chap-devops status` does not
list the model.

### Restarts

The model keeps its registration alive with a ping every 10 seconds. chap-core
keeps the registrations in `redis`, so a restart of `chap` alone keeps them.
If chap-core loses the registration, for example when `redis` restarts too,
the model log shows `keepalive.service_not_found`. The model registers again
30 seconds after that, so about 40 seconds after the restart, with nothing to
do on your side. When you are done with the model, the image route is
[Models outside the marketplace](../models.md#models-outside-the-marketplace).

All shapes: [Use cases](../use-cases.md).
