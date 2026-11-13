use std::net::SocketAddr;
use std::time::Duration;

use anyhow::{Context, Result};
use crownos_tailnet::{LocalApi, Peer, Route, Snapshot};
use tokio::net::TcpStream;
use tokio::task::JoinSet;

/// A host answers a connect within this, even across a relay.
const PROBE_TIMEOUT: Duration = Duration::from_millis(1_500);

pub(crate) async fn snapshot() -> Result<Snapshot> {
    tokio::task::spawn_blocking(|| LocalApi::default().snapshot())
        .await
        .context("reading the tailnet")?
        .context("tailscale")
}

pub(crate) async fn list(port: u16, all: bool) -> Result<()> {
    let snapshot = snapshot().await?;
    let mut probes = JoinSet::new();
    let mut listed = Vec::new();
    for peer in snapshot
        .peers
        .into_iter()
        .filter(|peer| all || (peer.online && peer.is_linux()))
    {
        let index = listed.len();
        if let Some(address) = peer.address().filter(|_| peer.online) {
            probes.spawn(async move { (index, is_sharing(SocketAddr::new(address, port)).await) });
        }
        listed.push((peer, false));
    }
    while let Some(probe) = probes.join_next().await {
        if let Ok((index, sharing)) = probe
            && let Some(entry) = listed.get_mut(index)
        {
            entry.1 = sharing;
        }
    }
    println!(
        "{:<20} {:<16} {:<8} {:<8} SHARING",
        "NAME", "ADDRESS", "OS", "ROUTE"
    );
    for (peer, sharing) in &listed {
        println!(
            "{:<20} {:<16} {:<8} {:<8} {}",
            peer.name,
            peer.address()
                .map(|address| address.to_string())
                .unwrap_or_default(),
            peer.os,
            route(peer),
            match (peer.online, sharing) {
                (false, _) => "offline",
                (true, true) => "yes",
                (true, false) => "no",
            }
        );
    }
    Ok(())
}

pub(crate) async fn whoami() -> Result<()> {
    let snapshot = snapshot().await?;
    let this = &snapshot.this;
    println!("{} ({})", this.name, this.dns_name);
    for address in &this.addresses {
        println!("  {address}");
    }
    if let Some(name) = snapshot.users.get(&this.user) {
        println!("signed in as {name}");
    }
    Ok(())
}

async fn is_sharing(address: SocketAddr) -> bool {
    tokio::time::timeout(PROBE_TIMEOUT, TcpStream::connect(address))
        .await
        .is_ok_and(|connected| connected.is_ok())
}

const fn route(peer: &Peer) -> &'static str {
    match peer.route {
        Route::Direct => "direct",
        Route::Relayed => "relayed",
        Route::Unknown => "-",
    }
}
