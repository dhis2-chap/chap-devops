# Chap with climate data from OGS

chap-core with an Open Geo Service beside it, so Chap has climate data to
fetch from inside the same deployment.

```sh
chap-devops init mychap --models chapkit_simple_multistep_model --with ogs,s3
cd mychap
chap-devops up
chap-devops status                 # chap-core, ogs and s3 lines, then the models
```

The first `chap-devops up` pulls the images that are not on the machine yet: the
chap-core images, the model image and the OGS image. The OGS image alone is
about 3 GB on disk. With the chap-core and model images already present, the
first `chap-devops up` took about a minute in one test run. It ends with these lines:

```text
started chap, chapkit-simple-multistep-model, ogs, postgres, redis, s3, worker
  chap-core  http://localhost:8700/docs
  ogs        http://localhost:8790
when the models are registered, run `chap-devops models configs sync` to give chap-core configured models; `chap-devops up --wait` does this itself
```

`chap-devops status` then shows this:

```text
chap-core   up   http://localhost:8700   2.9.0   auth: off
ogs         up   http://localhost:8790   0 datasets   32.0 KB data
s3          up   internal

MODEL                           STATE                       REACH          LAST PING
chapkit-simple-multistep-model  registered, not configured  via chap-core  1s ago

1 model registered
chapkit-simple-multistep-model: chap-core has no configured model for it, so nothing can run it; run `chap-devops models configs sync`
```

`registered, not configured` is the normal state after a plain `chap-devops up`.
A backtest and the Modeling App need a configured model. Make them:

```sh
chap-devops models configs sync
```

```text
chapkit_simple_multistep_model: created configured model monthly_climate
chapkit_simple_multistep_model: created configured model monthly_selfhistory
```

`chap-devops up --wait` does the same step for you. See
[Configured models](../models.md#configured-models). Now `chap-devops status` shows
the model as `registered`:

```text
MODEL                           STATE       REACH          LAST PING
chapkit-simple-multistep-model  registered  via chap-core  2s ago

1 model registered
```

chap-core reaches OGS at `http://ogs:9000` on the compose network, and you
reach it at `http://localhost:8790`. chap-devops does not configure chap-core to
fetch from OGS. chap-core has no setting for it: the two run side by side, and
you connect them. See [OGS](../components.md#ogs).

`init` writes `ogs/geoservice.yaml`, which is yours to edit. chap-devops changes
only its `authentication`, `storage` and `plugins_dir` keys. It also puts the data source credentials into `.env`, commented
out. ERA5-Land daily needs a Copernicus Climate Data Store account, and
ERA5-Land monthly needs an Earth Data Hub account. WorldPop and CHIRPS3 need no account.

It worked when `chap-devops status` shows chap-core, `ogs` and `s3` as `up` and each
model as `registered`.

## Climate data in and out

To put climate data in and get it out, see
[Ingesting a first dataset](./ogs-alone.md#ingesting-a-first-dataset) and the
sections after it. The same commands work here. Three days of CHIRPS3 took
between 10 and 40 seconds, and one year of monthly CHIRPS3 between 30 seconds
and one minute.

The per-district CSV in
[Getting it out](./ogs-alone.md#getting-it-out) reads the districts from a
DHIS2 on port 8780. This deployment has no DHIS2. Do one of these:

- Give `geometries` a GeoJSON `FeatureCollection` of your own districts. The
  feature ids become the `location` column.
- Add the demo DHIS2 with `chap-devops components enable dhis2`, then `chap-devops up`.
  `chap-devops up` returns while DHIS2 still starts. Run `chap-devops status` again until
  `dhis2` shows `up`. See [Growing a deployment](./growing.md).

The extent is Laos, like the demo DHIS2, until you change it.
`chap-devops doctor` warns about this on its `components` line, and tells you how
to change it. See
[`ogs/geoservice.yaml`](../components.md#ogsgeoserviceyaml).

Next: [OGS](../components.md#ogs), and
[Data source credentials](../components.md#data-source-credentials) for which
dataset needs which account.

All shapes: [Use cases](../use-cases.md).
