//! User notifications with an optional click action (what the dropped-tunnel notice needs:
//! "srv-x disconnected – click to reconnect", one notification per server set, replaced by a newer drop, removed
//! when the tunnel is up again).
//!
//! - Linux: D-Bus `org.freedesktop.Notifications` (`Notify`, `CloseNotification`) with the `default` action (click)
//!   and an optional button; `ActionInvoked` / `NotificationClosed` are received on a listener thread (zbus blocking
//!   API, pure Rust). Works with GNOME Shell, KDE Plasma, XFCE (xfce4-notifyd), dunst, mako.
//! - macOS: `osascript` `display notification` – **no click callback** (the notification is attributed to Script
//!   Editor, a click opens it) and no replace/close. A clean Rust path with click callbacks needs
//!   `UNUserNotificationCenter` (`ObjC` delegate, bundle id) – the Tauri app layer may replace this with
//!   `tauri-plugin-notification`; the API keeps the click callback optional ([`Notifier::supports_click`]).
//!   Title and body are passed as `osascript` arguments (`on run argv`), never spliced into the script.

use std::fmt;
use std::sync::Arc;

/// Called when the user clicks the notification or its action button.
pub type ClickHandler = Arc<dyn Fn() + Send + Sync>;

/// One notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notification {
    /// Identity: a newer notification with the same tag replaces the older one (e.g. `drop-<sorted ids>`).
    pub tag: String,
    pub title: String,
    pub body: String,
    /// Label of an extra button ("Reconnect"); clicking it calls the same handler as clicking the notification.
    pub action: Option<String>,
}

#[derive(Debug)]
pub enum NotifyError {
    /// No notification service (no D-Bus session bus / no notification daemon).
    Unavailable(String),
    Failed(String),
    Unsupported,
}

impl fmt::Display for NotifyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable(m) => write!(f, "notifications are not available: {m}"),
            Self::Failed(m) => write!(f, "could not show the notification: {m}"),
            Self::Unsupported => f.write_str("notifications are not supported on this OS yet"),
        }
    }
}

impl std::error::Error for NotifyError {}

/// The notification sender of this OS. Lives for the whole app run (the Linux listener thread ends with the bus
/// connection).
pub struct Notifier {
    inner: imp::Inner,
}

impl fmt::Debug for Notifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Notifier")
            .field("supports_click", &self.supports_click())
            .finish_non_exhaustive()
    }
}

impl Notifier {
    /// `app_name`: shown by the notification daemon ("MoleCP").
    pub fn new(app_name: &str) -> Result<Self, NotifyError> {
        Ok(Self {
            inner: imp::Inner::new(app_name)?,
        })
    }

    /// Click handlers are called (false on macOS with the osascript fallback).
    pub fn supports_click(&self) -> bool {
        self.inner.supports_click()
    }

    /// Shows (or replaces, same tag) a notification.
    pub fn show(&self, notification: &Notification, on_click: Option<ClickHandler>) -> Result<(), NotifyError> {
        self.inner.show(notification, on_click)
    }

    /// Removes the notification with `tag` (outdated: the tunnel is up again). No-op where unsupported.
    pub fn close(&self, tag: &str) -> Result<(), NotifyError> {
        self.inner.close(tag)
    }

    /// Tags of the notifications currently shown (Linux; empty on macOS) – for "clear every notification that
    /// names server X".
    pub fn shown_tags(&self) -> Vec<String> {
        self.inner.shown_tags()
    }
}

/// The `actions` array of `Notify` (pure): `default` = click on the notification, plus an optional button.
pub fn dbus_actions(notification: &Notification) -> Vec<String> {
    let mut actions = vec![
        "default".to_owned(),
        notification.action.clone().unwrap_or_else(|| "Open".to_owned()),
    ];
    if let Some(label) = &notification.action {
        actions.push("action".to_owned());
        actions.push(label.clone());
    }
    actions
}

/// `osascript` arguments for the macOS fallback (pure): the texts are arguments, not script source.
pub fn osascript_args(notification: &Notification) -> Vec<String> {
    vec![
        "-e".into(),
        "on run argv".into(),
        "-e".into(),
        "display notification (item 2 of argv) with title (item 1 of argv)".into(),
        "-e".into(),
        "end run".into(),
        notification.title.clone(),
        notification.body.clone(),
    ]
}

#[cfg(target_os = "linux")]
mod imp {
    use super::{ClickHandler, Notification, NotifyError, dbus_actions};
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex, PoisonError};
    use zbus::blocking::{Connection, MessageIterator, Proxy};
    use zbus::zvariant::Value;

    const SERVICE: &str = "org.freedesktop.Notifications";
    const PATH: &str = "/org/freedesktop/Notifications";

    struct Shown {
        id: u32,
        on_click: Option<ClickHandler>,
    }

    type State = Arc<Mutex<HashMap<String, Shown>>>;

    pub struct Inner {
        connection: Connection,
        app_name: String,
        state: State,
    }

    fn unavailable(e: &zbus::Error) -> NotifyError {
        NotifyError::Unavailable(e.to_string())
    }

    impl Inner {
        pub fn new(app_name: &str) -> Result<Self, NotifyError> {
            let connection = Connection::session().map_err(|e| unavailable(&e))?;
            let state: State = Arc::default();
            let rule = zbus::MatchRule::builder()
                .msg_type(zbus::message::Type::Signal)
                .interface(SERVICE)
                .and_then(|b| b.path(PATH))
                .map_err(|e| unavailable(&e))?
                .build();
            let messages = MessageIterator::for_match_rule(rule, &connection, Some(64)).map_err(|e| unavailable(&e))?;
            let listener_state = Arc::clone(&state);
            std::thread::Builder::new()
                .name("molecp-notifications".into())
                .spawn(move || listen(messages, &listener_state))
                .map_err(|e| NotifyError::Unavailable(e.to_string()))?;
            Ok(Self {
                connection,
                app_name: app_name.to_owned(),
                state,
            })
        }

        fn proxy(&self) -> Result<Proxy<'_>, NotifyError> {
            Proxy::new(&self.connection, SERVICE, PATH, SERVICE).map_err(|e| unavailable(&e))
        }

        #[allow(clippy::unused_self)] // same signature as the macOS implementation
        pub fn supports_click(&self) -> bool {
            true
        }

        pub fn show(&self, n: &Notification, on_click: Option<ClickHandler>) -> Result<(), NotifyError> {
            let replaces = self
                .state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get(&n.tag)
                .map_or(0, |s| s.id);
            let actions = dbus_actions(n);
            let actions: Vec<&str> = actions.iter().map(String::as_str).collect();
            let mut hints: HashMap<&str, Value<'_>> = HashMap::new();
            hints.insert("desktop-entry", Value::from("molecp"));
            hints.insert("urgency", Value::U8(1));
            let id: u32 = self
                .proxy()?
                .call(
                    "Notify",
                    &(
                        self.app_name.as_str(),
                        replaces,
                        "network-error",
                        n.title.as_str(),
                        n.body.as_str(),
                        actions,
                        hints,
                        -1i32,
                    ),
                )
                .map_err(|e| NotifyError::Failed(e.to_string()))?;
            self.state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(n.tag.clone(), Shown { id, on_click });
            Ok(())
        }

        pub fn close(&self, tag: &str) -> Result<(), NotifyError> {
            let shown = self.state.lock().unwrap_or_else(PoisonError::into_inner).remove(tag);
            if let Some(shown) = shown {
                let () = self
                    .proxy()?
                    .call("CloseNotification", &(shown.id,))
                    .map_err(|e| NotifyError::Failed(e.to_string()))?;
            }
            Ok(())
        }

        pub fn shown_tags(&self) -> Vec<String> {
            self.state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .keys()
                .cloned()
                .collect()
        }
    }

    /// Receives `ActionInvoked(id, key)` and `NotificationClosed(id, reason)`; handlers run outside the lock.
    fn listen(messages: MessageIterator, state: &State) {
        for message in messages.flatten() {
            let header = message.header();
            let Some(member) = header.member() else { continue };
            match member.as_str() {
                "ActionInvoked" => {
                    let Ok((id, _key)) = message.body().deserialize::<(u32, String)>() else {
                        continue;
                    };
                    let handler = state
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .values()
                        .find(|s| s.id == id)
                        .and_then(|s| s.on_click.clone());
                    if let Some(handler) = handler {
                        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| handler()));
                    }
                }
                "NotificationClosed" => {
                    let Ok((id, _reason)) = message.body().deserialize::<(u32, u32)>() else {
                        continue;
                    };
                    state
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .retain(|_, s| s.id != id);
                }
                _ => {}
            }
        }
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use super::{ClickHandler, Notification, NotifyError, osascript_args};
    use std::process::{Command, Stdio};

    pub struct Inner;

    #[allow(clippy::unused_self, clippy::unnecessary_wraps)] // same signatures as the Linux implementation
    impl Inner {
        pub fn new(_app_name: &str) -> Result<Self, NotifyError> {
            Ok(Self)
        }

        pub fn supports_click(&self) -> bool {
            false
        }

        pub fn show(&self, n: &Notification, _on_click: Option<ClickHandler>) -> Result<(), NotifyError> {
            let mut child = Command::new("/usr/bin/osascript")
                .args(osascript_args(n))
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| NotifyError::Failed(e.to_string()))?;
            // osascript returns quickly; reap it off the caller's thread
            std::thread::spawn(move || child.wait());
            Ok(())
        }

        pub fn close(&self, _tag: &str) -> Result<(), NotifyError> {
            Ok(())
        }

        pub fn shown_tags(&self) -> Vec<String> {
            Vec::new()
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod imp {
    use super::{ClickHandler, Notification, NotifyError};

    pub struct Inner;

    #[allow(clippy::unused_self, clippy::unnecessary_wraps)] // same signatures as the Linux implementation
    impl Inner {
        pub fn new(_app_name: &str) -> Result<Self, NotifyError> {
            Err(NotifyError::Unsupported)
        }
        pub fn supports_click(&self) -> bool {
            false
        }
        pub fn show(&self, _n: &Notification, _on_click: Option<ClickHandler>) -> Result<(), NotifyError> {
            Err(NotifyError::Unsupported)
        }
        pub fn close(&self, _tag: &str) -> Result<(), NotifyError> {
            Ok(())
        }
        pub fn shown_tags(&self) -> Vec<String> {
            Vec::new()
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn note(action: Option<&str>) -> Notification {
        Notification {
            tag: "drop-a".into(),
            title: "a \"quoted\" disconnected".into(),
            body: "end\" & do shell script \"x".into(),
            action: action.map(str::to_owned),
        }
    }

    #[test]
    fn actions() {
        assert_eq!(dbus_actions(&note(None)), vec!["default", "Open"]);
        assert_eq!(
            dbus_actions(&note(Some("Reconnect"))),
            vec!["default", "Reconnect", "action", "Reconnect"]
        );
    }

    #[test]
    fn osascript_keeps_texts_out_of_the_script() {
        let args = osascript_args(&note(None));
        let script: Vec<&String> = args.iter().skip(1).step_by(2).take(3).collect();
        assert!(script.iter().all(|s| !s.contains("quoted") && !s.contains("shell")));
        assert_eq!(args[6], "a \"quoted\" disconnected");
        assert_eq!(args[7], "end\" & do shell script \"x");
    }
}
