//! This machine's crownlink, which carries the picture once the host said yes.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use crownlink_linux::ipc::proto::crownlink::{
    ViewerResized, devices, forget, local_identity, set_unicursor_edge, set_viewer_title, stop,
    trust_computer,
};
use crownlink_linux::ipc::proto::{DeviceId, Edge as LinkEdge, Feature, LocalIdentity};
use crownos_ipc::adapter::tokio::AsyncClient;
use crownos_remote_rendezvous::{DeviceKey, Edge};

const SERVICE: &str = "crownlink";
const IPC_DIR: &str = "CROWNLINK_IPC_DIR";
/// The host dials once it trusted this machine, which can take a relay's few round trips.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const CONNECT_POLL: Duration = Duration::from_millis(250);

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

/// Retitles the window the host's picture is shown in.
pub(crate) async fn set_title(device: DeviceId, title: &str) -> Result<()> {
    let mut link = client()?;
    link.call::<set_viewer_title>(
        &set_viewer_title {
            id: device,
            title: title.to_owned(),
        },
        Vec::new(),
    )
    .await
    .context("crownlink did not retitle the window")?;
    Ok(())
}

/// The sizes the window showing the host's picture is configured to.
pub(crate) struct ViewerSizes {
    link: AsyncClient,
    device: DeviceId,
}

impl ViewerSizes {
    pub(crate) async fn watch(device: DeviceId) -> Result<Self> {
        let mut link = client()?;
        link.subscribe::<ViewerResized>()
            .await
            .context("crownlink did not report window sizes")?;
        Ok(Self { link, device })
    }

    /// The next logical size of the host's window.
    pub(crate) async fn next(&mut self) -> Result<(u16, u16)> {
        loop {
            let event = self
                .link
                .next_event::<ViewerResized>()
                .await
                .context("crownlink stopped reporting window sizes")?;
            if event.id == self.device {
                return Ok((event.width, event.height));
            }
        }
    }
}

impl std::fmt::Debug for ViewerSizes {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ViewerSizes")
            .field("device", &self.device)
            .finish_non_exhaustive()
    }
}

/// Waits until crownlink's llts session with the host is up.
pub(crate) async fn wait_connected(device: DeviceId) -> Result<()> {
    let mut link = client()?;
    let deadline = tokio::time::Instant::now() + CONNECT_TIMEOUT;
    loop {
        let known = link
            .call::<devices>(&devices {}, Vec::new())
            .await
            .context("crownlink did not list its devices")?;
        if known.iter().any(|info| info.id == device && info.connected) {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            bail!("the host's media engine did not connect in time");
        }
        tokio::time::sleep(CONNECT_POLL).await;
    }
}

/// Hands this machine's pointer to the host when it leaves at the edge facing `host_edge`,
/// the edge of the host's desktop it arrives at.
pub(crate) async fn arm_seamless(device: DeviceId, host_edge: Edge) -> Result<()> {
    let mut link = client()?;
    link.call::<set_unicursor_edge>(
        &set_unicursor_edge {
            id: device,
            edge: leaving_edge(host_edge),
        },
        Vec::new(),
    )
    .await
    .context("crownlink did not arm the edge")?;
    Ok(())
}

pub(crate) async fn disarm_seamless(device: DeviceId) -> Result<()> {
    let mut link = client()?;
    link.call::<stop>(
        &stop {
            id: device,
            feature: Feature::Unicursor,
        },
        Vec::new(),
    )
    .await
    .context("crownlink kept the edge armed")?;
    Ok(())
}

pub(crate) const fn leaving_edge(host_edge: Edge) -> LinkEdge {
    match host_edge {
        Edge::Left => LinkEdge::Right,
        Edge::Right => LinkEdge::Left,
        Edge::Top => LinkEdge::Bottom,
        Edge::Bottom => LinkEdge::Top,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pointer_leaves_at_the_edge_facing_where_it_arrives() {
        assert_eq!(leaving_edge(Edge::Left), LinkEdge::Right);
        assert_eq!(leaving_edge(Edge::Top), LinkEdge::Bottom);
    }
}
