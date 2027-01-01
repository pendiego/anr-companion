//! The running game's picture, for the glass to refract.
//!
//! Reads the game's window, not the screen: the menu never sees itself. The X server shrinks each frame, so only a
//! small one is ever copied to the app.

use std::{
    error::Error,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use x11rb::{
    NONE,
    connection::Connection as _,
    protocol::{
        composite::{ConnectionExt as _, Redirect},
        render::{ConnectionExt as _, CreatePictureAux, PictOp, Transform},
        xproto::{ConnectionExt as _, ImageFormat},
    },
};

use super::window_rects;
use crate::{
    glass::Backdrop,
    platform::{Rect, crop, overlap},
};

/// Enough for glass to look alive; the game keeps the machine.
const INTERVAL: Duration = Duration::from_millis(66);
/// Wider frames are shrunk by the X server until they fit.
const MAX_WIDTH: u16 = 1300;

type Latest = Mutex<Option<Arc<Backdrop>>>;

/// Stops when dropped.
pub struct Capture {
    stop: Arc<AtomicBool>,
    latest: Arc<Latest>,
}

impl Capture {
    pub fn start(window: u32) -> Capture {
        let capture = Capture { stop: Arc::default(), latest: Arc::default() };
        let (stop, latest) = (capture.stop.clone(), capture.latest.clone());
        std::thread::spawn(move || {
            if let Err(error) = run(window, &stop, &latest) {
                log::warn!("game capture: {error}");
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

fn run(window: u32, stop: &AtomicBool, latest: &Latest) -> Result<(), Box<dyn Error>> {
    // A connection of its own: the server frees everything, and lets the window go, when it closes.
    let (x, screen) = x11rb::connect(None)?;
    x.composite_query_version(0, 4)?.reply()?;
    x.render_query_version(0, 11)?.reply()?;
    x.composite_redirect_window(window, Redirect::AUTOMATIC)?.check()?;
    let visual = x.get_window_attributes(window)?.reply()?.visual;
    let formats = x.render_query_pict_formats()?.reply()?;
    let format = formats.screens[screen]
        .depths
        .iter()
        .flat_map(|depth| &depth.visuals)
        .find(|v| v.visual == visual)
        .ok_or("no picture format")?
        .format;

    let root = x.setup().roots[screen].root;
    // The menu lies on what the monitor shows of the window: only that goes behind the glass.
    let lying = || {
        let (inside, monitor) = window_rects(&x, root, Some(window))?;
        let [left, top, right, bottom] = inside?;
        crop(overlap([left, top, right, bottom], monitor)?, [left, top], [right - left, bottom - top])
    };

    let mut shown: Option<Arc<Backdrop>> = None;
    while !stop.load(Ordering::Relaxed) {
        let shape = x.get_geometry(window)?.reply()?;
        let whole: Rect = [0, 0, shape.width.max(1).into(), shape.height.max(1).into()];
        let [left, top, right, bottom] = lying().unwrap_or(whole);
        let (width, height) = ((right - left) as u16, (bottom - top) as u16);
        let small_width = width.min(MAX_WIDTH);
        let small_height = (u32::from(height) * u32::from(small_width) / u32::from(width)).max(1) as u16;
        let (contents, small) = (x.generate_id()?, x.generate_id()?);
        let (source, target) = (x.generate_id()?, x.generate_id()?);
        // The name points at the window's picture until it changes size.
        x.composite_name_window_pixmap(window, contents)?.check()?;
        x.create_pixmap(shape.depth, small, window, small_width, small_height)?.check()?;
        x.render_create_picture(source, contents, format, &CreatePictureAux::new())?.check()?;
        x.render_create_picture(target, small, format, &CreatePictureAux::new())?.check()?;
        // Fixed point 16.16: where in the game's picture each small pixel comes from.
        let scale = ((u64::from(width) << 16) / u64::from(small_width)) as i32;
        let matrix = Transform {
            matrix11: scale,
            matrix13: left << 16,
            matrix22: scale,
            matrix23: top << 16,
            matrix33: 1 << 16,
            ..Transform::default()
        };
        x.render_set_picture_transform(source, matrix)?.check()?;
        // ponytail: bilinear shimmers past half size; box-filter in steps if 4K frames look noisy behind the glass.
        x.render_set_picture_filter(source, b"bilinear", &[])?.check()?;

        while !stop.load(Ordering::Relaxed) {
            let now = x.get_geometry(window)?.reply()?;
            let moved = lying().unwrap_or(whole) != [left, top, right, bottom];
            if moved || (now.width, now.height) != (shape.width, shape.height) {
                break;
            }
            x.render_composite(PictOp::SRC, source, NONE, target, 0, 0, 0, 0, 0, 0, small_width, small_height)?;
            let image = x.get_image(ImageFormat::Z_PIXMAP, small, 0, 0, small_width, small_height, !0)?.reply()?;
            let mut pixels = image.data;
            // The fourth byte of a window without transparency is whatever was there.
            pixels.iter_mut().skip(3).step_by(4).for_each(|alpha| *alpha = 255);
            if let Some(backdrop) = Backdrop::new(pixels, small_width.into(), small_height.into())
                && !shown.as_ref().is_some_and(|shown| shown.resembles(&backdrop))
                && let Ok(mut latest) = latest.lock()
            {
                let backdrop = Arc::new(backdrop);
                shown = Some(backdrop.clone());
                *latest = Some(backdrop);
            }
            std::thread::sleep(INTERVAL);
        }
        x.render_free_picture(source)?;
        x.render_free_picture(target)?;
        x.free_pixmap(contents)?;
        x.free_pixmap(small)?;
        x.flush()?;
    }
    Ok(())
}
