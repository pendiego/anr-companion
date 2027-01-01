//! The controllers on Windows, read two ways side by side: XInput and Raw Input HID, so that a button still arrives
//! when one of them says nothing while a game has the keyboard. Only ever read: nothing is written to a controller.

use std::{
    cell::RefCell,
    collections::HashMap,
    ffi::c_void,
    mem::size_of,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
    thread::JoinHandle,
    time::Instant,
};

use windows::{
    Win32::{
        Devices::HumanInterfaceDevice::{
            HIDP_REPORT_TYPE, HIDP_STATUS_SUCCESS, HIDP_VALUE_CAPS, HidP_Input, PHIDP_PREPARSED_DATA,
        },
        Foundation::{ERROR_SUCCESS, HANDLE, HWND, LPARAM, LRESULT, NTSTATUS, POINT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Input::{
                GetRawInputData, GetRawInputDeviceInfoW, HRAWINPUT,
                KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON},
                RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RID_DEVICE_INFO, RID_INPUT, RIDEV_DEVNOTIFY,
                RIDEV_INPUTSINK, RIDI_DEVICEINFO, RIDI_DEVICENAME, RIDI_PREPARSEDDATA, RIM_TYPEHID,
                RegisterRawInputDevices, XboxController::XINPUT_STATE,
            },
            WindowsAndMessaging::{
                CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GIDC_ARRIVAL, GetCursorPos,
                HWND_MESSAGE, MSG, MsgWaitForMultipleObjects, PM_REMOVE, PeekMessageW, QS_ALLINPUT, RegisterClassExW,
                WINDOW_EX_STYLE, WINDOW_STYLE, WM_INPUT, WM_INPUT_DEVICE_CHANGE, WNDCLASSEXW,
            },
        },
    },
    core::{PCSTR, PSTR, s, w},
};

use super::driver::{function, library};
use crate::pad::{self, Event, Pad, PadKind, Sony};

/// Reads the controllers from a thread of its own, until dropped.
pub struct PadReader {
    events: Receiver<Event>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl PadReader {
    pub fn start() -> Option<PadReader> {
        let (send, events) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let thread = std::thread::Builder::new().name("pads".into()).spawn(move || run(&send, &stopped)).ok()?;
        Some(PadReader { events, stop, thread: Some(thread) })
    }

    /// What happened since the last call.
    pub fn events(&self) -> impl Iterator<Item = Event> + '_ {
        self.events.try_iter()
    }
}

impl Drop for PadReader {
    /// Waits for the thread: one still leaving must not unregister what the next one registers.
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

thread_local! {
    /// The reading thread's devices, here for its window to reach.
    static DEVICES: RefCell<Devices> = RefCell::default();
}

fn run(events: &Sender<Event>, stop: &AtomicBool) {
    let window = message_window();
    if !window.is_some_and(register) {
        log::warn!("controllers: Raw Input is not available, XInput only");
    }
    let mut xinput = XInput::new();
    let start = Instant::now();
    let (mut told, mut kind) = (Pad::default(), PadKind::Xbox);
    // Where the mouse was while a controller was last used.
    let mut resting: Option<POINT> = None;
    while !stop.load(Ordering::Relaxed) {
        let mut message = MSG::default();
        // SAFETY: this thread's own queue.
        unsafe {
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&message);
            }
        }
        let now = start.elapsed().as_millis() as u64;
        let (raw, sony, devices) = DEVICES.with_borrow(Devices::sum);
        let pad = xinput.read(now).or(raw);
        let whose = pad::kind(kind, told, pad, sony);
        let mut news = Vec::new();
        if (pad, whose) != (told, kind) {
            (told, kind) = (pad, whose);
            news.push(Event::Pad(pad, whose));
        }
        if pad != Pad::default() {
            resting = cursor();
        } else if resting.is_some_and(mouse_used) {
            resting = None;
            news.push(Event::Mouse);
        }
        if news.into_iter().any(|event| events.send(event).is_err()) {
            break;
        }
        // Without a controller there is nothing to hurry for. A Raw Input report ends the wait at once.
        let wait = if devices || xinput.connected() { 10 } else { 100 };
        // SAFETY: waits for this thread's messages only.
        unsafe { MsgWaitForMultipleObjects(None, false, wait, QS_ALLINPUT) };
    }
    if let Some(window) = window {
        // SAFETY: this thread made it. The registration is replaced by the next one.
        let _ = unsafe { DestroyWindow(window) };
    }
    DEVICES.take();
}

fn cursor() -> Option<POINT> {
    let mut at = POINT::default();
    // SAFETY: writes one point.
    unsafe { GetCursorPos(&mut at) }.ok().map(|()| at)
}

fn mouse_used(resting: POINT) -> bool {
    let moved = cursor().is_some_and(|at| at.x.abs_diff(resting.x) + at.y.abs_diff(resting.y) > 8);
    // SAFETY: plain queries.
    let clicked = [VK_LBUTTON, VK_RBUTTON].into_iter().any(|key| unsafe { GetAsyncKeyState(key.0.into()) } < 0);
    moved || clicked
}

/// A window nobody sees, to be told about Raw Input.
fn message_window() -> Option<HWND> {
    let class = w!("anr-companion-pads");
    // SAFETY: the class names a window procedure of this program. Registering it a second time just fails.
    unsafe {
        let instance = GetModuleHandleW(None).ok()?;
        let info = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(window_proc),
            hInstance: instance.into(),
            lpszClassName: class,
            ..Default::default()
        };
        RegisterClassExW(&info);
        let (style, plain) = (WINDOW_EX_STYLE(0), WINDOW_STYLE(0));
        let parent = Some(HWND_MESSAGE);
        CreateWindowExW(style, class, None, plain, 0, 0, 0, 0, parent, None, Some(instance.into()), None).ok()
    }
}

/// Gamepads and joysticks, also while another window has the focus.
fn register(window: HWND) -> bool {
    let devices = [0x04, 0x05].map(|usage| RAWINPUTDEVICE {
        usUsagePage: 0x01,
        usUsage: usage,
        dwFlags: RIDEV_INPUTSINK | RIDEV_DEVNOTIFY,
        hwndTarget: window,
    });
    // SAFETY: two well formed entries for a live window.
    unsafe { RegisterRawInputDevices(&devices, size_of::<RAWINPUTDEVICE>() as u32) }.is_ok()
}

unsafe extern "system" fn window_proc(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let pointer = lparam.0 as *mut c_void;
    match message {
        WM_INPUT => DEVICES.with_borrow_mut(|devices| devices.input(HRAWINPUT(pointer))),
        WM_INPUT_DEVICE_CHANGE => DEVICES.with_borrow_mut(|devices| {
            if wparam.0 as u32 == GIDC_ARRIVAL {
                devices.arrived(HANDLE(pointer));
            } else {
                devices.known.remove(&(pointer as isize));
            }
        }),
        _ => {}
    }
    // SAFETY: passes on what Windows sent.
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

type XInputGetState = unsafe extern "system" fn(u32, *mut XINPUT_STATE) -> u32;

struct XInput {
    get: Option<XInputGetState>,
    slots: [Option<Pad>; 4],
    /// When each empty place is asked again.
    retry: [u64; 4],
}

impl XInput {
    fn new() -> XInput {
        // SAFETY: the type above is the documented signature.
        let get = library(w!("xinput1_4.dll")).and_then(|dll| unsafe { function(dll, s!("XInputGetState")) });
        XInput { get, slots: [None; 4], retry: [0; 4] }
    }

    fn connected(&self) -> bool {
        self.slots.iter().any(Option::is_some)
    }

    /// The four places added up. An empty one is asked only once a second: asking it is slow.
    fn read(&mut self, now: u64) -> Pad {
        let Some(get) = self.get else { return Pad::default() };
        for i in 0..4 {
            if self.slots[i].is_none() && now < self.retry[i] {
                continue;
            }
            let was = self.slots[i].map_or(0, |pad| pad.stick);
            let mut state = XINPUT_STATE::default();
            // SAFETY: fills the state of one of the four places.
            self.slots[i] = (unsafe { get(i as u32, &mut state) } == ERROR_SUCCESS.0).then(|| {
                let g = state.Gamepad;
                pad::xinput(g.wButtons.0, g.bLeftTrigger, g.bRightTrigger, g.sThumbLX, g.sThumbLY, was)
            });
            if self.slots[i].is_none() {
                self.retry[i] = now + 1000;
            }
        }
        self.slots.iter().flatten().fold(Pad::default(), |all, pad| all.or(*pad))
    }
}

type GetUsages = unsafe extern "system" fn(
    HIDP_REPORT_TYPE,
    u16,
    u16,
    *mut u16,
    *mut u32,
    PHIDP_PREPARSED_DATA,
    PSTR,
    u32,
) -> NTSTATUS;
type GetUsageValue = unsafe extern "system" fn(
    HIDP_REPORT_TYPE,
    u16,
    u16,
    u16,
    *mut u32,
    PHIDP_PREPARSED_DATA,
    PCSTR,
    u32,
) -> NTSTATUS;
type GetValueCaps = unsafe extern "system" fn(
    HIDP_REPORT_TYPE,
    u16,
    u16,
    u16,
    *mut HIDP_VALUE_CAPS,
    *mut u16,
    PHIDP_PREPARSED_DATA,
) -> NTSTATUS;

#[derive(Clone, Copy)]
struct HidApi {
    usages: GetUsages,
    value: GetUsageValue,
    caps: GetValueCaps,
}

impl HidApi {
    fn open() -> Option<HidApi> {
        let dll = library(w!("hid.dll"))?;
        // SAFETY: the types above are the documented signatures.
        unsafe {
            Some(HidApi {
                usages: function(dll, s!("HidP_GetUsages"))?,
                value: function(dll, s!("HidP_GetUsageValue"))?,
                caps: function(dll, s!("HidP_GetSpecificValueCaps"))?,
            })
        }
    }
}

enum Kind {
    Sony { model: Sony, bluetooth: bool },
    /// The HID face of an XInput controller: described by Windows, not by a table here.
    Xbox { preparsed: Vec<u64>, hat_min: i32, max: [u32; 2] },
    Other,
}

struct Device {
    kind: Kind,
    pad: Pad,
}

#[derive(Default)]
struct Devices {
    hid: Option<HidApi>,
    known: HashMap<isize, Device>,
}

impl Devices {
    /// All of them added up, whether a PlayStation one holds something, and whether there is a controller at all.
    fn sum(&self) -> (Pad, bool, bool) {
        let pad = self.known.values().fold(Pad::default(), |all, device| all.or(device.pad));
        let sony = self.known.values().any(|d| matches!(d.kind, Kind::Sony { .. }) && d.pad != Pad::default());
        let any = self.known.values().any(|d| !matches!(d.kind, Kind::Other));
        (pad, sony, any)
    }

    fn arrived(&mut self, handle: HANDLE) {
        if handle.is_invalid() || self.known.contains_key(&(handle.0 as isize)) {
            return;
        }
        if self.hid.is_none() {
            self.hid = HidApi::open();
        }
        let kind = self.identify(handle);
        self.known.insert(handle.0 as isize, Device { kind, pad: Pad::default() });
    }

    fn identify(&self, handle: HANDLE) -> Kind {
        let mut info = RID_DEVICE_INFO { cbSize: size_of::<RID_DEVICE_INFO>() as u32, ..Default::default() };
        let mut size = info.cbSize;
        // SAFETY: the buffer has the size it says.
        let got = unsafe {
            GetRawInputDeviceInfoW(Some(handle), RIDI_DEVICEINFO, Some((&raw mut info).cast()), &mut size)
        };
        if got == u32::MAX || info.dwType != RIM_TYPEHID {
            return Kind::Other;
        }
        // SAFETY: the type says this member is the filled one.
        let (vendor, product) = unsafe { (info.Anonymous.hid.dwVendorId, info.Anonymous.hid.dwProductId) };
        let mut name = [0u16; 512];
        let mut length = name.len() as u32;
        // SAFETY: the length is in characters for this query. The name is only matched, never written down.
        let got = unsafe {
            GetRawInputDeviceInfoW(Some(handle), RIDI_DEVICENAME, Some(name.as_mut_ptr().cast()), &mut length)
        };
        if got == u32::MAX {
            return Kind::Other;
        }
        let name = String::from_utf16_lossy(&name).to_ascii_lowercase();
        if let Some(model) = pad::sony_model(vendor, product) {
            // The HID service of classic Bluetooth and of Bluetooth LE.
            let bluetooth = name.contains("{00001124") || name.contains("{00001812");
            Kind::Sony { model, bluetooth }
        } else if name.contains("ig_") {
            self.describe(handle).unwrap_or(Kind::Other)
        } else {
            Kind::Other
        }
    }

    fn describe(&self, handle: HANDLE) -> Option<Kind> {
        let hid = self.hid?;
        let mut size = 0;
        // SAFETY: first call asks for the size, second fills a buffer of that size, aligned to 8.
        let preparsed = unsafe {
            GetRawInputDeviceInfoW(Some(handle), RIDI_PREPARSEDDATA, None, &mut size);
            let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
            let data = Some(buffer.as_mut_ptr().cast());
            let got = GetRawInputDeviceInfoW(Some(handle), RIDI_PREPARSEDDATA, data, &mut size);
            if got == u32::MAX || buffer.is_empty() {
                return None;
            }
            buffer
        };
        let data = PHIDP_PREPARSED_DATA(preparsed.as_ptr() as isize);
        let range = |usage: u16| {
            let mut caps = HIDP_VALUE_CAPS::default();
            let mut count = 1;
            // SAFETY: room for the one entry asked for.
            let status = unsafe { (hid.caps)(HidP_Input, 0x01, 0, usage, &mut caps, &mut count, data) };
            (status == HIDP_STATUS_SUCCESS && count == 1).then_some(caps)
        };
        // An unsigned 16 bit axis often says its maximum is -1.
        let max = |usage| {
            range(usage).map_or(u32::from(u16::MAX), |c| match u32::try_from(c.LogicalMax) {
                Ok(max) if max > 0 => max,
                _ => (1u32 << c.BitSize.min(31)) - 1,
            })
        };
        let hat_min = range(0x39).map_or(1, |c| c.LogicalMin);
        let max = [max(0x30), max(0x31)];
        Some(Kind::Xbox { preparsed, hat_min, max })
    }

    /// One `WM_INPUT`.
    fn input(&mut self, handle: HRAWINPUT) {
        let mut size = 0;
        let header = size_of::<RAWINPUTHEADER>() as u32;
        // SAFETY: first call asks for the size.
        unsafe { GetRawInputData(handle, RID_INPUT, None, &mut size, header) };
        if (size as usize) < size_of::<RAWINPUTHEADER>() + 8 {
            return;
        }
        let mut buffer = vec![0u64; (size as usize).div_ceil(8).max(size_of::<RAWINPUT>().div_ceil(8))];
        // SAFETY: the buffer holds `size` bytes, aligned to 8.
        let got = unsafe { GetRawInputData(handle, RID_INPUT, Some(buffer.as_mut_ptr().cast()), &mut size, header) };
        if got != size {
            return;
        }
        let raw = buffer.as_ptr().cast::<RAWINPUT>();
        // SAFETY: Windows filled a RAWINPUT. The reports are only read inside the bytes it wrote.
        let (device, length, reports) = unsafe {
            if (*raw).header.dwType != RIM_TYPEHID.0 {
                return;
            }
            let hid = &raw const (*raw).data.hid;
            let (length, count) = ((*hid).dwSizeHid as usize, (*hid).dwCount as usize);
            let start = (&raw const (*hid).bRawData).cast::<u8>();
            let offset = start as usize - raw as usize;
            if length == 0 || length.saturating_mul(count) > (size as usize).saturating_sub(offset) {
                return;
            }
            ((*raw).header.hDevice, length, std::slice::from_raw_parts(start, length * count))
        };
        self.arrived(device);
        let hid = self.hid;
        let Some(device) = self.known.get_mut(&(device.0 as isize)) else { return };
        for report in reports.chunks_exact(length) {
            let was = device.pad.stick;
            let pad = match &device.kind {
                Kind::Sony { model, bluetooth } => pad::sony_report(*model, *bluetooth, report, was),
                Kind::Xbox { preparsed, hat_min, max } => {
                    hid.and_then(|api| xbox(api, preparsed, *hat_min, *max, report, was))
                }
                Kind::Other => return,
            };
            if let Some(pad) = pad {
                device.pad = pad;
            }
        }
    }
}

fn xbox(hid: HidApi, preparsed: &[u64], hat_min: i32, max: [u32; 2], report: &[u8], was: u8) -> Option<Pad> {
    let data = PHIDP_PREPARSED_DATA(preparsed.as_ptr() as isize);
    let mut bytes = report.to_vec();
    let mut usages = [0u16; 32];
    let mut count = usages.len() as u32;
    let length = bytes.len() as u32;
    // SAFETY: both buffers have the lengths passed, and the data belongs to this device.
    let status = unsafe {
        let text = PSTR(bytes.as_mut_ptr());
        (hid.usages)(HidP_Input, 0x09, 0, usages.as_mut_ptr(), &mut count, data, text, length)
    };
    if status != HIDP_STATUS_SUCCESS {
        return None;
    }
    let value = |usage: u16| {
        let mut out = 0;
        // SAFETY: as above.
        let status =
            unsafe { (hid.value)(HidP_Input, 0x01, 0, usage, &mut out, data, PCSTR(report.as_ptr()), length) };
        (status == HIDP_STATUS_SUCCESS).then_some(out)
    };
    let stick = match (value(0x30), value(0x31)) {
        (Some(x), Some(y)) => {
            // Both axes on the same scale.
            let scale = |v: u32, max: u32| (u64::from(v) * 65535 / u64::from(max.max(1))) as u32;
            pad::stick(scale(x, max[0]), scale(y, max[1]), 65535, was)
        }
        _ => 0,
    };
    Some(Pad {
        buttons: pad::xbox_hid_buttons(&usages[..(count as usize).min(usages.len())]),
        dpad: value(0x39).map_or(0, |v| pad::hat(v, hat_min)),
        stick,
    })
}
