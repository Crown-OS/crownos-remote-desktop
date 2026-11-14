//! The user's screen lock, as logind's locked hint for their graphical session: crownpositor
//! sets the hint while its lock screen is up. A guest is never let in on a locked screen, and a
//! lock ends the session that runs.

use futures_util::StreamExt;
use zbus::Connection;
use zbus::zvariant::OwnedObjectPath;

#[zbus::proxy(
    interface = "org.freedesktop.login1.User",
    default_service = "org.freedesktop.login1",
    default_path = "/org/freedesktop/login1/user/self"
)]
trait User {
    /// The user's graphical session.
    #[zbus(property)]
    fn display(&self) -> zbus::Result<(String, OwnedObjectPath)>;
}

#[zbus::proxy(
    interface = "org.freedesktop.login1.Session",
    default_service = "org.freedesktop.login1"
)]
trait Session {
    #[zbus(property)]
    fn locked_hint(&self) -> zbus::Result<bool>;
}

#[derive(Debug)]
pub(crate) struct ScreenLock {
    session: SessionProxy<'static>,
}

impl ScreenLock {
    /// `None` when the user has no graphical session that logind knows.
    pub(crate) async fn watch() -> zbus::Result<Option<Self>> {
        let bus = Connection::system().await?;
        let (_, path) = UserProxy::new(&bus).await?.display().await?;
        if path.as_str() == "/" {
            return Ok(None);
        }
        let session = SessionProxy::builder(&bus).path(path)?.build().await?;
        Ok(Some(Self { session }))
    }

    /// A hint that cannot be read counts as locked, so no guest gets in by an error.
    pub(crate) async fn is_locked(&self) -> bool {
        self.session.locked_hint().await.unwrap_or(true)
    }

    /// Resolves once the screen is locked.
    pub(crate) async fn locked(&self) {
        let mut changes = self.session.receive_locked_hint_changed().await;
        while !self.is_locked().await {
            if changes.next().await.is_none() {
                return;
            }
        }
    }
}
