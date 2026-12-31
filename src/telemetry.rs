//! Metrics read from ANR's logs (and `pacing-*.csv`). The DLL has no IPC.
//! Lines start with `[HH:MM:SS.mmm]`. Only the frame count needs it: every other pattern matches anywhere.

use std::{
    collections::{HashMap, VecDeque},
    fs,
    io::{BufRead, BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::LazyLock,
    time::{Duration, Instant, SystemTime},
};

use regex::Regex;
use rust_i18n::t;

use crate::gpu::Load;

/// Measurements older than this show as `—`, never as 0. ANR's slowest lines are 10 s apart.
pub const STALE: Duration = Duration::from_secs(25);
/// The same for an FPS counted several times a second. A longer gap between two counts is a pause, not slow frames.
const LIVE: Duration = Duration::from_secs(3);
/// Seconds an FPS stays on screen, a little less than five counts: nobody can read ten numbers a second.
const READABLE: f64 = 0.45;
/// 20 s of counts, about one per pixel of the overlay's chart.
pub const HISTORY: usize = 200;
/// Hours of play: what a game renders is only logged when it changes.
const FIRST_READ: u64 = 20 << 20;
/// The end of that, in bytes, where the counts are worth reading: more than `HISTORY` of them for two features.
const RECENT: usize = 128 << 10;
/// How often to look for a newer log. It takes far longer than reading what is new in a known one.
const LOOK: Duration = Duration::from_millis(500);
/// How long a game may take to load ANR and write its first log.
const LOAD_GRACE: Duration = Duration::from_secs(60);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Metrics {
    /// Measured: the frames the game draws itself.
    pub fps_real: Option<f32>,
    /// Calculated: `fps_real` times the multiplier. ANR does not log when generated frames show.
    pub fps_shown: Option<f32>,
    pub low_1: Option<f32>,
    pub frame_ms: Option<f32>,
    pub sr_ms: Option<f32>,
    pub rr_ms: Option<f32>,
    pub fg_ms: Option<f32>,
    pub multiplier: Option<u8>,
    pub render: Option<(u32, u32)>,
    pub output: Option<(u32, u32)>,
    pub recording_since: Option<Instant>,
    pub warning: Option<String>,
    /// The game has been running for a while and ANR never wrote a log.
    pub silent: bool,
    /// The game uses a graphics API that ANR does not support.
    pub wrong_api: bool,
    /// The only thing here that comes from the driver.
    pub load: Load,
    pub history: VecDeque<f32>,
    pub updated: Option<Instant>,
    pacing_at: Option<Instant>,
    /// Last FPS from frame counts or `pacing-*.csv`: these outrank the log's `pacing` line.
    live_at: Option<Instant>,
    low_at: Option<Instant>,
    /// Super resolution and ray reconstruction.
    cost_at: [Option<Instant>; 2],
    /// Last sign of frame generation at work.
    fg_at: Option<Instant>,
    /// Per feature: seconds since midnight and frames so far, at its last count and when its FPS last changed here.
    counts: HashMap<u32, [(f64, u64); 2]>,
    /// Per feature: what it renders from and upscales to. The last one is at work.
    sizes: Vec<(u32, (u32, u32), (u32, u32))>,
}

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).expect("static pattern")
}

static RESOLUTION: LazyLock<Regex> = LazyLock::new(|| regex(r"feature (\d+): (\d+)x(\d+) to (\d+)x(\d+), flags"));
/// A game may change what it renders without a new feature. ANR logs the first 16 changes (`WxH`), and every summary
/// has the smallest and largest since the last one (`WxH to WxH`).
static SUBRECT: LazyLock<Regex> =
    LazyLock::new(|| regex(r"feature (\d+): .*render subrect (?:\d+x\d+ to )?(\d+)x(\d+)"));
static RELEASED: LazyLock<Regex> = LazyLock::new(|| regex(r"feature (\d+) released after"));
static COUNT: LazyLock<Regex> =
    LazyLock::new(|| regex(r"^\[(\d+):(\d+):([\d.]+)\].* feature (\d+): (\d+) evaluates,"));
static COST: LazyLock<Regex> = LazyLock::new(|| regex(r"evaluates,.*\bours ([\d.]+) ms GPU"));
static PACING: LazyLock<Regex> =
    LazyLock::new(|| regex(r"pacing: \d+ real frames in .*interval median ([\d.]+) p99 ([\d.]+)"));
static MULTI: LazyLock<Regex> = LazyLock::new(|| regex(r"multi-frame count \d+ \((\d+)X\) from evaluate"));
static FG_COST: LazyLock<Regex> = LazyLock::new(|| {
    regex(r"GPU ms \(medians\): frame in ([\d.]+) pair ([\d.]+), per generated frame phase ([\d.]+) out ([\d.]+), (\d+)X")
});
static RECORD_STOP: LazyLock<Regex> = LazyLock::new(|| regex(r"RECORD (\([^)]*\) )?stopped"));
static WARNING: LazyLock<Regex> = LazyLock::new(|| regex(r"ours does not run \((.*)\); fallback"));

impl Metrics {
    pub fn parse_line(&mut self, line: &str, now: Instant) {
        let num = |c: &regex::Captures, i: usize| c[i].parse::<f32>().ok();
        let size = |c: &regex::Captures, i: usize| Some((c[i].parse().ok()?, c[i + 1].parse().ok()?));
        if let Some(c) = COUNT.captures(line)
            && let (Ok(h), Ok(m), Ok(s), Ok(feature), Ok(frames)) =
                (c[1].parse::<f64>(), c[2].parse::<f64>(), c[3].parse::<f64>(), c[4].parse(), c[5].parse())
        {
            self.count(h * 3600. + m * 60. + s, feature, frames, now);
        }
        if let Some(c) = SUBRECT.captures(line)
            && let (Ok(feature), Some(render)) = (c[1].parse::<u32>(), size(&c, 2))
            && let Some(&(_, _, output)) = self.sizes.iter().find(|s| s.0 == feature)
        {
            self.resize(feature, Some((render, output)));
        }
        if let Some(c) = PACING.captures(line) {
            let (Some(median), Some(p99)) = (num(&c, 1), num(&c, 2)) else { return };
            self.fg_at = Some(now);
            self.low_1 = (p99 > 0.).then(|| 1000. / p99);
            self.low_at = Some(now);
            // Not frames over seconds: the 10 s count time in menus and before the first frame too.
            if median > 0. && self.live_at.is_none_or(|at| now.saturating_duration_since(at) > STALE) {
                self.show(Some(median));
                self.plot(median, now);
            }
        } else if let Some(c) = COST.captures(line) {
            let rr = line.split(|ch: char| !ch.is_ascii_alphanumeric()).any(|w| w == "RR");
            if let Some(ms) = num(&c, 1) {
                let slot = usize::from(rr);
                *(if rr { &mut self.rr_ms } else { &mut self.sr_ms }) = Some(ms);
                self.cost_at[slot] = Some(now);
                self.warning = None;
                self.updated = Some(now);
            }
        } else if let Some(c) = FG_COST.captures(line) {
            let (Some(a), Some(b), Some(phase), Some(out), Some(k)) =
                (num(&c, 1), num(&c, 2), num(&c, 3), num(&c, 4), c[5].parse::<u8>().ok())
            else {
                return;
            };
            self.fg_ms = Some(a + b + f32::from(k.saturating_sub(1)) * (phase + out));
            self.multiplier = Some(k);
            self.fg_at = Some(now);
            self.warning = None;
            self.updated = Some(now);
        } else if let Some(c) = MULTI.captures(line) {
            self.multiplier = c[1].parse().ok();
            self.fg_at = Some(now);
        } else if line.contains("frame generation feature released") {
            (self.multiplier, self.fg_ms) = (None, None);
        } else if let Some(c) = RESOLUTION.captures(line) {
            let Ok(feature) = c[1].parse() else { return };
            self.resize(feature, size(&c, 2).zip(size(&c, 4)));
            self.updated = Some(now);
        } else if let Some(c) = RELEASED.captures(line) {
            let Ok(feature) = c[1].parse() else { return };
            self.resize(feature, None);
        } else if line.contains("RECORD started") {
            self.recording_since.get_or_insert(now);
        } else if RECORD_STOP.is_match(line) {
            self.recording_since = None;
        } else if let Some(c) = WARNING.captures(line) {
            self.warning = Some(c[1].to_owned());
            self.updated = Some(now);
        }
    }

    /// The feature's new sizes, or `None` once the game releases it.
    fn resize(&mut self, feature: u32, sizes: Option<((u32, u32), (u32, u32))>) {
        self.sizes.retain(|s| s.0 != feature);
        self.sizes.extend(sizes.map(|(render, output)| (feature, render, output)));
        (self.render, self.output) = self.sizes.last().map(|s| (s.1, s.2)).unzip();
    }

    /// A feature runs once per frame of the game, so two counts give the time of the frames between them.
    fn count(&mut self, at: f64, feature: u32, frames: u64, now: Instant) {
        let [last, shown] = self.counts.entry(feature).or_insert([(at, frames); 2]);
        let since = |(then, before): (f64, u64)| {
            let seconds = (at - then).rem_euclid(86_400.);
            let playing = frames > before && seconds > 0. && seconds <= LIVE.as_secs_f64();
            (seconds, playing.then(|| (seconds * 1000. / (frames - before) as f64) as f32))
        };
        let ((_, latest), (age, average)) = (since(*last), since(*shown));
        *last = (at, frames);
        if age >= READABLE {
            *shown = *last;
            self.show(average);
        }
        if let Some(ms) = latest {
            self.plot(ms, now);
            self.live_at = Some(now);
        }
    }

    fn show(&mut self, ms: Option<f32>) {
        self.fps_real = ms.map(|ms| 1000. / ms);
        self.frame_ms = ms;
    }

    fn plot(&mut self, ms: f32, now: Instant) {
        if self.history.len() == HISTORY {
            self.history.pop_front();
        }
        self.history.push_back(ms);
        self.pacing_at = Some(now);
        self.updated = Some(now);
    }

    /// What to show at `now`: derived values filled in, stale measurements dropped.
    pub fn view(&self, now: Instant) -> Metrics {
        let within = |at: Option<Instant>, age| at.is_some_and(|at| now.saturating_duration_since(at) <= age);
        let fresh = |at| within(at, STALE);
        let mut m = self.clone();
        if !within(m.pacing_at, if m.pacing_at == m.live_at { LIVE } else { STALE }) {
            (m.fps_real, m.frame_ms) = (None, None);
        }
        if !fresh(m.low_at) {
            m.low_1 = None;
        }
        if !fresh(m.cost_at[0]) {
            m.sr_ms = None;
        }
        if !fresh(m.cost_at[1]) {
            m.rr_ms = None;
        }
        if !fresh(m.fg_at) {
            (m.fg_ms, m.multiplier) = (None, None);
        }
        m.fps_shown = m.fps_real.zip(m.multiplier).map(|(fps, k)| fps * f32::from(k));
        m
    }

    /// The FPS to show first, with the locale key of its name: what the player sees, or the game's own without
    /// frame generation.
    pub fn fps(&self) -> Option<(f32, &'static str)> {
        let real = self.fps_real.map(|fps| (fps, "metric.fps_real"));
        self.fps_shown.map(|fps| (fps, "metric.fps_fg")).or(real)
    }

    /// Total ANR GPU time per real frame.
    pub fn anr_ms(&self) -> Option<f32> {
        [self.sr_ms, self.rr_ms, self.fg_ms].into_iter().flatten().reduce(|a, b| a + b)
    }

    /// The lowest FPS in `history`. Stands in for the 1% low, which ANR writes only while frame generation runs.
    pub fn lowest(&self) -> Option<f32> {
        self.history.iter().copied().reduce(f32::max).map(|ms| 1000. / ms)
    }

    pub fn has_data(&self) -> bool {
        self.fps_real.is_some() || self.anr_ms().is_some() || self.render.is_some()
    }
}

/// Incremental reader of the newest matching file in one folder.
struct Tail {
    dir: PathBuf,
    prefix: &'static str,
    suffix: &'static str,
    path: PathBuf,
    offset: u64,
    partial: Vec<u8>,
    /// Last write of the newest file, when we last looked.
    modified: Option<SystemTime>,
}

/// Whether ANR ever ran from this folder.
pub fn has_log(dir: &Path) -> bool {
    Tail::new(dir, "", ".log").newest().is_some()
}

impl Tail {
    fn new(dir: &Path, prefix: &'static str, suffix: &'static str) -> Tail {
        let (path, partial) = (PathBuf::new(), Vec::new());
        Tail { dir: dir.to_owned(), prefix, suffix, path, offset: 0, partial, modified: None }
    }

    fn newest(&self) -> Option<(SystemTime, u64, PathBuf)> {
        fs::read_dir(&self.dir)
            .ok()?
            .flatten()
            .filter(|e| {
                let name = e.file_name();
                let name = name.to_string_lossy();
                name.starts_with(self.prefix) && name.ends_with(self.suffix)
            })
            .filter_map(|e| {
                // `DirEntry::metadata` is cached from the listing on Windows and lags behind a growing log.
                let meta = fs::metadata(e.path()).ok()?;
                Some((meta.modified().ok()?, meta.len(), e.path()))
            })
            .max_by_key(|(modified, ..)| *modified)
    }

    /// Turns to the newest file.
    fn look(&mut self, line: &mut impl FnMut(&str)) {
        let Some((modified, len, path)) = self.newest() else { return };
        self.modified = Some(modified);
        if path != self.path {
            let first = self.path.as_os_str().is_empty();
            // A log that was already old when we started belongs to a past session.
            let old = first && modified.elapsed().is_ok_and(|age| age > STALE);
            self.offset = if old { len } else if first { len.saturating_sub(FIRST_READ) } else { 0 };
            self.path = path;
            self.partial.clear();
            // A CSV joined midway still needs its header row.
            if self.offset > 0 && self.suffix == ".csv" {
                let mut header = String::new();
                if let Ok(file) = fs::File::open(&self.path)
                    && BufReader::new(file).read_line(&mut header).is_ok()
                {
                    line(header.trim_end());
                }
            }
        } else if len < self.offset {
            self.offset = 0;
            self.partial.clear();
        }
    }

    /// Complete lines appended since the last call. A cut line waits for the rest.
    fn read(&mut self, look: bool, line: &mut impl FnMut(&str)) {
        if look {
            self.look(line);
        }
        let Ok(mut file) = fs::File::open(&self.path) else { return };
        if file.seek(SeekFrom::Start(self.offset)).is_err() {
            return;
        }
        let Ok(read) = file.read_to_end(&mut self.partial) else { return };
        self.offset += read as u64;
        let Some(end) = self.partial.iter().rposition(|&b| b == b'\n') else { return };
        let (mut at, recent) = (0, end.saturating_sub(RECENT));
        for raw in self.partial[..end].split(|&b| b == b'\n') {
            let text = String::from_utf8_lossy(raw);
            if at >= recent || !text.contains(" evaluates,") {
                line(text.trim_end_matches('\r'));
            }
            at += raw.len() + 1;
        }
        // Not `drain`: that would keep the room of the first read.
        self.partial = self.partial.split_off(end + 1);
    }
}

#[derive(Default)]
struct CsvColumns {
    at: usize,
    interval: usize,
    index: usize,
}

/// Follows one game's logs. Call [`Monitor::poll`] ten times a second.
pub struct Monitor {
    logs: Vec<Tail>,
    csv: Vec<Tail>,
    columns: Option<CsvColumns>,
    /// `(at_ms, real_interval_ms)` of the last 10 s.
    frames: VecDeque<(f64, f32)>,
    metrics: Metrics,
    /// When we last looked for newer files.
    looked: Option<Instant>,
    /// When the game started, while it has not written a log or CSV since.
    silent_since: Option<SystemTime>,
}

impl Monitor {
    pub fn new(dirs: &[PathBuf]) -> Monitor {
        Monitor {
            logs: dirs.iter().map(|d| Tail::new(d, "", ".log")).collect(),
            csv: dirs.iter().map(|d| Tail::new(d, "pacing-", ".csv")).collect(),
            columns: None,
            frames: VecDeque::new(),
            metrics: Metrics::default(),
            looked: None,
            silent_since: None,
        }
    }

    /// Warns when the game, running since `started`, never writes a log: it did not load ANR.
    pub fn game_started(mut self, started: Option<SystemTime>) -> Monitor {
        self.silent_since = started;
        self
    }

    pub fn poll(&mut self, now: Instant) -> Metrics {
        let look = self.looked.is_none_or(|at| now.saturating_duration_since(at) >= LOOK);
        if look {
            self.looked = Some(now);
        }
        let (metrics, columns, frames) = (&mut self.metrics, &mut self.columns, &mut self.frames);
        let mut min_index = u64::MAX;
        let mut rows = Vec::new();
        for tail in &mut self.csv {
            let previous = tail.path.clone();
            tail.read(look, &mut |line| {
                let cells: Vec<&str> = line.split(',').map(str::trim).collect();
                let column = |name: &str| cells.iter().position(|c| *c == name);
                if let (Some(at), Some(interval), Some(index)) =
                    (column("at_ms"), column("real_interval_ms"), column("index"))
                {
                    *columns = Some(CsvColumns { at, interval, index });
                } else if let Some(c) = columns {
                    let cell = |i: usize| cells.get(i).and_then(|v| v.parse::<f64>().ok());
                    if let (Some(at), Some(interval), Some(index)) = (cell(c.at), cell(c.interval), cell(c.index)) {
                        min_index = min_index.min(index as u64);
                        rows.push((index as u64, at, interval as f32));
                    }
                }
            });
            if previous != tail.path {
                frames.clear();
            }
        }
        frames.extend(rows.iter().filter(|r| r.0 == min_index && r.2 > 0.).map(|r| (r.1, r.2)));
        if let Some(&(last, _)) = frames.back().filter(|_| !rows.is_empty()) {
            while frames.front().is_some_and(|f| f.0 < last - 10_000.) {
                frames.pop_front();
            }
            let half = frames.iter().rev().take_while(|f| f.0 >= last - 500.);
            let (sum, count) = half.fold((0., 0u32), |(s, n), f| (s + f.1, n + 1));
            let mut sorted: Vec<f32> = frames.iter().map(|f| f.1).collect();
            sorted.sort_by(f32::total_cmp);
            metrics.low_1 = Some(1000. / sorted[(sorted.len() - 1) * 99 / 100]);
            (metrics.low_at, metrics.live_at) = (Some(now), Some(now));
            let ms = sum / count as f32;
            metrics.show(Some(ms));
            metrics.plot(ms, now);
        }
        for tail in &mut self.logs {
            tail.read(look, &mut |line| metrics.parse_line(line, now));
        }
        let mut view = metrics.view(now);
        if let Some(since) = self.silent_since {
            if self.logs.iter().chain(&self.csv).any(|t| t.modified.is_some_and(|at| at >= since)) {
                self.silent_since = None;
            } else if since.elapsed().is_ok_and(|age| age > LOAD_GRACE) {
                view.silent = true;
                view.warning = Some(t!("warning.not_loaded").into_owned());
            }
        }
        view
    }
}
