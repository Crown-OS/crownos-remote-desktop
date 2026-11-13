//! Whether an attributed caller may join, must be asked about, or is turned away.
//!
//! WhoIs is identity, not permission: tailscaled says which node and account are calling, and
//! this decides what that is worth here.

use std::collections::BTreeSet;

use crownos_remote_rendezvous::DeclineReason;
use crownos_tailnet::{NodeId, PeerIdentity, UserId};

use crate::config::RemoteDesktop;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Verdict {
    Refuse(DeclineReason),
    Ask,
    Admit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Policy {
    allow_same_user: bool,
    allowed_nodes: BTreeSet<NodeId>,
    ask: bool,
}

impl Policy {
    pub(crate) fn from_config(config: &RemoteDesktop) -> Self {
        Self {
            allow_same_user: config.allow_same_user,
            allowed_nodes: config.allowed_nodes.iter().cloned().map(NodeId).collect(),
            ask: config.ask_before_joining,
        }
    }

    pub(crate) fn judge(&self, caller: &PeerIdentity, this_user: UserId) -> Verdict {
        let allowed = self.allowed_nodes.contains(&caller.node)
            || (self.allow_same_user && caller.user == this_user);
        match (allowed, self.ask) {
            (false, _) => Verdict::Refuse(DeclineReason::NotAllowed),
            (true, true) => Verdict::Ask,
            (true, false) => Verdict::Admit,
        }
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod tests {
    use super::*;

    const THIS_USER: UserId = UserId(1);

    fn caller(node: &str, user: u64) -> PeerIdentity {
        PeerIdentity {
            node: NodeId(node.to_owned()),
            node_name: format!("{node}.example.ts.net"),
            user: UserId(user),
            login: "someone@example.com".to_owned(),
            display_name: "Someone".to_owned(),
        }
    }

    fn policy(allow_same_user: bool, allowed_nodes: &[&str], ask: bool) -> Policy {
        Policy::from_config(&RemoteDesktop {
            allow_same_user,
            allowed_nodes: allowed_nodes
                .iter()
                .map(|node| (*node).to_owned())
                .collect(),
            ask_before_joining: ask,
            ..RemoteDesktop::default()
        })
    }

    #[test]
    fn the_same_account_is_let_in_or_asked_about() {
        assert_eq!(
            policy(true, &[], true).judge(&caller("laptop", 1), THIS_USER),
            Verdict::Ask
        );
        assert_eq!(
            policy(true, &[], false).judge(&caller("laptop", 1), THIS_USER),
            Verdict::Admit
        );
    }

    #[test]
    fn strangers_are_refused_unless_their_node_is_listed() {
        let stranger = caller("other", 2);
        assert_eq!(
            policy(true, &[], false).judge(&stranger, THIS_USER),
            Verdict::Refuse(DeclineReason::NotAllowed)
        );
        assert_eq!(
            policy(true, &["other"], false).judge(&stranger, THIS_USER),
            Verdict::Admit
        );
    }

    #[test]
    fn same_user_can_be_switched_off() {
        assert_eq!(
            policy(false, &[], false).judge(&caller("laptop", 1), THIS_USER),
            Verdict::Refuse(DeclineReason::NotAllowed)
        );
    }
}
