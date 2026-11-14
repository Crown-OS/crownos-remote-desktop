//! This machine's crownlink, which carries the picture once the host said yes.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use crownlink_linux::ipc::proto::crownlink::{
    ViewerResized, devices, features, forget, local_identity, set_feature, set_unicursor_edge,
    set_viewer_title, stop, trust_computer,
};
use crownlink_linux::ipc::proto::{DeviceId, Edge as LinkEdge, Feature, FeatureSet, LocalIdentity};
use crownos_ipc::adapter::tokio::AsyncClient;
use crownos_remote_rendezvous::{DeviceKey, Edge, Mode};

const SERVICE: &str = "crownlink";
const IPC_DIR: &str = "CROWNLINK_IPC_DIR";
/// The host dials once it trusted this machine, which can take a relay's few round trips.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const CONNECT_POLL: Duration = Duration::from_millis(250);
const LISTED_TIMEOUT: Duration = Duration::from_secs(2);
const LISTED_POLL: Duration = Duration::from_millis(50);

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

/// The host, as crownlink trusts it for one session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Trusted {
    pub(crate) device: DeviceId,
    /// What a host the user paired before was allowed, given back when the session ends.
    /// `None` for a host this session introduced, which is forgotten instead.
    paired_with: Option<FeatureSet>,
}

/// Trusts the host. A host the user paired before stays paired when the session ends.
pub(crate) async fn trust(key: DeviceKey, name: &str, address: SocketAddr) -> Result<Trusted> {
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
    let paired_with = if paired_before {
        Some(allowed(&mut link, device).await?)
    } else {
        None
    };
    Ok(Trusted {
        device,
        paired_with,
    })
}

/// Allows the host only the feature the mode streams, so it cannot ask this machine for its
/// screen, camera or files while the session lasts.
pub(crate) async fn narrow(trusted: Trusted, mode: Mode) -> Result<()> {
    allow(trusted.device, FeatureSet::EMPTY.with(feature_for(mode))).await
}

/// Ends the session's trust: a host this session introduced is forgotten, and a host paired
/// before gets its features back.
pub(crate) async fn release(trusted: Trusted) -> Result<()> {
    match trusted.paired_with {
        Some(paired_with) => allow(trusted.device, paired_with).await,
        None => {
            let mut link = client()?;
            link.call::<forget>(&forget { id: trusted.device }, Vec::new())
                .await
                .context("crownlink kept the host trusted")?;
            Ok(())
        }
    }
}

const fn feature_for(mode: Mode) -> Feature {
    match mode {
        Mode::OwnWorkspace | Mode::Window => Feature::Monitor,
        Mode::SharedScreen | Mode::ViewOnly => Feature::Mirror,
        Mode::Seamless => Feature::Unicursor,
    }
}

/// crownlink lists a device a moment after it was told to trust it.
async fn allowed(link: &mut AsyncClient, device: DeviceId) -> Result<FeatureSet> {
    let deadline = tokio::time::Instant::now() + LISTED_TIMEOUT;
    loop {
        match link
            .call::<features>(&features { id: device }, Vec::new())
            .await
        {
            Ok(allowed) => return Ok(allowed),
            Err(error) if tokio::time::Instant::now() >= deadline => {
                return Err(error).context("crownlink did not say what the host may use");
            }
            Err(_) => tokio::time::sleep(LISTED_POLL).await,
        }
    }
}

/// Sets the host's features to `wanted`, changing only those that differ.
async fn allow(device: DeviceId, wanted: FeatureSet) -> Result<()> {
    let mut link = client()?;
    let current = allowed(&mut link, device).await?;
    for feature in Feature::ALL {
        let enabled = wanted.contains(feature);
        if current.contains(feature) != enabled {
            link.call::<set_feature>(
                &set_feature {
                    id: device,
                    feature,
                    enabled,
                },
                Vec::new(),
            )
            .await
            .with_context(|| format!("crownlink did not change {feature:?} for the host"))?;
        }
    }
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
