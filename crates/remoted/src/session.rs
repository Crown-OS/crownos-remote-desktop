//! One guest on this desktop.

use std::collections::BTreeMap;
use std::time::Instant;

use crownos_remote_rendezvous::{Mode, SessionId, Viewport};
use crownos_tailnet::PeerIdentity;

#[derive(Debug, Clone)]
pub(crate) struct Session {
    pub(crate) id: SessionId,
    pub(crate) guest: PeerIdentity,
    /// The name the guest's machine introduced itself with.
    pub(crate) guest_name: String,
    pub(crate) mode: Mode,
    pub(crate) viewport: Viewport,
    pub(crate) started: Instant,
}

impl Session {
    pub(crate) fn new_id() -> Result<SessionId, getrandom::Error> {
        let mut id = [0u8; 16];
        getrandom::fill(&mut id)?;
        Ok(SessionId(id))
    }
}

/// Every guest currently on this desktop.
#[derive(Debug, Default)]
pub(crate) struct Sessions {
    by_id: BTreeMap<[u8; 16], Session>,
}

impl Sessions {
    pub(crate) fn insert(&mut self, session: Session) {
        self.by_id.insert(session.id.0, session);
    }

    pub(crate) fn remove(&mut self, id: SessionId) -> Option<Session> {
        self.by_id.remove(&id.0)
    }

    pub(crate) fn len(&self) -> usize {
        self.by_id.len()
    }
}
