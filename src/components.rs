//! `.chap-devops/components.yaml` — which pieces a deployment is made of.
//!
//! A deployment is chap-core plus whatever else was asked for. chap-core is a
//! component like the others, on by default; OGS (Open Geo Service), an
//! S3-compatible object store and DHIS2 are opt-in. The file is intent, like
//! `project.yaml` and `models.yaml`: `chap-devops sync` renders one compose file per
//! enabled component from it.
//!
//! Every field carries a `serde` default, so a file that leaves a field out,
//! or a project without the file, loads as "chap-core on, nothing else".
//!
//! Two fields in here are records rather than intent, and each says so where it
//! is declared: [`OgsComponent::read_only`] mirrors what
//! `ogs/geoservice.yaml` says, and [`Dhis2Component::connected_at`] notes
//! when `chap-devops dhis2 connect` last finished. Neither is ever read as evidence -
//! OGS reads its own config file, and only `chap-devops dhis2 show` asks DHIS2.

use crate::error::{ChapError, Result};
use serde::{Deserialize, Serialize};

mod args;
mod blocks;
mod component;
mod dump_version;
mod external;
mod modeling_app;
mod notes;
mod seed;

pub use args::*;
pub use blocks::*;
pub use component::*;
pub use dump_version::*;
pub use external::*;
pub use modeling_app::*;
pub use notes::*;
pub use seed::*;

/// The enabled component set, inside [`crate::project::CHAP_DEVOPS_DIR`].
pub const COMPONENTS_FILE: &str = "components.yaml";

/// Compose file rendered for the `ogs` component.
pub const OGS_COMPOSE: &str = "compose.ogs.yml";
/// Compose file rendered for the `s3` component.
pub const S3_COMPOSE: &str = "compose.s3.yml";
/// Compose file rendered for the `dhis2` component.
pub const DHIS2_COMPOSE: &str = "compose.dhis2.yml";

/// Directory, relative to the project, holding the OGS instance config.
pub const OGS_DIR: &str = "ogs";
/// The OGS instance config, inside [`OGS_DIR`]. Mounted read-only at
/// `/app/geoservice.yaml`.
pub const OGS_CONFIG_FILE: &str = "geoservice.yaml";
/// Dataset plugins, inside [`OGS_DIR`]. Mounted read-only at
/// [`OGS_PLUGINS_TARGET`] when the directory exists.
pub const OGS_PLUGINS_DIR: &str = "plugins";
/// Where [`OGS_PLUGINS_DIR`] is mounted, and what the `plugins_dir` key of the
/// instance config then points at.
pub const OGS_PLUGINS_TARGET: &str = "/app/plugins";
/// The instance config key naming the plugin directory.
pub const OGS_PLUGINS_KEY: &str = "plugins_dir";
/// The instance config key that makes OGS read-only: with
/// `authentication: {enabled: true}` and no tokens, anyone can read and
/// nobody can change anything. OGS refuses the old `read_only` key.
pub const OGS_AUTH_KEY: &str = "authentication";
/// The instance config key that says where OGS keeps `catalog/`: its data
/// folder, or a bucket of the `s3` component.
pub const OGS_STORAGE_KEY: &str = "storage";

/// Image OGS is deployed from.
pub const OGS_IMAGE: &str = "ghcr.io/dhis2/open-geo-service";
/// Tag `ogs` follows unless `.env` pins another: the newest build. The
/// newest release, 0.2.0, has no authentication and no S3 storage, so it cannot
/// be the default yet.
pub const OGS_DEFAULT_TAG: &str = "main";
/// Container port OGS listens on, and the port chap-core reaches it at.
pub const OGS_CONTAINER_PORT: u16 = 9000;
/// Host port `ogs` publishes unless `--port` says otherwise: chap-devops's 87xx block,
/// away from the 9000 so much else defaults to (see
/// [`crate::project::DEFAULT_API_PORT`]).
pub const OGS_DEFAULT_PORT: u16 = 8790;
/// The `.env` variable that moves the OGS image pin.
pub const OGS_TAG_ENV_VAR: &str = "OGS_IMAGE_TAG";
/// The variable naming the public origin OGS builds its STAC and openEO links
/// from, which is what a deployment behind a reverse proxy needs.
pub const OGS_BASE_URL_ENV_VAR: &str = "GEOSERVICE_BASE_URL";

/// The dataset credential variables an OGS deployment is given, in the order
/// they are written and reported.
///
/// `CDS_API_KEY` is the Copernicus Climate Data Store: the ERA5-Land daily
/// datasets, ERA5-Heat and ESA CCI land cover. `EDH_API_KEY` is the DestinE
/// Earth Data Hub: the ERA5-Land monthly datasets and daily normals, and the
/// Copernicus DEM. `CDSE_S3_*` is the Copernicus Data Space Ecosystem, for
/// CLMS NDVI. WorldPop and CHIRPS3 are public and need none of them.
/// `docs/components.md` maps each dataset family to the account it needs.
///
/// OGS treats an empty variable as an unset one, so the compose file passes
/// all four unconditionally, and a deployment that sets none behaves as one
/// whose compose file never mentioned them.
pub const OGS_DATA_SOURCE_ENV_VARS: &[&str] = &[
    "CDS_API_KEY",
    "EDH_API_KEY",
    "CDSE_S3_ACCESS_KEY",
    "CDSE_S3_SECRET_KEY",
];

/// The settings of OGS that are passed only when `.env` sets them: the compute
/// limits, whose default OGS computes from the machine (an empty value is not
/// a number), and the take-over of a writer lease that an OGS stopped without
/// releasing (only `1` turns it on).
pub const OGS_OPTIONAL_ENV_VARS: &[&str] = &[
    "GEOSERVICE_MAX_CONCURRENT_JOBS",
    "DASK_NUM_WORKERS",
    "TOKIO_WORKER_THREADS",
    "GEOSERVICE_TAKE_OVER_WRITER_LEASE",
];

/// Image the `s3` component runs: RustFS, an S3-compatible object store.
pub const S3_IMAGE: &str = "rustfs/rustfs";
/// Tag `s3` follows unless `.env` pins another.
pub const S3_DEFAULT_TAG: &str = "latest";
/// Container port the object store listens on.
pub const S3_CONTAINER_PORT: u16 = 9000;
/// The `.env` variable that moves the object store's image pin.
pub const S3_TAG_ENV_VAR: &str = "S3_IMAGE_TAG";
/// The `.env` variables holding the object store's root credentials.
pub const S3_ACCESS_KEY_ENV_VAR: &str = "S3_ACCESS_KEY";
pub const S3_SECRET_KEY_ENV_VAR: &str = "S3_SECRET_KEY";
/// Bucket the one-shot init service creates for OGS.
pub const S3_BUCKET: &str = "ogs";
/// Region the bucket is signed for. RustFS ignores it, but SigV4 has to name
/// one, and OGS sends it too.
pub const S3_REGION: &str = "us-east-1";

/// Directory, relative to the project, holding the DHIS2 instance config.
pub const DHIS2_DIR: &str = "dhis2";
/// The DHIS2 instance config, inside [`DHIS2_DIR`]. Mounted read-only at
/// `/opt/dhis2/dhis.conf`, where DHIS2 requires it.
pub const DHIS2_CONFIG_FILE: &str = "dhis.conf";

/// Image the `dhis2` component runs. Multi-arch since 2.39.1-rc, so no overlay
/// or component file pins a platform for it.
pub const DHIS2_IMAGE: &str = "dhis2/core";
/// Minor line `dhis2` follows unless `.env` pins another. A two-part tag rather
/// than a full version, so a patch release arrives with a `docker pull`.
pub const DHIS2_DEFAULT_TAG: &str = "2.42";
/// The `.env` variable that moves the DHIS2 image pin.
pub const DHIS2_TAG_ENV_VAR: &str = "DHIS2_IMAGE_TAG";
/// Host port `dhis2` publishes unless something says otherwise: chap-devops's 87xx
/// block rather than the container's 8080, which a DHIS2 already running on
/// this machine is likely to hold (see [`crate::project::DEFAULT_API_PORT`]).
pub const DHIS2_DEFAULT_PORT: u16 = 8780;
/// The `.env` variable holding the DHIS2 database password, generated once and
/// never rewritten: the database volume was created with it.
pub const DHIS2_DB_PASSWORD_ENV_VAR: &str = "DHIS2_DB_PASSWORD";
/// The `.env` variable holding the key DHIS2 encrypts stored credentials with.
///
/// At least 24 characters, or DHIS2 stops on `ENCRYPTION_PASSWORD_TOO_SHORT`;
/// empty and it encrypts with a password compiled into its own source, which
/// every other DHIS2 in the world also has.
pub const DHIS2_ENCRYPTION_PASSWORD_ENV_VAR: &str = "DHIS2_ENCRYPTION_PASSWORD";
/// The `.env` variable that moves the seed dump the one-shot fetches.
pub const DHIS2_SEED_ENV_VAR: &str = "DHIS2_DB_DUMP_URL";
/// The `.env` variable with the password the restore of the seed gives every
/// DHIS2 user. It is in `.env` only, because it is a secret.
pub const DHIS2_SEED_PASSWORD_ENV_VAR: &str = "DHIS2_SEED_PASSWORD";
/// The `.env` variable that replaces the time `dhis2-db` gets to restore its
/// seed before a failed health check counts.
pub const DHIS2_DB_START_ENV_VAR: &str = "DHIS2_DB_START_PERIOD";
/// The `.env` variable that replaces the JVM options, the heap sizes among them.
pub const DHIS2_JAVA_ENV_VAR: &str = "DHIS2_JAVA_TOOL_OPTIONS";
/// What the compose file passes when [`DHIS2_JAVA_ENV_VAR`] is unset, written
/// into `.env` as the commented starting point an operator edits.
pub const DHIS2_DEFAULT_JAVA_OPTIONS: &str = "-Xms2g -Xmx4g -XX:+UseG1GC";

/// The DHIS2 climate demo database published for each minor line, keyed by the
/// minor.
///
/// A table rather than a URL built from the tag, because the published path does
/// not follow from it (the 2.42 line publishes `climate/laos/2.42/laos.sql.gz`).
/// Only dumps that are there belong in it: the 2.41 one this used to list is
/// gone, and a dead URL here fails the seed one-shot and with it `chap-devops up`. A
/// minor this does not list has no dump chap-devops can name, so such a deployment
/// starts empty and is told so.
pub const DHIS2_SEED_DUMPS: &[(&str, &str)] =
    &[("2.42", crate::compose::render::DHIS2_DEFAULT_SEED_URL)];

/// The DHIS2 versions chap-devops offers to pick between, newest first: the minor
/// lines it has been run against. Any other tag still works when given.
pub const DHIS2_VERSIONS: &[&str] = &["2.43", "2.42", "2.41"];

/// The name every container that has to reach this machine resolves it by.
pub const HOST_GATEWAY: &str = "host.docker.internal";

/// The whole of `components.yaml`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Components {
    #[serde(rename = "chap-core", default)]
    pub chap_core: ChapCoreComponent,
    #[serde(default)]
    pub ogs: OgsComponent,
    #[serde(default)]
    pub s3: S3Component,
    #[serde(default)]
    pub dhis2: Dhis2Component,
    /// A DHIS2 somewhere else, when one has been recorded. Absent from the
    /// file otherwise, so a deployment that never used it reads as it did.
    #[serde(
        rename = "dhis2-external",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub dhis2_external: Option<ExternalDhis2>,
    /// A chap-core somewhere else, when one has been recorded. Absent from the
    /// file otherwise.
    #[serde(
        rename = "chap-core-external",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub chap_core_external: Option<ExternalChapCore>,
    /// The address the host ports are published on, from `.env` and never
    /// from this file. `None` is every address.
    #[serde(skip)]
    pub published_on: Option<std::net::IpAddr>,
}

impl Components {
    /// Where this machine reaches a published host port: `localhost`, unless
    /// the ports are on one other address, because `localhost` does not answer
    /// then.
    pub fn host_url(&self, port: u16) -> String {
        match self.published_on {
            Some(address)
                if !address.is_unspecified() && address != std::net::Ipv4Addr::LOCALHOST =>
            {
                format!("http://{}:{port}", crate::dotenv::address(address))
            }
            _ => format!("http://localhost:{port}"),
        }
    }

    /// Whether one component is on.
    pub fn is_enabled(&self, component: Component) -> bool {
        match component {
            Component::ChapCore => self.chap_core.enabled,
            Component::Ogs => self.ogs.enabled,
            Component::S3 => self.s3.enabled,
            Component::Dhis2 => self.dhis2.enabled,
        }
    }

    /// Turn one on or off, leaving its settings alone.
    ///
    /// [`Dhis2Component::connected_at`] is the one thing a switch-off does not
    /// leave alone, and it is not a setting: it records that a
    /// `chap-devops dhis2 connect` finished against a DHIS2 this deployment no longer
    /// has. Forgetting it here rather than in `chap-devops components disable` is
    /// what keeps the browser's components page and `chap-devops init --force` from
    /// each having to remember to do it.
    pub fn set_enabled(&mut self, component: Component, on: bool) {
        match component {
            // Either this deployment runs chap-core or it names one elsewhere,
            // never both, so turning its own on forgets the other.
            Component::ChapCore => {
                self.chap_core.enabled = on;
                if on {
                    self.chap_core_external = None;
                }
            }
            Component::Ogs => self.ogs.enabled = on,
            Component::S3 => self.s3.enabled = on,
            Component::Dhis2 => {
                self.dhis2.enabled = on;
                if !on {
                    self.dhis2.connected_at = None;
                    self.dhis2.modeling_app_build = None;
                }
            }
        }
    }

    /// Whether there is a chap-core API to talk to: this deployment's own, or
    /// one elsewhere that it names.
    pub fn has_chap_core_api(&self) -> bool {
        self.chap_core.enabled || self.chap_core_external.is_some()
    }

    /// Whether `chap-devops up` and `chap-devops status` should still name
    /// `chap-devops dhis2 connect`.
    ///
    /// Local knowledge and nothing else: this deployment has a DHIS2, it has a
    /// chap-core for the route to point at, and
    /// [`Dhis2Component::connected_at`] records no connect. chap-core is part
    /// of it because `chap-devops dhis2 connect` refuses without one - the route
    /// would aim at a service that is not there - so a `--without chap-core`
    /// deployment is never asked for something it cannot do.
    ///
    /// An external DHIS2 ([`ExternalDhis2`]) is asked the same question of its
    /// own record: it is the DHIS2 `chap-devops dhis2 connect` would connect.
    pub fn dhis2_needs_connecting(&self) -> bool {
        self.has_chap_core_api()
            && match &self.dhis2_external {
                Some(external) => external.connected_at.is_none(),
                None => self.dhis2.enabled && self.dhis2.connected_at.is_none(),
            }
    }

    /// The `connected_at` record of whichever DHIS2 `chap-devops dhis2` talks to:
    /// the external one when there is one, the component otherwise.
    pub fn dhis2_connected_at_mut(&mut self) -> &mut Option<String> {
        match &mut self.dhis2_external {
            Some(external) => &mut external.connected_at,
            None => &mut self.dhis2.connected_at,
        }
    }

    /// The host port one component publishes, when it publishes one.
    pub fn port_of(&self, component: Component) -> Option<u16> {
        match component {
            Component::ChapCore => None,
            Component::Ogs => self.ogs.port.filter(|_| self.ogs.enabled),
            Component::S3 => self.s3.port.filter(|_| self.s3.enabled),
            Component::Dhis2 => self.dhis2.port.filter(|_| self.dhis2.enabled),
        }
    }

    /// Every enabled component, in [`Component::ALL`] order.
    pub fn enabled(&self) -> Vec<Component> {
        Component::ALL
            .iter()
            .copied()
            .filter(|c| self.is_enabled(*c))
            .collect()
    }

    /// `chap-core, ogs` — the enabled set as one cell. A chap-core elsewhere
    /// leads it as `chap-core (elsewhere)`: not a component this deployment
    /// runs, and still the one its models and its DHIS2 route talk to.
    pub fn label(&self) -> String {
        let mut names: Vec<&str> = self.enabled().iter().map(|c| c.name()).collect();
        if self.chap_core_external.is_some() {
            names.insert(0, "chap-core (elsewhere)");
        }
        if names.is_empty() {
            return "none".to_string();
        }
        names.join(", ")
    }

    /// The compose files the enabled components contribute, in the order they
    /// belong in the `-f` list: after `compose.chap-devops.yml`, before the
    /// marketplace umbrella.
    pub fn compose_files(&self) -> Vec<String> {
        self.enabled()
            .into_iter()
            .filter_map(Component::compose_file)
            .map(str::to_string)
            .collect()
    }

    /// The URL a human reaches OGS at from this machine, or `None` for an
    /// instance that publishes no host port - or none at all.
    ///
    /// A disabled component reaches nothing, so this answers on the same terms
    /// as [`Components::port_of`]: a recorded port belongs to an instance that
    /// is switched off until something turns it on.
    pub fn ogs_url(&self) -> Option<String> {
        self.port_of(Component::Ogs).map(|port| self.host_url(port))
    }

    /// The one cell that says how OGS is reached: its own host port, or the
    /// compose network plus whatever proxy the base URL names.
    ///
    /// An unpublished instance is not unreachable, it is reached somewhere
    /// else, so the base URL is printed where the address would be rather than
    /// being a setting nothing on the screen mentions.
    pub fn ogs_reach(&self) -> String {
        match (&self.ogs_url(), &self.ogs.base_url) {
            (Some(url), _) => url.clone(),
            (None, Some(base)) => format!("internal (proxy: {base})"),
            (None, None) => "internal".to_string(),
        }
    }

    /// The one cell that says how DHIS2 is reached: its own host port, or the
    /// compose network.
    ///
    /// The same terms [`Components::ogs_reach`] answers on, minus the proxy: the
    /// origin DHIS2 builds absolute links from is `server.base.url` in
    /// `dhis2/dhis.conf`, which is the operator's file, so chap-devops records no
    /// second copy of it to print here.
    pub fn dhis2_reach(&self) -> String {
        match self.port_of(Component::Dhis2) {
            Some(port) => self.host_url(port),
            None => "internal".to_string(),
        }
    }

    /// The dump the first `chap-devops up` would restore, or `None` for a database
    /// DHIS2 migrates from empty.
    ///
    /// `Dhis2Seed::Default` resolves through [`dhis2_seed_dump`], so a minor line
    /// with no published dump answers `None` exactly as `none` does - and
    /// [`dhis2_unknown_seed`] is the line that tells the operator which of the
    /// two happened.
    pub fn dhis2_seed_source(&self) -> Option<&str> {
        match &self.dhis2.seed {
            Dhis2Seed::Default => dhis2_seed_dump(&self.dhis2.image_tag),
            Dhis2Seed::None => None,
            Dhis2Seed::From(source) => Some(source.as_str()),
        }
    }

    /// The record of a `dhis2_db` that is created now.
    pub fn new_dhis2_database(&self) -> Dhis2Database {
        let seeded = self.dhis2_seed_source().is_some();
        Dhis2Database {
            seeded,
            seed_password: seeded && self.dhis2.seed_password,
        }
    }

    /// Whether the users of the DHIS2 database have the seed password. Without
    /// a record of the database, the setting is what there is to go by, and
    /// not the tag, which can have moved since.
    pub fn dhis2_has_seed_password(&self) -> bool {
        match &self.dhis2.database {
            Some(database) => database.seed_password,
            None => self.dhis2.seed != Dhis2Seed::None && self.dhis2.seed_password,
        }
    }

    /// Whether the seed was left at `default` and the pinned minor line has no
    /// dump chap-devops knows of.
    ///
    /// The database then starts empty, and [`dhis2_unknown_seed`] is the line
    /// that says so *with the reason*. One rule in one place, because that line
    /// and the general seed note would otherwise both say "starts empty" and a
    /// reader would get the same sentence twice.
    pub fn dhis2_seed_is_unknown(&self) -> bool {
        self.dhis2.seed == Dhis2Seed::Default && self.dhis2_seed_source().is_none()
    }
}

#[cfg(test)]
mod tests;
