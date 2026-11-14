//! Listening on the tailnet and holding one rendezvous per guest.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use crownos_remote_rendezvous::framed::{receive, send};
use crownos_remote_rendezvous::{
    Capabilities, Decision, DeclineReason, DeviceKey, Hello, Message, Mode, PROTOCOL_VERSION,
    Request, WireError,
};
use crownos_tailnet::{LocalApi, Peer, PeerIdentity, Snapshot, TailnetError};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinSet;

use crate::config::RemoteDesktop;
use crate::consent::{self, Answer};
use crate::engine::{Engine, EngineError};
use crate::policy::{Policy, Verdict};
use crate::session::{Session, Sessions};

/// A guest that has not greeted within this is not a guest.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
/// llts media is negotiated by crownlink, so the port is announced as unset here.
const MEDIA_PORT_UNSET: u16 = 0;

#[derive(Debug)]
pub(crate) struct Host {
    api: LocalApi,
    this: Peer,
    policy: Policy,
    answer_timeout: Duration,
    port: u16,
    hello: Hello,
    engine: Engine,
    sessions: Mutex<Sessions>,
}

impl Host {
    pub(crate) fn new(api: LocalApi, config: &RemoteDesktop, snapshot: Snapshot) -> Self {
        let hello = Hello {
            version: PROTOCOL_VERSION,
            display_name: snapshot.this.name.clone(),
            device_key: None,
            media_port: MEDIA_PORT_UNSET,
            capabilities: Capabilities {
                decode: Vec::new(),
                encode: Vec::new(),
                modes: vec![Mode::OwnWorkspace, Mode::SharedScreen, Mode::ViewOnly],
            },
        };
        Self {
            api,
            this: snapshot.this,
            policy: Policy::from_config(config),
            answer_timeout: Duration::from_secs(u64::from(config.answer_timeout_secs)),
            port: config.port,
            hello,
            engine: Engine,
            sessions: Mutex::new(Sessions::default()),
        }
    }

    fn guests(&self) -> usize {
        self.sessions
            .lock()
            .map(|sessions| sessions.len())
            .unwrap_or(0)
    }

    /// The greeting with crownlink's identity in it, when crownlink is up.
    async fn hello(&self) -> Hello {
        let mut hello = self.hello.clone();
        match self.engine.identity().await {
            Ok(identity) => {
                hello.device_key = Some(DeviceKey(identity.id.0));
                hello.media_port = identity.llts_port;
            }
            Err(error) => tracing::debug!(%error, "greeting without an llts identity"),
        }
        hello
    }
}

/// Accepts guests on every tailnet address until the listeners fail.
pub(crate) async fn serve(host: Arc<Host>) -> Result<()> {
    let mut listeners = JoinSet::new();
    for address in &host.this.addresses {
        let bound = SocketAddr::new(*address, host.port);
        match TcpListener::bind(bound).await {
            Ok(listener) => {
                tracing::info!(%bound, "accepting guests");
                listeners.spawn(accept_loop(Arc::clone(&host), listener));
            }
            Err(error) => tracing::warn!(%bound, %error, "cannot listen here"),
        }
    }
    if listeners.is_empty() {
        bail!("no tailnet address to listen on");
    }
    while let Some(finished) = listeners.join_next().await {
        finished.context("a listener task ended")??;
    }
    Ok(())
}

async fn accept_loop(host: Arc<Host>, listener: TcpListener) -> Result<()> {
    loop {
        let (stream, remote) = listener.accept().await.context("accepting a guest")?;
        tokio::spawn(converse(Arc::clone(&host), stream, remote));
    }
}

#[derive(Debug, thiserror::Error)]
enum ConversationError {
    #[error("not a tailnet peer: {0}")]
    Identity(#[from] TailnetError),
    #[error("the guest did not greet in time")]
    Timeout,
    #[error("the guest sent {0} where {1} was due")]
    OutOfOrder(&'static str, &'static str),
    #[error(transparent)]
    Wire(#[from] WireError),
    #[error("cannot start the session: {0}")]
    Engine(#[from] EngineError),
    #[error("cannot draw a session id: {0}")]
    SessionId(#[from] getrandom::Error),
}

async fn converse(host: Arc<Host>, mut stream: TcpStream, remote: SocketAddr) {
    if let Err(error) = run_conversation(&host, &mut stream, remote).await {
        tracing::info!(%remote, %error, "guest left");
    }
}

async fn run_conversation(
    host: &Host,
    stream: &mut TcpStream,
    remote: SocketAddr,
) -> Result<(), ConversationError> {
    let guest = identify(host, remote).await?;
    let hello = match expect(stream).await? {
        Message::Hello(hello) => hello,
        other => return Err(ConversationError::OutOfOrder(name_of(&other), "Hello")),
    };
    let ours = host.hello().await;
    send(stream, &Message::Hello(ours.clone())).await?;
    if !hello.is_acceptable() {
        let declined = Decision::Declined(DeclineReason::VersionMismatch);
        return Ok(send(stream, &Message::Decision(declined)).await?);
    }
    let request = match expect(stream).await? {
        Message::Request(request) => request,
        other => return Err(ConversationError::OutOfOrder(name_of(&other), "Request")),
    };
    tracing::info!(guest = %guest.node_name, name = %hello.display_name, mode = ?request.mode, "a guest asks to join");
    let decision = decide(host, &guest, &hello, &request).await?;
    let Decision::Accepted { session: id, .. } = decision else {
        return Ok(send(stream, &Message::Decision(decision)).await?);
    };
    let session = Session {
        id,
        guest,
        guest_name: hello.display_name,
        mode: request.mode,
        viewport: request.viewport,
        started: Instant::now(),
    };
    if hello.device_key.is_none() || ours.device_key.is_none() {
        tracing::warn!("no media engine on one side; turning the guest away");
        let busy = Decision::Declined(DeclineReason::Busy);
        return Ok(send(stream, &Message::Decision(busy)).await?);
    }
    let accepted = Decision::Accepted {
        session: id,
        mode: request.mode,
        media_port: ours.media_port,
    };
    send(stream, &Message::Decision(accepted)).await?;
    match expect(stream).await? {
        Message::Ready => {}
        Message::Leave => return Ok(()),
        other => return Err(ConversationError::OutOfOrder(name_of(&other), "Ready")),
    }
    let media = SocketAddr::new(remote.ip(), hello.media_port);
    let (device, introduced) = host
        .engine
        .trust(hello.device_key, &session.guest_name, media)
        .await?;
    let running = match host.engine.wait_connected(device).await {
        Ok(()) => host.engine.start(&session, device).await,
        Err(error) => Err(error),
    };
    let running = match running {
        Ok(running) => running,
        Err(error) => {
            tracing::warn!(%error, "the picture did not start");
            if introduced && let Err(error) = host.engine.untrust(device).await {
                tracing::debug!(%error, "the guest stays trusted in crownlink");
            }
            return Ok(send(stream, &Message::Leave).await?);
        }
    };
    if let Ok(mut sessions) = host.sessions.lock() {
        sessions.insert(session.clone());
    }
    tracing::info!(session = ?id, guest = %session.guest.node_name, guests = host.guests(), "session started");
    let outcome = attend(stream).await;
    if let Ok(mut sessions) = host.sessions.lock() {
        sessions.remove(id);
    }
    if let Err(error) = host.engine.stop(running).await {
        tracing::warn!(%error, "the session's feature did not stop");
    }
    if introduced && let Err(error) = host.engine.untrust(device).await {
        tracing::debug!(%error, "the guest was already forgotten");
    }
    tracing::info!(session = ?id, lasted = ?session.started.elapsed(), "session ended");
    outcome
}

/// Who is calling, as tailscaled vouches for the source address.
async fn identify(host: &Host, remote: SocketAddr) -> Result<PeerIdentity, ConversationError> {
    let api = host.api.clone();
    let address = remote.ip();
    tokio::task::spawn_blocking(move || api.whois(address))
        .await
        .map_err(|_| ConversationError::Timeout)?
        .map_err(ConversationError::from)
}

async fn expect(stream: &mut TcpStream) -> Result<Message, ConversationError> {
    tokio::time::timeout(HANDSHAKE_TIMEOUT, receive(stream))
        .await
        .map_err(|_| ConversationError::Timeout)?
        .map_err(ConversationError::from)
}

async fn decide(
    host: &Host,
    guest: &PeerIdentity,
    hello: &Hello,
    request: &Request,
) -> Result<Decision, ConversationError> {
    if !host.hello.capabilities.modes.contains(&request.mode) {
        return Ok(Decision::Declined(DeclineReason::UnsupportedMode));
    }
    match host.policy.judge(guest, host.this.user) {
        Verdict::Refuse(reason) => return Ok(Decision::Declined(reason)),
        Verdict::Admit => {}
        Verdict::Ask => {
            let summary = format!("{} wants to join your desktop", hello.display_name);
            let body = format!(
                "{} ({}) asks to {}.",
                guest.display_name,
                guest.node_name,
                describe(request.mode)
            );
            match consent::ask(&summary, &body, host.answer_timeout).await {
                Ok(Answer::Allowed) => {}
                Ok(Answer::Declined) => return Ok(Decision::Declined(DeclineReason::UserDeclined)),
                Ok(Answer::TimedOut) => return Ok(Decision::Declined(DeclineReason::NoAnswer)),
                Err(error) => {
                    tracing::warn!(%error, "nobody could be asked");
                    return Ok(Decision::Declined(DeclineReason::NoAnswer));
                }
            }
        }
    }
    Ok(Decision::Accepted {
        session: Session::new_id()?,
        mode: request.mode,
        media_port: MEDIA_PORT_UNSET,
    })
}

/// Stays with the guest until they leave or the connection drops.
async fn attend(stream: &mut TcpStream) -> Result<(), ConversationError> {
    loop {
        match receive(stream).await {
            Ok(Message::Leave) | Err(WireError::Closed) => return Ok(()),
            Ok(Message::Resize(viewport)) => {
                tracing::debug!(
                    ?viewport,
                    "resize requested; crownlink keeps the first size for now"
                );
            }
            Ok(other) => tracing::debug!(message = name_of(&other), "ignored mid-session"),
            Err(error) => return Err(error.into()),
        }
    }
}

const fn describe(mode: Mode) -> &'static str {
    match mode {
        Mode::OwnWorkspace => "work in a workspace of their own on this machine",
        Mode::SharedScreen => "see and control your screen",
        Mode::ViewOnly => "watch your screen",
        Mode::Seamless => "move their pointer and keyboard onto this desktop",
    }
}

const fn name_of(message: &Message) -> &'static str {
    match message {
        Message::Hello(_) => "Hello",
        Message::Request(_) => "Request",
        Message::Decision(_) => "Decision",
        Message::Ready => "Ready",
        Message::Resize(_) => "Resize",
        Message::Leave => "Leave",
    }
}
