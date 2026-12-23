# Jobs and the API

chap-core does everything slow on a worker: building a dataset, backtesting a
model, making a prediction. Each one of those is a *job*, and `/v1/jobs` is
where a deployment records what it has been asked to do. The Modeling App
starts jobs and watches them; `chap-devops jobs` is the same view from a terminal,
and `chap-devops api` is how a job is started from one.

```sh
chap-devops jobs                    # what this deployment has been doing
chap-devops jobs logs <id>          # why one of them failed
chap-devops api GET /v1/jobs        # the same list, unrendered
```

## What `chap-devops jobs` reports

One row per job, newest first, with a running job ahead of a finished one that
was queued in the same second:

```text
ID           TYPE             NAME                                   STATUS   QUEUED   DURATION
e3e9f243...  create_backtest  eval-chapkit-rwanda-malaria-bym-model  FAILURE  30m ago  10s
501d5b5d...  create_backtest  eval-chapkit-ghr-model                 SUCCESS  33m ago  2m 9s
0fa57ec9...  create_dataset   eval-chapkit-5ou-202101-202312         SUCCESS  47m ago  2s

3 jobs: 2 done, 1 failed
run `chap-devops jobs logs e3e9f243-2492-47cf-9d02-7de886154f70` to see why
```

After the evaluations and the forecast of [the Modeling App walk](./modeling-app.md),
the list was:

```text
ID           TYPE                       NAME                                       STATUS   QUEUED   DURATION
9d70cffa...  create_prediction          Multistep Laos dengue forecast prediction  SUCCESS  2m ago   6s
cfa5a546...  create_backtest_from_data  Multistep Laos dengue (Copy)               SUCCESS  4m ago   21s
dca52fb6...  create_backtest_from_data  Multistep Laos dengue                      SUCCESS  6m ago   24s

3 jobs: 3 done
```

`chap-devops jobs show <id>` prints the fields of one job: for a failed job the
error, then the times in local time, and what chap-core v2.4.0 and later record
about the dataset, the configured model, its parameters and who created it.
`--json` gives every field that chap-core sent. A failed job adds the
`chap-devops jobs logs` step. For the other statuses, the next commands are hints,
shown with `-v`: for a finished job, the row in chap-core's database and the
`chap-devops api` request that reads it.

| Column | What it holds |
| --- | --- |
| `ID` | The job id, cut to its first eight characters while those tell the listed jobs apart, and printed in full when they do not. Every subcommand takes the short form. |
| `TYPE` | chap-core's own job type: `create_dataset`, `create_backtest`, `create_backtest_from_data`, `create_prediction`, `run_baseline`. |
| `NAME` | The name whoever started the job gave it, which is the only field a person chose. |
| `STATUS` | The worker's state, unchanged. See the table below. |
| `QUEUED` | How long ago chap-core queued the job. |
| `DURATION` | The time from the queue to the end, for a job that has finished. `-` until then. |

chap-core does not record when a worker starts a job: its `start_time` is the
time when it queued the job (`BUGS.md`). Thus `DURATION` is the wait and the run
together.

From chap-core v2.5.0, a backtest also starts one `run_baseline` job for
each model built into chap-core, named `baseline/<model>`
(`<dataset>/baseline/<model>` on `master`). chap-core starts them once for each
backtest setup, so that every model can be compared with the baselines. Thus
one backtest can show as five jobs (four before chap-core v2.7.0).

`--status` filters (repeat it for more than one), `--type` filters by job type
and `--limit` keeps the newest N after the ordering, so `chap-devops jobs --limit 5`
is the five most recent. The filters work with or without the `list` verb:
`chap-devops jobs --status FAILURE` and `chap-devops jobs list --status FAILURE` are the
same command. If a filter leaves nothing, the command says `no job matches the
filters`.

`--json` prints `{"jobs": [...], "messages": [...]}`, with or without a filter.
`jobs` has the documents that chap-core sent, in the order of the table, with
the fields that this CLI does not show still in them.

## The status values

chap-core passes its worker's states through untouched, so the set is Celery's.
`chap-devops jobs` groups them into the four things the closing line counts:

| Status | Counted as | Meaning |
| --- | --- | --- |
| `PENDING` | running | Queued; no worker has started it. |
| `STARTED` | running | A worker is on it. |
| `RETRY` | running | It failed and the worker is trying again. |
| `SUCCESS` | done | Finished, and its result is in chap-core's database. |
| `FAILURE` | failed | It raised. `jobs show` gives the error, and `jobs logs` the whole text. |
| `REVOKED` | cancelled | Stopped by `chap-devops jobs cancel` or by the Modeling App. |

A status this CLI has never seen is counted as running: a new state is far more
likely to be a new way of being in flight than a new way of being finished.

## Where the error text lives

From chap-core v2.4.0, a failed job has an `error`: the message of chap-core's
own exception. `chap-devops jobs show` prints it. What the model said is in
`GET /v1/jobs/{id}/logs`, which holds chap-core's own log lines, then the model
container's stdout, then its stderr behind a `--- stderr ---` line, and finally
the Python traceback. It is not in `chap-devops logs`, because the model wrote it
inside a chapkit job that chap-core polled.

```sh
chap-devops jobs logs e3e9f243 --tail 20
```

```text
job e3e9f243-2492-47cf-9d02-7de886154f70 FAILURE (create_backtest eval-chapkit-rwanda-malaria-bym-model)
...
sh: 1: /usr/local/lib/R/site-library/INLA/bin/linux/64bit/inla.mkl.run: Permission denied
Error in inla.inlaprogram.has.crashed() :
  The inla-program exited with an error. Unless you interupted it yourself, please rerun with verbose=TRUE and check the output carefully.
Execution halted

stderr: The inla-program exited with an error. Unless you interupted it yourself, please rerun with verbose=TRUE and check the output carefully.
```

The log itself is the only thing on stdout, so it pipes into `grep` or `less`
unchanged. The line naming the job is on stderr, and so is the `stderr:` hint -
the last line of the `--- stderr ---` section that names an error, skipping the
warnings and the runtime's `Execution halted`. It is a best-effort read of
whatever the model wrote, printed only for a job that failed; the log above it
is the authority.

`--tail N` cuts the printed log to its last N lines. The hint is still read
from the whole log, so shortening the output never hides the reason.

## Stopping and forgetting a job

```sh
chap-devops jobs cancel <id>   # ask the worker to stop
chap-devops jobs delete <id>   # drop a finished job from the list
```

Both print the sentence chap-core answers with. `delete` on a job that is still
running is refused by chap-core with a 400, which `chap-devops` reports as
`job <id> is still running; cancel it first`.

## `chap-devops api`: one request, authenticated

```text
chap-devops api METHOD PATH [--data JSON|@FILE|-] [--url URL] [--raw] [--timeout SECONDS]
```

`chap-devops api` is `curl` with the three things that are tedious to get right
filled in: the base URL of *this* deployment, the `Authorization: Bearer`
header from its `.env`, and an exit code that distinguishes Chap being down
from Chap saying no.

| Part | Rule |
| --- | --- |
| `METHOD` | `GET`, `POST`, `PUT`, `PATCH` or `DELETE`, in any case. Anything else is a usage error before a byte is sent. |
| `PATH` | Starts with `/`, and may carry a query string: `/v1/analytics/evaluation-entry?backtestId=3&quantiles=0.5`. |
| `--data` | The JSON body: inline, `@path` to read a file, or `-` to read stdin. It is checked as JSON here and then sent byte for byte, with `Content-Type: application/json`. |
| `--url` | Talk to another chap-core instead of this deployment's. Works outside a project. The token sent is this deployment's own only when the URL is this deployment's API (same scheme, host and port; `localhost` and `127.0.0.1` count as one); to any other server only `CHAP_API_TOKEN` from the environment goes, so a typo in the host never hands it this deployment's token. |
| `--raw` | Write the body through untouched, without any of the rendering below. |
| `--timeout` | How long to wait for the answer, in seconds (30 by default). |

The answer goes to stdout, rendered the way it reads best:

- A JSON object or list is pretty-printed, two spaces per level.
- A JSON *string* is printed as its text, so
  `chap-devops api GET /v1/jobs/<id>/logs` reads like a log. `--json` turns that
  off, because a caller piping into a parser wants the document.
- Anything that is not JSON is written as it arrived.

Exit codes are the point of the command being a command rather than a shell
function:

| Code | Meaning |
| --- | --- |
| 0 | A 2xx. The body is on stdout; an empty body gets its status line on stderr so the run is never silent. |
| 1 | A 3xx that was not followed, a 4xx or a 5xx. The status line (`HTTP 404 Not Found`) is on stderr and the body is *still* on stdout, because a 422 from chap-core names the field it did not like. |
| 2 | chap-core could not be reached at all, with the sentence [`chap-devops status`](./status.md) uses, or the command line was wrong (an unknown method, a path with no leading slash, a `--data` that is not JSON). |

`-vv` narrates the request line and the headers that were sent. The token's
value never appears - the line reads `Authorization: Bearer <token>` - so a
`-vv` transcript is safe to paste into an issue. `-d` adds the bodies.

## The evaluation flow, end to end

The four steps behind one number in the Modeling App. Every one of them is a
job, and the job id is what carries you from one step to the next.

```sh
# 1. a dataset: observations plus the geojson they belong to
chap-devops api POST /v1/analytics/make-dataset --data @dataset.json
# -> {"id": "0fa57ec9-11b6-47a8-96ec-6c22580bbdf5"}   (a job id)

# 2. the row that job wrote, once it says SUCCESS
chap-devops jobs show 0fa57ec9            # Database result  1  -> /v1/crud/datasets/1

# 3. a backtest of one configured model against that dataset
chap-devops api POST /v1/analytics/create-backtest \
  --data '{"name":"eval-multistep","modelId":14,"datasetId":1,"nPeriods":3,"nSplits":3,"stride":1}'
# -> {"id": "59159ad4-893b-4bbf-a855-70a38c3fb787"}

# 4. poll it, then read what it produced
chap-devops jobs show 59159ad4            # Status  SUCCESS, Database result  3
chap-devops api GET /v1/crud/backtests/3 | head -30
chap-devops api GET /v1/visualization/metrics/3
chap-devops api GET '/v1/analytics/evaluation-entry?backtestId=3&quantiles=0.1&quantiles=0.5&quantiles=0.9'
```

Which model ids exist is `chap-devops api GET /v1/crud/configured-models` (or the Modeling App's
model list); `chap-devops status` is what says whether the model service behind an id
has registered at all, which is the first thing to check when a backtest fails
immediately.

A prediction is the same shape one step further on: `POST
/v1/analytics/make-prediction` for a one-off, or a prediction setup promoted
from a backtest and run on a schedule.

```sh
chap-devops api POST /v1/crud/prediction-setups --data '{"backtestId":3,"name":"multistep-monthly"}'
chap-devops api POST /v1/crud/prediction-setups/1/run --data @run.json
chap-devops api GET  /v1/crud/prediction-setups/1
chap-devops api PATCH /v1/crud/prediction-setups/1 --data '{"scheduleCronExpression":"17 3 * * 1"}'
```

`chap-devops api GET /openapi.json` is the whole contract, straight from the running
deployment, which is the version that matters rather than the one in any
document.

## The token in a script

```sh
TOKEN=$(chap-devops auth token)
curl -H "Authorization: Bearer $TOKEN" http://localhost:8700/v2/services
```

`chap-devops auth token` prints the token and nothing else: no label, no
abbreviation, one trailing newline. On a deployment with authentication off it
prints nothing at all on stdout, says so on stderr and exits 1, so a script
that captured an empty string stops instead of carrying on with an empty
header. `--json` gives `{"token": "..."}`, or `{"token": null}` when there is
none.

For reading rather than capturing, `chap-devops auth show --reveal` prints the same
value inside the report that says what it protects. See
[Authentication](./auth.md).

Every command that asks chap-core - `jobs`, `models test`, `status`, `doctor`
and `api` - takes the token from `.env` first and, when `.env` sets none, from
`CHAP_API_TOKEN` in the environment. Outside a deployment, and inside one
when `--url` names another server, `chap-devops api --url` reads only the
environment, which is the same variable `.env` sets. A `GET` follows a
redirect, and the token goes along only when it stays on the same host, on the
same or a more secure scheme (`http://` to `https://`). Another method does not
follow it: the command gives the address that chap-core named, so that you can
send the request there.

```sh
CHAP_API_TOKEN=$(chap-devops -C ~/mychap auth token) \
  chap-devops api GET /v1/jobs --url https://chap.example.org
```

## What talks to what

| Command | Requests it makes |
| --- | --- |
| `chap-devops jobs list` | `GET /v1/jobs`, with `status` and `type` as query parameters. |
| `chap-devops jobs show` | `GET /v1/jobs`, then `GET /v1/jobs/{id}` for the current status and `GET /v1/jobs/{id}/database_result` for a finished one. |
| `chap-devops jobs logs` | `GET /v1/jobs` to resolve the id, then `GET /v1/jobs/{id}/logs`. |
| `chap-devops jobs cancel` | `GET /v1/jobs` to resolve the id, then `POST /v1/jobs/{id}/cancel`. |
| `chap-devops jobs delete` | `GET /v1/jobs` to resolve the id, then `DELETE /v1/jobs/{id}`. |
| `chap-devops api` | Exactly the one request you asked for, and nothing else. |

Every one of them sends the API token when `.env` sets one, and every one of
them reports an unreachable chap-core with the sentence `chap-devops status` uses and
exit code 2. An id prefix is resolved against the job list, and `-vv` says which
full id it landed on.
