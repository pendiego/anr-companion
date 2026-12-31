//! The card and its sensors: Vulkan names it, `/sys` and NVML tell how hard it works. The app only reads.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        mpsc::{Receiver, SyncSender, sync_channel},
    },
    time::{Duration, Instant},
};

use super::super::nvml::Sensors;
use super::process;
use crate::gpu::{AMD, Card, INTEL, Load, NVIDIA, Reading};

/// Answers between two looks at the settings, as on Windows.
const SETTINGS: u32 = 20;

/// The card games run on: the fast one, where there are two.
pub fn card() -> Option<Card> {
    let mut wanted = wgpu::InstanceDescriptor::new_without_display_handle();
    wanted.backends = wgpu::Backends::VULKAN;
    let instance = wgpu::Instance::new(wanted);
    let adapters = async_io::block_on(instance.enumerate_adapters(wgpu::Backends::VULKAN));
    let rank = |kind| match kind {
        wgpu::DeviceType::DiscreteGpu => 0,
        wgpu::DeviceType::IntegratedGpu => 1,
        _ => 2,
    };
    let about = adapters.iter().map(wgpu::Adapter::get_info).filter(|a| a.device_type != wgpu::DeviceType::Cpu);
    let about = about.min_by_key(|a| rank(a.device_type))?;
    let driver = if about.driver_info.is_empty() { about.driver } else { about.driver_info };
    Some(Card { vendor: about.vendor, device: about.device, name: about.name, driver })
}

/// The card's folder in `/sys`.
fn folder(card: &Card) -> Option<PathBuf> {
    let number = |path: PathBuf| u32::from_str_radix(fs::read_to_string(path).ok()?.trim().strip_prefix("0x")?, 16).ok();
    let cards = fs::read_dir("/sys/class/drm").ok()?.flatten().map(|entry| entry.path().join("device"));
    cards
        .into_iter()
        .find(|dir| number(dir.join("vendor")) == Some(card.vendor) && number(dir.join("device")) == Some(card.device))
}

fn number(path: &Path) -> Option<u64> {
    fs::read_to_string(path).ok()?.trim().parse().ok()
}

fn nvml() -> Option<Sensors> {
    // SAFETY: NVIDIA's own library, whose start-up code is safe to run; it stays loaded for good.
    let library = Box::leak(Box::new(unsafe { libloading::Library::new("libnvidia-ml.so.1") }.ok()?));
    // SAFETY: only the address is taken here; `Sensors` gives each one its signature.
    Sensors::open(|name| unsafe { library.get(name.to_bytes_with_nul()).ok().map(|symbol| *symbol) })
}

/// Counters that only grow, and when they were read.
#[derive(Default)]
struct Counters {
    /// Time the game's work took: nanoseconds on `i915`, cycles on `xe`.
    busy: Option<u64>,
    /// The cycles there were, on `xe`.
    total: Option<u64>,
    /// Microjoules.
    energy: Option<u64>,
}

/// AMD's and Intel's sensors, as the kernel shows them.
pub struct Meter {
    vendor: u32,
    /// Intel's newer driver, which counts in its own way.
    xe: bool,
    device: PathBuf,
    proc: PathBuf,
    before: Option<(Instant, Counters)>,
}

impl Meter {
    /// `device` is the card's folder in `/sys`, `proc` is `/proc`.
    pub fn new(vendor: u32, device: PathBuf, proc: PathBuf) -> Meter {
        let xe = fs::read_link(device.join("driver")).is_ok_and(|driver| driver.ends_with("xe"));
        Meter { vendor, xe, device, proc, before: None }
    }

    /// The first of these files any of the card's sensor folders has.
    fn sensor(&self, names: &[&str]) -> Option<u64> {
        let folders: Vec<PathBuf> =
            fs::read_dir(self.device.join("hwmon")).ok()?.flatten().map(|entry| entry.path()).collect();
        names.iter().find_map(|name| folders.iter().find_map(|folder| number(&folder.join(name))))
    }

    /// Intel only tells each program how long the card worked for it: the game's own share.
    fn work(&self, pid: u32) -> (Option<u64>, Option<u64>) {
        let (busy_key, total_key) = if self.xe {
            ("drm-cycles-rcs:", Some("drm-total-cycles-rcs:"))
        } else {
            ("drm-engine-render:", None)
        };
        let (mut busy, mut total, mut seen) = (None, None::<u64>, Vec::new());
        for entry in fs::read_dir(self.proc.join(format!("{pid}/fdinfo"))).into_iter().flatten().flatten() {
            let Ok(text) = fs::read_to_string(entry.path()) else { continue };
            let value = |key: &str| {
                text.lines().find_map(|l| l.strip_prefix(key)?.split_ascii_whitespace().next()?.parse::<u64>().ok())
            };
            // Several descriptors of one client show the same counters.
            let Some(client) = value("drm-client-id:").filter(|id| !seen.contains(id)) else { continue };
            seen.push(client);
            if let Some(more) = value(busy_key) {
                busy = Some(busy.unwrap_or(0) + more);
            }
            total = total.max(total_key.and_then(value));
        }
        (busy, total)
    }

    pub fn load(&mut self, pid: u32, now: Instant) -> Load {
        let celsius = |name| self.sensor(&[name]).map(|milli| (milli / 1000) as i32).filter(|c| *c > 0);
        let watts = |microwatts: f64| Some((microwatts / 1e6).round() as i32).filter(|w| *w > 0);
        if self.vendor == AMD {
            return Load {
                percent: number(&self.device.join("gpu_busy_percent")).map(|p| p.min(100) as i32),
                celsius: celsius("temp1_input"),
                watts: self.sensor(&["power1_average", "power1_input"]).and_then(|w| watts(w as f64)),
            };
        }
        let (busy, total) = self.work(pid);
        let (temperature, energy): (_, &[&str]) = if self.xe {
            ("temp2_input", &["energy1_input", "energy2_input"])
        } else {
            ("temp1_input", &["energy1_input"])
        };
        let counters = Counters { busy, total, energy: self.sensor(energy) };
        let celsius = celsius(temperature);
        let mut load = Load { celsius, ..Load::default() };
        // After a pause the average would be old news.
        if let Some((then, before)) = &self.before
            && let elapsed = now.duration_since(*then)
            && elapsed > Duration::ZERO
            && elapsed < Duration::from_secs(5)
        {
            let grown = |now: Option<u64>, before: Option<u64>| Some(now?.checked_sub(before?)? as f64);
            let whole = if self.xe {
                grown(counters.total, before.total)
            } else {
                Some(elapsed.as_nanos() as f64)
            };
            load.percent = grown(counters.busy, before.busy)
                .zip(whole.filter(|w| *w > 0.))
                .map(|(busy, whole)| (busy / whole * 100.).round().min(100.) as i32);
            load.watts = grown(counters.energy, before.energy).and_then(|j| watts(j / elapsed.as_secs_f64()));
        }
        self.before = Some((now, counters));
        load
    }
}

enum Source {
    Nvidia(Sensors),
    Kernel(Meter),
}

/// NVIDIA's own frame generation, which the launch options turn on.
const SMOOTH_MOTION: &str = "NVPRESENT_ENABLE_SMOOTH_MOTION";

fn clashes(card: &Card, game: Option<u32>) -> Vec<&'static str> {
    let on = card.vendor == NVIDIA
        && game.and_then(|pid| process::variable(pid, SMOOTH_MOTION)).is_some_and(|value| value == "1");
    on.then_some("NVPRESENT_ENABLE_SMOOTH_MOTION=1").into_iter().collect()
}

/// Reads from a thread of its own: a sensor may take its time.
pub struct Driver {
    ask: SyncSender<Option<u32>>,
    last: Arc<Mutex<Reading>>,
}

impl Driver {
    /// Opens nothing until the first [`Driver::poll`].
    pub fn start(card: Card) -> Driver {
        let (ask, asked) = sync_channel(1);
        let last = Arc::new(Mutex::default());
        let answer = last.clone();
        std::thread::spawn(move || run(&card, &asked, &answer));
        Driver { ask, last }
    }

    /// The latest answer. Also asks for the next one, about the game that is running.
    pub fn poll(&self, game: Option<(u32, &Path)>) -> Reading {
        let _ = self.ask.try_send(game.map(|(pid, _)| pid));
        self.last.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

fn run(card: &Card, asked: &Receiver<Option<u32>>, answer: &Mutex<Reading>) {
    let Ok(mut game) = asked.recv() else { return };
    let source = match card.vendor {
        NVIDIA => nvml().map(Source::Nvidia),
        AMD | INTEL => folder(card).map(|dir| Source::Kernel(Meter::new(card.vendor, dir, "/proc".into()))),
        _ => None,
    };
    let Some(mut source) = source else {
        log::warn!("no sensors from the driver of {}", card.name);
        return;
    };
    let mut reading = Reading { clashes: clashes(card, game), ..Reading::default() };
    for turn in 1_u32.. {
        // Without a game nobody sees the numbers, and asking would wake a laptop's second card.
        reading.load = game.map_or_else(Load::default, |pid| match &mut source {
            Source::Nvidia(sensors) => sensors.load(),
            Source::Kernel(meter) => meter.load(pid, Instant::now()),
        });
        *answer.lock().unwrap_or_else(PoisonError::into_inner) = reading.clone();
        let Ok(now) = asked.recv() else { return };
        if now != game || turn.is_multiple_of(SETTINGS) {
            reading.clashes = clashes(card, now);
            game = now;
        }
    }
}
