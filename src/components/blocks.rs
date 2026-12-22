//! The per-component blocks of `components.yaml` and their `serde` defaults.

use super::*;

/// `true`, for the `serde` default of a flag that is on unless said otherwise.
fn enabled_by_default() -> bool {
    true
}

fn default_ogs_port() -> Option<u16> {
    Some(OGS_DEFAULT_PORT)
}

fn default_ogs_tag() -> String {
    OGS_DEFAULT_TAG.to_string()
}

/// chap-core's own block. It has no settings of its own: the API port, the
/// image tag and the model set all live in `project.yaml` and `models.yaml`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ChapCoreComponent {
    #[serde(default = "enabled_by_default")]
    pub enabled: bool,
}

impl Default for ChapCoreComponent {
    fn default() -> ChapCoreComponent {
        ChapCoreComponent { enabled: true }
    }
}

/// The `ogs` block.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct OgsComponent {
    #[serde(default)]
    pub enabled: bool,
    /// Host port OGS is published on. OGS has a web interface, so it is
    /// published by default rather than hidden on the compose network; `None`
    /// keeps it on the compose network alone, for a deployment whose way in is
    /// a reverse proxy.
    #[serde(default = "default_ogs_port")]
    pub port: Option<u16>,
    /// The public origin OGS builds absolute links from, for an instance
    /// reached through a proxy rather than on its own port. `None` leaves OGS
    /// to compose them from the request, which behind a proxy names the
    /// internal address.
    #[serde(default)]
    pub base_url: Option<String>,
    /// Whether the instance config turns ingestion over HTTP off.
    ///
    /// A record of what `ogs/geoservice.yaml` says, not the setting
    /// itself: that file is the operator's, and OGS reads it and not this.
    #[serde(default)]
    pub read_only: bool,
    /// The tag the compose file defaults to, and the one `.env` pins.
    #[serde(default = "default_ogs_tag")]
    pub image_tag: String,
}

impl Default for OgsComponent {
    fn default() -> OgsComponent {
        OgsComponent {
            enabled: false,
            port: Some(OGS_DEFAULT_PORT),
            base_url: None,
            read_only: false,
            image_tag: OGS_DEFAULT_TAG.to_string(),
        }
    }
}

/// The `s3` block.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct S3Component {
    #[serde(default)]
    pub enabled: bool,
    /// Host port the object store is published on. `None` — the default —
    /// keeps it inside the compose network, which is where OGS reaches it.
    #[serde(default)]
    pub port: Option<u16>,
}

fn default_dhis2_port() -> Option<u16> {
    Some(DHIS2_DEFAULT_PORT)
}

fn default_dhis2_tag() -> String {
    DHIS2_DEFAULT_TAG.to_string()
}

fn default_dhis2_image() -> String {
    DHIS2_IMAGE.to_string()
}

/// The DHIS2 database as the `chap-devops up` that created it made it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Dhis2Database {
    /// Whether it was restored from a dump. DHIS2 builds the others from empty.
    pub seeded: bool,
    /// Whether that restore gave every user the seed password.
    pub seed_password: bool,
}

/// The `dhis2` block.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Dhis2Component {
    #[serde(default)]
    pub enabled: bool,
    /// Host port DHIS2 is published on. DHIS2 is a web application people log
    /// into, so it is published by default rather than hidden on the compose
    /// network; `None` keeps it inside, for a deployment whose way in is a
    /// reverse proxy.
    #[serde(default = "default_dhis2_port")]
    pub port: Option<u16>,
    /// The tag the compose file defaults to, and the one `.env` pins.
    #[serde(default = "default_dhis2_tag")]
    pub image_tag: String,
    /// The image repository: `dhis2/core` for releases, and another (such as
    /// `dhis2/core-dev` with tag `master`, the next version) for trying one
    /// that is not released yet.
    #[serde(default = "default_dhis2_image")]
    pub image: String,
    /// What the database is restored from the first time it is created.
    #[serde(default)]
    pub seed: Dhis2Seed,
    /// Whether the restore of the seed gives every DHIS2 user one password,
    /// and turns on every account. The password is in `.env` as
    /// [`DHIS2_SEED_PASSWORD_ENV_VAR`](crate::components::DHIS2_SEED_PASSWORD_ENV_VAR),
    /// never here. `false` keeps the passwords of the dump.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub seed_password: bool,
    /// What `dhis2_db` was created from. `seed` and `image_tag` say it only
    /// until one of them changes. `None` when chap-devops does not know.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub database: Option<Dhis2Database>,
    /// Which Modeling App build `chap-devops dhis2 apps` and `connect`
    /// install. Set by `init --modeling-app` or by `--modeling-app` on those
    /// two commands.
    #[serde(default, skip_serializing_if = "ModelingApp::is_stable")]
    pub modeling_app: ModelingApp,
    /// The unstable build installed last; see [`ModelingAppBuild`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modeling_app_build: Option<ModelingAppBuild>,
    /// When `chap-devops dhis2 connect` last got as far as a verified route and both
    /// apps here, as a UTC timestamp. `None` for a deployment no such run has
    /// been recorded for, which is every deployment until one happens.
    ///
    /// **A record of a command that ran, not a fact about DHIS2, and never
    /// evidence.** It exists for one purpose: to stop `chap-devops up` and
    /// `chap-devops status` naming [`dhis2_connect_hint`] on a deployment that has
    /// already been through it. Nothing decides anything else by it. The route
    /// can be deleted, repointed or disabled in DHIS2's own interface a minute
    /// later and this timestamp will not move, because nothing here asks - only
    /// `chap-devops dhis2 show` does, and it asks DHIS2 rather than this file.
    ///
    /// So it is cleared wherever the thing it was true of can have gone:
    /// [`Components::set_enabled`] forgets it when the component is switched
    /// off - the seed dump a re-enabled DHIS2 restores ships a `chap` route
    /// pointing at somebody else's Chap, and a stale record would hide exactly
    /// that - and `chap-devops down --volumes` forgets it with `dhis2_db` itself.
    ///
    /// `None` when nothing has recorded a connect.
    #[serde(default)]
    pub connected_at: Option<String>,
}

impl Default for Dhis2Component {
    fn default() -> Dhis2Component {
        Dhis2Component {
            enabled: false,
            port: Some(DHIS2_DEFAULT_PORT),
            image_tag: DHIS2_DEFAULT_TAG.to_string(),
            image: DHIS2_IMAGE.to_string(),
            seed: Dhis2Seed::Default,
            seed_password: false,
            database: None,
            modeling_app: ModelingApp::Stable,
            modeling_app_build: None,
            connected_at: None,
        }
    }
}
