//! Under Wayland an X11 grab does not see keys pressed over a native window, so the menu key is also asked from the
//! desktop, through the GlobalShortcuts portal. Any failure leaves the X11 grab, which works over games.

use std::{
    pin::pin,
    sync::mpsc::{Receiver, Sender, channel},
    time::Duration,
};

use ashpd::{
    AppID,
    desktop::global_shortcuts::{GlobalShortcuts, NewShortcut},
};
use futures_lite::{StreamExt as _, future};
use rust_i18n::t;

use super::APP_ID;

pub struct Portal {
    chords: Sender<String>,
}

impl Portal {
    /// `None` outside Wayland, where the X11 grab hears every key.
    pub fn start(pressed: impl Fn() + Send + 'static) -> Option<Portal> {
        std::env::var_os("WAYLAND_DISPLAY").filter(|display| !display.is_empty())?;
        let (chords, asked) = channel();
        std::thread::spawn(move || {
            if let Err(error) = async_io::block_on(listen(&asked, &pressed)) {
                log::warn!("global shortcuts portal: {error}");
            }
        });
        Some(Portal { chords })
    }

    /// The chord that opens the menu, like `Ctrl+F11`.
    pub fn bind(&self, chord: &str) {
        let _ = self.chords.send(chord.to_owned());
    }
}

/// `CTRL+F11`: modifiers in capitals, the key by its X11 name.
fn trigger(chord: &str) -> String {
    let (modifiers, key) = chord.rsplit_once('+').map_or(("", chord), |(m, k)| (m, k));
    let key = match key {
        "PageUp" => "Page_Up".into(),
        "PageDown" => "Page_Down".into(),
        "Enter" => "Return".into(),
        "Backspace" => "BackSpace".into(),
        "PrintScreen" => "Print".into(),
        "ScrollLock" => "Scroll_Lock".into(),
        "Space" => "space".into(),
        letter if letter.len() == 1 => letter.to_ascii_lowercase(),
        other => other.to_owned(),
    };
    if modifiers.is_empty() { key } else { format!("{}+{key}", modifiers.to_ascii_uppercase()) }
}

async fn listen(chords: &Receiver<String>, pressed: &impl Fn()) -> ashpd::Result<()> {
    let Ok(mut chord) = chords.recv() else { return Ok(()) };
    // An older portal has nothing to register with, and may still take the shortcut.
    if let Err(error) = ashpd::register_host_app(AppID::try_from(APP_ID.to_owned())?).await {
        log::warn!("global shortcuts: could not register with the portal: {error}");
    }
    let portal = GlobalShortcuts::new().await?;
    let mut activated = pin!(portal.receive_activated().await?);
    loop {
        // A new chord is a new id, so the desktop asks about it instead of keeping the old key.
        let id = format!("open-menu-{}", chord.to_ascii_lowercase());
        let session = portal.create_session(Default::default()).await?;
        let shortcut = NewShortcut::new(&id, t!("action.open_menu")).preferred_trigger(trigger(&chord).as_str());
        portal.bind_shortcuts(&session, &[shortcut], None, Default::default()).await?.response()?;
        loop {
            let signal = future::or(async { activated.next().await.map(Some) }, async {
                async_io::Timer::after(Duration::from_millis(500)).await;
                Some(None)
            });
            let Some(signal) = signal.await else { return Ok(()) };
            if signal.is_some_and(|signal| signal.shortcut_id() == id) {
                pressed();
            }
            if let Some(new) = chords.try_iter().last().filter(|new| *new != chord) {
                chord = new;
                break;
            }
        }
        session.close().await?;
    }
}
