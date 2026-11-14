//! The media engine behind a session: crownlink, over its IPC.
//!
//! crownlink already turns a paired computer into an extra monitor (a virtual output the peer's
//! input lands on), mirrors this screen to it, or shares one cursor across both machines over
//! llts with GPU capture and encoding. A guest is such a computer: the rendezvous introduces it
//! by its llts key and tailnet address, crownlink trusts and dials it, and a session is one of
//! those features started for it.
//!
//! Seamless mode is armed on the guest, whose cursor leaves its own desktop, so the host only
//! trusts the guest and lets crownlink inject what arrives.

use std::net::SocketAddr;

use std::time::Duration;

use crownlink_linux::ipc::proto::crownlink::{
    MonitorTitleChanged, devices, forget, local_identity, set_monitor_mode, start_mirror,
    start_monitor, stop, trust_computer,
};
use crownlink_linux::ipc::proto::{
    DeviceId, Direction, Edge, Feature, LocalIdentity, MirrorOptions, MonitorMode, MonitorOptions,
    VideoLimits,
};
use crownos_remote_rendezvous::{DeviceKey, Mode, Viewport};

use crate::session::Session;
use crate::util::ipc::crownlink_client;

const MILLIHERTZ_PER_HERTZ: u32 = 1_000;

#[derive(Debug, thiserror::Error)]
pub(crate) enum EngineError {
    #[error("crownlink is not running: {0}")]
    Ipc(#[from] crownos_ipc::Error),
    #[error("the guest offered no llts key")]
    NoDeviceKey,
    #[error("the guest's media engine did not connect in time")]
    NotConnected,
}

/// A tailnet handshake across a relay takes a few round trips; a guest that is not up by then
/// is not coming.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const CONNECT_POLL: Duration = Duration::from_millis(250);

/// What was started for a guest, so it can be stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Running {
    device: DeviceId,
    feature: Feature,
}

#[derive(Debug, Default)]
pub(crate) struct Engine;

/// The titles of the window in front on one guest's monitor, as crownlink hears them.
pub(crate) struct TitleWatch {
    link: crownos_ipc::adapter::tokio::AsyncClient,
    device: DeviceId,
}

impl std::fmt::Debug for TitleWatch {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("TitleWatch")
            .field("device", &self.device)
            .finish_non_exhaustive()
    }
}

impl TitleWatch {
    /// The next title; the first one arrives once the output exists.
    pub(crate) async fn next(&mut self) -> Result<String, EngineError> {
        loop {
            let event = self.link.next_event::<MonitorTitleChanged>().await?;
            if event.id == self.device {
                return Ok(event.title);
            }
        }
    }
}

impl Engine {
    /// This machine's llts identity, which the rendezvous hands to guests.
    pub(crate) async fn identity(&self) -> Result<LocalIdentity, EngineError> {
        let mut link = crownlink_client()?;
        Ok(link
            .call::<local_identity>(&local_identity {}, Vec::new())
            .await?)
    }

    /// Trusts the peer behind `key` at `address` and returns the id crownlink knows it by,
    /// and whether this session introduced it: a device the user paired before stays paired.
    pub(crate) async fn trust(
        &self,
        key: Option<DeviceKey>,
        name: &str,
        address: SocketAddr,
    ) -> Result<(DeviceId, bool), EngineError> {
        let key = key.ok_or(EngineError::NoDeviceKey)?;
        let mut link = crownlink_client()?;
        let known = link.call::<devices>(&devices {}, Vec::new()).await?;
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
            .await?;
        Ok((device, !paired_before))
    }

    /// Starts listening for titles before the monitor exists, so the first is not missed.
    pub(crate) async fn watch_titles(&self, device: DeviceId) -> Result<TitleWatch, EngineError> {
        let mut link = crownlink_client()?;
        link.subscribe::<MonitorTitleChanged>().await?;
        Ok(TitleWatch { link, device })
    }

    /// Waits for crownlink's llts session with `device` to come up, which the trust started.
    pub(crate) async fn wait_connected(&self, device: DeviceId) -> Result<(), EngineError> {
        let mut link = crownlink_client()?;
        let deadline = tokio::time::Instant::now() + CONNECT_TIMEOUT;
        loop {
            let known = link.call::<devices>(&devices {}, Vec::new()).await?;
            if known.iter().any(|info| info.id == device && info.connected) {
                return Ok(());
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(EngineError::NotConnected);
            }
            tokio::time::sleep(CONNECT_POLL).await;
        }
    }

    pub(crate) async fn start(
        &self,
        session: &Session,
        device: DeviceId,
    ) -> Result<Option<Running>, EngineError> {
        let mut link = crownlink_client()?;
        let limits = limits_for(session.viewport);
        let feature = match session.mode {
            Mode::OwnWorkspace | Mode::Window => {
                self.follow(device, session.viewport).await?;
                let options = MonitorOptions {
                    placement: Edge::Right,
                    limits,
                };
                link.call::<start_monitor>(
                    &start_monitor {
                        id: device,
                        options,
                    },
                    Vec::new(),
                )
                .await?;
                Feature::Monitor
            }
            Mode::SharedScreen | Mode::ViewOnly => {
                let options = MirrorOptions {
                    direction: Direction::ToPeer,
                    limits,
                    remote_input: session.mode == Mode::SharedScreen,
                };
                link.call::<start_mirror>(
                    &start_mirror {
                        id: device,
                        options,
                    },
                    Vec::new(),
                )
                .await?;
                Feature::Mirror
            }
            Mode::Seamless => return Ok(None),
        };
        Ok(Some(Running { device, feature }))
    }

    /// Sizes the guest's workspace to its window; a shared screen keeps the host's size.
    pub(crate) async fn resize(
        &self,
        running: Running,
        viewport: Viewport,
    ) -> Result<(), EngineError> {
        match running.feature {
            Feature::Monitor => self.follow(running.device, viewport).await,
            _ => Ok(()),
        }
    }

    async fn follow(&self, device: DeviceId, viewport: Viewport) -> Result<(), EngineError> {
        let mut link = crownlink_client()?;
        link.call::<set_monitor_mode>(
            &set_monitor_mode {
                id: device,
                mode: monitor_mode(viewport),
            },
            Vec::new(),
        )
        .await?;
        Ok(())
    }

    pub(crate) async fn stop(&self, running: Running) -> Result<(), EngineError> {
        let mut link = crownlink_client()?;
        link.call::<stop>(
            &stop {
                id: running.device,
                feature: running.feature,
            },
            Vec::new(),
        )
        .await?;
        Ok(())
    }

    /// Forgets a guest once its session ended, so trust lasts exactly one session.
    pub(crate) async fn untrust(&self, device: DeviceId) -> Result<(), EngineError> {
        let mut link = crownlink_client()?;
        link.call::<forget>(&forget { id: device }, Vec::new())
            .await?;
        Ok(())
    }
}

const fn monitor_mode(viewport: Viewport) -> MonitorMode {
    MonitorMode {
        width: viewport.width,
        height: viewport.height,
        refresh_mhz: viewport.refresh_mhz,
        scale_120: viewport.scale_120,
    }
}

fn limits_for(viewport: Viewport) -> VideoLimits {
    VideoLimits {
        max_width: viewport.width,
        max_height: viewport.height,
        max_fps: u16::try_from(viewport.refresh_mhz / MILLIHERTZ_PER_HERTZ).unwrap_or(u16::MAX),
    }
}
