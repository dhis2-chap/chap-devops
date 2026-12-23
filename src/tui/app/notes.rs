//! The footer notes the reducer shows, kept apart so the tests can name them.

/// Footer note shown after enabling a starter.
pub const STARTER_WARNING: &str = "starters are not for real forecasts";

/// Footer note shown when a starter row is toggled while starters are hidden.
pub const STARTER_HIDDEN_HINT: &str = "press t to show starters first";

/// Footer note shown when `p` is pressed on a row that is not enabled.
pub const PUBLISH_NEEDS_ENABLED_HINT: &str = "enable the model first (space), then press p";

/// Footer note shown when a session without chap-core takes the host port off
/// a model, as `chap-devops models unexpose` refuses it.
pub const PORT_IS_THE_ONLY_WAY_IN: &str =
    "without chap-core, only its host port reaches the model; press p to change it";

/// Footer note shown when `s` is pressed with nothing to save.
pub const NOTHING_TO_SAVE_HINT: &str = "there is nothing to save";

/// Footer note shown when `u` is pressed with nothing to discard.
pub const NOTHING_TO_DISCARD_HINT: &str = "there is nothing to discard";

/// Footer note shown after `u` threw the pending changes away.
pub const DISCARDED_HINT: &str = "the pending changes are gone; nothing was written";

/// Footer note shown when `p` is pressed on a component that is not enabled.
pub const PORT_NEEDS_COMPONENT_HINT: &str = "enable the component first (space), then press p";

/// Footer note shown when `o` is pressed on a component this session has only
/// just enabled.
///
/// The address is a plan until the compose file exists and something is running
/// behind it, so the browser says what is missing rather than opening a port
/// nothing is on yet.
pub const OPEN_NEEDS_SAVING: &str =
    "press s to save the change first, then `chap-devops up` starts it";

/// Footer note shown when `o` is pressed on a component this deployment does
/// not have.
pub const OPEN_NEEDS_COMPONENT: &str = "enable the component first (space), then save with s";

/// Footer note shown when `p` is pressed on `chap-core`.
///
/// chap-core's host port is the API port, which lives in `project.yaml` rather
/// than in the component block, so this page is not where it is edited.
pub const CORE_PORT_IS_API_PORT: &str =
    "chap-core's host port is the API port; set CHAP_API_PORT in `.env`";

/// Why the component port prompt refuses `auto`.
pub const COMPONENT_HAS_NO_AUTO_PORT: &str =
    "`auto` picks from the model port range; type a number, or none";
