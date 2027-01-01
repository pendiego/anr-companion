//! What the app tells the desktop about itself: one copy at a time, the menu entry and the autostart.
//! And what it asks: whether there is a tray, and to say something without a window.

use std::{
    collections::HashMap,
    fs, io,
    os::{
        linux::net::SocketAddrExt as _,
        unix::{
            fs::MetadataExt as _,
            net::{SocketAddr, UnixListener, UnixStream},
        },
    },
    path::{Path, PathBuf},
    sync::OnceLock,
    time::Duration,
};

use ashpd::zbus::{self, Variant};
use futures_lite::future;

use super::APP_ID;

/// Held for the life of the process: the kernel frees the name when it ends.
pub struct Instance {
    listener: Option<UnixListener>,
}

impl Instance {
    /// Whether another copy asked this one to show itself.
    pub fn asked(&self) -> bool {
        let mut asked = false;
        // Every waiting knock, so one start is one request.
        while self.listener.as_ref().is_some_and(|l| l.accept().is_ok()) {
            asked = true;
        }
        asked
    }
}

/// `None` when another instance runs; it is asked to show itself.
/// After a restart, the old instance gets a few seconds to leave first.
pub fn single_instance(restarted: bool) -> Option<Instance> {
    let user = fs::metadata("/proc/self").map_or(0, |me| me.uid());
    let Ok(name) = SocketAddr::from_abstract_name(format!("anr-companion-{user}")) else {
        return Some(Instance { listener: None });
    };
    let mut tries = if restarted { 100 } else { 0 };
    loop {
        match UnixListener::bind_addr(&name) {
            Ok(listener) => {
                let listener = listener.set_nonblocking(true).is_ok().then_some(listener);
                return Some(Instance { listener });
            }
            Err(error) if error.kind() != io::ErrorKind::AddrInUse => return Some(Instance { listener: None }),
            Err(_) if tries == 0 => {
                // Connecting is the request.
                let _ = UnixStream::connect_addr(&name);
                return None;
            }
            Err(_) => {
                tries -= 1;
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }
}

fn flatpak() -> bool {
    std::env::var_os("ANR_COMPANION_PACKAGE").is_some_and(|package| package == "flatpak")
}

/// The AppImage this program is, by what its runtime sets: the file and the folder it is mounted on. A program opened
/// from inside another AppImage inherits both, and must not take that file for its own.
pub fn own_appimage(image: Option<PathBuf>, folder: Option<PathBuf>, exe: &Path) -> Option<PathBuf> {
    let folder = fs::canonicalize(folder?).ok()?;
    image.filter(|_| exe.starts_with(folder))
}

fn appimage() -> Option<PathBuf> {
    let var = |name| std::env::var_os(name).map(PathBuf::from);
    own_appimage(var("APPIMAGE"), var("APPDIR"), &std::env::current_exe().ok()?)
}

/// The file that was started: the AppImage, not what it unpacked. Asked first thing, because an update renames the
/// file and the system would then answer with the old one.
pub fn app_file() -> io::Result<PathBuf> {
    static FILE: OnceLock<Option<PathBuf>> = OnceLock::new();
    let file = FILE.get_or_init(|| appimage().or_else(|| std::env::current_exe().ok()));
    file.clone().ok_or_else(|| io::ErrorKind::NotFound.into())
}

/// The release asset that replaces it. A Flatpak is replaced by its own tool.
pub fn asset() -> Option<&'static str> {
    if flatpak() {
        None
    } else if appimage().is_some() {
        Some("anr-companion-linux-x86_64.AppImage")
    } else {
        Some("anr-companion-linux-x86_64")
    }
}

/// One argument of an `Exec` line: quoted, with the escapes of the Desktop Entry rules.
pub fn exec_argument(argument: &str) -> String {
    let mut out = String::from("\"");
    for c in argument.chars() {
        match c {
            // Escaped once for the quotes and once for the file.
            '\\' => out.push_str(r"\\\\"),
            '"' | '`' | '$' => {
                out.push_str(r"\\");
                out.push(c);
            }
            '%' => out.push_str("%%"),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The command that starts this app.
fn launcher() -> io::Result<String> {
    Ok(if flatpak() {
        format!("flatpak run {APP_ID}")
    } else {
        exec_argument(&app_file()?.to_string_lossy())
    })
}

fn entry(command: &str) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName=ANR Companion\nExec={command}\nIcon={APP_ID}\n\
         Categories=Game;Utility;\nStartupWMClass={APP_ID}\n"
    )
}

/// Writes only what differs.
fn keep(path: &Path, content: &[u8]) -> io::Result<()> {
    if fs::read(path).is_ok_and(|now| now == content) {
        return Ok(());
    }
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    fs::write(path, content)
}

/// Puts the app in the desktop's menu; the shortcuts portal also wants the entry. The Flatpak brings its own.
pub fn install_menu_entry() {
    if flatpak() {
        return;
    }
    let data = dirs::data_dir().unwrap_or_default();
    let written = launcher().and_then(|command| {
        keep(&data.join(format!("applications/{APP_ID}.desktop")), entry(&command).as_bytes())?;
        let icon = data.join(format!("icons/hicolor/scalable/apps/{APP_ID}.svg"));
        keep(&icon, include_bytes!("../../../assets/impulso.svg"))
    });
    if let Err(error) = written {
        log::warn!("menu entry: {error}");
    }
}

pub fn set_autostart(on: bool) -> io::Result<()> {
    let path = dirs::config_dir().unwrap_or_default().join(format!("autostart/{APP_ID}.desktop"));
    if on {
        return keep(&path, entry(&format!("{} --background", launcher()?)).as_bytes());
    }
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// What the desktop answers, unless it takes too long.
fn ask<T>(question: impl Future<Output = zbus::Result<T>>) -> Option<T> {
    let answer = async { question.await.map_err(|error| log::warn!("desktop: {error}")).ok() };
    let late = async {
        async_io::Timer::after(Duration::from_secs(2)).await;
        None
    };
    async_io::block_on(future::or(answer, late))
}

/// Whether there is somewhere to show the tray icon. GNOME has nowhere without an extension.
pub fn has_tray() -> bool {
    const TRAY: &str = "org.kde.StatusNotifierWatcher";
    let shown = ask(async {
        let bus = zbus::Connection::session().await?;
        let tray = zbus::Proxy::new(&bus, TRAY, "/StatusNotifierWatcher", TRAY).await?;
        tray.get_property("IsStatusNotifierHostRegistered").await
    });
    shown.unwrap_or(false)
}

/// Says something through the desktop, for when there is no window to say it in.
pub fn notify(title: &str, text: &str) {
    const SERVICE: &str = "org.freedesktop.Notifications";
    ask(async {
        let bus = zbus::Connection::session().await?;
        let hints = HashMap::<&str, Variant>::new();
        // No notification before it to replace, no buttons, and the desktop's own time on screen.
        let what = (title, 0u32, APP_ID, title, text, [""; 0], hints, -1i32);
        bus.call_method(Some(SERVICE), "/org/freedesktop/Notifications", Some(SERVICE), "Notify", &what).await
    });
}
