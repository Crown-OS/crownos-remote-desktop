use serde::{Deserialize, Serialize};

/// Where a sharing CrownOS machine listens on its tailnet addresses.
pub const DEFAULT_PORT: u16 = 47_480;
pub const PROTOCOL_VERSION: ProtocolVersion = ProtocolVersion(2);
pub const MAX_NAME_LEN: usize = 64;
pub const MAX_APP_ID_LEN: usize = 255;
pub const MAX_TITLE_LEN: usize = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ProtocolVersion(pub u16);

/// A machine's long-term X25519 public key on llts, the one its crownlink identity carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DeviceKey(pub [u8; 32]);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SessionId(pub [u8; 16]);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Codec {
    Hevc,
    H264,
    Av1,
}

/// How a guest works on the host.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Mode {
    /// A workspace of the guest's own: a virtual output in the guest's size, with the guest's
    /// cursor and keyboard focus, which the host can look at but does not have to.
    OwnWorkspace,
    /// The host's screen as the host sees it, with the guest's cursor drawn on it.
    SharedScreen,
    /// The host's screen, no input.
    ViewOnly,
    /// No picture: the guest's pointer and keyboard cross onto the host's desktop at an edge.
    Seamless,
    /// One app of the host's, run on an output of its own and shown on the guest as a window
    /// titled with the host's name and the app's window title.
    Window,
}

/// A desktop entry id on the host, such as `org.gnome.Nautilus`, never a command line.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AppId(String);

impl AppId {
    /// `None` unless `id` is a plausible desktop entry id: dot-separated parts of ASCII
    /// letters, digits, `_` and `-`, without the `.desktop` suffix.
    pub fn new(id: &str) -> Option<Self> {
        let id = id.strip_suffix(".desktop").unwrap_or(id);
        let valid = !id.is_empty()
            && id.len() <= MAX_APP_ID_LEN
            && id.split('.').all(|part| {
                !part.is_empty()
                    && part
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
            });
        valid.then(|| Self(id.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether it still passes [`AppId::new`] after crossing the wire.
    pub fn is_valid(&self) -> bool {
        Self::new(&self.0).as_ref() == Some(self)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Edge {
    Top,
    Bottom,
    Left,
    Right,
}

/// The size the guest will show the host's picture at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Viewport {
    pub width: u16,
    pub height: u16,
    pub refresh_mhz: u32,
    /// Output scale in 120ths, as crownos_virtual_output_v1 counts it.
    pub scale_120: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Capabilities {
    pub decode: Vec<Codec>,
    pub encode: Vec<Codec>,
    pub modes: Vec<Mode>,
}

/// The first message each side sends.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    pub version: ProtocolVersion,
    /// What the other user sees in prompts and on the cursor flag.
    pub display_name: String,
    /// Absent while the machine has no llts identity to offer yet.
    pub device_key: Option<DeviceKey>,
    /// The UDP port llts media is accepted on.
    pub media_port: u16,
    pub capabilities: Capabilities,
}

impl Hello {
    /// Whether the greeting is one this version can work with.
    pub fn is_acceptable(&self) -> bool {
        self.version == PROTOCOL_VERSION
            && !self.display_name.is_empty()
            && self.display_name.len() <= MAX_NAME_LEN
            && !self.display_name.chars().any(char::is_control)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub mode: Mode,
    pub viewport: Viewport,
    /// For [`Mode::Seamless`]: which edge of the host's desktop the guest's pointer enters at.
    pub edge: Option<Edge>,
    /// For [`Mode::Window`]: the app to run.
    pub app: Option<AppId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DeclineReason {
    /// Policy on the host refuses this node or account.
    NotAllowed,
    UserDeclined,
    NoAnswer,
    Busy,
    UnsupportedMode,
    VersionMismatch,
    /// The host's session is locked; guests never unlock a screen.
    Locked,
    /// The app a window session asked for is not installed on the host, or opens no window.
    NoSuchApp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Decision {
    Accepted {
        session: SessionId,
        mode: Mode,
        /// Where the host accepts the guest's llts handshake.
        media_port: u16,
    },
    Declined(DeclineReason),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Message {
    Hello(Hello),
    Request(Request),
    Decision(Decision),
    /// The guest trusts the host in its media engine and is listening on its
    /// media port; the host may now trust it back and start the picture.
    Ready,
    /// The guest's window changed size; the host resizes the workspace.
    Resize(Viewport),
    Leave,
    /// The host's window in front on the guest's output is now called this.
    Title(String),
}

/// What a title says once it is safe to show: control characters dropped, at most
/// [`MAX_TITLE_LEN`] bytes, cut at a character boundary.
pub fn shown_title(title: &str) -> String {
    let mut shown = String::with_capacity(title.len().min(MAX_TITLE_LEN));
    for character in title.chars().filter(|character| !character.is_control()) {
        if shown.len() + character.len_utf8() > MAX_TITLE_LEN {
            break;
        }
        shown.push(character);
    }
    shown
}
