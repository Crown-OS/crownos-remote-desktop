use std::collections::BTreeMap;
use std::net::IpAddr;

use crate::error::TailnetError;
use crate::status::{Node, Status, UserProfile, WhoIs};

const RUNNING: &str = "Running";
const LINUX: &str = "linux";

/// A node's stable id, the same for its whole life on the tailnet.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(pub String);

/// The account a node is signed in with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct UserId(pub u64);

/// How traffic to a peer travels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    /// A direct WireGuard path: the latency and bandwidth a remote desktop wants.
    Direct,
    /// Through a DERP relay: expect more latency and a lower usable bitrate.
    Relayed,
    /// No traffic has flowed yet, so the path is not known.
    Unknown,
}

/// One node of the tailnet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Peer {
    pub id: NodeId,
    /// The first label of the node's MagicDNS name, what users call the machine.
    pub name: String,
    /// The full MagicDNS name without its trailing dot.
    pub dns_name: String,
    pub os: String,
    pub online: bool,
    pub addresses: Vec<IpAddr>,
    pub user: UserId,
    pub route: Route,
}

impl Peer {
    /// The address to dial, IPv4 first.
    pub fn address(&self) -> Option<IpAddr> {
        self.addresses
            .iter()
            .find(|address| address.is_ipv4())
            .or(self.addresses.first())
            .copied()
    }

    pub fn is_linux(&self) -> bool {
        self.os.eq_ignore_ascii_case(LINUX)
    }

    /// Whether `query` names this peer: its short name, its MagicDNS name or one of its addresses.
    pub fn is_called(&self, query: &str) -> bool {
        let query = query.trim_end_matches('.');
        self.name.eq_ignore_ascii_case(query)
            || self.dns_name.eq_ignore_ascii_case(query)
            || query
                .parse::<IpAddr>()
                .is_ok_and(|address| self.addresses.contains(&address))
    }
}

impl From<Node> for Peer {
    fn from(node: Node) -> Self {
        let dns_name = node.dns_name.trim_end_matches('.').to_owned();
        let name = dns_name
            .split('.')
            .next()
            .filter(|label| !label.is_empty())
            .unwrap_or(&node.host_name)
            .to_owned();
        let route = match (node.cur_addr.is_empty(), node.relay.is_empty()) {
            (false, _) => Route::Direct,
            (true, false) => Route::Relayed,
            (true, true) => Route::Unknown,
        };
        Self {
            id: NodeId(node.id),
            name,
            dns_name,
            os: node.os,
            online: node.online,
            addresses: node.tailscale_ips,
            user: UserId(node.user_id),
            route,
        }
    }
}

/// Who is behind an address, as the coordination server vouches for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerIdentity {
    pub node: NodeId,
    /// The node's MagicDNS name without its trailing dot.
    pub node_name: String,
    pub user: UserId,
    /// The account's login, personal data: shown to the local user, never sent anywhere.
    pub login: String,
    pub display_name: String,
}

impl From<WhoIs> for PeerIdentity {
    fn from(whois: WhoIs) -> Self {
        Self {
            node: NodeId(whois.node.stable_id),
            node_name: whois.node.name.trim_end_matches('.').to_owned(),
            user: UserId(whois.node.user),
            login: whois.user_profile.login_name,
            display_name: whois.user_profile.display_name,
        }
    }
}

/// The tailnet at one moment: this machine, every other node, and the accounts they belong to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub this: Peer,
    pub peers: Vec<Peer>,
    /// Display name per account.
    pub users: BTreeMap<UserId, String>,
}

impl Snapshot {
    /// The node called `query`, by short name, MagicDNS name or address; this machine included,
    /// so a host can be tried from its own terminal.
    pub fn peer_called(&self, query: &str) -> Option<&Peer> {
        std::iter::once(&self.this)
            .chain(&self.peers)
            .find(|peer| peer.is_called(query))
    }

    /// This machine's own tailnet addresses, the only ones a service should listen on.
    pub fn addresses(&self) -> &[IpAddr] {
        &self.this.addresses
    }
}

impl TryFrom<Status> for Snapshot {
    type Error = TailnetError;

    fn try_from(status: Status) -> Result<Self, TailnetError> {
        if status.backend_state != RUNNING {
            return Err(TailnetError::NotRunning(status.backend_state));
        }
        let users = status
            .user
            .into_values()
            .map(
                |UserProfile {
                     id, display_name, ..
                 }| (UserId(id), display_name),
            )
            .collect();
        Ok(Self {
            this: Peer::from(status.this),
            peers: status.peer.into_values().map(Peer::from).collect(),
            users,
        })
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

    /// A status document in tailscaled's shape, with invented names and addresses.
    pub(crate) const STATUS: &str = r#"{
      "Version": "1.104.1",
      "BackendState": "Running",
      "TailscaleIPs": ["100.64.0.1", "fd7a:115c:a1e0::1"],
      "Self": {
        "ID": "nSELF00000CNTRL", "HostName": "desk", "DNSName": "desk.example.ts.net.",
        "OS": "linux", "UserID": 1001, "Online": true,
        "TailscaleIPs": ["100.64.0.1", "fd7a:115c:a1e0::1"], "Relay": "fra", "CurAddr": ""
      },
      "Peer": {
        "nodekey:aa": {
          "ID": "nLAPTOP000CNTRL", "HostName": "laptop", "DNSName": "laptop.example.ts.net.",
          "OS": "linux", "UserID": 1001, "Online": true,
          "TailscaleIPs": ["100.64.0.2"], "Relay": "fra", "CurAddr": "203.0.113.9:41641"
        },
        "nodekey:bb": {
          "ID": "nPHONE0000CNTRL", "HostName": "phone", "DNSName": "phone.example.ts.net.",
          "OS": "android", "UserID": 1002, "Online": false,
          "TailscaleIPs": ["100.64.0.3"], "Relay": "fra", "CurAddr": ""
        }
      },
      "User": {
        "1001": {"ID": 1001, "LoginName": "ada@example.com", "DisplayName": "Ada"},
        "1002": {"ID": 1002, "LoginName": "bob@example.com", "DisplayName": "Bob"}
      }
    }"#;

    fn snapshot() -> Snapshot {
        let status: Status = serde_json::from_str(STATUS).expect("the fixture parses");
        Snapshot::try_from(status).expect("the fixture is a running tailnet")
    }

    #[test]
    fn peers_keep_their_short_name_route_and_owner() {
        let snapshot = snapshot();
        assert_eq!(snapshot.this.name, "desk");
        assert_eq!(snapshot.addresses().len(), 2);
        let laptop = snapshot.peer_called("laptop").expect("laptop is a peer");
        assert_eq!(laptop.dns_name, "laptop.example.ts.net");
        assert_eq!(laptop.route, Route::Direct);
        assert_eq!(laptop.user, UserId(1001));
        assert!(laptop.is_linux());
        assert!(laptop.is_called("LAPTOP.example.ts.net."));
        assert!(laptop.is_called("100.64.0.2"));
        assert_eq!(laptop.address(), "100.64.0.2".parse().ok());
        let phone = snapshot.peer_called("phone").map(|peer| peer.route);
        assert_eq!(phone, Some(Route::Relayed));
        assert_eq!(
            snapshot.users.get(&UserId(1002)).map(String::as_str),
            Some("Bob")
        );
    }

    #[test]
    fn a_stopped_backend_is_an_error() {
        let stopped = STATUS.replacen("\"Running\"", "\"NeedsLogin\"", 1);
        let result = serde_json::from_str::<Status>(&stopped)
            .map_err(TailnetError::from)
            .and_then(Snapshot::try_from);
        assert!(matches!(result, Err(TailnetError::NotRunning(state)) if state == "NeedsLogin"));
    }

    #[test]
    fn whois_strips_the_trailing_dot() {
        let whois: WhoIs = serde_json::from_str(
            r#"{"Node":{"StableID":"nLAPTOP000CNTRL","Name":"laptop.example.ts.net.","User":1001},
                "UserProfile":{"ID":1001,"LoginName":"ada@example.com","DisplayName":"Ada"}}"#,
        )
        .expect("the fixture parses");
        let identity = PeerIdentity::from(whois);
        assert_eq!(identity.node_name, "laptop.example.ts.net");
        assert_eq!(identity.user, UserId(1001));
        assert_eq!(identity.display_name, "Ada");
    }
}
