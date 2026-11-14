//! `crownos-remoted`: the host side of CrownOS remote desktop.
//!
//! It listens on this machine's tailnet addresses only. Every connection is attributed to a
//! node and an account by tailscaled before a byte of it is read, judged by the user's policy,
//! put to the user when the policy says to ask, and then handed to crownlink, which already owns
//! the GPU capture, the encoder, the transport and the guest's virtual output.

mod app;
mod config;
mod consent;
mod engine;
mod host;
mod lock;
mod policy;
mod session;
mod util;

use std::sync::Arc;

use anyhow::{Context, Result};
use crownos_tailnet::LocalApi;
use tokio::signal::unix::{SignalKind, signal};
use tracing_subscriber::EnvFilter;

use crate::config::RemoteDesktop;
use crate::host::Host;
use crate::lock::ScreenLock;

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();
    let config: RemoteDesktop = crownos_config::load(RemoteDesktop::SECTION);
    if !config.enabled {
        tracing::info!(
            "remote desktop is off; set `enabled: true` in ~/.config/crownos/{}.ron",
            RemoteDesktop::SECTION
        );
        return Ok(());
    }
    let api = LocalApi::default();
    let snapshot = tokio::task::spawn_blocking({
        let api = api.clone();
        move || api.snapshot()
    })
    .await
    .context("reading the tailnet")??;
    let lock = match ScreenLock::watch().await {
        Ok(Some(lock)) => Some(lock),
        Ok(None) => {
            tracing::warn!("no graphical session to follow; guests join without a lock check");
            None
        }
        Err(error) => {
            tracing::warn!(%error, "logind is not reachable; guests join without a lock check");
            None
        }
    };
    let host = Arc::new(Host::new(api, &config, snapshot, lock));
    let mut terminate = signal(SignalKind::terminate()).context("listening for SIGTERM")?;
    tokio::select! {
        served = host::serve(Arc::clone(&host)) => return served,
        _ = tokio::signal::ctrl_c() => {}
        _ = terminate.recv() => {}
    }
    host.close().await;
    Ok(())
}
