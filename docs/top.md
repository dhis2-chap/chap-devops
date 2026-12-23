# Watching everything: chap-devops top

`chap-devops top` shows every chap-devops deployment on this machine as one tree that keeps
itself up to date: the deployments made with `chap-devops init` and the
[`chap-devops run` groups](./run.md) alike, each with its services under it -
chap-core and its worker and databases, DHIS2, OGS, the object store and the
models - and what each container is doing.

```text
chap-devops · top                                     2 deployments · 7/11 running · 18:11:59, every 2 s
╭ Deployments ─────────────────────────────────────────────────────────────────────────────────────────╮
│ DEPLOYMENT / SERVICE               STATE               CPU      MEMORY    URL                        │
│──────────────────────────────────────────────────────────────────────────────────────────────────────│
│ ▾ mychap  init                     6/10 running                           /home/me/mychap            │
│ ├─ chap                            running (healthy)   6.52%    442.9MiB  http://localhost:8700      │
│ ├─ postgres                        running (healthy)   0.02%    35.27MiB                             │
│ ├─ redis                           running (healthy)   0.28%    12.56MiB                             │
│ ├─ worker                          running (healthy)   101.79%  1.118GiB                             │
│ ├─ dhis2                           running (starting)  22.82%   1.982GiB  http://localhost:8780      │
│ ├─ dhis2-db                        running (healthy)   0.04%    71.71MiB                             │
│ ├─ dhis2-dump                      done                                                              │
│ ├─ dhis2-prep                      done                                                              │
│ ├─ ogs                             not created                            http://localhost:8790      │
│ ├─ auto-arima-chapkit              created                                http://localhost:8700/v2/s~│
│ ├─ auto-arima-chapkit-init         exited (1)                                                        │
│ └─ chapkit-simple-multistep-model  exited (137)                           http://localhost:8700/v2/s~│
│ ▾ run/trial  run                   1/1 running                                                       │
│ └─ chapkit-ewars-model             running (healthy)   0.43%    108.9MiB                             │
│──────────────────────────────────────────────────────────────────────────────────────────────────────│
│ chap  442.9MiB / 31.29GiB                                                                            │
╰──────────────────────────────────────────────────────────────────────────────────────────────────────╯
 [j/k] move  [space] fold  [l] log  [r] refresh  [?] help  [q] quit
```

| Key | What it does |
| --- | --- |
| `j`/`k`, the arrows | Move the cursor, or scroll the log. |
| `g`/`G`, Home/End | Go to the first or the last line. |
| PageUp/PageDown, `ctrl-u`/`ctrl-d` | Jump a page. |
| space, Enter | Fold or unfold the deployment under the cursor. |
| `l` | Open or close the [log](#the-log) of the service. |
| `tab` | Go to the log, or back to the tree. |
| `s` | [Stop the model](#stop-a-model) under the cursor. |
| `r` | Look at docker again now, not at the next tick. |
| `?` | Show the keys. |
| `esc` | Close the log. With no log open, quit. |
| `q`, `ctrl-c` | Quit. |

The key bar shows only the keys that do something where the cursor is. A narrow
terminal shows fewer of them, and `?` shows them all.

`--interval SECONDS` (2 by default, at most 3600) sets how often docker is asked. Docker is
asked from a thread of its own, so a slow daemon never holds up a key.

`--no-color`, or `NO_COLOR` in the environment, turns the color off. The screen
shows no `-vv` trace.

## The states

| State | What it means |
| --- | --- |
| `running (healthy)`, `running (starting)`, `running (unhealthy)` | The container runs, with the result of its health check. |
| `created` | The container exists and did not start. Often a service that it waits for failed. |
| `exited (N)`, `restarting (N)` | The container ended with the exit code `N`. |
| `done` | A one-shot, such as `dhis2-dump`, did its task. It is not in the count of the deployment. |
| `not created` | The service is in the deployment and has no container. `chap-devops up` creates it. |
| `stopping` | The stop that you asked for is not complete. |

The `-init` container of a model shows only when it failed. That failure is the
reason that the model does not start.

If docker does not answer, the last tree stays on the screen, with its time. The
reason is above the key bar: `could not ask docker: ...`.

## A narrow terminal

The name of a service is always complete. When the terminal is too narrow, the
columns go in this order: URL, MEMORY, CPU, STATE. What the columns leave out of
the row under the cursor is in the lines under the tree. On a wide terminal,
MEMORY also shows the limit, and the tree also shows the id of each model.

## The log

`l` shows the last 200 lines of the log of the service in a pane under the tree,
without color codes. The pane starts at the end of the log and gets new lines at
each look at docker. When you scroll up, the rows that you read stay, and the
border says how many rows are below.

With `tab`, the keys go back to the tree and the pane stays open. It then shows
the log of each service that the cursor goes to. A service that wrote nothing has
`no log lines`.

## Stop a model

`s` stops the model under the cursor, after a `y`. It is the same as
`chap-devops stop`: it takes the model out of its deployment, and `chap-devops up` no
longer starts it. The data of the model stays. `chap-devops run` or
`chap-devops models enable` brings it back.

The other keys work while the model stops. If you quit before the stop is
complete, `chap-devops top` closes the screen, waits for the stop and says what it
did. If docker refuses the stop, the screen says so and names the command that
removes the container.

Only a model stops here. A deployment stops with `chap-devops -C DIR down`, which the
screen names.

## Recording CPU and memory

`chap-devops top --record FILE` shows no screen. It looks at docker at each
interval and adds one JSON line for each container to `FILE`. Use it while a load
test or a long backtest runs, to see what each container used over time:

```sh
chap-devops top --record usage.jsonl --interval 5 --duration 600
```

The recording stops after `--duration` seconds, or at Ctrl-C. If docker stops
for a while, the recording has a gap and a warning says so. If docker does not
answer the first time, the recording ends with an error. At the end,
`chap-devops top` says how much it wrote:

```text
recorded 51 samples in 3 ticks over 6 s to `usage.jsonl`
```

A line has the fields below. A container that is not running has no `cpu_percent`
and no memory fields.

| Field | What it holds |
| --- | --- |
| `unix`, `time` | When docker was asked: Unix seconds, and the same time in this machine's zone. |
| `deployment`, `service`, `role`, `model` | Which container it is, as in the tree. |
| `state` | docker's state, such as `running` or `exited`. |
| `cpu_percent` | `docker stats` CPU, in percent of one core: `250.0` is two and a half cores. |
| `memory_bytes`, `memory_limit_bytes` | The memory the container uses, and its limit. |

The file is appended to, so two recordings to the same file make one longer
recording. One `docker stats` look takes about two seconds, so ticks can come
less often than `--interval` asks. Use the `unix` field, not a count of
ticks, for the time axis.

```sh
jq -r 'select(.service == "worker") | [.time, .cpu_percent, .memory_bytes] | @tsv' usage.jsonl
```

## How it finds them

Every container chap-devops starts carries labels that say what it is (see
[Container labels](./concepts.md#container-labels)), so one
`docker ps -a --filter label=io.github.dhis2-chap.chap-devops.role` finds them all, on any
deployment, wherever its directory is. Compose's own labels say which
deployment and which service each one is, and the directory compose ran in;
from that directory `chap-devops top` reads the deployment's state for the URLs. A
deployment whose directory is gone still shows, without them.

The deployment the command runs in, and every `chap-devops run` group with a model
enabled, show even with no container. A group with no model is left out. The
services come from the compose files of the deployment, so each one that has no
container is in the tree as `not created`.

## In a script

Off a terminal - piped, or under `--json` - `chap-devops top` prints one snapshot of
the same tree and exits:

```sh
chap-devops top --json | jq '.deployments[] | {name, kind, services: [.services[] | {service, state, cpu}]}'
```

Each deployment has `project` (the compose project name), `name`, `kind`
(`init` or `run`), `group`, `dir` and `services`; each service has `service`,
`role`, `model`, `state`, `exit_code`, `health`, `cpu`, `memory` and `url`. `state`
is docker's own word, or `not created`: a one-shot that is done has `exited`
and the `exit_code` 0. If docker does not answer, the command fails. For the models
of one deployment with their registration state, [`chap-devops ps`](./run.md) and
`chap-devops status` say more.
