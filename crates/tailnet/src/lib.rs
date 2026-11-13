//! The tailnet as this machine sees it, read from the local `tailscaled` over its Unix socket.
//!
//! Tailscale already solves identity, NAT traversal and encryption for every CrownOS machine a
//! user signs in to. This crate exposes the two answers the remote desktop needs from it: which
//! peers exist and how to reach them ([`LocalApi::snapshot`]), and who is behind an incoming
//! connection ([`LocalApi::whois`]), authenticated by the kernel and WireGuard rather than by
//! anything this crate does itself.

mod error;
mod local_api;
mod peer;
mod status;

pub use error::TailnetError;
pub use local_api::{DEFAULT_SOCKET, LocalApi};
pub use peer::{NodeId, Peer, PeerIdentity, Route, Snapshot, UserId};
