//! One guest on this desktop.

use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};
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

    /// Adds `session` unless its guest is here already: a guest's media engine trusts and
    /// forgets this machine once per session, so a second session would end the first.
    fn admit(&mut self, session: &Session) -> bool {
        let here = self
            .by_id
            .values()
            .any(|other| other.guest.node == session.guest.node);
        if !here {
            self.insert(session.clone());
        }
        !here
    }
}

/// A guest's place in [`Sessions`] from the request until the session ends, on every path.
#[derive(Debug)]
pub(crate) struct Seat<'a> {
    sessions: &'a Mutex<Sessions>,
    id: SessionId,
}

impl<'a> Seat<'a> {
    pub(crate) fn reserve(sessions: &'a Mutex<Sessions>, session: &Session) -> Option<Self> {
        let mut guests = sessions.lock().unwrap_or_else(PoisonError::into_inner);
        guests.admit(session).then(|| Self {
            sessions,
            id: session.id,
        })
    }
}

impl Drop for Seat<'_> {
    fn drop(&mut self) {
        let mut guests = self.sessions.lock().unwrap_or_else(PoisonError::into_inner);
        guests.remove(self.id);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use crownos_remote_rendezvous::Viewport;
    use crownos_tailnet::{NodeId, UserId};

    use super::*;

    fn session(node: &str, id: u8) -> Session {
        Session {
            id: SessionId([id; 16]),
            guest: PeerIdentity {
                node: NodeId(node.to_owned()),
                node_name: format!("{node}.example.ts.net"),
                user: UserId(1),
                login: "someone@example.com".to_owned(),
                display_name: "Someone".to_owned(),
            },
            guest_name: node.to_owned(),
            mode: Mode::Window,
            viewport: Viewport {
                width: 800,
                height: 600,
                refresh_mhz: 60_000,
                scale_120: 120,
            },
            started: Instant::now(),
        }
    }

    #[test]
    fn a_guest_holds_one_seat_until_its_session_ends() {
        let sessions = Mutex::new(Sessions::default());
        let first = Seat::reserve(&sessions, &session("laptop", 1)).unwrap();
        assert!(Seat::reserve(&sessions, &session("laptop", 2)).is_none());
        let other = Seat::reserve(&sessions, &session("tablet", 3));
        assert!(other.is_some());
        drop(first);
        assert!(Seat::reserve(&sessions, &session("laptop", 4)).is_some());
    }
}
