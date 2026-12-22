//! The port `models dev` gives a model, and the lock that holds it.

use crate::error::{ChapError, Result};
use crate::project::Project;
use std::collections::BTreeSet;

/// The port of a model, held until this is dropped.
///
/// The model listens only some seconds after its port is picked. The lock
/// keeps another `models dev` from picking the same port in that time.
pub(super) struct Port {
    pub(super) number: u16,
    /// `None` when the lock file could not be opened: then only a listener
    /// marks the port as used.
    _lock: Option<std::fs::File>,
}

impl Port {
    /// `None` when something listens on the port, or a `models dev` holds it.
    pub(super) fn hold(number: u16) -> Option<Port> {
        if crate::ports::is_busy(number) {
            return None;
        }
        let path = std::env::temp_dir().join(format!("chap-devops-dev-{number}.lock"));
        let file = std::fs::File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path)
            .ok();
        match file.as_ref().map(std::fs::File::try_lock) {
            Some(Err(std::fs::TryLockError::WouldBlock)) => None,
            _ => Some(Port {
                number,
                _lock: file,
            }),
        }
    }

    /// The port of `--port`, or a free one of the deployment.
    pub(super) fn pick(project: &Project, asked: Option<u16>) -> Result<Port> {
        if let Some(number) = asked {
            return Port::hold(number).ok_or_else(|| {
                ChapError::Usage(format!(
                    "port {number} is already in use on this machine; stop what uses it, or drop \
                     `--port` for a free one"
                ))
                .into()
            });
        }
        let held = std::cell::RefCell::new(None);
        crate::compose::ports::allocator_for(project, &BTreeSet::new())?.allocate(&|number| {
            *held.borrow_mut() = Port::hold(number);
            held.borrow().is_none()
        })?;
        Ok(held
            .into_inner()
            .expect("the allocator took a port it held"))
    }
}
