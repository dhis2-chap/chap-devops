//! Where chap-core and the model services are reached from this machine.

use super::{BIND_ADDRESS_ENV_VAR, ENV_FILE, Project, ROOT_PATH_ENV_VAR};
use std::net::{IpAddr, Ipv4Addr};

impl Project {
    /// Base URL of chap-core's API on this machine: the one this deployment
    /// runs, or the one elsewhere it names.
    pub fn api_url(&self) -> String {
        match &self.state.components.chap_core_external {
            Some(external) => external.url.trim_end_matches('/').to_string(),
            None => format!("http://{}:{}", self.api_host(), self.effective_api_port()),
        }
    }

    /// The host part of [`Project::api_url`]: `localhost`, unless `.env`
    /// publishes the API on one other address, because `localhost` does not
    /// answer then.
    fn api_host(&self) -> String {
        std::fs::read_to_string(self.dir.join(ENV_FILE))
            .ok()
            .and_then(|body| crate::dotenv::non_empty(&body, BIND_ADDRESS_ENV_VAR))
            .and_then(|value| {
                let address: IpAddr = value.trim_matches(['[', ']']).parse().ok()?;
                (!address.is_unspecified() && address != Ipv4Addr::LOCALHOST).then_some(address)
            })
            .map_or("localhost".to_string(), |address| match address {
                IpAddr::V4(v4) => v4.to_string(),
                IpAddr::V6(v6) => format!("[{v6}]"),
            })
    }

    /// The path prefix chap-core mounts its whole API under, from this
    /// project's `.env`, or `""` for the usual deployment that has none.
    ///
    /// `CHAP_ROOT_PATH` is never written by `init`: it is what a deployment
    /// behind a reverse proxy adds by hand, and chap-core passes it to FastAPI
    /// as `root_path`, so every route moves with it - `/docs` included. Read
    /// best-effort like every other line of that file, and normalised to a
    /// leading slash and no trailing one so it can be concatenated.
    ///
    /// Only the addresses a person is sent to use it. `chap-devops status` asks
    /// `/health`, which the container's own healthcheck reaches without the
    /// prefix, so nothing that probes the API is changed by this.
    pub fn root_path(&self) -> String {
        let Ok(body) = std::fs::read_to_string(self.dir.join(ENV_FILE)) else {
            return String::new();
        };
        let Some(value) = crate::dotenv::non_empty(&body, ROOT_PATH_ENV_VAR) else {
            return String::new();
        };
        let path = value
            .trim()
            .trim_end_matches('/')
            .trim_start_matches('/')
            .to_string();
        if path.is_empty() {
            String::new()
        } else {
            format!("/{path}")
        }
    }

    /// Where a person reaches chap-core's API from this machine: the origin plus
    /// whatever [`Project::root_path`] prefixes it with, without a trailing
    /// slash.
    pub fn api_base(&self) -> String {
        format!("{}{}", self.api_url(), self.root_path())
    }

    /// chap-core's read-only proxy to one model service, the way to reach a
    /// model that publishes no host port of its own.
    pub fn proxy_url(&self, service_id: &str) -> String {
        format!("{}/v2/services/{service_id}/run/", self.api_url())
    }

    /// The host port of a model, else chap-core's proxy to it. `None` when
    /// there is no chap-core either: only the compose network reaches it.
    pub fn model_url(&self, service_id: &str, host_port: Option<u16>) -> Option<String> {
        match host_port {
            Some(port) => Some(format!("http://localhost:{port}")),
            None => self
                .state
                .components
                .has_chap_core_api()
                .then(|| self.proxy_url(service_id)),
        }
    }
}
