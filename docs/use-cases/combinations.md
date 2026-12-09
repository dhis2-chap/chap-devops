# Combinations

Components and models combine freely: `--only` names exactly the components
you want (and chap-core only if you list it), `--with` adds components to
chap-core, and `--models` names the model services either way.

Each example below makes a deployment with its own name. Run each `chap-devops init`
from the directory where you keep your deployments, not from inside another
deployment. All three use the default host ports, so only one of them can be
up at a time. `chap-devops init` warns about this, and `chap-devops up` offers to stop the
other deployment. To run them side by side, see
[Several deployments on one machine](./several-deployments.md).

## Climate data and a DHIS2, no Chap

OGS with its object store beside a DHIS2, for work on climate data in DHIS2
without Chap in the picture:

```sh
chap-devops init lab --only ogs,s3,dhis2
cd lab
chap-devops up                     # DHIS2's first start takes several minutes
chap-devops status                 # run it again until every line says up
chap-devops open ogs
chap-devops open dhis2
```

The first `chap-devops up` pulls the images that are not on the machine yet: OGS
(about 3 GB on disk), DHIS2 (about 1.2 GB) and PostGIS (about 0.8 GB). With the
images already present, `chap-devops up` took 14 seconds and DHIS2 answered about 25
seconds later. While DHIS2 starts, `chap-devops status` ends with
`` 1 of 3 components is still starting; run `chap-devops status` again in a moment ``.
Then it shows:

```text
ogs     up   http://localhost:8790   0 datasets   32.0 KB data
s3      up   internal
dhis2   up   http://localhost:8780

all 3 components are up
```

To wait in one command instead, run `chap-devops up --wait --timeout 1200`. It first
says `waiting up to 1200s for ogs and dhis2 to answer`. It returns only when
OGS answers its health check and DHIS2 answers `/api/ping`, and ends with:

```text
started dhis2, dhis2-db, ogs, s3
ready in 17s
  ogs    up  http://localhost:8790
  dhis2  up  http://localhost:8780
```

The 17 seconds count from the end of the compose step. A first start of DHIS2
can take longer than the default 300 seconds, so keep `--timeout 1200`.

It worked when `chap-devops status` shows `ogs`, `s3` and `dhis2` as `up`. OGS is on
`http://localhost:8790` and DHIS2 on `http://localhost:8780` (login `admin` /
`district`). Inside the deployment, DHIS2 reaches OGS at `http://ogs:9000`.
To put climate data into OGS and get it out per DHIS2 org unit, see
[Getting it out](./ogs-alone.md#getting-it-out).

`chap-devops dhis2 connect` refuses, because this deployment has no chap-core:

```text
error: chap-core is not a component of this deployment, so the route would point at a service that is not there; run `chap-devops components enable chap-core` first
```

To add Chap later, do these steps in the deployment directory:

```sh
chap-devops components enable chap-core
chap-devops up
chap-devops status                 # run it again until the chap-core line says up
chap-devops dhis2 connect
```

For about 10 seconds after `chap-devops up`, the chap-core line says `starting`.
`chap-devops dhis2 connect` took about 30 seconds, most of it for analytics.

chap-core comes without models: `chap-devops status` says
`` no models enabled; run `chap-devops models enable ID` to add one ``. Its image tag
is `latest`, not a release. If the chap-core images are not on the machine, the
first `chap-devops up` pulls about 15 GB. See
[Growing a deployment](./growing.md) for the tag and how to pin a release.

## A model beside OGS, no Chap

```sh
chap-devops init ogs-model --only ogs --models chapkit_simple_multistep_model
cd ogs-model
chap-devops up --wait
chap-devops status
```

The first `chap-devops up` pulls the model image (about 1 GB on disk) and the OGS
image (about 3 GB) if they are not on the machine. `chap-devops up --wait` returns
once the model answers on its own host port and OGS answers its health check.
Then
`chap-devops status` shows:

```text
ogs   up   http://localhost:8790   0 datasets   32.0 KB data

MODEL                           STATE  REACH      LAST PING
chapkit-simple-multistep-model  up     port 5001  -

1 model up, answering on its own host port
ogs is up
```

If the `ogs` line says `starting`, run `chap-devops status` again in a moment. The
model answers on `http://localhost:5001`, as in
[A chapkit model service on its own](./model-alone.md), and OGS on
`http://localhost:8790`.

## Everything

```sh
chap-devops init full --models chapkit_simple_multistep_model --with ogs,s3,dhis2
cd full
chap-devops up --wait --timeout 1200
chap-devops status
chap-devops dhis2 connect          # the route to chap-core, the apps, analytics
```

chap-core, its models, OGS with the object store and a DHIS2, all in one
deployment. The images take about 28 GB on disk, so a first `chap-devops up` that
pulls them all can take a long time. The running deployment used about 5 GB of
memory; give Docker 8 GB or more.

`chap-devops up --wait` returns only when chap-core, OGS, DHIS2 and the model answer.
DHIS2 answers when `/api/ping` returns 200. A first start of DHIS2 can take
longer than the default 300 seconds, so the command sets `--timeout 1200`.
With the images already present, the command took 31 seconds and ended with:

```text
ready in 13s
  chap-core                       up          http://localhost:8700
  chapkit-simple-multistep-model  registered  http://localhost:8700/v2/services/chapkit-simple-multistep-model/run/
  ogs                             up          http://localhost:8790
  dhis2                           up          http://localhost:8780
created configured models in chap-core for chapkit_simple_multistep_model (monthly_climate, monthly_selfhistory)
```

The 13 seconds count from the end of the compose step. Then `chap-devops status`
shows:

```text
chap-core   up   http://localhost:8700   2.4.0   auth: off
ogs         up   http://localhost:8790   0 datasets   32.0 KB data
s3          up   internal
dhis2       up   http://localhost:8780

MODEL                           STATE       REACH          LAST PING
chapkit-simple-multistep-model  registered  via chap-core  10s ago

1 model registered
chap-devops has not connected this DHIS2 to Chap; run `chap-devops dhis2 connect`
```

If you use `chap-devops up` without `--wait`, run `chap-devops status` again until the
component lines say `up`. The model line then says `registered, not
configured`, because `chap-devops up` without `--wait` makes no configured models.
`chap-devops dhis2 connect` makes them, and so does `chap-devops models configs sync`.
`chap-devops models configs` lists them.

`chap-devops dhis2 connect` took about 35 seconds, most of it for analytics. It
worked when `chap-devops dhis2 connect` ends with
`` the Modeling App can reach Chap; open DHIS2 with `chap-devops open dhis2` ``.
Follow [Chap with a local DHIS2](./chap-with-local-dhis2.md) for the DHIS2
side, and [Chap with climate data from OGS](./chap-with-ogs.md) for the OGS
side.

## Settings any of these take

`--dhis2-tag` (see [Picking the version](./dhis2-alone.md#picking-the-version))
and `--dhis2-seed` (see [Picking the data](./dhis2-alone.md#picking-the-data))
for DHIS2, `--ogs-read-only`
and `--ogs-base-url` for OGS, and `--api-port`, `--ogs-port`, `--dhis2-port`
for ports other than the defaults (see
[Several deployments on one machine](./several-deployments.md)).

All shapes: [Use cases](../use-cases.md).
