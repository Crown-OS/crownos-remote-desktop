//! The media engine behind a session: crownlink, over its IPC.
//!
//! crownlink already turns a paired computer into an extra monitor (a virtual output the peer's
//! input lands on), mirrors this screen to it, or shares one cursor across both machines over
//! llts with GPU capture and encoding. A guest is such a computer, so a session is one of those
//! features started for it; what the engine lacks is a way to trust a peer by key and address
//! instead of nearby pairing, which `docs/plan.md` tracks as the crownlink change this repo needs.
//!
//! Until that lands the guest is found among crownlink's paired computers by the name it
//! introduced itself with, which is the guest's claim and not tailscaled's. Key-based trust
//! replaces the lookup; it must not outlive the interim.
//!
//! Seamless mode is armed on the guest, whose cursor leaves its own desktop, so it is not started
//! here.

use crownlink_linux::ipc::proto::crownlink::{devices, start_mirror, start_monitor, stop};
use crownlink_linux::ipc::proto::{
    DeviceClass, DeviceId, DeviceInfo, Direction, Edge, Feature, MirrorOptions, MonitorOptions,
    VideoLimits,
};
use crownos_ipc::adapter::tokio::AsyncClient;
use crownos_remote_rendezvous::{Mode, Viewport};

use crate::session::Session;

const SERVICE: &str = "crownlink";
const MILLIHERTZ_PER_HERTZ: u32 = 1_000;

#[derive(Debug, thiserror::Error)]
pub(crate) enum EngineError {
    #[error("crownlink is not running: {0}")]
    Ipc(#[from] crownos_ipc::Error),
    #[error("{0} is not a paired computer in crownlink yet")]
    GuestNotPaired(String),
    #[error("seamless mode is armed by the guest, not the host")]
    GuestDriven,
}

/// What was started for a guest, so it can be stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Running {
    device: DeviceId,
    feature: Feature,
}

#[derive(Debug, Default)]
pub(crate) struct Engine;

impl Engine {
    pub(crate) async fn start(&self, session: &Session) -> Result<Running, EngineError> {
        let mut link = AsyncClient::connect(SERVICE)?;
        let paired = link.call::<devices>(&devices {}, Vec::new()).await?;
        let device = paired_computer(&paired, &session.guest_name)
            .ok_or_else(|| EngineError::GuestNotPaired(session.guest_name.clone()))?;
        let limits = limits_for(session.viewport);
        let feature = match session.mode {
            Mode::OwnWorkspace => {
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
            Mode::Seamless => return Err(EngineError::GuestDriven),
        };
        Ok(Running { device, feature })
    }

    pub(crate) async fn stop(&self, running: Running) -> Result<(), EngineError> {
        let mut link = AsyncClient::connect(SERVICE)?;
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
}

fn paired_computer(devices: &[DeviceInfo], name: &str) -> Option<DeviceId> {
    devices
        .iter()
        .find(|device| {
            device.trusted && device.class == DeviceClass::Computer && device.name == name
        })
        .map(|device| device.id)
}

fn limits_for(viewport: Viewport) -> VideoLimits {
    VideoLimits {
        max_width: viewport.width,
        max_height: viewport.height,
        max_fps: u16::try_from(viewport.refresh_mhz / MILLIHERTZ_PER_HERTZ).unwrap_or(u16::MAX),
    }
}
