# A new model of your own

For starting a new forecasting model: `chap-devops models new` makes the project,
and a chap-devops deployment trains it, predicts with it and scores it through
chap-core. There are two ways to run it:

- **With no image**, from its folder. You need uv, and R for an R model. A change
  is live in seconds, so this is the fast way while you write the model.
- **As an image** that Docker builds. Python, uv and R are not necessary on the
  machine, and the image is what you publish in the end.

## Make the project

```sh
chap-devops models new dengue-lags
```

```text
created dengue-lags in dengue-lags (fn-py template, service id dengue-lags)
next: commit it, then run `chap-devops models dev dengue-lags` from a deployment to use it with no build, or build the image as `dengue-lags/README.md` says
```

The default type, `fn-py`, is a chapkit service with the model in Python, in
`main.py`. For a model in R scripts, add `--template shell-r`. For a model in
the MLproject format, use `--template mlproject-py` or `--template
mlproject-r`. [The types](../models.md#the-types) lists all nine.

The example model predicts, for each location, the mean of `disease_cases` in
the last `window` periods. Replace it with your model. `README.md` in the
project lists the files to change.

## Run it with no image

This is for a chapkit service (`fn-py` and the `shell-*` types). For an
MLproject type, use `chap-devops chapkit mlproject run DIR` in place of `models
dev`.

```sh
cd dengue-lags
git init && git add . && git commit -m "feat: first version"
cd ..
chap-devops init lab --models none
cd lab
chap-devops up --wait
chap-devops models dev ../dengue-lags --reload
```

It worked when a line says `dengue-lags 0.1.0 is ready in chap-core`. In another
terminal, in `lab`:

```sh
chap-devops models test dengue-lags --backtest --seed 7
```

[Your model from its checkout, with Chap](./model-on-host.md) explains each step,
and what to do after a change. When the model is good, build its image.

## Build the image

If you did the section above, press Ctrl-C to stop `models dev`, run
`cd ../dengue-lags`, and leave out the first two lines. In the project:

```sh
cd dengue-lags
git init && git add . && git commit -m "feat: first version"
docker build --platform linux/amd64 --build-arg GIT_REVISION=$(git rev-parse HEAD) -t dengue-lags:dev .
cd ..
```

chap-core stores a model only if the image has a git revision, so build from
a commit with `GIT_REVISION`. The first build pulls the base image,
`ghcr.io/dhis2-chap/chapkit-py`. A rebuild takes some seconds.

## Run the image with chap-core

Stop `models dev` first, if it runs. If you made `lab` above, leave the first
line out.

```sh
chap-devops init lab --models none
cd lab
chap-devops models add dengue-lags:dev
chap-devops up --wait
chap-devops status
```

`chap-devops up --wait` returns when the model has registered, and it creates the
configured model `default`. `chap-devops status` then shows:

```text
chap-core   up   http://localhost:8700   2.9.0   auth: off

MODEL        STATE       REACH          LAST PING
dengue-lags  registered  via chap-core  3s ago

1 model registered
```

## Test it through chap-core

```sh
chap-devops models test dengue_lags --backtest --seed 7
```

```text
testing 1 model (through chap-core: a dataset, a backtest and its scores)
dengue-lags    pass      16s   crps 35.5  mae 35.5  rmse 38.8
  configured model: default (id 14)

1 of 1 model passes
```

The test makes a dataset from the model's own sample data, runs a backtest in
chap-core, and prints its scores. `--seed` makes the data the same on every
run, so two runs can be compared.

## Give an option another value

`window` is an option of the model, with 3 as the default. A configured model
gives it another value:

```sh
chap-devops models configs add dengue_lags --name long --set window=6
chap-devops models test dengue_lags --backtest --seed 7 --config long
```

```text
created configured model long of dengue_lags
testing 1 model (through chap-core: a dataset, a backtest and its scores)
dengue-lags    pass      13s   crps 41.4  mae 41.4  rmse 43.2
  configured model: long (id 15)

1 of 1 model passes
```

The Modeling App shows `long` under **Model configuration**, next to `default`. See
[Configured models](../models.md#configured-models).

## After a change

chap-core stores each version of a model only once. If you build a new commit
under the same version, the model registers, but its backtests fail:

```text
dengue-lags    FAIL       8s   ValueError: Model template 'dengue-lags' version '0.1.0' is stored from revision 'db139b6b09185e0be0971d31cafb39f126c910...
```

So, before you build again, raise `version` in `main.py` (in `MLproject` for
an MLproject type), for example to `0.1.1`. Then commit, and build with the
same `docker build` line. In `lab`:

```sh
chap-devops up --wait
chap-devops models test dengue_lags --backtest --seed 7
```

```text
dengue-lags    pass      13s   crps 39.5  mae 39.5  rmse 42.3
  configured model: default (id 16)

1 of 1 model passes
```

In this run, the change was `window: int = 4` in `main.py`, so the score is
different. `chap-devops up` created the configured model `default` of version 0.1.1. A configured
model belongs to one version, so `long` is not there for 0.1.1: add it again
with `chap-devops models configs add`.

To run the model service alone, with no deployment: `chap-devops run
dengue-lags:dev`. To publish the image, push the project to GitHub: the
workflow in `.github/workflows/publish.yml` builds it and publishes it to GHCR.
Then `chap-devops models add` takes the repository URL, as in
[Models outside the marketplace](../models.md#models-outside-the-marketplace).

These lines come from chap-devops 0.101.0, chap-core 2.4.0 and chapkit 2.3.1 on macOS (arm64, the image under amd64 emulation), on
2026-10-08.

More: [A new model project](../models.md#a-new-model-project).

All shapes: [Use cases](../use-cases.md).
