//! The rendezvous: what a guest and a host say to each other over the tailnet before any pixel
//! moves. Both greet with a [`Hello`], the guest sends a [`Request`], the host answers with a
//! [`Decision`]; on `Accepted` the guest trusts the host in its media engine and says
//! [`Message::Ready`], and only then does the host trust the guest back and dial it, so the
//! first handshake meets a peer that already expects it. After that the connection only carries
//! a [`Message::Resize`] or a [`Message::Leave`]. Media never travels here; it goes through llts
//! on the port each side announced.
//!
//! Frames are a little-endian `u32` length followed by a postcard body, capped at
//! [`wire::MAX_FRAME_LEN`].

mod error;
mod message;
pub mod wire;

#[cfg(feature = "tokio")]
pub mod framed;

pub use error::WireError;
pub use message::{
    AppId, Capabilities, Codec, DEFAULT_PORT, Decision, DeclineReason, DeviceKey, Edge, Hello,
    MAX_APP_ID_LEN, MAX_NAME_LEN, MAX_TITLE_LEN, Message, Mode, PROTOCOL_VERSION, ProtocolVersion,
    Request, SessionId, Viewport, shown_title,
};
