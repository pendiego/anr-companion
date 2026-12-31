//! Intel's sensors and driver settings, through the Intel Graphics Control Library. The declarations follow
//! `igcl_api.h` (intel/drivers.gpu.control-library).

use std::{
    ffi::{CString, c_char, c_void},
    path::Path,
    ptr::{null, null_mut},
};

use windows::{
    Win32::{
        Foundation::LUID,
        System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW},
    },
    core::{HSTRING, s, w},
};

use super::driver::{Library, function, library};
use crate::gpu::Load;

type Handle = *mut c_void;

/// `ctl_init_args_t`
#[repr(C)]
struct InitArgs {
    size: u32,
    version: u8,
    app_version: u32,
    flags: u32,
    supported_version: u32,
    app: [u8; 16],
}

/// `ctl_device_adapter_properties_t`
#[repr(C)]
struct Properties {
    size: u32,
    version: u8,
    id: *mut LUID,
    id_size: u32,
    _type_and_driver: [u8; 44],
    vendor: u32,
    device: u32,
    _rest: [u8; 248],
}

/// `ctl_oc_telemetry_item_t`
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Item {
    supported: u8,
    units: i32,
    kind: i32,
    value: f64,
}

impl Item {
    fn get(&self) -> Option<f64> {
        // `CTL_DATA_TYPE_DOUBLE`
        (self.supported != 0 && self.kind == 9).then_some(self.value)
    }
}

/// `ctl_power_telemetry_t`: seconds, joules, and seconds of work, all counted since the start.
#[repr(C)]
#[derive(Clone, Copy)]
struct Telemetry {
    size: u32,
    version: u8,
    time: Item,
    chip_energy: Item,
    _voltage_and_clock: [Item; 2],
    temperature: Item,
    activity: Item,
    render_activity: Item,
    _media_activity: Item,
    _limits: [u8; 8],
    _memory: [Item; 7],
    _memory_limits: [u8; 8],
    card_energy: Item,
    _rest: [u64; 77],
}

/// `ctl_3d_feature_getset_t`
#[repr(C)]
struct Feature {
    size: u32,
    version: u8,
    feature: i32,
    app: *const c_char,
    app_length: i8,
    set: u8,
    kind: i32,
    /// `ctl_property_int_t`: whether it is on, then the number.
    on: u8,
    number: i32,
    custom_size: i32,
    custom: *mut c_void,
}

const _: () = assert!(
    size_of::<InitArgs>() == 36
        && size_of::<Properties>() == 320
        && size_of::<Telemetry>() == 1024
        && size_of::<Feature>() == 56
);

pub(super) struct Intel {
    card: Handle,
    telemetry: unsafe extern "C" fn(Handle, *mut Telemetry) -> i32,
    feature: unsafe extern "C" fn(Handle, *mut Feature) -> i32,
    before: Option<Telemetry>,
}

/// Two Intel cards with a driver each may bring two versions of the library that crash together: Intel's own
/// PresentMon looks at the versions before it starts one.
// ponytail: different folders count as different versions; compare the files if this hides sensors that would work.
fn mixed_drivers() -> bool {
    let mut paths = (0..32).filter_map(|i| {
        let key = HSTRING::from(format!(
            r"SYSTEM\CurrentControlSet\Control\Class\{{4d36e968-e325-11ce-bfc1-08002be10318}}\{i:04}"
        ));
        let mut path = [0_u16; 512];
        let mut size = size_of_val(&path) as u32;
        // SAFETY: the buffer has the size given.
        let result = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                &key,
                w!("ControlApiPath"),
                RRF_RT_REG_SZ,
                None,
                Some(path.as_mut_ptr().cast()),
                Some(&mut size),
            )
        };
        result.is_ok().then_some(path)
    });
    let first = paths.next();
    paths.any(|path| Some(path) != first)
}

impl Intel {
    /// The card with this PCI device number.
    pub fn open(device: u32) -> Option<Intel> {
        if mixed_drivers() {
            return None;
        }
        // SAFETY: the signatures are the ones of `igcl_api.h`.
        unsafe {
            let igcl = library(w!("ControlLib.dll"))?;
            let init: unsafe extern "C" fn(*mut InitArgs, *mut Handle) -> i32 = function(igcl, s!("ctlInit"))?;
            let enumerate: unsafe extern "C" fn(Handle, *mut u32, *mut Handle) -> i32 =
                function(igcl, s!("ctlEnumerateDevices"))?;
            let properties: unsafe extern "C" fn(Handle, *mut Properties) -> i32 =
                function(igcl, s!("ctlGetDeviceProperties"))?;

            let mut args = InitArgs {
                size: size_of::<InitArgs>() as u32,
                version: 0,
                app_version: 1 << 16 | 1,
                flags: 1, // CTL_INIT_FLAG_USE_LEVEL_ZERO: no sensors without it
                supported_version: 0,
                app: [0; 16],
            };
            let (mut api, mut count) = (null_mut(), 0);
            if init(&mut args, &mut api) != 0 || enumerate(api, &mut count, null_mut()) != 0 {
                return None;
            }
            let mut cards = vec![null_mut(); count as usize];
            if enumerate(api, &mut count, cards.as_mut_ptr()) != 0 {
                return None;
            }
            let card = cards.into_iter().find(|card| {
                let mut id = LUID::default();
                let mut about = Properties {
                    size: size_of::<Properties>() as u32,
                    version: 0,
                    id: &mut id,
                    id_size: size_of::<LUID>() as u32,
                    _type_and_driver: [0; 44],
                    vendor: 0,
                    device: 0,
                    _rest: [0; 248],
                };
                properties(*card, &mut about) == 0 && about.vendor == crate::gpu::INTEL && about.device == device
            })?;
            Some(Intel {
                card,
                telemetry: function(igcl, s!("ctlPowerTelemetryGet"))?,
                feature: function(igcl, s!("ctlGetSet3DFeature"))?,
                before: None,
            })
        }
    }

    /// Whether the driver holds the frame rate back, in one game or, without a name, in all of them.
    fn limits_frames(&self, app: Option<&CString>) -> Option<bool> {
        let mut feature = Feature {
            size: size_of::<Feature>() as u32,
            version: 0,
            feature: 2, // CTL_3D_FEATURE_FRAME_LIMIT
            app: app.map_or(null(), |app| app.as_ptr()),
            app_length: app.map_or(0, |app| app.count_bytes() as i8),
            set: 0,
            kind: 2, // CTL_PROPERTY_VALUE_TYPE_INT32
            on: 0,
            number: 0,
            custom_size: 0,
            custom: null_mut(),
        };
        // SAFETY: as in `open`; it only reads, and `app` outlives the call.
        let result = unsafe { (self.feature)(self.card, &mut feature) };
        (result == 0).then_some(feature.on != 0)
    }
}

impl Library for Intel {
    fn load(&mut self) -> Load {
        let mut now = Telemetry {
            size: size_of::<Telemetry>() as u32,
            version: 1,
            time: Item::default(),
            chip_energy: Item::default(),
            _voltage_and_clock: Default::default(),
            temperature: Item::default(),
            activity: Item::default(),
            render_activity: Item::default(),
            _media_activity: Item::default(),
            _limits: [0; 8],
            _memory: Default::default(),
            _memory_limits: [0; 8],
            card_energy: Item::default(),
            _rest: [0; 77],
        };
        // SAFETY: as in `open`.
        if unsafe { (self.telemetry)(self.card, &mut now) } != 0 {
            self.before = None;
            return Load::default();
        }
        let before = self.before.replace(now);
        // How much a counter grew in each second since the last look.
        let rate = |counter: fn(&Telemetry) -> &Item| {
            let before = before.as_ref()?;
            let seconds = now.time.get()? - before.time.get()?;
            let grown = counter(&now).get()? - counter(before).get()?;
            // After a pause the average would be old news.
            (seconds > 0. && seconds < 5. && grown >= 0.).then(|| grown / seconds)
        };
        let watts = |counter| rate(counter).map(|w| w.round() as i32).filter(|w| *w > 0);
        Load {
            percent: rate(|t| &t.activity)
                .or_else(|| rate(|t| &t.render_activity))
                .map(|busy| (busy * 100.).round().min(100.) as i32),
            celsius: now.temperature.get().map(|t| t.round() as i32).filter(|t| *t > 0),
            // The whole card, or else the chip alone.
            watts: watts(|t| &t.card_energy).or_else(|| watts(|t| &t.chip_energy)),
        }
    }

    /// Intel wants no other limiter while XeLL paces the frames, and OptiScaler turns XeLL on for every Intel card.
    fn clashes(&mut self, exe: Option<&Path>) -> Vec<&'static str> {
        let app = exe
            .and_then(|exe| CString::new(exe.file_name()?.to_str()?).ok())
            .filter(|app| app.count_bytes() <= i8::MAX as usize);
        let own = app.and_then(|app| self.limits_frames(Some(&app)));
        own.or_else(|| self.limits_frames(None)).unwrap_or(false).then_some("FPS Limiter").into_iter().collect()
    }
}
