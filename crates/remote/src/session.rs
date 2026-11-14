//! A joined session, until either side leaves: the host's titles go onto the window that
//! shows it, and the window's settled size goes back to the host.

use std::cell::RefCell;
use std::time::Duration;

use anyhow::Result;
use crownlink_linux::ipc::proto::DeviceId;
use crownos_remote_rendezvous::framed::{receive, send};
use crownos_remote_rendezvous::{Message, Viewport, WireError, shown_title};
use tokio::net::TcpStream;

use crate::util::crownlink::{self, ViewerSizes};
use crate::util::viewport::to_pixels;

/// A window being dragged to a new size configures many times; only where it stops counts,
/// since every new size rebuilds the host's encoder.
const SETTLE: Duration = Duration::from_millis(300);

#[derive(Debug)]
pub(crate) struct Attended<'a> {
    pub(crate) host_name: &'a str,
    /// The host as this machine's crownlink knows it, when a picture is shown.
    pub(crate) device: Option<DeviceId>,
    /// What the window started at, whose refresh and scale every resize keeps.
    pub(crate) viewport: Viewport,
    /// Subscribed before the picture starts, so the window's first size is not missed.
    pub(crate) sizes: Option<ViewerSizes>,
}

pub(crate) async fn attend(stream: &mut TcpStream, session: Attended<'_>) -> Result<()> {
    let (mut reader, mut writer) = stream.split();
    let title = RefCell::new(String::new());
    let host = async {
        loop {
            match receive(&mut reader).await {
                Ok(Message::Title(shown)) => {
                    let shown = window_title(session.host_name, &shown_title(&shown));
                    retitle(session.device, &shown).await;
                    title.replace(shown);
                }
                ended => return ended,
            }
        }
    };
    let window = async {
        let (Some(device), Some(mut sizes)) = (session.device, session.sizes) else {
            return std::future::pending().await;
        };
        let mut sent = None;
        while let Ok(mut size) = sizes.next().await {
            while let Ok(Ok(later)) = tokio::time::timeout(SETTLE, sizes.next()).await {
                size = later;
            }
            let shown = title.borrow().clone();
            if !shown.is_empty() {
                retitle(Some(device), &shown).await;
            }
            if sent == Some(size) {
                continue;
            }
            sent = Some(size);
            let resized = Viewport {
                width: to_pixels(size.0, session.viewport.scale_120),
                height: to_pixels(size.1, session.viewport.scale_120),
                ..session.viewport
            };
            if send(&mut writer, &Message::Resize(resized)).await.is_err() {
                break;
            }
            println!(
                "the host follows the window: {}x{}",
                resized.width, resized.height
            );
        }
        std::future::pending().await
    };
    println!("press Ctrl-C to leave");
    let ended = tokio::select! {
        _ = tokio::signal::ctrl_c() => None,
        ended = host => Some(ended),
        () = window => None,
    };
    if let Some(ended) = ended {
        report_end(ended);
    }
    send(stream, &Message::Leave).await?;
    Ok(())
}

/// `{host} {title}`, or the host's name alone until its window has a title.
fn window_title(host_name: &str, title: &str) -> String {
    if title.is_empty() {
        host_name.to_owned()
    } else {
        format!("{host_name} {title}")
    }
}

/// Before the window opens there is nothing to retitle; its first configure tries again.
async fn retitle(device: Option<DeviceId>, title: &str) {
    if let Some(device) = device {
        let _ = crownlink::set_title(device, title).await;
    }
}

fn report_end(ended: Result<Message, WireError>) {
    match ended {
        Ok(Message::Leave) | Err(WireError::Closed) => println!("the host ended the session"),
        Ok(other) => println!("the host sent {other:?}"),
        Err(error) => println!("the connection failed: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_are_named_after_the_host_then_the_app() {
        assert_eq!(window_title("desk", "Downloads"), "desk Downloads");
        assert_eq!(window_title("desk", ""), "desk");
    }
}
