//! This machine's crownlink, which carries the picture once the host said yes.

use std::net::SocketAddr;
use std::path::PathBuf;

use anyhow::{Context, Result};
use crownlink_linux::ipc::proto::crownlink::{devices, forget, local_identity, trust_computer};
use crownlink_linux::ipc::proto::{DeviceId, LocalIdentity};
use crownos_ipc::adapter::tokio::AsyncClient;
use crownos_remote_rendezvous::DeviceKey;

const SERVICE: &str = "crownlink";
const IPC_DIR: &str = "CROWNLINK_IPC_DIR";

fn client() -> Result<AsyncClient> {
    let client = match std::env::var_os(IPC_DIR).map(PathBuf::from) {
        Some(dir) => AsyncClient::connect_in(&dir, SERVICE),
        None => AsyncClient::connect(SERVICE),
    };
    client.context("crownlink is not running")
}

/// This machine's llts id and port, or nothing when crownlink is not running.
pub(crate) async fn identity() -> Option<LocalIdentity> {
    let mut link = client().ok()?;
    link.call::<local_identity>(&local_identity {}, Vec::new())
        .await
        .ok()
}

/// Trusts the host, returning its id and whether this session introduced it; a host the user
/// paired before is left paired afterwards.
pub(crate) async fn trust(
    key: DeviceKey,
    name: &str,
    address: SocketAddr,
) -> Result<(DeviceId, bool)> {
    let mut link = client()?;
    let known = link
        .call::<devices>(&devices {}, Vec::new())
        .await
        .context("crownlink did not list its devices")?;
    let paired_before = known.iter().any(|info| info.id.0 == key.0 && info.trusted);
    let device = link
        .call::<trust_computer>(
            &trust_computer {
                key: key.0,
                name: name.to_owned(),
                address: address.to_string(),
            },
            Vec::new(),
        )
        .await
        .context("crownlink refused to trust the host")?;
    Ok((device, !paired_before))
}

pub(crate) async fn untrust(device: DeviceId) -> Result<()> {
    let mut link = client()?;
    link.call::<forget>(&forget { id: device }, Vec::new())
        .await
        .context("crownlink kept the host trusted")?;
    Ok(())
}
