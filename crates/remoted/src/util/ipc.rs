//! Reaching crownlink's IPC socket, in the directory it was told to use.

use std::path::PathBuf;

use crownos_ipc::adapter::tokio::AsyncClient;

const SERVICE: &str = "crownlink";
/// crownlink's own override for running several daemons side by side.
const IPC_DIR: &str = "CROWNLINK_IPC_DIR";

pub(crate) fn crownlink_client() -> Result<AsyncClient, crownos_ipc::Error> {
    match std::env::var_os(IPC_DIR).map(PathBuf::from) {
        Some(dir) => AsyncClient::connect_in(&dir, SERVICE),
        None => AsyncClient::connect(SERVICE),
    }
}
