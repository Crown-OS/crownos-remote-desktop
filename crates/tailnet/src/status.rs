//! The JSON tailscaled serves, as far as the remote desktop reads it.

use std::collections::BTreeMap;
use std::net::IpAddr;

use serde::Deserialize;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct Status {
    pub(crate) backend_state: String,
    #[serde(rename = "Self")]
    pub(crate) this: Node,
    #[serde(default)]
    pub(crate) peer: BTreeMap<String, Node>,
    #[serde(default)]
    pub(crate) user: BTreeMap<String, UserProfile>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct Node {
    #[serde(rename = "ID")]
    pub(crate) id: String,
    pub(crate) host_name: String,
    #[serde(rename = "DNSName")]
    pub(crate) dns_name: String,
    #[serde(rename = "OS")]
    pub(crate) os: String,
    #[serde(default)]
    pub(crate) online: bool,
    #[serde(default, rename = "TailscaleIPs")]
    pub(crate) tailscale_ips: Vec<IpAddr>,
    #[serde(default)]
    pub(crate) relay: String,
    #[serde(default)]
    pub(crate) cur_addr: String,
    #[serde(rename = "UserID")]
    pub(crate) user_id: u64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct UserProfile {
    #[serde(rename = "ID")]
    pub(crate) id: u64,
    pub(crate) login_name: String,
    pub(crate) display_name: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WhoIs {
    pub(crate) node: WhoIsNode,
    pub(crate) user_profile: UserProfile,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WhoIsNode {
    #[serde(rename = "StableID")]
    pub(crate) stable_id: String,
    pub(crate) name: String,
    pub(crate) user: u64,
}
