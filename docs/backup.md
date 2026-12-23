# Backup and restore

A deployment is four things: the files in the project directory, the chap-core
database in PostgreSQL with its `datasets` volume, one data volume per model
service, and the state of each enabled component: the `ogs` and `s3` volumes,
the `dhis2_home` volume and a `pg_dump` of the DHIS2 database.
`chap-devops backup create` puts all four into one `tar.gz`, and
`chap-devops backup restore` puts them back.

## The archive

A plain gzipped tar with a flat layout, so `tar -tzf` reads it and an admin can
restore it by hand:

```text
chap-devops-backup-<project>-<YYYYMMDD-HHMMSS>.tar.gz
  manifest.yaml              what this archive is: the chap-devops version that wrote
                             it, the UTC timestamp, the project directory name,
                             the chap-core image tag (no key for a deployment
                             without chap-core), the PostgreSQL server
                             version, every enabled model with its service id,
                             version, image tag, host port (null when it
                             publishes none), data dir, uid:gid and volume, and
                             what was included (or why it was not)
  files/                     .env, .chap-devops/**, ogs/**, dhis2/** and every
                             compose*.yml at the project root
  db/chap_core.dump          pg_dump in the custom format (-Fc)
  db/datasets.tar            chap-core's datasets volume, when the deployment
                             has one: the files of each dataset in the dump
  models/<service_id>.tar    one model's data directory, as tar saw it
  components/<name>.tar      one component volume, likewise: ogs, s3 and
                             dhis2-home
  components/dhis2-db.dump   the DHIS2 database: pg_dump -Fc without
                             analytics_*, aggregated_*, completeness_*, _* and
                             the rows of audit
```

The archive holds `.env` and the database dumps, so chap-devops creates it
readable by its owner only (mode `0600`), as it does `.env`. Keep it that way
when you copy it to another machine.

Every member but the manifest is optional, and the manifest records which ones
are there: what was included, what was skipped and why, and how long each
service was held still while its volume was read.

`ogs/geoservice.yaml` is in `files/` because it is the operator's own
file rather than a rendered artifact: `chap-devops sync` only ever creates a missing
one, so nothing can rebuild the edits made to it. `dhis2/dhis.conf` is the same
kind of file and is in `files/` on the same grounds - DHIS2 does not start
without it, and all `chap-devops sync` can do is scaffold a fresh one.

What is collected is the whole of each such directory rather than those two
files, because what an operator puts beside them - `ogs/plugins/` is the case in
point - is theirs for the same reason; anything nested under `dhis2/` is in the
archive too. A directory is collected whether or not its component is enabled at
the time, because `chap-devops components disable` leaves it alone and says it is
yours, so a backup taken while a component is off still protects its files. See
[DHIS2](./dhis2.md#dhis2dhisconf).

The archive is built and read with the system `tar` binary rather than a Rust
tar crate, so what an operator sees with `tar -tzf` is exactly what
`chap-devops backup restore` sees.

The `logs`, `runs`, `renv`, `uv` and `pytensor` volumes are deliberately left
out: they are caches that rebuild themselves, and they are far larger than
everything above put together.

## Taking a backup

```sh
chap-devops backup create [--out PATH] [--no-db] [--no-models] [--no-components]
```

The archive is named `chap-devops-backup-<project>-<YYYYMMDD-HHMMSS>.tar.gz` (UTC)
and written to the current directory, unless `--out` names a file or a
directory to put it in. A path that ends in `/` is a directory. chap-devops makes the
directories that do not exist yet. If an archive with that name is already
there (two backups in the same second), chap-devops adds `-2`, `-3`, ... before
`.tar.gz`. A file that `--out` names is overwritten.

PostgreSQL has to be running for the database part, because the dump goes
through `docker compose exec`. When it is not, the command writes nothing and
stops:

```text
error: the postgres container is not running, so the database cannot be dumped; start it with `chap-devops up`, or pass --no-db
```

Model data is read through the overlay's one-shot `<service_id>-init`
container, which mounts the same named volume at the same path as the model
itself, so it works whether the model is running, stopped, or removed by
`chap-devops down`. Every model overlay has one, root included. A model that has never
started has no volume yet; it is skipped with a warning and recorded as such
in the manifest. A read that fails - the busybox image cannot be pulled, tar
errors out - is different: the archive is still written, for what it does
hold, and the volume is recorded as failed in the manifest, but `backup
create` exits non-zero and names what it could not read, so a cron job or a
script does not take a partial backup for a whole one. The same applies when
Docker does not answer: chap-devops then does not know that a volume is missing or
that a service is stopped, so it does not read the data and says why:

```text
error: /srv/ogs/chap-devops-backup-ogs-20261012-113057.tar.gz was written without the data of ogs_data; fix what stopped the read, then run `chap-devops backup create` again
  caused by: ogs_data: docker is not answering, so the ogs_data volume was not read
```

Component data is read through a throwaway `busybox` container instead: no
component one-shot - `s3-init`, `dhis2-dump`, `dhis2-prep` - mounts a volume
that ends up in the archive. The DHIS2 database is the exception: it is a
`pg_dump` run in `dhis2-db`, so `dhis2-db` must be running. If it is not, the
backup marks it as failed and exits non-zero; start it with `chap-devops up`, or pass
`--no-components`. `--no-components` leaves all of it out.

`dhis2` contributes two members rather than one, `dhis2-home` and `dhis2-db`,
because it keeps `/opt/dhis2` - the installed apps and the file store - apart
from its database. Its third volume, `dhis2_dump`, is deliberately left out: it
is a download cache the `dhis2-dump` one-shot refills on its own, so archiving it
would add the whole seed dump to every backup of the deployment for nothing.
`chap-devops components disable dhis2 --purge` still takes it, and `chap-devops doctor` does
not call it a leftover; the archive is the one place it costs something.

`chap-devops backup create` prints one line: where the archive is, and its size.
With `-v`, a hint for each part gives its size. For chap-core, one model and
DHIS2 on the Laos demo database, the backup took 6 seconds:

```text
$ chap-devops -v backup create
wrote /srv/chapx/chap-devops-backup-chapx-20261012-113057.tar.gz (34.2 MB gzipped, 70.2 MB of data)
hint: files: .env, .chap-devops/components.yaml, .chap-devops/compose.chap-core.v2.4.0.yml, .chap-devops/models.yaml, .chap-devops/project.yaml, dhis2/dhis.conf, compose.chapkit-simple-multistep-model.yml, compose.dhis2.yml, compose.marketplace.yml, compose.chap-devops.yml, compose.yml
hint: database: chap_core as chap (1.1 MB), PostgreSQL 17.11 (Debian 17.11-1.pgdg13+2)
hint: model chapkit-simple-multistep-model: /app/data (11.9 MB, paused for 0.6 s)
hint: component dhis2: /opt/dhis2 (48.8 MB, paused for 1.3 s)
hint: component dhis2: the database as a pg_dump without analytics_*, aggregated_*, completeness_*, _* and the data of audit (8.3 MB)
hint: `chap-devops backup restore /srv/chapx/chap-devops-backup-chapx-20261012-113057.tar.gz` restores it
```

The archive path is printed resolved, without `..` parts: `--out ../archives`
prints `/srv/archives/...`.

A part left out by `--no-db`, `--no-models` or `--no-components` is a hint. A
part left out for another reason, such as a model that never started, is a
warning:

```text
warning: chapkit-simple-multistep-model: no ck_chapkit_simple_multistep_model_data volume yet, so there is no data to back up; the service has never started
```

`chap-devops backup create` holds the state lock of the deployment to the end.
A command that changes the deployment, such as `up` or `models enable`, waits
for the backup and says `` `chap-devops backup create` is changing this
deployment; waiting for it to finish ``. Commands that only read, such as
`status`, do not wait. See
[One change at a time](./concepts.md#one-change-at-a-time).

A service that is running is paused for the seconds its volume takes to read,
as the `paused for 1.3 s` above shows.

`docker compose pause` freezes the processes in the container without touching
its storage, so nothing writes into a half-read tar - a chapkit model keeps a
live SQLite database in its data directory, and a tar of a file that is being
written to is a tar of a torn database. The service is always let go again,
including when the read fails. A Ctrl-C while the backup holds a service lets
it go at the next step, and says so. The line names every service that the
backup paused until then. For the deployment above, a Ctrl-C while `dhis2` was
paused gave:

```text
error: stopped by Ctrl-C; no archive was written; chapkit-simple-multistep-model, dhis2 were held for the backup and run again
```

The command exits with code 130 and removes its staging directory.

Only a second Ctrl-C, or a kill, leaves the service paused. A second Ctrl-C
stops chap-devops at once, and says to run `chap-devops up`. `chap-devops status` then shows the service as
`paused`, with a warning:

```text
warning: dhis2 is paused, so it does not answer; run `chap-devops up` to resume it
```

The next `chap-devops up` resumes it and says so:

```text
resuming dhis2, left paused (an interrupted `chap-devops backup create`?)
```

Where `pause` is unsupported the service is
stopped and started instead (`stopped for 6.0 s`), and where neither works the
read goes ahead with a warning. The database needs none of this: `pg_dump`
reads one transactional snapshot, however busy chap-core is while it runs.

**chap-core's datasets.** A chap-core that stores its datasets as files keeps
them in the `datasets` volume, and each dataset in the database names its
folder there. The backup needs both, so `--no-db` leaves out both. chap-devops
pauses `chap` and `worker` before the dump starts, and resumes them when it has
read the volume. The dump itself can take longer. So a dataset that someone
deletes during the backup is in the archive with its files, or not at all.

A dataset that has no files in the volume gives a warning, because chap-core
cannot read it:

```text
warning: 1 of 12 datasets have no files in chap-core's `datasets` volume, so the backup has none for them, and chap-core cannot read them; `chap-devops logs chap` names them
```

An archive with datasets has the manifest schema version 2. chap-devops 0.130.0
and older do not read it, and say so. Those versions also do not save the
files: a backup that they make of such a chap-core is not complete. After you
update chap-devops, make a new backup.

**OGS with the object store stops instead.** OGS holds a writer lease in the
store while it runs, and a copy with a held lease makes an OGS that refuses to
start. So `backup create` stops `ogs` and `s3`, reads the data folder and the store,
and starts them again. OGS does not answer until then.

**A large volume means a long pause.** A paused service does not answer.
Before chap-devops pauses a running model or component service for a volume of 1 GiB
or more, it warns. The warning for a model ends with `` or use `--no-models` to
omit the data of every model ``.
The DHIS2 database is not paused at all: it is a `pg_dump` without the
analytics tables, see [DHIS2](./dhis2.md#backing-it-up).

```text
warning: ogs is paused while chap-devops copies 3.1 GB of `mychap_ogs_data`, and it does not answer until the copy is done; this can take minutes, so run the backup when nobody uses it, or use `--no-components` to omit the volumes of every component
```

Two things to know about the pause. Docker cannot run a health check on a
frozen container, so it marks a paused service unhealthy until its next health
check, up to 30 seconds after the pause. A `chap-devops up` in that time would
fail with `dependency failed to start`. So `backup create` waits, after the
archive is written, until each service that was healthy before is healthy
again:

```text
waiting for the next health check of s3, which Docker marks unhealthy after the pause
```

The wait ends after 60 seconds, with a warning that names the services. A
Ctrl-C in that time ends only the wait: the archive is complete. And a `chap-devops backup create` that is killed
outright cannot unpause what it paused; `chap-devops docker run -- unpause SERVICE`
lets it go.

Everything is staged under `.chap-devops/tmp/` (the same filesystem as the project,
so a multi-gigabyte model volume never lands in a small `/tmp`) and packed in
one `tar -czf` to `.<name>.tmp` beside the destination, which is renamed into
place only once tar has finished. The staging directory is removed afterwards,
also when the backup fails. A failure halfway leaves no half-written archive,
and any archive already at that path - last night's, say - exactly as it was.

Ctrl-C removes the staging directory too, in a backup and in a restore. A
staging directory that a killed run left behind is removed by the next
`chap-devops backup create` or `chap-devops backup restore`: each one holds a
lock in `.chap-devops/tmp/<kind>-<pid>.lock`, and a staging directory whose lock no
run holds is a leftover.

chap-devops reads and writes a component volume through a `busybox` container
with the name `chap-devops-volume-<pid>-<n>`. If Ctrl-C stops the run, chap-devops removes
that container with `docker rm -f`. If the run was killed and the container
stays, it holds the volume, so `chap-devops down --volumes` cannot remove that volume
and warns `volume is in use`. To find the container, run
`docker ps -a --filter name=chap-devops-volume`. Remove it with `docker rm -f NAME`.

## Restoring

```sh
chap-devops backup restore ARCHIVE [--yes] [--files-only] [--db-only] [--no-models]
                             [--no-components] [--adopt-identity] [--no-start]
```

The restore goes into a deployment that exists. In a directory without
`.chap-devops/project.yaml`, it stops with ``run `chap-devops init` first``. To restore on
a new machine or in a new directory, make the deployment first, then restore
into it:

```sh
chap-devops init chapy --models none
cd chapy
chap-devops backup restore /srv/backups/chap-devops-backup-chapx-20261012-113057.tar.gz
```

The models and components that `init` sets do not matter: the restore replaces
`.chap-devops/` with the one from the archive.

It first prints what the archive holds, what it will overwrite and what it will
stop, and asks. `--yes` answers in advance; without a terminal to ask at and
without `--yes` it refuses rather than guessing. Nothing is touched before the
plan has been printed and confirmed.

The restore stops before it changes anything when it cannot be sure of the
result:

- Docker does not say which services run, for example because a compose file is
  missing. A volume must not be emptied while its service runs. Start Docker,
  or write the compose file again with `chap-devops sync`.
- The archive does not hold something that its manifest lists. The error names
  what is missing and, for data, the option that leaves it out.
- The archive lists a name that `chap-devops backup create` does not write.

Then, in order:

1. `docker compose stop chap worker <models> <components>`, only the services
   that are actually running, so nothing is woken up just to be stopped,
2. the files go back over the project directory, and `chap-devops sync` re-renders
   the compose files from the `.chap-devops/` that just arrived. A
   `.chap-devops/models.yaml`, `.chap-devops/models-manual.yaml` or `.chap-devops/components.yaml`
   the archive does not carry is removed here rather than kept: the deployment
   the backup came from had none, and keeping this one's would mix the two. The
   `removes` line of the plan names each one, and no copy is kept. A
   path in the archive's manifest that leads outside the project directory,
   or a compose file name in the restored `.chap-devops/` that does, stops the
   restore before anything is written. A `.env` that differs
   from the one in the archive is kept as `.env.before-restore`. If that file is
   there already, the copy gets the name `.env.before-restore-2`, then `-3`, and
   so on: a copy is never replaced. The database
   credentials in it stay this deployment's: `POSTGRES_USER`,
   `POSTGRES_PASSWORD`, `POSTGRES_DB`, `CHAP_DATABASE_URL` and
   `DHIS2_DB_PASSWORD`. A role and its password live in the database volume,
   the restore keeps this deployment's volume, and `pg_restore` restores rows,
   not roles, so the archive's password would not open it. The DHIS2 database
   is a `pg_dump` too, and it loads into this deployment's role.
   `DHIS2_ENCRYPTION_PASSWORD` comes from the archive when the restore loads
   the DHIS2 database, because DHIS2 encrypted some of those rows with it. When
   the restore leaves the DHIS2 database out, it stays this deployment's. Under
   `--adopt-identity` the volumes are the archive's, and so are the
   credentials. Every step
   below works from the deployment as it now is, so a `compose.ogs.yml` that
   arrived with the archive is in the `-f` list the rest of the restore uses,
3. postgres is started on its own (`docker compose up -d postgres`) if it is not
   up; once `docker compose ps` reports it healthy, `psql -tAc 'select 1'` has
   to answer first. Then `pg_restore --no-owner` loads the dump into a new
   database, `chap_core_restore`. When the load is complete, the new database
   replaces the current one. When the archive holds `db/datasets.tar`, the
   `datasets` volume is then emptied and refilled through a `busybox`
   container. An archive without it leaves the volume as it is,
4. each model's data directory is emptied, hidden files included, and refilled
   through its init
   container, then chowned back to the model's numeric uid:gid (busybox resolves
   no account names, which is why the numbers matter),
5. each component data volume is emptied and refilled the same way, through a
   `busybox` container, since no component one-shot mounts a volume the archive
   holds. The DHIS2 database is the exception: chap-devops starts `dhis2-db` alone,
   makes the database new (`dropdb`, `createdb`), loads the dump with
   `pg_restore -j 4`, and sets the mark of a complete restore,
6. the port check of `chap-devops up`, then `docker compose up -d`, unless
   `--no-start`.

If the archive holds the DHIS2 database, run `chap-devops dhis2 analytics` after the
restore, when the `dhis2` line of `chap-devops status` says `up`. The dump has no
analytics tables, so DHIS2 has no data for its dashboards and the Modeling App
until then. The restore ends with a line that says so. On the Laos demo
database, DHIS2 said `up` less than 10 seconds after the restore, and
`chap-devops dhis2 analytics` took 30 seconds.

The order is the whole design: nothing writes to the database or a data volume
while its storage is being swapped underneath it.

When it is done, the restore prints what it restored in one line, and the next
step. For the chap-core, model and DHIS2 archive above, the restore took 19
seconds:

```text
restored 11 files, the chap_core database, the data of chapkit-simple-multistep-model, dhis2, dhis2-db
the deployment is starting
the DHIS2 dump has no analytics tables; when DHIS2 answers, run `chap-devops dhis2 analytics` to make them again
```

The services it stopped, the files, the `.env` copy, the kept credentials and
the identity are hints, shown with `-v`. For a restore into a new deployment
that had not started yet:

```text
restored 11 files, the chap_core database, the data of chapkit-simple-multistep-model, dhis2, dhis2-db
hint: files: .env, .chap-devops/components.yaml, ...
hint: the previous .env is in .env.before-restore
hint: kept this deployment's POSTGRES_PASSWORD, DHIS2_DB_PASSWORD in .env: its database volumes stayed, and they open only with these values
hint: chapv-60913c is kept; the archive's own (chapx-31ab52) is not adopted, so this deployment keeps its containers and volumes
the deployment is starting
hint: `chap-devops status` shows when it answers
the DHIS2 dump has no analytics tables; when DHIS2 answers, run `chap-devops dhis2 analytics` to make them again
```

The `kept` line names only the values that differ from the archive's.

In a deployment that had not started yet, the restore creates a missing
component volume itself, with the labels that Docker Compose gives its own
volumes (`docker volume create --label com.docker.compose.project=...
--label com.docker.compose.volume=...`). So a later `docker compose up` gives no
warning about it, and `chap-devops down --volumes` removes it.

Under `--no-start` or `--files-only`, ``run `chap-devops up` to apply`` replaces
`the deployment is starting`. The line about the DHIS2 analytics tables still
comes after it.

### When the database restore fails

The dump goes into a new database, and the current one stays until the load is
complete. So a dump that does not load changes nothing in the database:

```text
  caused by: the chap_core database was not changed
```

The new database also makes it possible to go back after an update. A newer
chap-core adds and renames tables, and a restore over them would fail. During
the load, the disk holds both databases.

`pg_restore` exits 1 both when it finished and only complained about objects
that were there already or not at all, and when it restored
nothing at all - a refused connection, a role that does not exist and a server
that is not listening are all exit 1 as well. Exit 1 therefore counts as
success only when

- `pg_restore` printed its closing `errors ignored on restore: N`, which it
  reaches only after finishing, and
- every `pg_restore: error:` line it printed is one of `already exists`,
  `does not exist` or `must be owner of`, which lose nothing, and none of them
  came from loading rows. A `COPY` into a table that `does not exist` reads
  like a harmless drop, but its rows were never imported:

  ```text
  pg_restore: error: could not execute query: ERROR:  relation "public.jobs" does not exist
  Command was: COPY public.jobs (id, name) FROM stdin;
  ```

Anything else, and any exit above 1, fails the restore: the last lines of
`pg_restore`'s stderr are printed, the exit code is non-zero, nothing claims
the database was restored, and neither the model volumes nor
`docker compose up -d` are reached. The `select 1` in step 3 exists so that the
common case - the wrong credentials, a postgres that is not up yet - fails
before the load starts, with the error PostgreSQL actually gave.

### When the restore does not finish

A step that fails stops the restore. The error says what is restored, what can
be half-written and which services do not run:

```text
error: the restore did not finish: restored 11 files; chap, worker were stopped and do not run; fix the cause, then run `chap-devops backup restore` again
  caused by: the chap_core database was not changed
  caused by: pg_restore failed (exit 1): could not execute query: ERROR:  out of shared memory
```

The restore can run again from the start: it replaces the same files, database
and volumes.

A Ctrl-C stops the restore at the next step, with the same line and exit code
130. chap-devops removes the staging directory and the `busybox` container that
wrote to a component volume. A second Ctrl-C stops chap-devops at once, with no
message.

### Whose deployment it becomes

A restore never takes the archive's compose project name. That name is what
every container and named volume of a deployment is prefixed with, so adopting
it would point this deployment at the volumes of the one the backup came from
and abandon its own. Restoring production's archive into a staging copy is a
normal thing to do, and the plan says which name is kept:

```text
  identity    chapy-8df379 is kept; the archive's own (chapx-31ab52) is not adopted, so this deployment keeps its containers and volumes
```

Everything else in `.chap-devops/project.yaml` does come from the archive, the API
port included - the `.env` beside it sets that too, and the two have to agree.
The DHIS2 port in `.chap-devops/components.yaml` also comes from the archive.

The labels of the plan are padded to one width: `files`, `database`, `models`,
`components` and `identity`. Above them, the `from` line names the deployment
that the archive came from and its chap-core tag, for example
`from   deployment chapx (chap-core v2.4.0)`. For a deployment without
chap-core, it says `from   deployment chapx (no chap-core)`.

### A second deployment on the same machine

A staging copy on the machine of the deployment it copies gets that
deployment's ports from the archive (by default 8700, 8780 for DHIS2 and 8790
for OGS). Before the restore starts the deployment, it does the port check of
`chap-devops up`. If the other deployment is up, the restore puts the data back and
then stops. For the chap-core, model and DHIS2 archive above:

```text
error: restored 11 files, the chap_core database, the data of chapkit-simple-multistep-model, dhis2, dhis2-db, and did not start the deployment: 2 host ports this deployment needs are already in use
  port 8700 (needed by chap) is in use, and chapx (/srv/chapx) publishes it too; stop it with `chap-devops -C /srv/chapx down`, or move this one: set CHAP_API_PORT=8701 in `.env`
  port 8780 (needed by dhis2) is in use, and chapx (/srv/chapx) publishes it too; stop it with `chap-devops -C /srv/chapx down`, or move this one: run `chap-devops components enable dhis2 --port 8781`
  or run `chap-devops up --no-preflight` to hand the conflict to Docker
  or run `chap-devops up --replace` to stop chapx first
  if you move the port, run `chap-devops up` to start it
```

The data is restored at that point, and the command exits with code 1. The
ports that you set at `chap-devops init` do not prevent this, because the restore
writes the ports of the archive. To prevent it, restore without the start and
move the ports before `chap-devops up`:

```sh
cd chapy
chap-devops backup restore ../chapx/chap-devops-backup-chapx-20261012-113057.tar.gz --no-start
```

1. Set `CHAP_API_PORT=8701` in `.env`.
2. If the archive enables DHIS2, run `chap-devops components enable dhis2 --port 8781`.
   If it enables OGS, run `chap-devops components enable ogs --port 8791`.
3. Run `chap-devops up`.
4. If the archive holds the DHIS2 database, run `chap-devops dhis2 analytics` when
   DHIS2 answers.

If you skip the steps, `chap-devops up` names the ports in use and the commands that
move them. A restore that stopped at the port check does the same: do steps 1
to 4. A `--files-only` restore also writes the ports of the archive, so do the
same steps after it.

The port check also sees a port that the restore moves a running service to.
If the `dhis2` of this deployment runs on 8781 and the archive sets 8780, the
check looks at 8780, because `chap-devops up` recreates `dhis2` on that port.

### Taking over the identity

`--adopt-identity` is the takeover, for the one case that wants it: this
deployment *is* the one in the archive, moved to another directory or another
machine, and should answer to its name again. The plan says so:

```text
  identity    compose project chapx-31ab52, taken over from the archive (--adopt-identity)
  leaves      the containers and volumes of chapy-8df379, if it has any, stay in Docker, and this directory does not name them any more
  shared      /srv/chapx also records the compose project name chapx-31ab52, so the two directories use the same containers and volumes; use only one of them, or remove /srv/chapx
```

The `leaves` line is about the name that this deployment had before. The
restore stops all its containers first, and not only the services of step 1.
To delete them and their data, run `docker compose -p chapy-8df379 down`, then
`chap-devops cleanup`.

If containers of the archive's name run on this machine, the restore stops
before it changes anything, because it would replace their data while they use
it. The error names the `docker compose -p chapx-31ab52 stop` that stops them.

On the same machine, the old directory then has the same compose project name.
The `shared` line is in the plan only when the old directory is still there,
and the closing lines of the restore repeat it as a warning. `chap-devops doctor` in
either directory warns on its `compose project` line: `<name>, and <dir>
records the same name, so these directories use the same containers and
volumes`, with the fix `use only one of these directories, or remove <dir>`.
`chap-devops down --volumes` in the old directory removes the volumes the new one
uses. Remove the old directory, and do not run chap-devops in it again.

The restore records the takeover as `adopted_identity: true` in
`.chap-devops/project.yaml`. So `chap-devops doctor` does not warn that the database volume
predates the deployment: the volume is the one from the old directory.

### Scopes

- `--files-only` does step 2 and nothing else, and needs no Docker at all,
  which is handy for rebuilding a project directory on a new machine before
  starting anything. Its plan says `files only (--files-only): no service is
  stopped or started`.
- `--db-only` restores the chap-core database alone: it stops `chap` and
  `worker` (step 1), does step 3, and then starts the deployment (step 6)
  unless `--no-start`. A running model loses chap-core for that time, and
  registers again within about a minute.
- `--no-models` leaves the model data volumes as they are.
- `--no-components` leaves the component data volumes as they are.
- `--no-start` skips the last step.

`--files-only` cannot be combined with `--db-only`, `--no-models`,
`--no-components` or `--no-start`, `--db-only` cannot be combined with
`--no-models` or `--no-components`, and `--adopt-identity` cannot be combined
with `--db-only`.

## JSON output

With `--json`, both commands print one JSON object. Its `messages` hold the
lines of the human output, each with its `level`, the hints included.

- `chap-devops backup create` gives `path`, `size_bytes` and the `manifest` of the
  archive.
- `chap-devops backup restore` gives `files`, `database`, `database_warnings`,
  `models`, `components`, `stopped`, `started`, `env_backup`,
  `kept_credentials`, `removed_state` and the `plan` it followed, with the
  manifest of the archive in it.

Under `--json`, the restore prints its plan and its question to stderr, so
stdout holds only the JSON object. Without a terminal, pass `--yes`, or the
restore stops with `pass --yes`. A command that fails gives `"ok": false` and
the message in `error`, as every chap-devops command does.

## The same thing without chap-devops

Every step is an ordinary Docker command. They all need the project's `-f` list,
which `chap-devops docker run -- ...` supplies (or write out

```sh
docker compose -f compose.yml -f compose.chap-devops.yml -f compose.marketplace.yml ...
```

yourself). `$PGU` and `$PGDB` are `POSTGRES_USER` and `POSTGRES_DB` from `.env`,
defaulting to `chap` and `chap_core`.

| step | command |
| --- | --- |
| list an archive | `tar -tzf <archive>` |
| read its manifest | `tar -xzf <archive> -O manifest.yaml` |
| unpack the files | `tar -xzf <archive> -C <project> --strip-components=1 files` |
| dump the database | `docker compose exec -T postgres pg_dump -U $PGU -Fc $PGDB > chap_core.dump` |
| make the database new | in `postgres`: `dropdb -U $PGU --if-exists --force $PGDB`, then `createdb -U $PGU $PGDB` |
| load the database | `docker compose exec -T postgres pg_restore -U $PGU -d $PGDB --no-owner < chap_core.dump` |
| read a model's data | `docker compose run --rm --no-deps -T <service>-init tar cf - -C <data_dir> . > <service>.tar` |
| write it back | `docker compose run --rm --no-deps -T <service>-init sh -c 'rm -rf <data_dir>/* <data_dir>/.[!.]* <data_dir>/..?* 2>/dev/null; tar xf - -C <data_dir>' < <service>.tar` |
| hand it to the model | `docker compose run --rm --no-deps -T <service>-init chown -R 1000:1000 <data_dir>` (`0:0` for a root model) |
| check the connection | `docker compose exec -T postgres psql -U $PGU -d $PGDB -tAc 'select 1'` |
| hold a service still | `docker compose pause <service>`, and `unpause` afterwards |
| read a component volume | `docker run --rm -v <project>_ogs_data:/v busybox:1.38 tar -C /v -cf - . > ogs.tar` |
| write it back | `docker run --rm -i -v <project>_ogs_data:/v busybox:1.38 sh -c 'rm -rf /v/* /v/.[!.]* /v/..?* 2>/dev/null; tar -C /v -xf -' < ogs.tar` |
| dump the DHIS2 database | `docker compose exec -T dhis2-db sh -c 'pg_dump -U "$POSTGRES_USER" -d "$POSTGRES_DB" -Fc -Z 1 -T "analytics_*" -T "aggregated_*" -T "completeness_*" -T "_*" --exclude-table-data=audit' > dhis2-db.dump` |
| load it | `docker compose cp dhis2-db.dump dhis2-db:/tmp/d.dump`, then in `dhis2-db`: `dropdb --force`, `createdb` and `pg_restore -j 4 --no-owner --no-privileges /tmp/d.dump` |
| mark it complete | in `dhis2-db`: `psql -U "$POSTGRES_USER" -d "$POSTGRES_DB" -c "COMMENT ON DATABASE \"$POSTGRES_DB\" IS 'chap-devops: seed restored'"` |

On a seeded deployment, the health check of `dhis2-db` asks for the mark. The
new database from `createdb` does not have it. Without the last step, the
health check fails, Docker marks `dhis2-db` unhealthy after 30 checks (about 5
minutes), and `dhis2` waits for a healthy `dhis2-db` before it starts. See
[DHIS2](./dhis2.md#a-restore-that-stops).

Stop `chap`, `worker`, the model services, `ogs`, `s3` and `dhis2` before you
load a database or a data volume. Keep `dhis2-db` running for its own dump and
restore. Start the services again afterwards. `<data_dir>` and
the uid:gid are in the manifest, one entry per model; `<project>` is the
`compose_project` in `.chap-devops/project.yaml`, which is also the prefix
`docker volume ls` shows.
