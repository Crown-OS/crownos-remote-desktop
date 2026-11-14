use std::net::SocketAddr;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use crownlink_linux::ipc::proto::DeviceId;
use crownos_remote_rendezvous::framed::{receive, send};
use crownos_remote_rendezvous::{
    AppId, Capabilities, Decision, DeclineReason, DeviceKey, Edge, Hello, Message, Mode,
    PROTOCOL_VERSION, Request, Viewport,
};
use tokio::net::TcpStream;

use crate::peers::snapshot;
use crate::session::{self, Attended};
use crate::util::crownlink::{self, ViewerSizes};
use crate::util::hex::hex;
use crate::util::viewport::scale_120;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const ANSWER_TIMEOUT: Duration = Duration::from_secs(90);
const MILLIHERTZ_PER_HERTZ: u32 = 1_000;
/// The media port is announced once the guest side drives a decoder.
const MEDIA_PORT_UNSET: u16 = 0;

#[derive(Debug)]
pub(crate) struct Options {
    pub(crate) peer: String,
    pub(crate) port: u16,
    pub(crate) mode: Mode,
    pub(crate) edge: Option<Edge>,
    pub(crate) app: Option<AppId>,
    pub(crate) size: (u16, u16),
    pub(crate) refresh: u32,
    pub(crate) scale: f32,
}

pub(crate) async fn run(options: Options) -> Result<()> {
    if options.mode == Mode::Seamless && options.edge.is_none() {
        bail!("seamless mode needs --edge");
    }
    if options.mode == Mode::Window && options.app.is_none() {
        bail!("window mode needs --app, a desktop entry id such as org.gnome.Nautilus");
    }
    let snapshot = snapshot().await?;
    let host = snapshot
        .peer_called(&options.peer)
        .with_context(|| format!("no machine called {} on the tailnet", options.peer))?;
    let address = host
        .address()
        .context("the machine has no tailnet address")?;
    let target = SocketAddr::new(address, options.port);
    let mut stream = tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(target))
        .await
        .with_context(|| format!("{} did not answer at {target}", host.name))??;
    let identity = crownlink::identity().await;
    let hello = Hello {
        version: PROTOCOL_VERSION,
        display_name: snapshot.this.name.clone(),
        device_key: identity.map(|identity| DeviceKey(identity.id.0)),
        media_port: identity.map_or(MEDIA_PORT_UNSET, |identity| identity.llts_port),
        capabilities: Capabilities::default(),
    };
    send(&mut stream, &Message::Hello(hello)).await?;
    let Message::Hello(theirs) = receive(&mut stream).await? else {
        bail!("{} did not greet back", host.name);
    };
    let viewport = Viewport {
        width: options.size.0,
        height: options.size.1,
        refresh_mhz: options.refresh.saturating_mul(MILLIHERTZ_PER_HERTZ),
        scale_120: scale_120(options.scale),
    };
    let request = Request {
        mode: options.mode,
        viewport,
        edge: options.edge,
        app: options.app,
    };
    send(&mut stream, &Message::Request(request)).await?;
    println!("asking {} ({}) ...", theirs.display_name, host.dns_name);
    let answer = tokio::time::timeout(ANSWER_TIMEOUT, receive(&mut stream))
        .await
        .context("the host never answered")??;
    match answer {
        Message::Decision(Decision::Accepted {
            session,
            mode,
            media_port,
        }) => {
            println!("joined in {mode:?} mode, session {}", hex(&session.0));
            let trusted = match theirs.device_key {
                Some(key) => {
                    let media = SocketAddr::new(address, media_port);
                    match crownlink::trust(key, &theirs.display_name, media).await {
                        Ok(trusted) => {
                            if let Err(error) = crownlink::narrow(trusted, mode).await {
                                println!("the host may ask this machine for more: {error:#}");
                            }
                            Some(trusted)
                        }
                        Err(error) => {
                            println!("no picture: {error:#}");
                            None
                        }
                    }
                }
                None => {
                    println!("no picture: the host has no crownlink identity");
                    None
                }
            };
            let device = trusted.map(|trusted| trusted.device);
            let sizes = match device {
                Some(device) if matches!(mode, Mode::OwnWorkspace | Mode::Window) => {
                    ViewerSizes::watch(device)
                        .await
                        .inspect_err(|error| println!("the host keeps its first size: {error:#}"))
                        .ok()
                }
                _ => None,
            };
            send(&mut stream, &Message::Ready).await?;
            let armed = match (device, options.edge) {
                (Some(device), Some(edge)) if mode == Mode::Seamless => {
                    arm_seamless(device, edge).await
                }
                _ => None,
            };
            let attended = Attended {
                host_name: &theirs.display_name,
                device,
                viewport,
                sizes,
            };
            session::attend(&mut stream, attended).await?;
            if let Some(device) = armed
                && let Err(error) = crownlink::disarm_seamless(device).await
            {
                println!("{error:#}");
            }
            if let Some(trusted) = trusted
                && let Err(error) = crownlink::release(trusted).await
            {
                println!("{error:#}");
            }
            Ok(())
        }
        Message::Decision(Decision::Declined(reason)) => bail!("{}", explain(reason)),
        other => bail!("unexpected answer {other:?}"),
    }
}

/// The device the edge was armed for, once the host's crownlink is connected.
async fn arm_seamless(device: DeviceId, edge: Edge) -> Option<DeviceId> {
    let armed = async {
        crownlink::wait_connected(device).await?;
        crownlink::arm_seamless(device, edge).await
    };
    match armed.await {
        Ok(()) => {
            println!(
                "move the pointer past the {:?} edge of this screen to cross over",
                crownlink::leaving_edge(edge)
            );
            Some(device)
        }
        Err(error) => {
            println!("no seamless pointer: {error:#}");
            None
        }
    }
}

const fn explain(reason: DeclineReason) -> &'static str {
    match reason {
        DeclineReason::NotAllowed => "the host does not allow this machine or account",
        DeclineReason::UserDeclined => "the host declined",
        DeclineReason::NoAnswer => "nobody answered at the host",
        DeclineReason::Busy => "the host cannot start a session right now",
        DeclineReason::UnsupportedMode => "the host does not offer that mode",
        DeclineReason::VersionMismatch => "the host speaks another protocol version",
        DeclineReason::Locked => "the host's screen is locked",
        DeclineReason::NoSuchApp => "the host has no such app",
    }
}
