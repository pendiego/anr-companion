//! Liquid glass, computed on the CPU: GPUI has neither custom shaders nor backdrop filters.
//! Pure pixels here; `ui::material` turns them into elements. Every buffer is BGRA with straight alpha.

use std::path::Path;

/// The frosted copy is this wide: blurring it is cheap, and it only ever shows blurred.
const SOFT_WIDTH: usize = 160;
const INK: [f32; 3] = [16. / 255., 18. / 255., 24. / 255.];

/// What is behind the glass, stretched (or cropped) over the whole window.
pub struct Backdrop {
    sharp: Vec<u8>,
    size: [usize; 2],
    /// Frosted copy, BGRA.
    soft: Vec<[u8; 4]>,
    soft_size: [usize; 2],
    /// Crop to the window's aspect ratio instead of stretching.
    cover: bool,
}

impl Backdrop {
    /// `None` unless `bgra` is exactly `width × height` pixels, and not a sliver.
    pub fn new(bgra: Vec<u8>, width: usize, height: usize, cover: bool) -> Option<Backdrop> {
        if width < 16 || height < 16 || bgra.len() != width * height * 4 {
            return None;
        }
        let step = width.div_ceil(SOFT_WIDTH);
        let soft_size = [width / step, (height / step).max(2)];
        // It is about to be blurred: every other pixel is plenty.
        let stride = if step > 3 { 2 } else { 1 };
        let mut soft = Vec::with_capacity(soft_size[0] * soft_size[1]);
        for y in 0..soft_size[1] {
            for x in 0..soft_size[0] {
                let (mut sum, mut count) = ([0u32; 3], 0u32);
                for row in (y * step..((y + 1) * step).min(height)).step_by(stride) {
                    for column in (x * step..((x + 1) * step).min(width)).step_by(stride) {
                        let i = (row * width + column) * 4;
                        for channel in 0..3 {
                            sum[channel] += u32::from(bgra[i + 2 - channel]);
                        }
                        count += 1;
                    }
                }
                soft.push(sum.map(|s| s as f32 / (count.max(1) * 255) as f32));
            }
        }
        for _ in 0..3 {
            soft = blur(&soft, soft_size, 2);
        }
        let soft = soft.into_iter().map(|[r, g, b]| [byte(b), byte(g), byte(r), 255]).collect();
        Some(Backdrop { sharp: bgra, size: [width, height], soft, soft_size, cover })
    }

    /// A picture cropped to the window: a game's artwork.
    pub fn load(path: &Path) -> Option<Backdrop> {
        let image = image::open(path).ok()?.into_rgba8();
        let (width, height) = image.dimensions();
        let mut pixels = image.into_raw();
        pixels.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p.swap(0, 2));
        Backdrop::new(pixels, width as usize, height as usize, true)
    }

    /// Soft white lights in a dark room, for games without artwork.
    pub fn studio() -> Backdrop {
        const SIZE: [usize; 2] = [320, 200];
        // (x, y, reach, brightness)
        const LIGHTS: [(f32, f32, f32, f32); 4] =
            [(0.10, 0.05, 0.46, 0.62), (0.92, 0.22, 0.34, 0.42), (0.70, 1.0, 0.44, 0.50), (0.20, 0.95, 0.26, 0.26)];
        let mut pixels = Vec::with_capacity(SIZE[0] * SIZE[1] * 4);
        for y in 0..SIZE[1] {
            for x in 0..SIZE[0] {
                let (u, v) = (x as f32 / SIZE[0] as f32, y as f32 / SIZE[1] as f32);
                let light: f32 = LIGHTS
                    .iter()
                    .map(|(lx, ly, reach, power)| {
                        let distance = ((u - lx).powi(2) + ((v - ly) * 0.7).powi(2)) / (reach * reach);
                        power * (-2.2 * distance).exp()
                    })
                    .sum();
                // A trace of blue, so the grey does not look dirty.
                pixels.extend([byte(0.095 + light), byte(0.082 + light * 0.98), byte(0.078 + light * 0.96), 255]);
            }
        }
        Backdrop::new(pixels, SIZE[0], SIZE[1], true).expect("the buffer has the declared size")
    }

    /// Window position (0 to 1) → picture position (0 to 1).
    fn place(&self, at: [f32; 2], window: [f32; 2]) -> [f32; 2] {
        if !self.cover {
            return at;
        }
        let ratio = (window[0] / window[1]) / (self.size[0] as f32 / self.size[1] as f32);
        if ratio < 1. {
            [0.5 + (at[0] - 0.5) * ratio, at[1]]
        } else {
            [at[0], 0.5 + (at[1] - 0.5) / ratio]
        }
    }

    /// Whether both look the same through frosted glass: a paused game needs no new frame.
    pub fn resembles(&self, other: &Backdrop) -> bool {
        self.size == other.size
            && self.soft.iter().zip(&other.soft).all(|(a, b)| (0..3).all(|c| a[c].abs_diff(b[c]) < 2))
    }

    fn shape(&self) -> ([usize; 2], [usize; 2], bool) {
        (self.size, self.soft_size, self.cover)
    }
}

fn blur(pixels: &[[f32; 3]], [w, h]: [usize; 2], radius: usize) -> Vec<[f32; 3]> {
    let pass = |source: &[[f32; 3]], horizontal: bool| -> Vec<[f32; 3]> {
        let mut out = Vec::with_capacity(source.len());
        for y in 0..h {
            for x in 0..w {
                let mut sum = [0.; 3];
                for offset in 0..=2 * radius {
                    let along = |v: usize, max: usize| (v + offset).saturating_sub(radius).min(max - 1);
                    let i = if horizontal { y * w + along(x, w) } else { along(y, h) * w + x };
                    for channel in 0..3 {
                        sum[channel] += source[i][channel];
                    }
                }
                out.push(sum.map(|s| s / (2 * radius + 1) as f32));
            }
        }
        out
    };
    pass(&pass(pixels, true), false)
}

fn smooth(from: f32, to: f32, v: f32) -> f32 {
    let t = ((v - from) / (to - from)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn byte(v: f32) -> u8 {
    (v.clamp(0., 1.) * 255. + 0.5) as u8
}

/// Distance to a rounded rectangle's edge (negative inside) and the direction out of it.
fn edge(at: [f32; 2], size: [f32; 2], radius: f32) -> (f32, [f32; 2]) {
    let q = [at[0] - size[0] / 2., at[1] - size[1] / 2.];
    let a = [q[0].abs() - (size[0] / 2. - radius), q[1].abs() - (size[1] / 2. - radius)];
    let sign = [q[0].signum(), q[1].signum()];
    if a[0] > 0. && a[1] > 0. {
        let length = (a[0] * a[0] + a[1] * a[1]).sqrt();
        (length - radius, [sign[0] * a[0] / length, sign[1] * a[1] / length])
    } else if a[0] > a[1] {
        (a[0] - radius, [sign[0], 0.])
    } else {
        (a[1] - radius, [0., sign[1]])
    }
}

/// How a piece of glass treats the light going through it.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    /// Width of the curved edge, in logical pixels.
    pub band: f32,
    /// How far the edge bends what is behind it, in logical pixels.
    pub bend: f32,
    /// How dark the flat part is: text sits there.
    pub tint: f32,
    /// How dark the very edge is.
    pub rim: f32,
    /// Light added all over.
    pub lift: f32,
    /// Colour kept from what is behind, on the flat part. The edge keeps all of it.
    pub color: f32,
}

/// One piece of glass, in window coordinates and logical pixels.
#[derive(Clone, Copy, Debug)]
pub struct Pane {
    pub origin: [f32; 2],
    pub size: [f32; 2],
    pub radius: f32,
    pub window: [f32; 2],
    pub look: Look,
}

/// Blends two BGRA pixels, two channels per multiplication. `t` is 0 to 256.
#[inline(always)]
fn blend(a: u32, b: u32, t: u32) -> u32 {
    const PAIR: u32 = 0x00FF_00FF;
    let low = ((a & PAIR) * (256 - t) + (b & PAIR) * t) >> 8;
    let high = ((a >> 8) & PAIR) * (256 - t) + ((b >> 8) & PAIR) * t;
    (low & PAIR) | (high & !PAIR)
}

/// Four neighbouring pixels: the first one's index and how far between them, in 256ths.
#[derive(Clone, Copy)]
struct Tap {
    base: u32,
    x: u16,
    y: u16,
}

impl Tap {
    fn new(at: [f32; 2], [w, h]: [usize; 2]) -> Tap {
        let x = (at[0] * w as f32 - 0.5).clamp(0., (w - 1) as f32);
        let y = (at[1] * h as f32 - 0.5).clamp(0., (h - 1) as f32);
        let (column, row) = ((x as usize).min(w - 2), (y as usize).min(h - 2));
        let part = |v: f32| (v * 256. + 0.5) as u16;
        Tap { base: (row * w + column) as u32, x: part(x - column as f32), y: part(y - row as f32) }
    }

    /// The BGRA pixel there, `shift` pixels further along.
    #[inline(always)]
    fn read(self, pixels: &[[u8; 4]], width: usize, shift: i32) -> [u8; 4] {
        let base = self.base.wrapping_add_signed(shift) as usize;
        let (x, y) = (u32::from(self.x), u32::from(self.y));
        let row = |row: &[[u8; 4]]| blend(u32::from_le_bytes(row[0]), u32::from_le_bytes(row[1]), x);
        blend(row(&pixels[base..base + 2]), row(&pixels[base + width..base + width + 2]), y).to_le_bytes()
    }
}

/// Everything about one pixel of glass that does not depend on the picture. Fractions are in 255ths.
#[derive(Clone, Copy)]
struct Ray {
    soft: Tap,
    sharp: Tap,
    /// Red looks this many pixels further along, blue this many back: the edge splits colours.
    split: i32,
    /// 0 frosted, 255 clear.
    clear: u8,
    color: u8,
    tint: u8,
    light: u8,
    alpha: u8,
}

/// One piece of glass worked out in advance: how it bends light only depends on its shape. Showing a new picture
/// through it is then a few lookups per pixel.
pub struct Lens {
    rays: Vec<Ray>,
    size: [usize; 2],
    shape: ([usize; 2], [usize; 2], bool),
}

impl Lens {
    /// `region` is `x, y, width, height` inside the pane, seen in `size` pixels.
    pub fn new(backdrop: &Backdrop, pane: &Pane, region: [f32; 4], size: [usize; 2]) -> Lens {
        let mut rays = Vec::with_capacity(size[0] * size[1]);
        let density = size[0] as f32 / region[2];
        for y in 0..size[1] {
            for x in 0..size[0] {
                let at = [
                    region[0] + (x as f32 + 0.5) / size[0] as f32 * region[2],
                    region[1] + (y as f32 + 0.5) / size[1] as f32 * region[3],
                ];
                rays.push(Ray::new(backdrop, pane, at, density));
            }
        }
        Lens { rays, size, shape: backdrop.shape() }
    }

    /// Whether it was made for pictures shaped like this one.
    pub fn fits(&self, backdrop: &Backdrop) -> bool {
        self.shape == backdrop.shape()
    }

    pub fn size(&self) -> [usize; 2] {
        self.size
    }

    /// BGRA pixels, transparent outside the rounded corners. The backdrop must fit.
    pub fn show(&self, backdrop: &Backdrop) -> Vec<u8> {
        assert!(self.fits(backdrop));
        let (soft_width, width) = (backdrop.soft_size[0], backdrop.size[0]);
        let (soft, sharp) = (&backdrop.soft[..], backdrop.sharp.as_chunks::<4>().0);
        let unit = |v: u8| f32::from(v) * (1. / 255.);
        let mut out = vec![0; self.rays.len() * 4];
        for (ray, out) in self.rays.iter().zip(out.as_chunks_mut::<4>().0) {
            if ray.alpha == 0 {
                continue;
            }
            let mut seen = [0; 4];
            if ray.clear < 255 {
                seen = ray.soft.read(soft, soft_width, 0);
            }
            if ray.clear > 0 {
                let mut clear = ray.sharp.read(sharp, width, 0);
                if ray.split != 0 {
                    clear[2] = ray.sharp.read(sharp, width, ray.split)[2];
                    clear[0] = ray.sharp.read(sharp, width, -ray.split)[0];
                }
                let t = u32::from(ray.clear) + u32::from(ray.clear >> 7);
                seen = blend(u32::from_le_bytes(seen), u32::from_le_bytes(clear), t).to_le_bytes();
            }
            let color = [unit(seen[2]), unit(seen[1]), unit(seen[0])];
            let light = 0.3 * color[0] + 0.59 * color[1] + 0.11 * color[2];
            // Less glare: white text must stay readable over a bright scene.
            let (keep, dim) = (unit(ray.color), 1. - 0.25 * light);
            let (tint, lift) = (unit(ray.tint), unit(ray.light));
            for channel in 0..3 {
                let shown = (light + (color[channel] - light) * keep) * dim;
                out[2 - channel] = byte(shown + (INK[channel] - shown) * tint + lift);
            }
            out[3] = ray.alpha;
        }
        out
    }
}

impl Ray {
    fn new(backdrop: &Backdrop, pane: &Pane, at: [f32; 2], density: f32) -> Ray {
        let look = pane.look;
        let (distance, normal) = edge(at, pane.size, pane.radius);
        // 0 on the flat part, 1 at the rim of a quarter-circle bevel.
        let slope = if look.band > 0. { (1. + distance / look.band).clamp(0., 1.) } else { 0. };
        let bulge = 1. - (1. - slope * slope).sqrt();
        let clear = smooth(0.1, 0.7, slope);
        let place = |bend: f32| {
            let [x, y] = [0, 1].map(|i| pane.origin[i] + at[i] - normal[i] * bulge * bend);
            backdrop.place([x / pane.window[0], y / pane.window[1]], pane.window)
        };
        let [w, h] = backdrop.size;
        let sharp = Tap::new(place(look.bend), backdrop.size);
        // Kept inside the picture on both sides, so the lookups never leave it.
        let far = Tap::new(place(look.bend * 0.93), backdrop.size);
        let (base, last) = (sharp.base as i32, ((h - 1) * w - 2) as i32);
        let split = (far.base as i32 - base).clamp(-base.min(last - base), base.min(last - base));
        Ray {
            soft: Tap::new(place(look.bend), backdrop.soft_size),
            sharp,
            split,
            clear: byte(clear),
            // Neutral in the middle, true at the edge.
            color: byte(look.color + (1. - look.color) * clear),
            tint: byte(look.tint + (look.rim - look.tint) * smooth(0.15, 1., slope)),
            light: byte(look.lift + 0.07 * slope.powi(6)),
            alpha: if pane.radius > 0. { byte(0.5 - distance * density) } else { 255 },
        }
    }
}
