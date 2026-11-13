//! Asking the person at this desk whether a guest may join, as a crownotify card with two
//! buttons. Anything but a press of Allow is a refusal.
//!
//! Any process of the same user can answer a notification through crownotify's IPC, so this is
//! the interim prompt; the portal-backed prompt the agent-access work adds replaces it.

use std::time::Duration;

use crownos_ipc::adapter::tokio::AsyncClient;
use crownotify::proto::protocol::{
    ActionInvoked, NotificationClosed, close_notification, send_general_notification,
};

const SERVICE: &str = "crownotify";
const APP_NAME: &str = "Remote Desktop";
const ALLOW: &str = "allow";
const DECLINE: &str = "decline";
/// The card stays until the prompt's own timeout closes it.
const NEVER_EXPIRES: u32 = u32::MAX;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Answer {
    Allowed,
    Declined,
    TimedOut,
}

#[derive(Debug, thiserror::Error)]
#[error("cannot ask through crownotify: {0}")]
pub(crate) struct ConsentError(#[from] crownos_ipc::Error);

/// Puts the question on screen and waits for the answer.
pub(crate) async fn ask(
    summary: &str,
    body: &str,
    timeout: Duration,
) -> Result<Answer, ConsentError> {
    let mut client = AsyncClient::connect(SERVICE)?;
    client.subscribe::<ActionInvoked>().await?;
    client.subscribe::<NotificationClosed>().await?;
    let id = client
        .call::<send_general_notification>(
            &send_general_notification {
                app_name: APP_NAME.to_owned(),
                summary: summary.to_owned(),
                body: body.to_owned(),
                expire_timeout: NEVER_EXPIRES,
                actions: [ALLOW, "Allow", DECLINE, "Decline"]
                    .map(str::to_owned)
                    .to_vec(),
            },
            Vec::new(),
        )
        .await?;
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        if let Some(answer) = pending_answer(&mut client, id) {
            return Ok(answer);
        }
        match tokio::time::timeout_at(deadline, client.pump()).await {
            Ok(pumped) => pumped?,
            Err(_) => {
                client
                    .notify::<close_notification>(&close_notification { id }, Vec::new())
                    .await?;
                return Ok(Answer::TimedOut);
            }
        }
    }
}

fn pending_answer(client: &mut AsyncClient, id: u32) -> Option<Answer> {
    let inner = client.client_mut();
    while let Some(ActionInvoked {
        id: invoked,
        action,
    }) = inner.next_event::<ActionInvoked>()
    {
        if invoked == id {
            return Some(if action == ALLOW {
                Answer::Allowed
            } else {
                Answer::Declined
            });
        }
    }
    while let Some(NotificationClosed { id: closed, .. }) = inner.next_event::<NotificationClosed>()
    {
        if closed == id {
            return Some(Answer::Declined);
        }
    }
    None
}
