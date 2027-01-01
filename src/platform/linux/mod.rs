//! The Linux side of [`crate::platform`]. Proton games are X11 windows, so X11 covers Wayland sessions too.

mod capture;
mod desktop;
mod driver;
mod launchers;
mod pad;
mod portal;
mod process;
mod x11;

pub use capture::Capture;
pub use desktop::{
    Instance, app_file, asset, exec_argument, has_tray, install_menu_entry, notify, own_appimage, set_autostart,
    single_instance,
};
pub use driver::{Driver, Meter, card};
pub use launchers::{games_of, launcher_games, libraries, shortcuts};
pub use pad::PadReader;
pub(super) use portal::Portal;
pub use process::{
    environment_readable, exe_of, hidden, modules, outside, processes, variable, wine_prefix, wineserver_runs,
};
pub(super) use x11::window_rects;
pub use x11::{
    area, display_of, display_works, foreground, handle_of, make_click_through, may_cover, place, press, raise,
    restore_foreground, take_focus,
};

/// NVIDIA App's DLSS override is a Windows thing: nothing to read here.
pub fn driver_frame_generation(_: Option<&std::path::Path>) -> Option<bool> {
    None
}

pub type WindowHandleRaw = u32;

pub use super::APP_ID;
