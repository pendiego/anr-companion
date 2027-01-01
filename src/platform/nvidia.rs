//! NVIDIA's sensors through NVML, and its driver settings through NVAPI. The declarations follow `nvml.h` and
//! `nvapi.h` (NVIDIA/nvapi).

use std::{
    mem::{transmute_copy, zeroed},
    os::windows::ffi::OsStrExt,
    path::Path,
    ptr::null_mut,
};

use windows::core::{PCSTR, s, w};

use super::{
    driver::{Library, function, library},
    nvml::{Handle, Sensors},
};
use crate::gpu::Load;

fn sensors() -> Option<Sensors> {
    let nvml = library(w!("nvml.dll"))?;
    // SAFETY: the names are NUL-terminated, and nothing here frees the library.
    Sensors::open(|name| unsafe { function(nvml, PCSTR(name.as_ptr().cast())) })
}

/// `NvAPI_UnicodeString`
type Text = [u16; 2048];

/// `NVDRS_APPLICATION_V1`
#[repr(C)]
struct Application {
    version: u32,
    is_predefined: u32,
    names: [Text; 3],
}

/// `NVDRS_SETTING_V1`
#[repr(C)]
struct Setting {
    version: u32,
    name: Text,
    id: u32,
    kind: u32,
    location: u32,
    is_current_predefined: u32,
    is_predefined_valid: u32,
    predefined: [u32; 1025],
    current: [u32; 1025],
}

/// `MAKE_NVAPI_VERSION`, for the first version of `T`.
const fn version<T>() -> u32 {
    size_of::<T>() as u32 | 1 << 16
}

const _: () = assert!(version::<Application>() == 0x13008 && version::<Setting>() == 0x13020);

/// Driver settings, by game.
struct Settings {
    create: unsafe extern "C" fn(*mut Handle) -> i32,
    destroy: unsafe extern "C" fn(Handle) -> i32,
    load: unsafe extern "C" fn(Handle) -> i32,
    find: unsafe extern "C" fn(Handle, *const Text, *mut Handle, *mut Application) -> i32,
    base: unsafe extern "C" fn(Handle, *mut Handle) -> i32,
    get: unsafe extern "C" fn(Handle, Handle, u32, *mut Setting) -> i32,
}

/// The driver's own frame generation. NVIDIA's header has no name for it; NVIDIA Profile Inspector does.
const SMOOTH_MOTION: u32 = 0xB0D3_84C0;

/// The frame generation settings of NVIDIA App's DLSS override, as `NvApiDriverSettings.h` names them:
/// `NGX_DLSS_FG_OVERRIDE`, `NGX_DLSSG_MODE` and `NGX_DLSSG_MULTI_FRAME_COUNT`.
const FG_OVERRIDE: u32 = 0x10E4_1E03;
const FG_MODE: u32 = 0x1030_8298;
const FG_COUNT: u32 = 0x104D_6667;
/// `NGX_DLSSG_MODE_OFF`. Zero leaves it to the game.
const FG_MODE_OFF: u32 = 1;

/// Whether the driver changes a game's DLSS Frame Generation. `None` when its settings cannot be read. Only reads.
pub fn driver_frame_generation(exe: Option<&Path>) -> Option<bool> {
    let [latest, mode, count] = Settings::open()?.values(exe, [FG_OVERRIDE, FG_MODE, FG_COUNT])?;
    let mode = mode.unwrap_or(0);
    Some(mode != FG_MODE_OFF && (latest == Some(1) || mode > FG_MODE_OFF || count.is_some_and(|count| count > 0)))
}

impl Settings {
    fn open() -> Option<Settings> {
        // SAFETY: the signatures are the ones of `nvapi.h`, and the numbers the ones of `nvapi_interface.h`.
        unsafe {
            let nvapi = library(w!("nvapi64.dll"))?;
            let query: unsafe extern "C" fn(u32) -> Handle = function(nvapi, s!("nvapi_QueryInterface"))?;
            unsafe fn method<F: Copy>(query: unsafe extern "C" fn(u32) -> Handle, id: u32) -> Option<F> {
                // SAFETY: the caller pairs each number with its signature.
                unsafe {
                    let method = query(id);
                    (!method.is_null()).then(|| transmute_copy(&method))
                }
            }
            let initialize: unsafe extern "C" fn() -> i32 = method(query, 0x0150_E828)?;
            if initialize() != 0 {
                return None;
            }
            Some(Settings {
                create: method(query, 0x0694_D52E)?,
                destroy: method(query, 0xDAD9_CFF8)?,
                load: method(query, 0x375D_BD6B)?,
                find: method(query, 0xEEE5_66B2)?,
                base: method(query, 0xDA84_66A0)?,
                get: method(query, 0x73BF_8338)?,
            })
        }
    }

    /// The values a game gets for `ids`, its own or the ones for all games: `None` for what nobody ever set. `None`
    /// as a whole when the settings do not load.
    fn values<const N: usize>(&self, exe: Option<&Path>, ids: [u32; N]) -> Option<[Option<u32>; N]> {
        // SAFETY: as in `open`; the structures are plain numbers, for which zero is fine.
        unsafe {
            let mut session = null_mut();
            if (self.create)(&mut session) != 0 {
                return None;
            }
            // A new session each time: it holds a copy of the settings.
            let values = ((self.load)(session) == 0)
                .then(|| self.profile(session, exe))
                .flatten()
                .map(|profile| ids.map(|id| self.read(session, profile, id)));
            (self.destroy)(session);
            values
        }
    }

    /// The game's profile, or the one for all games.
    ///
    /// # Safety
    /// The session must be a live one.
    unsafe fn profile(&self, session: Handle, exe: Option<&Path>) -> Option<Handle> {
        // SAFETY: as in `values`.
        unsafe {
            let mut profile = null_mut();
            let known = exe.is_some_and(|exe| {
                let mut path: Text = [0; 2048];
                // The driver wants `c:/Folder/App.exe`. The last character stays zero.
                for (to, from) in path[..2047].iter_mut().zip(exe.as_os_str().encode_wide()) {
                    *to = if from == u16::from(b'\\') { u16::from(b'/') } else { from };
                }
                let mut application = Box::new(Application { version: version::<Application>(), ..zeroed() });
                (self.find)(session, &path, &mut profile, &mut *application) == 0
            });
            if !known && (self.base)(session, &mut profile) != 0 {
                return None;
            }
            Some(profile)
        }
    }

    /// # Safety
    /// The session must be a live one, and the profile one of its own.
    unsafe fn read(&self, session: Handle, profile: Handle, id: u32) -> Option<u32> {
        // SAFETY: as in `values`.
        unsafe {
            let mut setting = Box::new(Setting { version: version::<Setting>(), ..zeroed() });
            ((self.get)(session, profile, id, &mut *setting) == 0).then_some(setting.current[0])
        }
    }
}

pub(super) struct Nvidia {
    sensors: Option<Sensors>,
    settings: Option<Settings>,
}

impl Nvidia {
    pub fn open() -> Option<Nvidia> {
        let (sensors, settings) = (sensors(), Settings::open());
        (sensors.is_some() || settings.is_some()).then_some(Nvidia { sensors, settings })
    }
}

impl Library for Nvidia {
    fn load(&mut self) -> Load {
        self.sensors.as_ref().map(Sensors::load).unwrap_or_default()
    }

    fn clashes(&mut self, exe: Option<&Path>) -> Vec<&'static str> {
        let on = self.settings.as_ref().is_some_and(|s| s.values(exe, [SMOOTH_MOTION]) == Some([Some(1)]));
        on.then_some("Smooth Motion").into_iter().collect()
    }
}
