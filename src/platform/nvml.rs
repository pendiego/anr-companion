//! NVIDIA's sensors through NVML, which both systems' drivers install. The declarations follow `nvml.h`.

use std::{
    ffi::{CStr, c_void},
    mem::transmute_copy,
    ptr::null_mut,
};

use crate::gpu::Load;

pub(super) type Handle = *mut c_void;

/// `nvmlUtilization_t`, in percent.
#[repr(C)]
#[derive(Default)]
struct Utilization {
    gpu: u32,
    memory: u32,
}

pub(super) struct Sensors {
    card: Handle,
    utilization: unsafe extern "C" fn(Handle, *mut Utilization) -> i32,
    temperature: unsafe extern "C" fn(Handle, i32, *mut u32) -> i32,
    power: unsafe extern "C" fn(Handle, *mut u32) -> i32,
}

/// # Safety
/// `F` must be a function pointer with the signature the library gives to `name`.
unsafe fn function<F: Copy>(symbol: &impl Fn(&CStr) -> Option<*const c_void>, name: &CStr) -> Option<F> {
    // SAFETY: promised by the caller.
    symbol(name).filter(|f| !f.is_null()).map(|f| unsafe { transmute_copy(&f) })
}

impl Sensors {
    /// `symbol` looks a function up in the system's NVML, which must stay loaded.
    pub fn open(symbol: impl Fn(&CStr) -> Option<*const c_void>) -> Option<Sensors> {
        // SAFETY: the signatures are the ones of `nvml.h`.
        unsafe {
            let init: unsafe extern "C" fn() -> i32 = function(&symbol, c"nvmlInit_v2")?;
            let by_index: unsafe extern "C" fn(u32, *mut Handle) -> i32 =
                function(&symbol, c"nvmlDeviceGetHandleByIndex_v2")?;
            let mut card = null_mut();
            // ponytail: the first card; compare `nvmlDeviceGetPciInfo_v3` with `Card::device` if two are ever common.
            if init() != 0 || by_index(0, &mut card) != 0 {
                return None;
            }
            Some(Sensors {
                card,
                utilization: function(&symbol, c"nvmlDeviceGetUtilizationRates")?,
                temperature: function(&symbol, c"nvmlDeviceGetTemperature")?,
                power: function(&symbol, c"nvmlDeviceGetPowerUsage")?,
            })
        }
    }

    pub fn load(&self) -> Load {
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
