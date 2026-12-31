//! The Linux side of [`crate::platform`]. Proton games are X11 windows, so X11 covers Wayland sessions too.

mod capture;
mod desktop;
mod driver;
mod portal;
mod process;
mod x11;

pub use capture::Capture;
pub use desktop::{Instance, app_file, asset, exec_argument, install_menu_entry, set_autostart, single_instance};
pub use driver::{Driver, Meter, card};
pub(super) use portal::Portal;
pub use process::{environment_readable, exe_of, modules, variable, wineserver_runs};
pub use x11::{area, display_of, foreground, make_click_through, restore_foreground, take_focus};

pub type WindowHandleRaw = u32;

pub use super::APP_ID;
