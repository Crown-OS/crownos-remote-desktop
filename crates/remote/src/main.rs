//! `crownos-remote`: the guest side from a terminal. Lists the machines on the tailnet that are
//! sharing, and joins one.

mod connect;
mod peers;
mod util;

use anyhow::Result;
use clap::{Parser, Subcommand, ValueEnum};
use crownos_remote_rendezvous::{DEFAULT_PORT, Edge, Mode};

#[derive(Debug, Parser)]
#[command(name = "crownos-remote", about, version)]
struct Cli {
    /// The port hosts listen on.
    #[arg(long, default_value_t = DEFAULT_PORT, global = true)]
    port: u16,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// The machines on the tailnet and whether they are sharing.
    Peers {
        /// Include machines that are offline or not Linux.
        #[arg(long)]
        all: bool,
    },
    /// Join a machine's desktop.
    Connect {
        /// Its short name, MagicDNS name or tailnet address.
        peer: String,
        #[arg(long, value_enum, default_value_t = ModeArg::Own)]
        mode: ModeArg,
        /// For seamless mode: the edge of the host's desktop your pointer enters at.
        #[arg(long, value_enum)]
        edge: Option<EdgeArg>,
        /// The size to show the host at, as WIDTHxHEIGHT.
        #[arg(long, default_value = "1920x1080", value_parser = util::viewport::parse_size)]
        size: (u16, u16),
        /// Refresh rate in hertz.
        #[arg(long, default_value_t = 60)]
        refresh: u32,
        /// Output scale.
        #[arg(long, default_value_t = 1.0)]
        scale: f32,
    },
    /// This machine as the tailnet sees it.
    Whoami,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum ModeArg {
    /// A workspace of your own on the host.
    Own,
    /// The host's screen, with control.
    Shared,
    /// The host's screen, watching only.
    View,
    /// Your pointer and keyboard cross onto the host at an edge.
    Seamless,
}

impl From<ModeArg> for Mode {
    fn from(mode: ModeArg) -> Self {
        match mode {
            ModeArg::Own => Self::OwnWorkspace,
            ModeArg::Shared => Self::SharedScreen,
            ModeArg::View => Self::ViewOnly,
            ModeArg::Seamless => Self::Seamless,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum EdgeArg {
    Top,
    Bottom,
    Left,
    Right,
}

impl From<EdgeArg> for Edge {
    fn from(edge: EdgeArg) -> Self {
        match edge {
            EdgeArg::Top => Self::Top,
            EdgeArg::Bottom => Self::Bottom,
            EdgeArg::Left => Self::Left,
            EdgeArg::Right => Self::Right,
        }
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::Peers { all } => peers::list(cli.port, all).await,
        Command::Connect {
            peer,
            mode,
            edge,
            size,
            refresh,
            scale,
        } => {
            connect::run(connect::Options {
                peer,
                port: cli.port,
                mode: mode.into(),
                edge: edge.map(Edge::from),
                size,
                refresh,
                scale,
            })
            .await
        }
        Command::Whoami => peers::whoami().await,
    }
}
