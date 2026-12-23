# Ports

## One published port

A deployment of chap-core and models publishes **one** host port: chap-core's
API, 8700 by default and `chap-devops init --api-port N` otherwise. Nothing else in it
needs one. The opt-in [components](./components.md) are the exception, and each
one publishes a well-known port of its own: see
[Component ports](#component-ports).

chap-core reaches each model over the compose default network at
`http://<service_id>:8000`, and that internal URL is what a model registers
with. PostgreSQL and Valkey sit on a second network that model services never
join.

So a model service only gets `expose: ["8000"]`, which declares the container
port without asking the host for anything.

That one port is open to whatever can reach it, unless the deployment has an API
token: see [Authentication](./auth.md). In a new deployment, only this machine
can connect to it. To let other machines connect, see
[Who can connect](#who-can-connect).

## Reaching a model

Two ways:

```sh
# through chap-core's read-only proxy, no host port needed
curl http://localhost:8700/v2/services/chapkit-simple-multistep-model/run/api/v1/info
open http://localhost:8700/v2/services/chapkit-simple-multistep-model/run/docs

# or give that model a port of its own
chap-devops models expose chapkit-simple-multistep-model            # lowest free port, 5001 up
chap-devops models expose chapkit-simple-multistep-model --port 5010
chap-devops models unexpose chapkit-simple-multistep-model          # and take it away again
chap-devops up                                           # apply either change
```

In a deployment without chap-core there is no proxy, so a model gets a host
port when it is enabled, from the same range; see
[Model services without chap-core](./components.md#model-services-without-chap-core).

`expose` and `unexpose` only rewrite the overlay's `ports:`; they never
re-resolve the version, so they are safe on a deployment running a build you do
not want moved. `chap-devops models enable ID --port N|auto` does the same thing
while enabling.

`chap-devops models list` shows either the port or `via chap-core`, `chap-devops status`
says the same in its `REACH` column, and
`chap-devops models info ID` prints the proxy URL for a model with no port of its
own. Without chap-core, the two tables say `no host port`, and `unexpose`
refuses. In the terminal UI (`chap-devops models`), `p` opens a prompt on the row under the cursor that takes
a port number, `auto`, or nothing at all, and `P` takes the port away.

`p` works the same way on the components page of the terminal UI, with a narrower
prompt: a number, or an empty line or `none`, and **not** `auto`. `auto` means
the lowest free port in the model range, and a component publishes a well-known
port of its own outside it, so there is nothing for `auto` to pick from. `p` on
`chap-core` is refused rather than prompted - its host port is the API port,
which `CHAP_API_PORT` in `.env` sets - and the footer names that line instead. See
[The components page](./models.md#the-components-page).

Model ports come from the range 5001 to 5999. `init --port-base N` moves the
range: it starts at N and ends at N + 998, or at 5999 if that is higher, and it
never goes past 65535. `port_range` in `.chap-devops/project.yaml` holds the two
numbers. A port has to be free twice over: unclaimed by
`.chap-devops/models.yaml`, by every `compose*.yml` in the directory and by
chap-core's API port as `.env` sets it, and with nothing on the machine
listening on it. So two models never collide, and
neither does a model and something else you are running. `--port N` claims one
explicitly, and the command fails if it is taken.

## Which address a model port is published on

A model port is published on the address of the deployment, which is this
machine only in a new one: see [Who can connect](#who-can-connect). Models
have no login. `--bind` names another address for one model:

```sh
chap-devops models enable chapkit_simple_multistep_model --port auto --bind 127.0.0.1
chap-devops models expose chapkit_simple_multistep_model --bind 127.0.0.1   # an enabled one
chap-devops models add ghcr.io/org/model:latest --port auto --bind 127.0.0.1
```

The overlay then publishes `"127.0.0.1:5001:8000"`, which only this machine's
own processes can reach: `docker port <container>` shows `127.0.0.1:5001`. A
model's own `--bind` is recorded as `bind:` in `.chap-devops/models.yaml` and wins over
the deployment's `model_bind:` in `.chap-devops/project.yaml`. The deployment that
`chap-devops run` keeps sets `model_bind:` to `127.0.0.1`. With neither, the port
follows `CHAP_BIND_ADDRESS` in `.env`. `--bind 0.0.0.0` asks for every
address, which is how one model leaves a loopback default. An IPv6
address is written bare (`--bind ::1`) and rendered in brackets.
[`chap-devops run`](./run.md) groups publish every model on `127.0.0.1`.

The URLs chap-devops prints say `localhost`, or the address in
`CHAP_BIND_ADDRESS` if it names one interface. For a model with a `--bind` to
one LAN address, use that address instead.

A model registered with a chap-core elsewhere must stay reachable from it:
chap-core calls it back on its host port, and a loopback-only port does not
answer a container. `chap-devops sync` warns when a model is set up that way and
names the `expose --bind 0.0.0.0` that undoes it.

## Component ports

A component publishes a well-known port of its own rather than one from the
model range:

| Component | Default host port | Why that one |
| --- | --- | --- |
| `ogs` | 8790 | OGS serves a web interface as well as an API, so it is published. |
| `s3` | none | OGS reaches the object store at `http://s3:9000` inside the deployment; nothing out here needs it. |
| `dhis2` | 8780 | Not the container's 8080, which a DHIS2 already running on this machine likely holds. DHIS2 is a web application people log into. |

A component port that one of this deployment's own models already publishes
is warned about when it is set, whether or not that model is up, with the next
free port as the way out: `chap-devops up` could not start both.

Each is set at creation time or afterwards, and `none` is how any of them is
kept off the host entirely:

```sh
chap-devops init mychap --with ogs,s3 --ogs-port 9010 --s3-port 9002
chap-devops init mychap --with ogs --ogs-port none        # reachable only inside
chap-devops init mychap --with dhis2 --dhis2-port 18080
chap-devops components enable ogs --port 9010             # or afterwards
chap-devops components enable dhis2 --port none           # behind a reverse proxy
```

`--ogs-port`, `--s3-port` and `--dhis2-port` each need their component: asking
for a port for something this deployment is not getting is refused rather than
silently ignored, because a port that quietly did nothing would leave you
waiting for a service on an address no file mentions.

`chap-devops open NAME` opens the component at that port in a browser - and says so
rather than opening anything when the component publishes none. See
[Reaching a component from a browser](./components.md#reaching-a-component-from-a-browser).

8000, 8080 and 9000 are what most development servers default to, so chap-devops's
own services start one block away from them: chap-core on 8700, DHIS2 on 8780
and OGS on 8790, while inside the deployment they keep their container ports
(`http://chap:8000`, `http://ogs:9000`). Two deployments on the same defaults
still collide with each other. Neither the `init` probe nor `chap-devops components
enable` refuses a taken port; both warn, name a free one, and put the way out
on the same line:

```text
warning: port 8780 is also used by demo (/home/me/demo), which is not running; run only one of them at a time, or run `chap-devops components enable dhis2 --port 8781`
```

`chap-devops components enable` probes the port it is given the same way `init` does,
and warns rather than refuses:

```text
enabled ogs on http://localhost:8790
warning: port 8790 is already in use on this machine (needed by ogs); free it, or run `chap-devops components enable ogs --port 8791`
run `chap-devops up` to apply
```

A warning, because the listener is often something you are about to stop, and
because nothing is started here: `chap-devops up` is where a taken port becomes a
refusal. A port one of this deployment's own running services publishes now
is not a conflict at all. As at `init`, a port no one is listening on but
another deployment on this machine claims gets the same line with that
deployment named.

Two services of one deployment can also have the same port, for example after
`init --with ogs --api-port 8790`. They can never both start. `init` warns, and
the port line of `chap-devops doctor` fails:

```text
warning: port 8790 (needed by ogs) is also published by chap in this deployment, so `chap-devops up` cannot start both; run `chap-devops components enable ogs --port 8791`
```

## How the API port is set

The API's port is not an edit of `compose.yml`. That file is upstream's, byte
for byte. `chap-devops sync` renders a small `compose.chap-devops.yml` next to it and puts
it in the `-f` list:

```yaml
services:
  chap:
    ports: !override
      - "${CHAP_BIND_ADDRESS:+${CHAP_BIND_ADDRESS}:}${CHAP_API_PORT:-8700}:8000"
```

`!override` (Compose 2.24.4+, which is why that is the supported minimum)
replaces chap's own mapping rather than adding to it, which is why the API ends
up on exactly one port; a file listed in `include:` could not do that at all,
which is why `compose.chap-devops.yml` is a separate `-f` entry rather than part of
the umbrella.

The port comes from `api_port` in `.chap-devops/project.yaml`, and `CHAP_API_PORT` in
`.env` overrides it without touching `.chap-devops/`.

Because Compose reads `.env` last, that line wins - and `chap-devops` follows it, so
the CLI and Compose always talk about the same port. It is the port
`chap-devops status` probes (unless `--url` names another), the port `chap-devops up`'s
preflight reserves, and the port `chap-devops doctor` checks - and the checklist names
the file it came from when the two disagree:

```text
ok    api port                   18000 is free (from .env, over the 8700 recorded in .chap-devops/project.yaml)
```

`chap-devops status --json` carries the same answer as two fields, `api_port` and
`api_port_source` (`env` or `project`). A `CHAP_API_PORT=` line that is
commented out, empty or not a port is not an override, and the recorded value
stands.

`init` never rewrites a `.env` it finds, since the database password in it
outlives the rest, so

```sh
chap-devops init --api-port 8710 --force
```

over an existing deployment moves `.chap-devops/project.yaml` and `compose.chap-devops.yml`
and then warns that the older `CHAP_API_PORT=` line is still what Chap
will use. Edit that line, or pass `--fresh-env` (which rotates the database
password too; see the [`.env` contract](./concepts.md#the-env-contract)).

That is why every message about a busy API port - from `init`, `up`'s
preflight and `doctor` - names that `.env` line and not `init --force`: the
line is there from the first `init` on, so it is the one edit that moves the
port.

`CHAP_API_PORT` is written as an active line even at 8700, so the one published
port is discoverable by reading `.env`.

## Who can connect

`CHAP_BIND_ADDRESS` in `.env` is the address that every host port of the
deployment is published on: chap-core, OGS, the object store, DHIS2 and the
models. `init` writes it, and its closing lines say who can connect:

```text
network: only this machine can connect; for other machines, set `CHAP_BIND_ADDRESS=0.0.0.0` in `.env`, then run `chap-devops up`
```

| Value | Who can connect |
| --- | --- |
| `127.0.0.1` | This machine only. This is the default of a new deployment. |
| `0.0.0.0` | Every machine that can reach this one. |
| One address, such as `10.0.0.7` | Machines that can reach that address. `localhost` does not answer then, and `chap-devops` prints and uses that address. |

To set it for a new deployment, use `--host` (`--bind` is the same option):

```sh
chap-devops init mychap --host 0.0.0.0 --api-token
```

To change it later, edit the line in `.env` and start the deployment again:

```text
CHAP_BIND_ADDRESS=0.0.0.0
```

```sh
chap-devops up
```

`up` creates the containers again with the new address. Their data stays. Write
an IPv6 address in brackets in `.env`: `[::1]`.

If the API answers on the network, give it a token with `chap-devops auth enable`.
`init` warns when it has none. OGS and the models have no login. On Linux, a
port that Docker publishes is open even when `ufw` blocks it.

With `127.0.0.1`, these do not reach the deployment:

- a DHIS2 or a browser on another machine;
- a model on another machine that registers with this chap-core;
- on Linux, a container of another deployment that uses `host.docker.internal`.

A DHIS2 or a model in the same deployment is not affected: it uses the compose
network. A reverse proxy on this machine is not affected either.

There are three cases where `init` does not write `127.0.0.1`:

- `--chap-core-url` with a chap-core on another machine, or on Linux in a
  container. It calls the models back on their host ports, so `init` writes
  `0.0.0.0`.
- `--adopt`, when the old `.env` sets the address. The new one keeps it.
- `--fresh-env`, when the old `.env` sets the address. The new one keeps it.

If `.env` has no `CHAP_BIND_ADDRESS` line, the ports are published on every
address. `init --force` keeps `.env`, so `--host` then changes nothing, and a
warning names the line to set.

## The preflight

`chap-devops up` checks that every host port this deployment is about to publish is free
before it calls Docker, and refuses with one line per conflict:

```text
error: 2 host ports this deployment needs are already in use; nothing was started
  port 8700 is already in use on this machine (needed by chap); free it, or set CHAP_API_PORT=8701 in `.env`
  port 5001 is already in use on this machine (needed by chapkit-simple-multistep-model); free it, or run `chap-devops models expose chapkit-simple-multistep-model --port auto`
  or run `chap-devops up --no-preflight` to hand the conflict to Docker
```

Docker finds the same conflict eventually, several seconds in and named after a
container rather than a port.

- A port that a running container of this deployment publishes now is
  skipped, so `chap-devops up` on a running deployment stays a no-op. If the
  recreate moves a running service to another port, the check looks at the
  new port.
- `chap-devops up --no-preflight` hands the question back to Docker.
- A port that another running chap-devops deployment publishes is named with that
  deployment and the command that stops it, and at a terminal `up` offers to
  stop it and start this one instead; `chap-devops up --replace` does that without
  asking. A stopped deployment is not named, and `--replace` does not stop it. See
  [A host port is already in use](./troubleshooting.md#a-host-port-is-already-in-use).
- `chap-devops init` probes the API port too, but only warns: the process holding it
  is often a previous deployment you are about to replace. It warns as well
  when nothing is listening and another deployment already uses that port -
  one in a directory beside the new one, or one Docker has started at least
  once from anywhere - naming it and the first port above that neither a
  listener nor another deployment holds. Both stay warnings, and 8700 stays
  the default: `chap-devops init hello1 && chap-devops init hello2` writes two deployments
  on one port that take turns, and `--api-port N` or `CHAP_API_PORT` in `.env`
  moves either one. The same goes for a component's port, such as the one
  `ogs` publishes. A deployment written somewhere else and never started is in
  neither search, so that collision still waits for `chap-devops up`.

The probe is a bind, not a connect, so it needs no privileges and leaves
nothing behind: a listening socket has no `TIME_WAIT`. It takes four binds
rather than one, because `std` sets `SO_REUSEADDR` on Unix and on BSD (macOS
included) that lets a wildcard bind succeed next to a loopback-only listener
and the other way round. Only the same address reliably collides, so every
address Chap could be published on is tried in turn.

## Internal-only models and the proxy URL

`via chap-core` - in `chap-devops status`, in `chap-devops models list` and in the
`PORT` column of the terminal UI - means the model publishes no host port of its own.
The way in is chap-core:

```text
http://localhost:8700/v2/services/<service_id>/run/
```

`chap-devops -v status` prints that line once, under the table, rather than repeating a
URL per row. `chap-devops models info ID` prints the model's own proxy URL. The
model's chapkit endpoints hang off it, so `/run/api/v1/info` and `/run/docs`
both work.
