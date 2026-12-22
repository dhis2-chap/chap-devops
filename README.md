# chap-devops

[![ci](https://github.com/dhis2-chap/chap-devops/actions/workflows/ci.yml/badge.svg)](https://github.com/dhis2-chap/chap-devops/actions/workflows/ci.yml)
[![release](https://img.shields.io/github/v/release/dhis2-chap/chap-devops)](https://github.com/dhis2-chap/chap-devops/releases/latest)
[![license](https://img.shields.io/badge/license-AGPL--3.0-blue)](LICENSE)
[![docs](https://img.shields.io/badge/docs-dhis2--chap.github.io%2Fchap--devops-informational)](https://dhis2-chap.github.io/chap-devops/)

Run [Chap](https://chap.dhis2.org) — and optionally DHIS2, forecasting models, and Open Geo Service — on your own machine with one command. `chap-devops` is a small binary that writes a Docker Compose deployment and manages it for you.

> [!WARNING]
> At this time, `chap-devops` is an internal tool for the Chap team. It is not for production deployments.

## For AI agents

AI agents and LLMs helping someone use chap-devops: read [dhis2-chap.github.io/chap-devops/ai.html](https://dhis2-chap.github.io/chap-devops/ai.html) ([`docs/ai.md`](docs/ai.md)) first.

## Before you start

You need:

- **Docker**, with Compose v2.24.4 or newer. [Docker Desktop](https://docs.docker.com/get-docker/) on macOS/Windows, or Docker Engine on Linux.
- **8 GB of memory for Docker** if you want to include DHIS2 (DHIS2 alone uses 4–5 GB). Set this in Docker Desktop → Settings → Resources.
- **~20 GB of disk** for the Chap images (about 6 GB to download), plus 1–1.5 GB more if you include DHIS2.

**Windows:** install [WSL 2](https://learn.microsoft.com/en-us/windows/wsl/install) and Docker Desktop, turn on Docker Desktop's WSL integration (Settings → Resources → WSL integration), then run everything below from inside WSL.

## 1. Install chap-devops

**macOS and Linux (and Windows via WSL):**

```sh
curl -fsSL https://raw.githubusercontent.com/dhis2-chap/chap-devops/main/install.sh | sh
```

If the script prints `... is not on your PATH`, copy the `export PATH=...` line into your shell profile and open a new terminal.

The installer also adds `cdx` as a short alias for `chap-devops` — so `cdx up` is the same as `chap-devops up`.

Then check that everything the deployment needs is there:

```sh
chap-devops doctor
```

<details>
<summary>Other ways to install (manual download, from source)</summary>

See the [Install docs](https://dhis2-chap.github.io/chap-devops/install.html) for direct archive downloads per platform, `cargo install --path .` from a checkout, Windows notes, and the macOS quarantine workaround (`xattr -d com.apple.quarantine chap-devops`) if a browser-extracted binary refuses to run.

</details>

## 2. Pick a setup

Each setup runs `chap-devops init <name>`, which creates a self-contained deployment directory (named `<name>`, e.g. `mychap` below) that you can start, stop, and delete. Pick one:

### a. Chap only (no DHIS2)

Just chap-core and one forecasting model, for trying the API or running `chap eval` on your own CSV.

```sh
chap-devops init mychap --models chapkit_simple_multistep_model
cd mychap
chap-devops up --wait              # returns when chap-core and the model are ready
chap-devops status
```

chap-core answers on <http://localhost:8700>.

### b. Chap with a local DHIS2 (Laos demo data)

The fastest way to try Chap end-to-end. You get chap-core, a model, and a DHIS2 that comes preloaded with Laos demo data. `chap-devops dhis2 connect` installs the Modeling App in it.

```sh
chap-devops init mychap --models chapkit_simple_multistep_model --with dhis2
cd mychap
chap-devops up                     # first start can take several minutes
chap-devops status                 # wait until the dhis2 line says "up"
chap-devops dhis2 connect          # install Modeling App and wire it to Chap
chap-devops open dhis2             # http://localhost:8780, admin / district
```

On an Apple-silicon Mac, `up` returns in seconds once images are pulled, and DHIS2 is reachable in under a minute. Under x86 emulation, DHIS2 can take 8–15 minutes to come up — watch `chap-devops logs -f dhis2`.

### c. Chap with a local DHIS2 (empty, bring your own metadata)

Same as (b), but starts DHIS2 with an empty database so you can import your own metadata (org units, data elements, programs, users, …):

```sh
chap-devops init mychap --models chapkit_simple_multistep_model \
  --with dhis2 --dhis2-seed none
cd mychap
chap-devops up
chap-devops status                 # wait until dhis2 says "up"
chap-devops open dhis2             # log in as admin / district
```

The `admin` / `district` login still works on an empty DHIS2 and is a superuser. From there, import metadata the usual way — through **Import/Export** in the DHIS2 UI, or `POST /api/metadata` — then run:

```sh
chap-devops dhis2 connect          # install Modeling App and wire it to Chap
```

To seed from your own SQL dump instead, put it in the deployment directory and pass `--dhis2-seed dumps/mine.sql.gz` to `init`. For a different DHIS2 version, add `--dhis2-tag 2.43`. See [A DHIS2 on its own → Picking the data](https://dhis2-chap.github.io/chap-devops/use-cases/dhis2-alone.html#picking-the-data).

### d. Other setups
For additional setup configurations, see the full [Use cases list](https://dhis2-chap.github.io/chap-devops/use-cases.html).

Next step inside the Modeling App: [Your first forecast in the Modeling App](https://dhis2-chap.github.io/chap-devops/modeling-app.html).

## 3. Day-to-day commands

Run these inside the deployment directory:

| Command | What it does |
| --- | --- |
| `chap-devops up` | Start what is on disk. Does not pull newer images. |
| `chap-devops status` | Health of each service and the registered models. |
| `chap-devops logs -f <service>` | Follow logs for one service (e.g. `dhis2`, or `chap` for chap-core). |
| `chap-devops models` | Open the terminal UI: browse the marketplace, toggle models and components on/off. |
| `chap-devops models dev <folder>` | Run a model you are writing from its folder, with no image to build. |
| `chap-devops models add <repo-or-image>` | Add a model that isn't in the marketplace. |
| `chap-devops update` | Fetch newer versions of Chap and the models (moves pins). |
| `chap-devops restart` | Apply updates to running services. |
| `chap-devops down` | Stop the deployment (keeps data). |
| `chap-devops down --volumes --yes` | Stop and delete all data. |

Every command ends with a line saying what it did, and takes `--json` for scripting.

## Development

```sh
make test            # run the test suite
make check           # formatting and clippy
make release         # universal macOS binary at bin/chap-devops
make install         # copy bin/chap-devops to $PREFIX/bin (default ~/.local)
make vendor          # refresh the embedded marketplace snapshot
make docs-serve      # build and serve the docs at http://localhost:3000
```

`make help` lists every target. See [Development](https://dhis2-chap.github.io/chap-devops/development.html) for CI, releases, and architecture.

Licensed under AGPL-3.0, like chap-core.
