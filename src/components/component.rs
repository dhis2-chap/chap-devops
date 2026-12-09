//! [`Component`]: the names of the pieces a deployment is made of.

use super::*;

/// One component, by name.
///
/// The names are what `chap-devops components enable NAME` and `init --with NAME`
/// accept, and what `components.yaml` keys its blocks on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Component {
    /// chap-core, its worker, Valkey and PostgreSQL. On by default.
    ChapCore,
    /// Open Climate Service, beside chap-core.
    Ocs,
    /// An S3-compatible object store, for OCS to keep its objects in.
    S3,
    /// DHIS2 and its own database, beside Chap.
    Dhis2,
}

impl Component {
    /// Every component, in the order they are listed and rendered.
    pub const ALL: &'static [Component] = &[
        Component::ChapCore,
        Component::Ocs,
        Component::S3,
        Component::Dhis2,
    ];

    /// The name this component is spelled with everywhere.
    pub fn name(self) -> &'static str {
        match self {
            Component::ChapCore => "chap-core",
            Component::Ocs => "ocs",
            Component::S3 => "s3",
            Component::Dhis2 => "dhis2",
        }
    }

    /// One line saying what it is, for `chap-devops components list`.
    pub fn summary(self) -> &'static str {
        match self {
            Component::ChapCore => "Chap itself: chap-core, its worker, Valkey and PostgreSQL",
            Component::Ocs => "Open Climate Service: climate data, reachable at http://ocs:9000",
            Component::S3 => "RustFS, an S3-compatible object store OCS will keep objects in",
            Component::Dhis2 => "DHIS2 and its own database, for a deployment that wants one",
        }
    }

    /// The component a name stands for.
    ///
    /// Accepts the underscore spelling of `chap-core` as well, since the
    /// marketplace ids around it use underscores.
    pub fn from_name(name: &str) -> Result<Component> {
        let wanted = name.trim().to_ascii_lowercase().replace('_', "-");
        Component::ALL
            .iter()
            .copied()
            .find(|c| c.name() == wanted)
            .ok_or_else(|| ChapError::UnknownComponent(name.trim().to_string()).into())
    }

    /// The compose service whose container says whether this component is
    /// running.
    ///
    /// The three opt-in components name their own service, so this is
    /// [`Component::name`] for them; chap-core's is upstream's `chap`, which is
    /// the one reason this is a method rather than that one. Every caller that
    /// asks docker whether a component is up goes through here, so
    /// `chap-devops status`, `chap-devops doctor` and `chap-devops open` all judge it by the same
    /// container.
    pub fn service(self) -> &'static str {
        match self {
            Component::ChapCore => crate::compose::API_SERVICE,
            Component::Ocs => crate::compose::OCS_SERVICE,
            Component::S3 => crate::compose::S3_SERVICE,
            Component::Dhis2 => crate::compose::DHIS2_SERVICE,
        }
    }

    /// Whether this component takes a host port at all.
    pub fn takes_port(self) -> bool {
        matches!(self, Component::Ocs | Component::S3 | Component::Dhis2)
    }

    /// The compose file `chap-devops sync` renders for this component.
    ///
    /// `None` for chap-core: its services come from upstream's `compose.yml`
    /// and `compose.chap-devops.yml`, which are the deployment itself rather than one
    /// component's file, so there is nothing a `disable` or a re-init could
    /// remove on its own.
    pub fn compose_file(self) -> Option<&'static str> {
        match self {
            Component::ChapCore => None,
            Component::Ocs => Some(OCS_COMPOSE),
            Component::S3 => Some(S3_COMPOSE),
            Component::Dhis2 => Some(DHIS2_COMPOSE),
        }
    }

    /// The directory this component keeps its own files in, relative to the
    /// project directory.
    ///
    /// The operator's half of a component, and the opposite of
    /// [`Component::compose_file`] in every way that matters: the compose file is
    /// rendered from `.chap-devops/` and `chap-devops sync` can always write it again, while
    /// what is in here is scaffolded once and never rewritten, so an edit made
    /// to it exists nowhere else. `ocs/climate-service.yaml` and
    /// `dhis2/dhis.conf` are the two, and the whole directory is named rather
    /// than the file, because what an operator puts beside that file -
    /// `ocs/plugins/` is the case in point - is theirs on the same grounds.
    ///
    /// The one place this is written down, because a name in one place is a name
    /// the next component is forgotten from: [`crate::backup::project_files`]
    /// collects the directory of every component that has one, so a fifth
    /// component's files are in the archive the moment this method answers for
    /// it.
    ///
    /// `None` for chap-core, whose every setting is in `.chap-devops/` and `.env`, and
    /// for `s3`, which is configured by its compose file and two `.env` keys and
    /// has nothing on disk for anyone to edit.
    pub fn dir(self) -> Option<&'static str> {
        match self {
            Component::ChapCore | Component::S3 => None,
            Component::Ocs => Some(OCS_DIR),
            Component::Dhis2 => Some(DHIS2_DIR),
        }
    }

    /// The named volumes this component keeps its data in, as the compose file
    /// `chap-devops sync` renders declares them, in the order they are reported.
    ///
    /// A slice rather than one name because a component is not limited to one
    /// volume: `ocs` and `s3` have a single data volume each, and a component
    /// that is several services can keep one volume per service. Empty for
    /// chap-core: its volumes are upstream's own, declared in a compose file
    /// this CLI does not write, and `chap-devops down --volumes` is what removes
    /// them. So an empty slice is "nothing chap-devops names here", which is what
    /// `components disable --purge` refuses on.
    ///
    /// Every volume the component's compose file declares belongs here, whether
    /// or not it holds anything worth keeping: this is the list `chap-devops doctor`
    /// decides leftovers by, so a volume left out would be reported as one on a
    /// deployment that legitimately has it, and `--purge` would leave it behind.
    /// `dhis2_dump` is the case in point - a download cache the one-shot refills
    /// on its own - and [`crate::backup::COMPONENT_VOLUMES`] is where it is left
    /// out, because an archive is the one place it costs something.
    pub fn volumes(self) -> &'static [&'static str] {
        match self {
            Component::Ocs => &[crate::compose::render::OCS_VOLUME],
            Component::S3 => &[crate::compose::render::S3_VOLUME],
            Component::Dhis2 => &[
                crate::compose::render::DHIS2_HOME_VOLUME,
                crate::compose::render::DHIS2_DB_VOLUME,
                crate::compose::render::DHIS2_DUMP_VOLUME,
            ],
            Component::ChapCore => &[],
        }
    }

    /// Whether the compose service `service` belongs to this component.
    ///
    /// The one place this rule lives, because every caller that stops or
    /// inspects a component's containers has to draw the same line. A component
    /// owns the service named after it and every `<name>-<suffix>` sibling
    /// beside it: the one-shots that prepare it, `s3-init` and `dhis2-prep`
    /// among them, and the further services a component that is more than one
    /// container brings. The hyphen is the whole of the boundary, so `s3` owns
    /// `s3-init` and not some service whose name merely starts with those two
    /// characters.
    ///
    /// chap-core is the exception, and the reason this is a method rather than
    /// a table of names: its services are upstream's - `chap`, `chap-worker`,
    /// Valkey, PostgreSQL - named in a file this CLI does not write and sharing
    /// no prefix with the component, so the only thing they have in common is
    /// that no other component claims them. Asking the other components is what
    /// keeps that true: a hand-kept list of the names that are not chap-core's
    /// would hand a fourth component's services to chap-core, and `chap-devops
    /// components disable chap-core` would stop them. A model service falls to
    /// chap-core on the same rule, which is the answer it has always given, and
    /// harmless because `disable` refuses while any model is enabled.
    pub fn owns_service(self, service: &str) -> bool {
        match self {
            Component::ChapCore => !Component::ALL
                .iter()
                .any(|other| *other != Component::ChapCore && other.owns_service(service)),
            named => service
                .strip_prefix(named.name())
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('-')),
        }
    }
}
