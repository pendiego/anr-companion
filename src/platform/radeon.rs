//! AMD's sensors and driver settings, through ADLX.
//!
//! ADLX hands out C++ objects. Only a few of their methods matter here, so each one is called by its place in the
//! interface, counted in the C declarations of `SDK/Include` (GPUOpen-LibrariesAndSDKs/ADLX).

use std::{
    ffi::c_void,
    mem::{ManuallyDrop, transmute_copy},
    path::Path,
    ptr::NonNull,
};

use windows::core::{PCWSTR, s, w};

use super::driver::{Library, function, library};
use crate::gpu::Load;

type Pointer = Option<NonNull<c_void>>;

/// `ADLX_SUCCEEDED`: OK, already enabled or already initialized.
fn succeeded(result: i32) -> bool {
    (0..=2).contains(&result)
}

/// One reference to an ADLX object.
struct Object(NonNull<c_void>);

impl Object {
    /// # Safety
    /// Method number `slot` of this interface must have the signature `F`.
    unsafe fn method<F: Copy>(&self, slot: usize) -> F {
        // SAFETY: an object starts with the pointer to its table of methods.
        unsafe {
            let table = *self.0.as_ptr().cast::<*const *const c_void>();
            transmute_copy(&*table.add(slot))
        }
    }

    /// # Safety
    /// Method number `slot` must take a pointer to a `T` and nothing else.
    unsafe fn get<T: Default>(&self, slot: usize) -> Option<T> {
        let mut value = T::default();
        // SAFETY: promised by the caller.
        let result = unsafe {
            self.method::<unsafe extern "system" fn(NonNull<c_void>, *mut T) -> i32>(slot)(self.0, &mut value)
        };
        succeeded(result).then_some(value)
    }

    /// # Safety
    /// Method number `slot` must take an `A` and a pointer to the object it returns.
    unsafe fn object<A>(&self, slot: usize, argument: A) -> Option<Object> {
        let mut object = Pointer::None;
        // SAFETY: promised by the caller. Whoever receives an object owns one reference to it.
        let result = unsafe {
            self.method::<unsafe extern "system" fn(NonNull<c_void>, A, *mut Pointer) -> i32>(slot)(
                self.0,
                argument,
                &mut object,
            )
        };
        object.filter(|_| succeeded(result)).map(Object)
    }
}

impl Drop for Object {
    fn drop(&mut self) {
        // SAFETY: every interface but `IADLXSystem`, which is never dropped, has `Release` second.
        unsafe { self.method::<unsafe extern "system" fn(NonNull<c_void>) -> i32>(1)(self.0) };
    }
}

pub(super) struct Radeon {
    gpu: Object,
    performance: Object,
    /// Each with `IsSupported` and `IsEnabled` as methods 3 and 4.
    features: Vec<(&'static str, Object)>,
}

impl Radeon {
    pub fn open() -> Option<Radeon> {
        // SAFETY: the signatures are the ones of `ADLX.h`, and each slot the one of the method named beside it.
        unsafe {
            let adlx = library(w!("amdadlx64.dll"))?;
            let version: unsafe extern "C" fn(*mut u64) -> i32 = function(adlx, s!("ADLXQueryFullVersion"))?;
            let initialize: unsafe extern "C" fn(u64, *mut Pointer) -> i32 = function(adlx, s!("ADLXInitialize"))?;
            // Asking for the driver's own version suits old and new drivers: interfaces only ever grow.
            let (mut full, mut system) = (0, Pointer::None);
            if !succeeded(version(&mut full)) || !succeeded(initialize(full, &mut system)) {
                return None;
            }
            let system = ManuallyDrop::new(Object(system?));

            let gpus = Object(system.get::<Pointer>(1)??); // GetGPUs
            let count = gpus.method::<unsafe extern "system" fn(NonNull<c_void>) -> u32>(3)(gpus.0); // Size
            let gpu = (0..count)
                .filter_map(|i| gpus.object(11, i)) // At_GPUList
                // The one with the most memory of its own is not the one inside the processor.
                .max_by_key(|gpu| gpu.get::<u32>(11))?; // TotalVRAM

            let mut features = Vec::new();
            if let Some(settings) = system.get::<Pointer>(7).flatten().map(Object) { // Get3DSettingsServices
                features.extend(settings.object(3, gpu.0).map(|o| ("Radeon Anti-Lag", o))); // GetAntiLag
                let newer: Option<Object> = settings.object::<PCWSTR>(2, w!("IADLX3DSettingsServices1")); // QueryInterface
                let motion = newer.and_then(|s| s.get::<Pointer>(17).flatten()); // GetAMDFluidMotionFrames
                features.extend(motion.map(|o| ("AMD Fluid Motion Frames", Object(o))));
            }
            let performance = Object(system.get::<Pointer>(9)??); // GetPerformanceMonitoringServices
            Some(Radeon { gpu, performance, features })
        }
    }
}

impl Library for Radeon {
    fn load(&mut self) -> Load {
        let whole = |v: f64| v.round() as i32;
        // SAFETY: as in `open`.
        unsafe {
            let load = self.performance.object(18, self.gpu.0).map(|now| Load { // GetCurrentGPUMetrics
                percent: now.get(4).map(whole),                                 // GPUUsage
                celsius: now.get(7).map(whole),                                 // GPUTemperature
                // GPUTotalBoardPower, else the chip alone in GPUPower: each generation has one or both.
                watts: [10, 9].into_iter().find_map(|slot| now.get(slot).map(whole).filter(|w| *w > 0)),
            });
            load.unwrap_or_default()
        }
    }

    /// Only the settings for all games: ADLX does not tell the ones of a single game.
    fn clashes(&mut self, _: Option<&Path>) -> Vec<&'static str> {
        // SAFETY: as in `open`; this is IsEnabled.
        let on = |feature: &Object| unsafe { feature.get::<u8>(4) }.is_some_and(|on| on != 0);
        self.features.iter().filter(|(_, feature)| on(feature)).map(|(name, _)| *name).collect()
    }
}
