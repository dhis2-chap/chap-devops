# Your first forecast in the Modeling App

A walk from a fresh deployment to an evaluated model and a three-month dengue
forecast, by clicking in the Modeling App. It takes about fifteen minutes, most
of it waiting for the model. It starts where
[Chap with a local DHIS2](./use-cases/chap-with-local-dhis2.md) ends:

```sh
chap-devops init mychap --models chapkit_simple_multistep_model --with dhis2
cd mychap
chap-devops up
chap-devops status          # until the dhis2 line says up
chap-devops dhis2 connect
chap-devops open dhis2
```

`chap-devops dhis2 connect` points the DHIS2 route `chap` at chap-core, installs the
Modeling App and the DHIS2 Climate App, and runs the DHIS2 analytics tables.
It also makes the configured models that the Modeling App lists. It took about
40 seconds. Its last line is
`` the Modeling App can reach Chap; open DHIS2 with `chap-devops open dhis2` ``.

Tested on 2026-12-22 with chap-devops v0.126.4, Modeling App 7.9.0, DHIS2
2.42.7.1 with the Laos demo database, chap-core v2.9.0 and Simple Multistep
(chapkit) 0.1.5. Other versions of the Modeling
App may name a button differently; the steps stay the same. `chap-devops dhis2 show`
says which Modeling App version a deployment has.

## What the demo data holds

The DHIS2 that `chap-devops` starts is seeded with a demo database from Laos:

| Data | Where it is in DHIS2 | Range |
| --- | --- | --- |
| Dengue cases | `Dengue Cases (Any) - Weekly` | 2019 to 2024, weekly |
| Rainfall | `CCH - Precipitation (CHIRPS)` | 2015 to April 2025 |
| Temperature | `CCH - Air temperature (ERA5-Land)` | 2015 to April 2025 |
| Population | `LSB: Population (Estimated-single age)` | 2016 to 2025, yearly |

for Lao PDR, its 18 provinces and their districts. The Modeling App adds the
weekly cases up to months when a dataset is monthly.

## 1. Open the Modeling App

Log in to DHIS2 with `admin` / `district`, open the app menu (the grid of
squares at the top right), type `Modeling` in its search box and pick
**Modeling**: the menu shows only a few top apps until you search. The
dashboard lists the latest evaluations and prediction setups. It is empty
until the first evaluation. The picture is from the end of this walkthrough, and
it also shows an evaluation and a setup of another model, `my-model`.

![The Modeling App dashboard](images/modeling-app/01-dashboard.png)

## 2. Create a dataset

An evaluation needs a saved dataset: the periods, the places and the data that
the models read. In **Datasets**, choose **New dataset** and fill in:

| Field | Value |
| --- | --- |
| Dataset name | anything, for example `Laos dengue and climate` |
| Period type | Monthly |
| From period / To period | 2019 January to 2024 December: pick the year in the box at the top of the picker, then the month |
| Organisation units | **Select organisation units**, tick **Lao PDR**, pick the level **Province** below the tree, then **Confirm Selection** |

![Organisation units: Lao PDR at the Province level](images/modeling-app/03-org-units.png)

Under **Data columns**, each column has a name that the models know and a DHIS2
data item. Click a name beside **Suggested** to add its column, then search for
the data item:

| Column name | DHIS2 data item |
| --- | --- |
| `disease_cases` | `Dengue Cases (Any) - Weekly` |
| `rainfall` | `CCH - Precipitation (CHIRPS)` |
| `mean_temperature` | `CCH - Air temperature (ERA5-Land)` |
| `mean_relative_humidity` | `CCH - Relative humidity (ERA5-Land)` |

A search for the dengue cases also finds the items
`CHAP Dengue Cases (Any) - Weekly Quantile ...`. The `CHAP` items hold
forecasts, not cases. Pick `Dengue Cases (Any) - Weekly` exactly.

**Model support**, on the right, counts the models that can use the dataset.
**Supported** and **Not supported** list them by name.

![Mapping the data columns to DHIS2 data](images/modeling-app/04-map-data.png)

Choose **Check data**. It checks the data without saving anything, and should
say *All 18 locations can be successfully imported*. Below the form, **Data
completeness** shows the periods and the places with missing values.

![The data check: 18 valid locations](images/modeling-app/05-dry-run.png)

Close it and choose **Create dataset**. The app says *Dataset created*.

## 3. Start an evaluation

An evaluation asks: had this model been used in the past, how close would its
forecasts have come? It trains the model on the earlier data, forecasts the
months after, and compares the forecast with what really happened, several
times over.

In the *Dataset created* message, choose **New evaluation**. The dataset is
filled in. Later, **New evaluation** in **Evaluate**, **Overview** opens the
same page, and you pick the dataset there.

1. Give a **Name**, for example `Multistep Laos dengue`.
2. Choose **Select modeling packages**. The list has only the models that can
   use the dataset.
3. Click **Simple Multistep Model (chapkit)**, then **Add to selection**, then
   **Use selected modeling packages**.
4. Under **Model configuration**, keep `monthly_climate`.
5. Choose **Add configuration**, and pick `monthly_selfhistory` in the new box.
   **Start evaluation** stays disabled while a box is empty.
6. Leave the **Backtest parameters** as they are: 3 forecast periods, 7 splits,
   a step of 1, 1 training run, and the future-weather provider *Seasonal
   climatology*.
7. Choose **Start evaluation**.

![Selecting the model](images/modeling-app/02-select-model.png)

![Two configurations of one model](images/modeling-app/12-configurations.png)

**Simple Multistep Model (chapkit)** is the model `chap-devops` started with
`--models chapkit_simple_multistep_model`. It has two configurations in its
marketplace entry: `monthly_climate` uses rainfall, temperature and relative
humidity, and `monthly_selfhistory` uses only the case history. The app makes
one evaluation for each configuration.

The list shows one entry for each model, with its author. Each model enabled
with `chap-devops models enable` adds an entry. chap-core 2.4 and later does not
make the configurations itself: `chap-devops up --wait`, `chap-devops dhis2
connect` and `chap-devops models configs sync` make them. To add a configuration
of your own with other option values, run `chap-devops models configs add`. See
[Configured models](./models.md#configured-models).

If a model is not in the list:

- Look at **Not supported** on the dataset page. The dataset can miss a column
  that the model needs, or have another period type.
- Run `chap-devops status`. If it shows the model as `registered, not
  configured`, run `chap-devops models configs sync`.

The page **Models** lists every configured model, ten on a page. A model that
you added is likely on the last page. The page also lists models that chap-core
ships configured on its own and runs inside its worker, such as **CHAP-EWARS
Model**, and the built-in baselines, such as **Persistence**, **Global median**
and **Seasonal median**. chap-core runs the baselines beside each evaluation, so
you can compare a model with them. None of these are models that `chap-devops`
started. `chap-devops models test --all` makes each model train and predict.

The app moves to **Jobs**, where the evaluations run. The two took about 20
seconds each on an Apple Silicon Mac, where the model runs under
emulation. `chap-devops jobs` in the terminal shows the same work as
`create_backtest` jobs, and one `run_baseline` job for each baseline.

## 4. Read the result

Back in **Evaluate**, **Overview**, open the first evaluation. The app names it
after the name you gave, the model and the configuration:
`Multistep Laos dengue/chapkit-simple-multistep-model:monthly_climate`. The chart shows the
real cases (orange) and, for the period picked under **Split period**, the
model's forecast. The list on the left switches between all of Laos and one
province.

![An evaluation result](images/modeling-app/06-evaluation.png)

**Evaluation metrics**, lower on the right, scores the forecasts over every
split and province: lower is better for *CRPS (log1p)*, *Winkler 25-75
(log1p)*, *MAE*, *RMSE* and *MAPE*, and *Coverage 10-90* should be close to its
target of 0.8 (80% of the real values inside the 80% interval). **Compare
with** picks a baseline, and each metric shows how much better or worse it is
than that baseline. **Show all metrics** lists the others.

![Evaluation metrics](images/modeling-app/07-metrics.png)

To compare the two evaluations, choose **Compare with...** on the first one.
In the empty box, pick the evaluation that ends in `monthly_selfhistory`. The box
also lists the baselines, such as *Persistence (baseline)*. The comparison shows
the two side by side, province by province, with their metrics. The box
**Location(s)** starts with ten provinces selected.

To evaluate another model on the same data, choose **Create new based on...**.
It asks which settings to copy: the name, the dataset and the model. Choose
**Create**. The name of the copy ends in `(Copy)`. More marketplace models come
with `chap-devops models enable ID` and `chap-devops up --wait` (`chap-devops
models list` shows the ids).

![Two evaluations side by side](images/modeling-app/08-compare.png)

## 5. Make a forecast

On the first evaluation, **Create prediction setup** keeps the model, the data
mapping and the provinces under a name: type one in **Setup name**, leave
**Signal policy** at *No signal policy* and **Set default import mapping**
off, and **Save**. The app then opens the setup.
Once the evaluation has a setup, the same button says **Predict**.

![Creating a prediction setup](images/modeling-app/09-prediction-setup.png)

On the setup, choose **Run prediction**. The page fills in a name for the
run. In **Training period**, set the last training period to the last month
with case data: **2024 December** for the demo data. Then choose **Run
prediction** again. The app goes back to the setup, where the run shows as
*Running*. The forecast covers the three months after that month.

![Running a prediction](images/modeling-app/10-run-prediction.png)

The row in the app says *Success* within a minute, without a reload.
**Go to last run** shows one chart per province:
the real cases up to December 2024 and the forecast for January to March 2025.

![A forecast per province](images/modeling-app/11-forecast.png)

**Import**, on the right of the forecast, opens a page that writes the
forecast back into DHIS2 as data, where dashboards and maps can use it. It
needs five data elements for the forecast's quantiles. Each box is empty at
first. Open it and search for `CHAP Dengue`. Pick `CHAP Dengue Cases (Any) - Weekly Quantile High` to
`... Quantile Low`.

Leave **Use signal outputs** off. It imports 1 when an outbreak is likely and
0 otherwise, and a setup with no signal policy raises no signals.
**Clear and import** asks once more before it writes, then the app goes back
to the setup and says *Prediction data posted successfully*. DHIS2 2.42.7
accepted the monthly values into those elements, but their data set is weekly. For a monthly forecast, create monthly data
elements in DHIS2's Maintenance app and pick those.

## When something goes wrong

| What you see | What to do |
| --- | --- |
| Typing `Modeling` in the app menu finds nothing | `chap-devops dhis2 connect` has not run, or failed; run it and read its last line. |
| The model list does not have the model `chap-devops` enabled | Look at **Not supported** on the dataset page first. Then `chap-devops status`: the model must be `registered`. If it says `registered, not configured`, run `chap-devops models configs sync`. Otherwise the line under the table says why. |
| `Oops! Sorry, an unexpected error`, or `Unnamed evaluation` rows, after the deployment was recreated | The browser holds a login to the DHIS2 that was removed: open DHIS2 again and log in. See [Troubleshooting](./troubleshooting.md#oops-sorry-an-unexpected-error-or-unnamed-evaluation-in-the-modeling-app). |
| **Clear and import** does nothing | Scroll down: the page names each quantile box that is still empty, for example `Quantile high is required`. Fill all five. |
| **Run prediction** says `Cannot run prediction` and `Missing prediction setup details` | The model probably has a new version since the setup was made. Evaluate the new version, and make a new prediction setup from that evaluation. Or go back to the old version: see [Prediction setups and model updates](./updating.md#prediction-setups-and-model-updates). |
| A job in **Jobs** says it failed | `chap-devops jobs`, then `chap-devops jobs logs ID` with the id it prints: the model's own error is at the end. |

More on connecting DHIS2 and Chap: [DHIS2](./dhis2.md). The Modeling App's own
guide is at
[chap.dhis2.org](https://chap.dhis2.org/chap-modeling-platform/modeling-app/).
