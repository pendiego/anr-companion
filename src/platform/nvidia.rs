//! NVIDIA's sensors through NVML, and its driver settings through NVAPI. The declarations follow `nvml.h` and
//! `nvapi.h` (NVIDIA/nvapi).

use std::{
    ffi::c_void,
    mem::{transmute_copy, zeroed},
    os::windows::ffi::OsStrExt,
    path::Path,
    ptr::null_mut,
};

use windows::core::{s, w};

use super::driver::{Library, function, library};
use crate::gpu::Load;

type Handle = *mut c_void;

/// `nvmlUtilization_t`, in percent.
#[repr(C)]
#[derive(Default)]
struct Utilization {
    gpu: u32,
    memory: u32,
}

struct Sensors {
    card: Handle,
    utilization: unsafe extern "C" fn(Handle, *mut Utilization) -> i32,
    temperature: unsafe extern "C" fn(Handle, i32, *mut u32) -> i32,
    power: unsafe extern "C" fn(Handle, *mut u32) -> i32,
}

impl Sensors {
    fn open() -> Option<Sensors> {
        // SAFETY: the signatures are the ones of `nvml.h`.
        unsafe {
            let nvml = library(w!("nvml.dll"))?;
            let init: unsafe extern "C" fn() -> i32 = function(nvml, s!("nvmlInit_v2"))?;
            let by_index: unsafe extern "C" fn(u32, *mut Handle) -> i32 =
                function(nvml, s!("nvmlDeviceGetHandleByIndex_v2"))?;
            let mut card = null_mut();
            // ponytail: the first card; compare `nvmlDeviceGetPciInfo_v3` with `Card::device` if two are ever common.
            if init() != 0 || by_index(0, &mut card) != 0 {
                return None;
            }
            Some(Sensors {
                card,
                utilization: function(nvml, s!("nvmlDeviceGetUtilizationRates"))?,
                temperature: function(nvml, s!("nvmlDeviceGetTemperature"))?,
                power: function(nvml, s!("nvmlDeviceGetPowerUsage"))?,
            })
        }
    }

    fn load(&self) -> Load {
        let (mut busy, mut celsius, mut milliwatts) = (Utilization::default(), 0, 0);
        // SAFETY: as in `open`. The sensor 0 is the chip.
        let (busy_ok, celsius_ok, watts_ok) = unsafe {
            (
                (self.utilization)(self.card, &mut busy) == 0,
                (self.temperature)(self.card, 0, &mut celsius) == 0,
                (self.power)(self.card, &mut milliwatts) == 0,
            )
        };
        Load {
            percent: busy_ok.then_some(busy.gpu as i32),
            // A card that just woke up says 0.
            celsius: (celsius_ok && celsius > 0).then_some(celsius as i32),
            // Most laptops do not tell.
            watts: (watts_ok && milliwatts > 0).then_some(((milliwatts + 500) / 1000) as i32),
        }
    }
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

    /// The value a game gets, its own or the one for all games. `None` when nobody ever set it.
    fn get(&self, exe: Option<&Path>, id: u32) -> Option<u32> {
        // SAFETY: as in `open`; the structures are plain numbers, for which zero is fine.
        unsafe {
            let mut session = null_mut();
            if (self.create)(&mut session) != 0 {
                return None;
            }
            // A new session each time: it holds a copy of the settings.
            let value = ((self.load)(session) == 0).then(|| self.read(session, exe, id)).flatten();
            (self.destroy)(session);
            value
        }
    }

    /// # Safety
    /// The session must be a live one.
    unsafe fn read(&self, session: Handle, exe: Option<&Path>, id: u32) -> Option<u32> {
        // SAFETY: as in `get`.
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
        let (sensors, settings) = (Sensors::open(), Settings::open());
        (sensors.is_some() || settings.is_some()).then_some(Nvidia { sensors, settings })
    }
}

impl Library for Nvidia {
    fn load(&mut self) -> Load {
        self.sensors.as_ref().map(Sensors::load).unwrap_or_default()
    }

    fn clashes(&mut self, exe: Option<&Path>) -> Vec<&'static str> {
        let on = self.settings.as_ref().is_some_and(|s| s.get(exe, SMOOTH_MOTION) == Some(1));
        on.then_some("Smooth Motion").into_iter().collect()
    }
}
