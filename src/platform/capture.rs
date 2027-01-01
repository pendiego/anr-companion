//! The running game's picture, for the glass to refract.
//!
//! Captures the game's window, not the screen: the menu never sees itself, and stays visible to
//! Sunshine, Parsec and OBS (excluding it from screen capture would hide it there).

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use windows::{
    Foundation::TimeSpan,
    Graphics::{
        Capture::{
            Direct3D11CaptureFramePool, GraphicsCaptureAccess, GraphicsCaptureAccessKind, GraphicsCaptureItem,
        },
        DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
        SizeInt32,
    },
    Win32::{
        Foundation::{HMODULE, HWND, RECT},
        Graphics::{
            Direct3D::D3D_DRIVER_TYPE_HARDWARE,
            Direct3D11::{
                D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_BOX, D3D11_CPU_ACCESS_READ,
                D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE,
                D3D11_RESOURCE_MISC_GENERATE_MIPS, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
                D3D11_USAGE_STAGING, D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
            },
            Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute},
            Dxgi::{
                Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC},
                IDXGIDevice,
            },
        },
        System::WinRT::{
            Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess},
            Graphics::Capture::IGraphicsCaptureItemInterop,
            RO_INIT_MULTITHREADED, RoInitialize,
        },
    },
    core::{Error, Interface as _, Result, factory},
};

use super::{WindowHandleRaw, crop, overlap, windows_impl::window_rects};
use crate::glass::Backdrop;

/// Enough for glass to look alive; the game keeps the machine.
const INTERVAL: Duration = Duration::from_millis(66);
/// Wider frames are halved on the GPU until they fit.
const MAX_WIDTH: u32 = 1300;

/// Stops when dropped.
pub struct Capture {
    stop: Arc<AtomicBool>,
    latest: Arc<Mutex<Option<Arc<Backdrop>>>>,
}

impl Capture {
    pub fn start(window: WindowHandleRaw) -> Capture {
        let capture = Capture { stop: Arc::default(), latest: Arc::default() };
        let (stop, latest) = (capture.stop.clone(), capture.latest.clone());
        std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                // Returns `Ok` when the window changes size: start again.
                if let Err(error) = run(window, &stop, &latest) {
                    log::warn!("game capture: {error}");
                    break;
                }
            }
        });
        capture
    }

    /// The newest frame, once.
    pub fn take(&self) -> Option<Arc<Backdrop>> {
        self.latest.lock().ok()?.take()
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn texture(device: &ID3D11Device, desc: &D3D11_TEXTURE2D_DESC) -> Result<ID3D11Texture2D> {
    let mut texture = None;
    // SAFETY: both pointers outlive the call.
    unsafe { device.CreateTexture2D(desc, None, Some(&mut texture))? };
    texture.ok_or_else(Error::empty)
}

/// What of the captured picture the menu lies on: the game's inside, as far as its monitor shows it. The picture is
/// of the whole window, title bar and borders included.
fn lying(window: WindowHandleRaw, width: u32, height: u32) -> Option<D3D11_BOX> {
    let (inside, monitor) = window_rects(window)?;
    let shown = overlap(inside?, monitor)?;
    let mut frame = RECT::default();
    let (at, length) = ((&raw mut frame).cast(), size_of::<RECT>() as u32);
    // SAFETY: the system writes a `RECT` of the length given.
    unsafe { DwmGetWindowAttribute(HWND(window as *mut _), DWMWA_EXTENDED_FRAME_BOUNDS, at, length).ok()? };
    let [left, top, right, bottom] = crop(shown, [frame.left, frame.top], [width as i32, height as i32])?;
    Some(D3D11_BOX {
        left: left as u32,
        top: top as u32,
        front: 0,
        right: right as u32,
        bottom: bottom as u32,
        back: 1,
    })
}

fn run(window: WindowHandleRaw, stop: &AtomicBool, latest: &Mutex<Option<Arc<Backdrop>>>) -> Result<()> {
    let (mut device, mut context) = (None::<ID3D11Device>, None::<ID3D11DeviceContext>);
    // SAFETY: this thread owns every object below; out-pointers outlive their calls.
    let (winrt, item) = unsafe {
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )?;
        let dxgi: IDXGIDevice = device.as_ref().ok_or_else(Error::empty)?.cast()?;
        let winrt: IDirect3DDevice = CreateDirect3D11DeviceFromDXGIDevice(&dxgi)?.cast()?;
        let interop = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
        let item: GraphicsCaptureItem = interop.CreateForWindow(HWND(window as *mut _))?;
        (winrt, item)
    };
    let (Some(device), Some(context)) = (device, context) else { return Err(Error::empty()) };

    let size: SizeInt32 = item.Size()?;
    let (width, height) = (size.Width.max(1) as u32, size.Height.max(1) as u32);
    let pool =
        Direct3D11CaptureFramePool::CreateFreeThreaded(&winrt, DirectXPixelFormat::B8G8R8A8UIntNormalized, 2, size)?;
    let session = pool.CreateCaptureSession(&item)?;
    let _ = session.SetIsCursorCaptureEnabled(false);
    if let Ok(access) = GraphicsCaptureAccess::RequestAccessAsync(GraphicsCaptureAccessKind::Borderless) {
        let _ = access.join();
    }
    // Windows 10 draws a yellow frame around whatever is captured: go without the live picture there.
    session.SetIsBorderRequired(false)?;
    let _ = session.SetMinUpdateInterval(TimeSpan { Duration: INTERVAL.as_micros() as i64 * 10 });

    let whole = D3D11_BOX { left: 0, top: 0, front: 0, right: width, bottom: height, back: 1 };
    let mut part = lying(window, width, height).unwrap_or(whole);
    let (width, height) = (part.right - part.left, part.bottom - part.top);
    let level = (0..).find(|level| width >> level <= MAX_WIDTH).unwrap_or(0);
    let (small_width, small_height) = ((width >> level).max(1), (height >> level).max(1));
    let chain = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: level + 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
        CPUAccessFlags: 0,
        MiscFlags: D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32,
    };
    let mips = texture(&device, &chain)?;
    let staging = texture(
        &device,
        &D3D11_TEXTURE2D_DESC {
            Width: small_width,
            Height: small_height,
            MipLevels: 1,
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            MiscFlags: 0,
            ..chain
        },
    )?;
    let mut view = None;
    // SAFETY: the view's texture outlives it.
    unsafe { device.CreateShaderResourceView(&mips, None, Some(&mut view))? };
    let view = view.ok_or_else(Error::empty)?;

    session.StartCapture()?;
    let mut resized = false;
    let mut shown: Option<Arc<Backdrop>> = None;
    while !stop.load(Ordering::Relaxed) && !resized {
        // Only the newest frame matters.
        let mut frame = None;
        while let Ok(next) = pool.TryGetNextFrame() {
            frame = Some(next);
        }
        if let Some(frame) = frame {
            let now = frame.ContentSize()?;
            resized = now.Width != size.Width || now.Height != size.Height;
            if let Some(next) = lying(window, size.Width.max(1) as u32, size.Height.max(1) as u32) {
                // Another size of the part needs other textures.
                if (next.right - next.left, next.bottom - next.top) == (width, height) {
                    part = next;
                } else {
                    resized = true;
                }
            }
            let access: IDirect3DDxgiInterfaceAccess = frame.Surface()?.cast()?;
            // SAFETY: the mapped rows are read before `Unmap`, inside the texture's bounds.
            let pixels = unsafe {
                let source: ID3D11Texture2D = access.GetInterface()?;
                context.CopySubresourceRegion(&mips, 0, 0, 0, 0, &source, 0, Some(&part));
                context.GenerateMips(&view);
                context.CopySubresourceRegion(&staging, 0, 0, 0, 0, &mips, level, None);
                let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
                let row = small_width as usize * 4;
                let mut pixels = Vec::with_capacity(row * small_height as usize);
                for y in 0..small_height as usize {
                    let start = mapped.pData.cast::<u8>().add(y * mapped.RowPitch as usize);
                    pixels.extend_from_slice(std::slice::from_raw_parts(start, row));
                }
                context.Unmap(&staging, 0);
                pixels
            };
            let _ = frame.Close();
            if let Some(backdrop) = Backdrop::new(pixels, small_width as usize, small_height as usize)
                && !shown.as_ref().is_some_and(|shown| shown.resembles(&backdrop))
                && let Ok(mut latest) = latest.lock()
            {
                let backdrop = Arc::new(backdrop);
                shown = Some(backdrop.clone());
                *latest = Some(backdrop);
            }
        }
        std::thread::sleep(INTERVAL);
    }
    let _ = session.Close();
    let _ = pool.Close();
    Ok(())
}
