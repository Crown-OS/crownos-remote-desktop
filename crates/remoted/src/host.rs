//! Listening on the tailnet and holding one rendezvous per guest.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use crownlink_linux::ipc::proto::DeviceId;
use crownos_remote_rendezvous::framed::{receive, send};
use crownos_remote_rendezvous::{
    Capabilities, Decision, DeclineReason, DeviceKey, Hello, Message, Mode, PROTOCOL_VERSION,
    Request, WireError, shown_title,
};
use crownos_tailnet::{LocalApi, Peer, PeerIdentity, Snapshot, TailnetError};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::task::JoinSet;

use crate::app::{self, DesktopEntry, RunningApp};
use crate::config::RemoteDesktop;
use crate::consent::{self, Answer};
use crate::engine::{Engine, EngineError, Running, TitleWatch, Trusted};
use crate::lock::ScreenLock;
use crate::policy::{Policy, Verdict};
use crate::session::{Seat, Session, Sessions};

/// A guest that has not greeted within this is not a guest.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
/// llts media is negotiated by crownlink, so the port is announced as unset here.
const MEDIA_PORT_UNSET: u16 = 0;
/// The compositor names the window in front within a loop iteration of creating the output.
const OUTPUT_READY_TIMEOUT: Duration = Duration::from_secs(5);
/// Long enough for an app's grace period and crownlink's release of the guest.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(5);
const SHUTDOWN_POLL: Duration = Duration::from_millis(50);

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
    lock: Option<ScreenLock>,
    closing: watch::Sender<bool>,
}

/// Why the host ends a session the guest did not leave.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ending {
    ScreenLocked,
    HostStopping,
}

impl std::fmt::Display for Ending {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::ScreenLocked => "the screen locked",
            Self::HostStopping => "remoted is stopping",
        })
    }
}

impl Host {
    pub(crate) fn new(
        api: LocalApi,
        config: &RemoteDesktop,
        snapshot: Snapshot,
        lock: Option<ScreenLock>,
    ) -> Self {
        let mut modes = vec![
            Mode::OwnWorkspace,
            Mode::SharedScreen,
            Mode::ViewOnly,
            Mode::Seamless,
        ];
        if config.allow_remote_apps {
            modes.push(Mode::Window);
        }
        let hello = Hello {
            version: PROTOCOL_VERSION,
            display_name: snapshot.this.name.clone(),
            device_key: None,
            media_port: MEDIA_PORT_UNSET,
            capabilities: Capabilities {
                decode: Vec::new(),
                encode: Vec::new(),
                modes,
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
            lock,
            closing: watch::Sender::new(false),
        }
    }

    /// Ends every attended session, then waits a moment for each to clean up after itself.
    pub(crate) async fn close(&self) {
        self.closing.send_replace(true);
        let deadline = tokio::time::Instant::now() + SHUTDOWN_GRACE;
        while self.guests() > 0 && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(SHUTDOWN_POLL).await;
        }
    }

    async fn ending(&self) -> Ending {
        let mut closing = self.closing.subscribe();
        tokio::select! {
            () = self.locked() => Ending::ScreenLocked,
            _ = closing.wait_for(|closing| *closing) => Ending::HostStopping,
        }
    }

    async fn is_locked(&self) -> bool {
        match &self.lock {
            Some(lock) => lock.is_locked().await,
            None => false,
        }
    }

    /// Resolves once the screen is locked; never without a lock to follow.
    async fn locked(&self) {
        match &self.lock {
            Some(lock) => lock.locked().await,
            None => std::future::pending().await,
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
    #[error("the guest's output never came up")]
    OutputMissing,
    #[error("cannot start the app: {0}")]
    Launch(#[from] std::io::Error),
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
    let entry = match wanted_app(host, &request) {
        Ok(entry) => entry,
        Err(reason) => {
            return Ok(send(stream, &Message::Decision(Decision::Declined(reason))).await?);
        }
    };
    let session = Session {
        id: Session::new_id()?,
        guest,
        guest_name: hello.display_name.clone(),
        mode: request.mode,
        viewport: request.viewport,
        started: Instant::now(),
    };
    let id = session.id;
    let Some(_seat) = Seat::reserve(&host.sessions, &session) else {
        tracing::info!(guest = %session.guest.node_name, "already a guest here");
        let busy = Decision::Declined(DeclineReason::Busy);
        return Ok(send(stream, &Message::Decision(busy)).await?);
    };
    if let Some(reason) = decide(host, &session.guest, &hello, &request, entry.as_ref()).await {
        return Ok(send(stream, &Message::Decision(Decision::Declined(reason))).await?);
    }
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
    let trusted = host
        .engine
        .trust(hello.device_key, &session.guest_name, media)
        .await?;
    let device = trusted.device;
    let started = async {
        host.engine.narrow(trusted, session.mode).await?;
        let titles = match &entry {
            Some(_) => Some(host.engine.watch_titles(device).await?),
            None => None,
        };
        host.engine.wait_connected(device).await?;
        let running = host.engine.start(&session, device).await?;
        Ok::<_, EngineError>((titles, running))
    };
    let (titles, running) = match started.await {
        Ok(started) => started,
        Err(error) => {
            tracing::warn!(%error, "the picture did not start");
            release(host, trusted).await;
            return Ok(send(stream, &Message::Leave).await?);
        }
    };
    tracing::info!(session = ?id, guest = %session.guest.node_name, guests = host.guests(), "session started");
    let window = match (entry, titles) {
        (Some(entry), Some(titles)) => match open_window(&entry, device, titles).await {
            Ok(window) => Some(window),
            Err(error) => {
                tracing::warn!(%error, app = entry.name, "the app did not start");
                None
            }
        },
        _ => None,
    };
    let outcome = match window {
        Some(window) => attend_window(host, stream, running, window).await,
        None if session.mode == Mode::Window => Ok(send(stream, &Message::Leave).await?),
        None => attend(host, stream, running).await,
    };
    if let Some(running) = running
        && let Err(error) = host.engine.stop(running).await
    {
        tracing::warn!(%error, "the session's feature did not stop");
    }
    release(host, trusted).await;
    tracing::info!(session = ?id, lasted = ?session.started.elapsed(), "session ended");
    outcome
}

/// Who is calling, as tailscaled vouches for the source address.
async fn release(host: &Host, trusted: Trusted) {
    match host.engine.release(trusted).await {
        Ok(()) => {}
        Err(error) if trusted.introduced() => {
            tracing::debug!(%error, "the guest was already forgotten");
        }
        Err(error) => tracing::warn!(%error, "the guest keeps only its session's feature"),
    }
}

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

/// The app a window session runs, looked up before anyone is asked about it.
fn wanted_app(host: &Host, request: &Request) -> Result<Option<DesktopEntry>, DeclineReason> {
    if !host.hello.capabilities.modes.contains(&request.mode) {
        return Err(DeclineReason::UnsupportedMode);
    }
    if request.mode != Mode::Window {
        return Ok(None);
    }
    let app = request
        .app
        .as_ref()
        .filter(|app| app.is_valid())
        .ok_or(DeclineReason::NoSuchApp)?;
    app::find(app).map(Some).map_err(|error| {
        tracing::info!(%error, "turning a window session away");
        DeclineReason::NoSuchApp
    })
}

async fn decide(
    host: &Host,
    guest: &PeerIdentity,
    hello: &Hello,
    request: &Request,
    entry: Option<&DesktopEntry>,
) -> Option<DeclineReason> {
    if host.is_locked().await {
        return Some(DeclineReason::Locked);
    }
    match host.policy.judge(guest, host.this.user) {
        Verdict::Refuse(reason) => return Some(reason),
        Verdict::Admit => {}
        Verdict::Ask => {
            let summary = format!("{} wants to join your desktop", hello.display_name);
            let wish = match entry {
                Some(entry) => format!("run {} here and see it as a window", entry.name),
                None => describe(request.mode).to_owned(),
            };
            let body = format!(
                "{} ({}) asks to {wish}.",
                guest.display_name, guest.node_name
            );
            match consent::ask(&summary, &body, host.answer_timeout).await {
                Ok(Answer::Allowed) => {}
                Ok(Answer::Declined) => return Some(DeclineReason::UserDeclined),
                Ok(Answer::TimedOut) => return Some(DeclineReason::NoAnswer),
                Err(error) => {
                    tracing::warn!(%error, "nobody could be asked");
                    return Some(DeclineReason::NoAnswer);
                }
            }
        }
    }
    host.is_locked().await.then_some(DeclineReason::Locked)
}

/// Stays with the guest until they leave, the connection drops or the screen locks.
async fn attend(
    host: &Host,
    stream: &mut TcpStream,
    running: Option<Running>,
) -> Result<(), ConversationError> {
    loop {
        let received = tokio::select! {
            received = receive(stream) => received,
            ending = host.ending() => {
                tracing::info!(%ending, "ending the session");
                return Ok(send(stream, &Message::Leave).await?);
            }
        };
        match received {
            Ok(Message::Leave) | Err(WireError::Closed) => return Ok(()),
            Ok(Message::Resize(viewport)) => {
                if let Some(running) = running
                    && let Err(error) = host.engine.resize(running, viewport).await
                {
                    tracing::warn!(%error, ?viewport, "the workspace keeps its size");
                }
            }
            Ok(other) => tracing::debug!(message = name_of(&other), "ignored mid-session"),
            Err(error) => return Err(error.into()),
        }
    }
}

/// A guest's app and the titles of its window, once the app was started onto its output.
#[derive(Debug)]
struct OpenWindow {
    app: RunningApp,
    titles: TitleWatch,
}

async fn open_window(
    entry: &DesktopEntry,
    device: DeviceId,
    mut titles: TitleWatch,
) -> Result<OpenWindow, ConversationError> {
    tokio::time::timeout(OUTPUT_READY_TIMEOUT, titles.next())
        .await
        .map_err(|_| ConversationError::OutputMissing)??;
    let app = RunningApp::launch(entry, &app::monitor_output(device))?;
    tracing::info!(app = entry.name, "the guest's app is starting");
    Ok(OpenWindow { app, titles })
}

/// Like [`attend`], while also passing the app's window title down and ending the session
/// when the window goes away, or when the app ends without ever showing one.
async fn attend_window(
    host: &Host,
    stream: &mut TcpStream,
    running: Option<Running>,
    window: OpenWindow,
) -> Result<(), ConversationError> {
    let OpenWindow {
        mut app,
        mut titles,
    } = window;
    let (mut reader, mut writer) = stream.split();
    let guest = async {
        loop {
            match receive(&mut reader).await {
                Ok(Message::Leave) | Err(WireError::Closed) => return Ok(()),
                Err(error) => return Err(ConversationError::from(error)),
                Ok(Message::Resize(viewport)) => {
                    if let Some(running) = running
                        && let Err(error) = host.engine.resize(running, viewport).await
                    {
                        tracing::warn!(%error, ?viewport, "the window keeps its size");
                    }
                }
                Ok(other) => tracing::debug!(message = name_of(&other), "ignored mid-session"),
            }
        }
    };
    let window = async {
        let mut shown = false;
        let mut app_running = true;
        loop {
            tokio::select! {
                title = titles.next() => {
                    let title = shown_title(&title?);
                    if title.is_empty() && shown {
                        return Ok::<_, ConversationError>(());
                    }
                    shown |= !title.is_empty();
                    send(&mut writer, &Message::Title(title)).await?;
                }
                exited = app.exited(), if app_running => {
                    app_running = false;
                    tracing::debug!(?exited, "the app's first process ended");
                    if !shown {
                        return Ok(());
                    }
                }
            }
        }
    };
    let window_closed = tokio::select! {
        left = guest => Err(left),
        closed = window => Ok(closed),
        ending = host.ending() => {
            tracing::info!(%ending, "ending the session");
            Ok(Ok(()))
        }
    };
    app.stop().await;
    match window_closed {
        Err(left) => left,
        Ok(closed) => {
            if let Err(error) = closed {
                tracing::debug!(%error, "the window stopped reporting");
            }
            Ok(send(stream, &Message::Leave).await?)
        }
    }
}

const fn describe(mode: Mode) -> &'static str {
    match mode {
        Mode::OwnWorkspace => "work in a workspace of their own on this machine",
        Mode::SharedScreen => "see and control your screen",
        Mode::ViewOnly => "watch your screen",
        Mode::Seamless => "move their pointer and keyboard onto this desktop",
        Mode::Window => "run an app here and see it as a window",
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
        Message::Title(_) => "Title",
    }
}
