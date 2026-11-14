//! One app run for a guest: started onto the output streamed to them, in a process group of
//! its own so that everything it spawned ends with the session.

mod desktop_entry;

use std::process::{ExitStatus, Stdio};
use std::time::Duration;

use crownlink_linux::ipc::proto::DeviceId;
use rustix::process::{Pid, Signal, kill_process_group};
use tokio::process::{Child, Command};

pub(crate) use desktop_entry::{DesktopEntry, find};

/// crownpositor's launch target variable: `output:NAME` maps the app's windows there.
const LAUNCH_TARGET: &str = "WORKSPACE";
/// crownlink names a peer's monitor `crownlink-` and the first bytes of its id in hex, and the
/// compositor puts `VIRTUAL-` before every virtual output's name.
const OUTPUT_PREFIX: &str = "VIRTUAL-crownlink-";
const OUTPUT_ID_BYTES: usize = 4;
const GRACE: Duration = Duration::from_secs(2);

/// The full name of the output crownlink makes for `guest`'s monitor.
pub(crate) fn monitor_output(guest: DeviceId) -> String {
    guest
        .0
        .iter()
        .take(OUTPUT_ID_BYTES)
        .fold(OUTPUT_PREFIX.to_owned(), |mut name, byte| {
            name.push_str(&format!("{byte:02x}"));
            name
        })
}

#[derive(Debug)]
pub(crate) struct RunningApp {
    child: Child,
    group: Option<Pid>,
}

impl RunningApp {
    pub(crate) fn launch(entry: &DesktopEntry, output: &str) -> std::io::Result<Self> {
        let child = Command::new(&entry.program)
            .args(&entry.arguments)
            .env(LAUNCH_TARGET, format!("output:{output}"))
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .kill_on_drop(true)
            .spawn()?;
        let group = child
            .id()
            .and_then(|id| i32::try_from(id).ok())
            .and_then(Pid::from_raw);
        Ok(Self { child, group })
    }

    /// Resolves once the program it started exits.
    pub(crate) async fn exited(&mut self) -> std::io::Result<ExitStatus> {
        self.child.wait().await
    }

    /// Asks the whole group to end, then ends it.
    pub(crate) async fn stop(mut self) {
        let Some(group) = self.group else {
            return;
        };
        let _ = kill_process_group(group, Signal::TERM);
        if tokio::time::timeout(GRACE, self.child.wait())
            .await
            .is_err()
        {
            let _ = kill_process_group(group, Signal::KILL);
            let _ = self.child.wait().await;
        }
    }
}

#[cfg(test)]
#[allow(clippy::indexing_slicing)]
mod tests {
    use super::*;

    #[test]
    fn names_the_output_crownlink_makes() {
        let mut id = [0u8; 32];
        id[..4].copy_from_slice(&[0xf1, 0xc7, 0x02, 0xd7]);
        assert_eq!(monitor_output(DeviceId(id)), "VIRTUAL-crownlink-f1c702d7");
    }
}
