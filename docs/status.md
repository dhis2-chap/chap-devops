# Status and output

## What `chap-devops status` reports

One line for chap-core, one line per enabled component, one row per model, and
one line saying what it adds up to. Under that line, each row that needs a fix
gets a line that says what to do. With `-v`, the hints are there too:

```text
chap-core   up   http://localhost:8700   2.3.1   auth: on
ogs         up   http://localhost:8790   3 datasets   212.0 MB data
s3          up   internal

MODEL                             STATE                    REACH               LAST PING
chapkit-simple-multistep-model    registered               port 5001           12s ago
chapkit-rwanda-malaria-bym-model  running, not registered  via chap-core       -
auto-arima-chapkit                not running              via chap-core       -
some-other-service                unmanaged                http://c0ffee:8000  3s ago

2 of 3 models are not registered.
chapkit-rwanda-malaria-bym-model: restart it with `chap-devops restart --all chapkit-rwanda-malaria-bym-model`
auto-arima-chapkit: start Chap with `chap-devops up`, then `chap-devops logs auto-arima-chapkit`
hint: models without a host port are reachable through chap-core at http://localhost:8700/v2/services/<id>/run/
```

In a deployment without chap-core nothing registers, so the STATE column says
what the model answered itself: `up` when `GET /health` on its host port
answered, `running, not answering` when its container is up and `/health` did
not answer (still starting, or failed: read `chap-devops logs <id>`),
`unhealthy`, and `not running`. The closing line counts those instead of registrations, and the
exit code is non-zero while any model is not `up`. In `--json`, the list
`missing` is empty, because no model is expected to register.

There is one line per row that needs a fix. When no row needs one, a hint
(shown with `-v`) names the one check `status` cannot do itself. A model whose
container started under two minutes ago is not stuck yet, so its line says to
run `chap-devops status` again in a minute, not to restart it. See
[When everything registered](#when-everything-registered) below.

With a chap-core that this deployment does not run, a model that does not
register gets one more line: if `chap-devops logs <id>` shows `App never became
ready`, enable the model again with a network. A hint says what the two log
lines that matter mean.

A model can get a warning when chap-core cannot run it. A model reports no git
revision when its registration has `git_revision: null`, or has no
`git_revision` key on chap-core 2.4 or later. chapkit 2.1 leaves out the key.
For a model of this deployment, the warning is:

- `` ID: it reports no git revision, so chap-core stores no model template for
  it and `chap-devops models configs sync` cannot configure it; build its image again
  with `--build-arg GIT_REVISION=$(git rev-parse HEAD)`, then run `chap-devops
  restart` ``

For that row, `status` does not also print the ``run `chap-devops models
configs sync` `` line. A model of this deployment can also get
[``ID: it registered git revision REVISION, which is not the commit of its image tag``](./troubleshooting.md#it-registered-git-revision-revision-which-is-not-the-commit-of-its-image-tag).
A model registered from outside the deployment gets one of these:

- `` ID: it reports no git revision, so chap-core stores no model template for
  it; set `GIT_REVISION` where it runs, then start it again ``
- `ID: chap-core stores its model template VERSION from another git revision
  and refuses to run it; set a new version in the model, then start it again`
- `` ID: chap-core has configured models of it of other versions only, not of
  VERSION; run `chap-devops models configs sync ID` ``

The last warning comes when the model registered with a new version. chap-core
keeps the configured models of the old version, but it does not run them. So
`chap-devops models test --backtest` has nothing to run until `sync` creates
configured models of the new version.

The version is chap-core's own when it publishes one, and otherwise the tag
`.chap-devops/project.yaml` pins, marked `(pinned)` so nobody reads it as the running
build. A moving tag such as `latest` is marked `(from the pin)` instead, because
a moving tag pins nothing.

With a chap-core elsewhere, the line shows only the version that chap-core
reports, and nothing when it does not answer. There is no pin and no
moving-tag cell. If it does not answer, the error line ends with `` this
deployment does not run it, so start it there, or set another URL with
`chap-devops components enable chap-core --url URL` ``.

A deployment pinned to a moving tag (`latest`, `master`) gets one more
cell, because the tag alone does not say which build is behind it: the digest
the running image was pulled at, and the commit chap-core reports at
`/system/info`. Either is left off when it could not be had. See
[Switching chap-core's tag](./updating.md#switching-chap-cores-tag).

```text
chap-core   up   http://localhost:8190   2.4.0.dev0   master: running cc09e3654ff2, revision 7bf2a98739f4   auth: off
```

`auth: on` means that `status` had a token - `CHAP_API_TOKEN` from `.env`, or
from the environment when `.env` sets none - and sent it to chap-core as
`Authorization: Bearer` on every request. `auth: off` means that `status` sent
no token. With `--url`, the token from `.env` goes only to the address of this
deployment. Another server gets the token from the environment, or none. See
[Authentication](./auth.md).

A chap-core that answers `401` to that token is `up, token rejected` rather than
`down`: it answered, and its log says it started fine. The registry is behind
the same token, so the model table is left out rather than filled with
`not registered` rows it could not check, and the error line under it is about
the token. `status` exits non-zero, and `--json` carries `"state": "rejected"`.
See [401 from the Modeling App](./troubleshooting.md#401-from-the-modeling-app).

The STATE cell of the chap-core line uses the same words as the component
lines where the state is the same:

| State | Meaning |
| --- | --- |
| `up` | chap-core answered as chap-core. |
| `up, token rejected` | chap-core answered and refused the API token. |
| `starting` | Its container started moments ago, or its health check is still starting. |
| `down (container unhealthy)` | Its container runs, it does not answer, and the health check of the container failed. |
| `down` | It does not answer, and its container runs, chap-core runs elsewhere, or docker could not be asked. |
| `not running` | Its container is stopped or does not exist. `chap-devops up` starts it. |

Under `--json`, `api.state` is `up`, `rejected`, `down`, `not-running` or
`off` (no chap-core in the deployment). `not-running` is the word a component
in that state gets. A starting chap-core is `down`
there, and `api_starting` is `true`.

Each enabled [component](./components.md) other than chap-core gets a line of
its own, directly under it and in the order the compose files are rendered. OGS
is asked over HTTP at `http://localhost:<port>/health`; the object store is
judged by its container alone, also when it publishes a host port.

`dhis2` waits for `dhis2-db` and `dhis2-prep`. When one of these fails, DHIS2
never starts, so the `dhis2` line is `unhealthy` and the closing line names the
service to read: `` `chap-devops logs dhis2-db` says why ``.

A `dhis2` line is judged by its container first, exactly as the OGS one is, and
only then asked anything: one request to `/api/ping`, the single route DHIS2
answers without credentials, and the same route its container's healthcheck is
built out of - judged by the status code, not the body. That request is there for
a failure OGS does not have. A Spring context that failed to come up - an
unreadable `dhis2/dhis.conf`, a PostgreSQL extension the image cannot find, a
Flyway checksum that does not match the database - leaves Tomcat running and
serving pages while every `/api/*` request answers 404, so a container that is up
is no evidence at all that the instance works. A 200 from `/api/ping` is, and a
container that is up while the ping goes unanswered reads `starting` rather than
`up`. An instance with no host port cannot be asked from out here and is judged
by its container alone, like the object store.

The line carries no version, and deliberately: no component line does. DHIS2
tells only a logged-in session which version it is running - `/api/system/info`
answers nothing else, and `chap-devops` holds credentials for no instance - and the
`image_tag` in `.chap-devops/components.yaml` is not that version either. It is intent:
the tag the next `chap-devops up` would start, while the container standing there was
created, and migrated `dhis2_db`, at whatever tag was in force when it was
created. Printing the recorded one beside a live container would name a version
that container is not. The recorded tag is `chap-devops doctor`'s `image dhis2` line,
and moving it is an edit to `.chap-devops/components.yaml` and a `chap-devops sync`; see
[Changing the DHIS2 version](./dhis2.md#changing-the-dhis2-version).

A `dhis2` line that reads `up` gets one more line under the verdict while
nothing has recorded a `chap-devops dhis2 connect` for this deployment:

```text
no models enabled; run `chap-devops models enable ID` to add one
chap-devops has not connected this DHIS2 to Chap; run `chap-devops dhis2 connect`
```

Being `up` is not being connected: the Modeling App reaches chap-core through a
DHIS2 route that nothing creates on its own, and a deployment can otherwise sit
with both rows `up` and the app unable to see Chap at all. The line is read off
`.chap-devops/components.yaml` and asks DHIS2 nothing, which is why it says what
*chap-devops* has recorded; it waits for the row to read `up`, because a DHIS2 that is
not answering cannot be connected to anything. It is not printed on a deployment
without chap-core, where `chap-devops dhis2 connect` refuses. Once a connect is
recorded the line stops - which is a suppressed hint and not a verdict on the
route, and [`connected_at`, and what it is
not](./dhis2.md#connected_at-and-what-it-is-not) says what that record is worth
and which command actually asks DHIS2.

See [DHIS2](./dhis2.md) for the component, and [a DHIS2 that answers but 404s
every API request](./troubleshooting.md#a-dhis2-that-answers-but-404s-every-api-request)
for what that failure looks like from the outside.

| State | Meaning |
| --- | --- |
| `up` | Answering its health endpoint, or - for a component with no endpoint to ask - running. |
| `starting` | Its container is up but it is not answering yet. For `dhis2`, also while its database starts or restores. |
| `unhealthy` | It does not answer, and it is broken, not starting: the health check of its container failed, or the container stopped with an error or restarts again and again. A service that it needs can be the broken one. The closing line names the log to read: `chap-devops logs <service>`. |
| `not running` | It has no container, or somebody stopped it. `chap-devops up` starts it. |
| `paused` | Its container is paused, as an interrupted `chap-devops backup create` can leave it, so it does not answer. `chap-devops up` resumes it. The closing line says `` 1 of 2 components is paused; run `chap-devops up` to resume it ``. |
| `elsewhere` | A DHIS2 recorded with `chap-devops dhis2 use`. `status` does not ask it, and it does not change the exit code. `chap-devops dhis2 show` asks it. |
| `unknown` | It does not answer, and docker could not be asked whether its container runs. |

An OGS line carries two more facts when they can be had, which are the two an
operator would otherwise open its landing page for:

| Cell | Where it comes from |
| --- | --- |
| `3 datasets` | `GET /datasets?f=json`, asked only when `/health` has just answered, with a three-second timeout of its own. |
| `212.0 MB data` | `du -sk /app/data` inside the running container (`docker compose exec -T ogs`), bounded at ten seconds. |

Both are silent when they could not be had - an instance that is down, an older
OGS without the JSON dataset list, a docker that could not be asked - so the
line is the one it has always been rather than one with holes in it. A size is
only read from a container that is running; what the data volume holds while
the container is down is [`chap-devops doctor`](./doctor.md)'s to report, where the
question is how much data a `chap-devops down --volumes` would destroy. Under
`--json` the two are `components[].datasets` and `components[].data_bytes`,
both `null` where the line says nothing.

A deployment with `chap-core` disabled has no chap-core line at all, and
`status` does not exit non-zero over an API that is not meant to be there. Its
closing line counts components rather than models - `both components are up`,
or `` 1 of 2 components is not running; start it with `chap-devops up` `` - because it
has no models to count and the models line would name `chap-devops models enable`,
the one command such a deployment refuses. When all components are up, a hint
names `chap-devops open` for each one that has a page. See
[Standalone OGS](./components.md#standalone-ogs).

Every model the project enables gets a row, registered or not, with its state
taken from the registry and `docker compose ps` together.

| State | Meaning |
| --- | --- |
| `registered` | The container is up, chap-core knows about it, and it has a configured model. `chap-devops models configs` lists the configured models. |
| `registered, not configured` | chap-core knows it, but has no configured model of the version it registered with, so nothing can run it and the Modeling App does not list it. Run `chap-devops models configs sync`. This state does not make `status` exit non-zero. |
| `running, not registered` | The container is up but chap-core has never heard from it. |
| `not running` | The project enables it, but no container exists or it is stopped. |
| `unhealthy` | Its container stopped with an error or restarts again and again. `chap-devops logs <id>` says why. |
| `paused` | Its container is paused, as an interrupted `chap-devops backup create` can leave it, so it does not answer. `chap-devops up` resumes it. |
| `unknown` | It is not registered, and docker could not be asked whether its container runs. |
| `unmanaged` | chap-core has a service registered that this project does not enable. |
| `registered, unreachable` | chap-core knows it, but cannot reach the model's `/health` through its proxy. Usually the model registered with an address chap-core cannot use, such as `localhost` from inside a container. |

`via chap-core` in `REACH` means the model publishes no host port of its own;
the way in is a hint under the table (shown with `-v`), not repeated per row.
In a deployment without chap-core, the cell says `no host port`. A
model that does publish one reads `port 5001`. `--json` is unchanged: it
carries `internal` and the full `http://localhost:5001` as it always has. See
[Ports](./ports.md).

A model whose container is up but which never registered is the interesting
case. chapkit stops trying five attempts into its startup, so one that came up
before chap-core was healthy stays invisible until it is restarted, which is
what its hint says. The hint asks for `chap-devops restart --all <id>` rather than a
plain `chap-devops restart`: nothing about the service has changed, so there is
nothing a restart would recreate on its own, and `--all` is what recreates it
anyway.

### When everything registered

When every model is registered there is nothing to fix. One thing is left to
do, and `-v` shows it as a hint under the closing line:

```text
all 5 models registered
hint: run `chap-devops models test --all` to check they can run
```

Registration is a heartbeat. It says the service is alive and talking to
chap-core, not that it can train or predict - a model whose runtime is broken,
or whose account cannot write, registers exactly like a working one and fails
on the first real job. `chap-devops status` cannot settle that without running the
models, which takes minutes; `chap-devops models test` does, at two levels. See
[Testing a model](./models.md#testing-a-model).

## What `up` means

`up` means chap-core answered *as* chap-core: `/health` has to be JSON with a
`status` field, and `/v2/services` has to parse as `{count, services}`. A bare
200 from something else holding the port, a dev server, a proxy, an older
deployment, is reported as down, naming what answered instead:

```text
chap-core   down   http://localhost:8700   v2.3.1 (pinned)   auth: off
...
error: chap-core at http://localhost:8700 is not responding: port 8700 answers
but it is not chap-core (got text/html)
```

The check is lenient about the fields chap-core sends, since it may add fields,
rename optional ones or leave one empty and none of that should turn
`chap-devops status` into a crash, and strict about who is answering.

A chap-core whose own container is up and failing its healthcheck is a
different answer from a port nobody is listening on, and it says so:

```text
chap-core   down (container unhealthy)   http://localhost:8700   v2.3.1 (pinned)   auth: off
...
error: chap-core at http://localhost:8700 is not responding: ...
why chap is unhealthy:
  sqlalchemy.exc.OperationalError: (psycopg2.OperationalError) ... password authentication
  failed for user "chap"
  the database volume holds a different password than .env (a previous deployment with the
  same name, or --fresh-env); the `volumes` line of `chap-devops doctor` says which, and
  `chap-devops down --volumes` removes the volume if this deployment's data can go
```

The lines are the tail of the container's own log, filtered to the ones that
look like the failure. See
[Troubleshooting](./troubleshooting.md#dependency-failed-to-start-container--is-unhealthy).

## Exit codes and short-circuits

`chap-devops status` exits non-zero when anything this deployment declares is not
where it should be: the API down, a model not registered, or a component not
`up`. One rule for every deployment shape, because a script polling it as a
health gate cannot know which shape it is polling, and a component that died
has to be as visible as a model that did not register.

The rows have already named what is wrong - which models are missing and what
to do about each one, which component is not up - so that exit adds nothing
further; only an API that is not answering prints its one error line, because
nothing else on the screen says why. Under `--json`, that line is a `warning`
in `messages`. `starting` counts as not up: a component
whose container is running but not answering is a deployment that is not ready,
whatever it will be a moment later.

A project whose containers do not exist at all skips the model table: nothing
can have registered with a chap-core that has never started. With a chap-core
elsewhere, the table stays: that chap-core can run while nothing runs here. A
deployment that is chap-core and nothing else is then the one line

```text
Chap is not running; start it with `chap-devops up`
```

A deployment that has components prints their rows first and puts that line
under them, in the shape a running deployment has. The rows are read from
`.chap-devops/components.yaml` rather than from docker, so they are known whether
anything is up or not, and they say the one thing the single line cannot: which
components this deployment is made of, and where each of them will answer.

```text
ogs   not running   http://localhost:8790
s3    not running   internal

nothing in this deployment is running; start it with `chap-devops up`
```

That wording is the other half of it: a deployment chap-core is not a component
of is never told that Chap is not running, because there is no Chap in it to be
running.

If docker cannot be asked, for example because it does not answer within 30
seconds, a row that would say `not running` says `unknown`. One warning gives
the reason, and the closing line does not say that nothing runs:

```text
warning: could not ask docker about this deployment: `docker compose ps -a --format json` did not answer within 30 seconds
chap-devops does not know what runs in this deployment; `chap-devops doctor` checks docker
```

`--url` turns the short-circuit off, because then the question is about that
API and not about this machine. `--url` also overrides the default of
`http://localhost:<api_port>`, and `--timeout SECONDS` (5 by default) bounds
each request.

## Never silent

Every command ends with a line saying what it did or found, plus the next step
when there is one; empty output is a bug.

- `chap-devops logs` on a deployment that was never started says so instead of
  printing nothing, and fails, where bare `docker compose logs` prints nothing
  and exits 0.
- `chap-devops logs SERVICE` lists the services when `SERVICE` is not one of them.
- `chap-devops down` reports how many containers it stopped, and that the volumes are
  still there, under the compose project name they are prefixed with;
  `chap-devops down --volumes` reports the volumes it removed, by name.
- `chap-devops up` ends with which services it started or recreated and which it left
  alone.
- `chap-devops docker pull` says how many images it pulled.
- `chap-devops docker ps` on a deployment with no containers says
  `` nothing is running for this deployment; start it with `chap-devops up` `` rather
  than printing a bare header.

- `chap-devops models test` prints a header saying which level is being run, one row
  per model with the verdict, the time and what happened, and a closing line
  that counts the three buckets; a model that could not be tested says why and
  what to do about it rather than being left out.

Output that reads as status verifies what it claims rather than assuming it.
Where something is wrong there is one summary line and one hint per problem,
instead of the same fact three times over.

## Output

On a terminal, tables, status words, and the `error:` and `warning:` labels
have color. Piped into a file or another program, the output is plain text.
stdout and stderr are separate: `2>err.log` writes plain text to the file, and
stdout keeps its color. `--no-color`, or `NO_COLOR` in the environment, turns
the color off.

### Levels

Each line that a command prints when it is done has a level:

| Level | What it says | Where it goes | Shown |
| --- | --- | --- | --- |
| `info` | What the command did or found, and a step you must do next (`run \`chap-devops up\` to apply`). | stdout | always |
| `warning` | Something that needs attention. The command still worked. | stderr, after `warning:` | always |
| `hint` | Background and optional next commands: the files that were written, where a value came from, a command that shows more. | stdout, after `hint:` | with `-v` |

The lines print in the order of the report, so a warning comes after the lines
above it, not first.

Errors are not a level. A command that fails prints the error on stderr and
exits with a code that is not 0.

Two commands use stdout for something else: `chap-devops api` for the response
body, and `chap-devops chap` for the output of chap. They print every line on
stderr, with the same levels. Under `--json`, `chap-devops api` prints the
lines on stderr as `{"messages": [...]}`.

A short example. Without `-v`, `chap-devops models expose` prints two lines:

```text
$ chap-devops models expose chapkit-simple-multistep-model
exposed chapkit-simple-multistep-model on http://localhost:5001
run `chap-devops up` to apply
```

With `-v`, the hints are there too:

```text
$ chap-devops -v models expose chapkit-simple-multistep-model
exposed chapkit-simple-multistep-model on http://localhost:5001
hint: wrote compose.chapkit-simple-multistep-model.yml
run `chap-devops up` to apply
```

### Verbosity

| Flag | Shows |
| --- | --- |
| (none) | The `info` and `warning` lines. |
| `-v`, `--verbose` | Also the `hint` lines. |
| `-vv` | Also the trace on stderr: each external command, each HTTP request with its status and time, the registry source, and the files that `sync` compared. |
| `-d`, `--debug` | Everything `-vv` shows, and also the response bodies (cut to 2 KB), the raw `docker compose ps` JSON, and the path of the project state that the command read. |

`-V` is not a verbosity flag: `chap-devops -V` (`--version`) prints the version of
chap-devops. The trace never goes to stdout, so `-vv` and `-d` never change what a
script reads:

```text
$ chap-devops -vv status
$ docker compose -f /srv/chapx/compose.yml -f /srv/chapx/compose.chap-devops.yml -f /srv/chapx/compose.marketplace.yml ps -a --format json
asking chap-core at http://localhost:8700
GET http://localhost:8700/health
GET http://localhost:8700/health -> 200 in 12ms
GET http://localhost:8700/v2/services
GET http://localhost:8700/v2/services -> 200 in 8ms
GET http://localhost:8700/system/info
GET http://localhost:8700/system/info -> 200 in 3ms
chap-core   up   http://localhost:8700   2.9.0   auth: on
```

A token never shows in the trace: a request with a token shows
`Authorization: Bearer <token>`, so a `-vv` or `-d` transcript is safe to
paste into an issue.

### With `--json`

`--json` shows all the levels, whatever the verbosity. The document of a
command that uses levels has a `messages` list with every line and its level:

```json
{
  "host_port": 5001,
  "id": "chapkit_simple_multistep_model",
  "messages": [
    {"level": "info", "text": "exposed chapkit-simple-multistep-model on http://localhost:5001"},
    {"level": "hint", "text": "wrote compose.chapkit-simple-multistep-model.yml"},
    {"level": "info", "text": "run `chap-devops up` to apply"}
  ],
  "ok": true,
  "previous": null,
  "service_id": "chapkit-simple-multistep-model",
  "url": "http://localhost:5001",
  "written": ["/srv/chapx/compose.chapkit-simple-multistep-model.yml"]
}
```

A script reads the fields of the document. The `messages` are the same words
that a person sees, so a script can show them or keep them in a log.

### Global options

These options work on every command, before or after the command name.
`chap-devops <command> --help` lists them under "Global options":

| Option | What it does |
| --- | --- |
| `--json` | Prints one JSON document on stdout, with all the levels. |
| `--no-color` | Prints no color. `NO_COLOR` in the environment does the same. |
| `-v`, `-vv`, `-d` | Sets the verbosity, as in the table above. |
| `-C DIR` | Uses the deployment in `DIR`, or in a directory above it. |

The registry options (`--registry-url`, `--offline`, `--cache-dir`) are also
accepted everywhere, so `chap-devops --offline init` works. The help lists them under
"Registry options" only for the commands that use them:

- All three: `init`, `run`, `stop`, `models` and its subcommands (not `models
  new` and `models dev`), `components
  enable`, `components disable`, `registry`, `sync`, `update`, `up`,
  `backup restore`, `chap`, `doctor`, `auth enable`, `auth disable`, `auth
  rotate` and `dhis2 connect`.
- `--offline` only: `chapkit` and `dhis2 apps`.
- `--offline` and `--cache-dir`: `self update`.

On the other commands they change nothing but the once-a-day notice that a
newer release exists: `--offline` stops it, and `--cache-dir` is where it keeps
its record.

## `--json`

`--json` works on every command except `chap`, `chapkit` and `completions`, and
prints exactly one document on stdout. A line the wrapper has to say for itself goes to stderr there, so a parser's stdin stays
that one document. Warnings always go to stderr for the same reason, and an
error under `--json` is a JSON object with `error` and `causes`.

```sh
chap-devops --json status | jq '.models[] | select(.state != "registered")'
chap-devops --json status | jq '.components'   # one entry per enabled component
chap-devops --json docker ps
chap-devops --json docker config        # the merged configuration as JSON
```

`chap-devops chap` and `chap-devops chapkit` reject `--json`: they print the output of
another program, so there is nothing to serialise. `chap-devops completions` prints
a shell script and ignores it. `chap-devops models` with `--json` prints the list
and does not open the terminal UI.

The Docker wrappers exit with Compose's own exit code, so `chap-devops up` is a
drop-in for `docker compose up` in a script.
