use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    time::{Duration, Instant},
};

use anr_companion::{
    compat::{self, Build, Compat},
    config::{Config, Saved},
    covers,
    game::{self, Game, InstallKind, Layout, fields},
    glass::{Backdrop, Lens, Look, Pane},
    gpu::{self, Card, Load, Reading},
    hotkeys::{self, Action, Shortcuts},
    ini::IniFile,
    report,
    install::{self, Package, Plan},
    pad::{self, Mode, Navigator, Pad, PadKind, Press, Sony},
    risk::{self, Risk},
    state::AppState,
    steam::{self, Play},
    telemetry::{Metrics, Monitor},
    ui::material,
    updater::Latest,
    wine,
};
use sha2::{Digest, Sha256};

/// Read at run time too: a test `.exe` cross-built here runs elsewhere.
fn manifest() -> PathBuf {
    std::env::var_os("CARGO_MANIFEST_DIR").map_or_else(|| env!("CARGO_MANIFEST_DIR").into(), PathBuf::from)
}

/// A fresh directory per test, removed on drop.
struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Temp {
        let dir = std::env::temp_dir().join(format!("anr-companion-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }

    fn file(&self, path: &str, content: &[u8]) -> PathBuf {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        path
    }

    fn fixture(&self, path: &str, name: &str) -> PathBuf {
        self.file(path, &fs::read(manifest().join("tests/fixtures").join(name)).unwrap())
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn changed_lines(a: &str, b: &str) -> Vec<String> {
    assert_eq!(a.lines().count(), b.lines().count());
    a.lines().zip(b.lines()).filter(|(a, b)| a != b).map(|(_, b)| b.to_owned()).collect()
}

#[test]
fn ini_changes_only_the_asked_lines() {
    let t = Temp::new("ini");
    let anr = t.fixture("anr.ini", "anr.ini");
    let before = fs::read_to_string(&anr).unwrap();
    IniFile::update(&anr, &[(None, "sr", "0")]).unwrap();
    assert_eq!(changed_lines(&before, &fs::read_to_string(&anr).unwrap()), ["sr = 0"]);
    assert_eq!(fs::read_to_string(t.0.join("anr.ini.companion.bak")).unwrap(), before);

    // Empty values keep the file's spelling in both directions.
    IniFile::update(&anr, &[(None, "record_dir", r"D:\rec")]).unwrap();
    assert!(fs::read_to_string(&anr).unwrap().contains("record_dir = D:\\rec\n"));
    IniFile::update(&anr, &[(None, "record_dir", "")]).unwrap();
    assert!(fs::read_to_string(&anr).unwrap().contains("record_dir =\n"));

    let opti = t.fixture("OptiScaler.ini", "OptiScaler.ini");
    let before = fs::read_to_string(&opti).unwrap();
    IniFile::update(&opti, &[(Some("FrameGen"), "FGInput", "nofg")]).unwrap();
    assert_eq!(changed_lines(&before, &fs::read_to_string(&opti).unwrap()), ["FGInput=nofg"]);
}

#[test]
fn ini_keeps_crlf_bom_and_adds_missing_keys() {
    let t = Temp::new("crlf");
    let path = t.file("a.ini", "\u{feff}[A]\r\nx=1\r\n\r\n; about B\r\n[B]\r\ny=2\r\n".as_bytes());
    IniFile::update(&path, &[(Some("A"), "z", "3"), (Some("C"), "w", "4")]).unwrap();
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "\u{feff}[A]\r\nx=1\r\nz=3\r\n\r\n; about B\r\n[B]\r\ny=2\r\n[C]\r\nw=4\r\n"
    );
}

#[test]
fn ini_update_keeps_a_change_made_outside() {
    let t = Temp::new("race");
    let path = t.file("a.ini", b"a = 1\nb = 1\n");
    let loaded = IniFile::load(&path).unwrap();
    assert_eq!(loaded.get(None, "a"), Some("1"));
    fs::write(&path, "a = 1\nb = 9\n").unwrap();
    IniFile::update(&path, &[(None, "a", "2")]).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "a = 2\nb = 9\n");
}

const PACING: &str = "[12:00:01.000] [info] pacing: 600 real frames in 10.0 s, interval median 16.00 p99 25.00 max 30.00 ms";

#[test]
fn telemetry_reads_pacing_and_costs() {
    let now = Instant::now();
    let mut m = Metrics::default();
    for line in [
        "x SR feature 1: 1920x1080 to 3840x2160, flags 0x2b, quality 1, ours",
        "x SR feature 1: 120 evaluates, 0 skipped, ours 1.234 ms GPU (median of 120)",
        "x RR feature 2: 120 evaluates, ours 2.000 ms GPU (median of 120)",
        "multi-frame count 3 (4X) from evaluate 7",
        "GPU ms (medians): frame in 1.0 pair 2.0, per generated frame phase 0.5 out 0.25, 4X",
        PACING,
    ] {
        m.parse_line(line, now);
    }
    let v = m.view(now);
    assert_eq!((v.fps_real, v.fps_shown, v.low_1), (Some(62.5), Some(250.), Some(40.)));
    assert_eq!((v.sr_ms, v.rr_ms, v.fg_ms), (Some(1.234), Some(2.0), Some(3.0 + 3.0 * 0.75)));
    assert_eq!((v.render, v.output), (Some((1920, 1080)), Some((3840, 2160))));

    let stale = m.view(now + Duration::from_secs(26));
    assert_eq!((stale.fps_real, stale.fps_shown, stale.sr_ms, stale.fg_ms), (None, None, None, None));

    m.parse_line("x RECORD started", now);
    assert!(m.recording_since.is_some());
    m.parse_line("x RECORD (D3D12, x) stopped (key): 3 s in y", now);
    assert!(m.recording_since.is_none());
    m.parse_line("x SR feature 1: ours does not run (no program (1x1)); fallback nvidia", now);
    assert_eq!(m.warning.as_deref(), Some("no program (1x1)"));

    let mut sr_only = Metrics::default();
    sr_only.parse_line("SR feature 1: 5 evaluates, ours 1.0 ms GPU (median of 5)", now);
    assert_eq!(sr_only.view(now).fps_real, None);
}

#[test]
fn telemetry_measures_fps_from_frame_counts() {
    let now = Instant::now();
    let count = |time: &str, feature: &str, frames: u32| {
        format!("[{time}] {feature}: {frames} evaluates, 0 failed, 1 resets; ours 5.454 ms GPU (median of 120)")
    };
    let fps = |m: &Metrics, at| m.view(at).fps_real.map(f32::round);
    let mut m = Metrics::default();
    m.parse_line(&count("23:59:59.700", "RR feature 1", 1000), now);
    assert_eq!(fps(&m, now), None);
    // Across midnight.
    m.parse_line(&count("00:00:00.200", "RR feature 1", 1030), now);
    assert_eq!(fps(&m, now), Some(60.));
    // Another feature has its own count.
    m.parse_line(&count("00:00:00.300", "SR feature 2", 5), now);
    m.parse_line(&count("00:00:00.800", "SR feature 2", 50), now);
    assert_eq!(fps(&m, now), Some(90.));
    // The 10 s average does not replace it, but brings the 1% low.
    m.parse_line("[00:00:00.900] [info] multi-frame count 2 (3X) from evaluate 1", now);
    m.parse_line(PACING, now);
    let v = m.view(now);
    assert_eq!((fps(&m, now), v.low_1), (Some(90.), Some(40.)));
    // What the player sees comes first, while frame generation runs.
    let main = |v: Metrics| v.fps().map(f32::round);
    assert_eq!(main(v), Some(270.));
    m.parse_line("[00:00:01.000] [info] frame generation feature released", now);
    assert_eq!(main(m.view(now)), Some(90.));
    // A pause is not a slow frame, and the last number does not outlive it.
    let later = now + Duration::from_secs(20);
    assert_eq!(fps(&m, later), None);
    m.parse_line(&count("00:00:20.800", "SR feature 2", 51), later);
    assert_eq!(fps(&m, later), None);
    m.parse_line(&count("00:00:21.300", "SR feature 2", 66), later);
    assert_eq!(fps(&m, later), Some(30.));
    // Without frame generation the 1% low runs out, the lowest FPS does not.
    let off = m.view(now + Duration::from_secs(26));
    assert_eq!((off.low_1, off.lowest().map(f32::round)), (None, Some(30.)));
}

#[test]
fn telemetry_charts_every_count_but_changes_the_number_twice_a_second() {
    let mut now = Instant::now();
    let mut m = Metrics::default();
    let (mut tenths, mut frames) = (0, 1000);
    let mut play = |m: &mut Metrics, drawn: u32| {
        (tenths, frames, now) = (tenths + 1, frames + drawn, now + Duration::from_millis(100));
        let time = format!("00:00:{:02}.{}00", tenths / 10, tenths % 10);
        m.parse_line(&format!("[{time}] SR feature 1: {frames} evaluates, 0 failed, 1 resets; ours 1.2 ms GPU"), now);
        m.view(now)
    };
    for _ in 0..6 {
        play(&mut m, 10);
    }
    // From 100 FPS to 20: in the chart at once, in the number once it was up for half a second.
    let seen: Vec<_> = (0..5).map(|_| play(&mut m, 2)).collect();
    assert_eq!(seen[0].history.back().map(|ms| ms.round()), Some(50.));
    let numbers: Vec<_> = seen.iter().map(|v| v.fps_real.unwrap().round()).collect();
    assert_eq!(numbers, [100., 100., 100., 100., 20.]);
}

#[test]
fn telemetry_follows_a_resolution_change() {
    let now = Instant::now();
    let mut m = Metrics::default();
    let mut after = |line: &str| {
        m.parse_line(line, now);
        let v = m.view(now);
        v.render.zip(v.output).map(|(render, output)| (render.1, output.1))
    };
    let summary = |feature: u32, sizes: &str| {
        format!("SR feature {feature}: 60 evaluates, 0 failed, 1 resets; ours 1.200 ms GPU (median of 60), render subrect {sizes}")
    };
    // The size of a feature whose creation was not seen is unknown.
    assert_eq!(after(&summary(1, "1024x576 to 1024x576")), None);
    assert_eq!(after("SR feature 1: 1024x576 to 2048x1152, flags 0x2b, quality 0, ours"), Some((576, 1152)));
    // Another quality in the same feature: a line of its own, and later only the summaries.
    assert_eq!(after("SR feature 1: evaluate 900: render subrect 1366x768 (was 1024x576)"), Some((768, 1152)));
    assert_eq!(after(&summary(1, "1024x576 to 1180x664")), Some((664, 1152)));
    // Another output is a new feature. The old one's last summary comes with its release.
    assert_eq!(after("SR feature 2: 1280x720 to 2560x1440, flags 0x2b, quality 1, ours"), Some((720, 1440)));
    after(&summary(1, "1180x664 to 1180x664"));
    assert_eq!(after("SR feature 1 released after 960 evaluates"), Some((720, 1440)));
    // Upscaling off.
    assert_eq!(after("SR feature 2 released after 60 evaluates"), None);
}

#[test]
fn telemetry_tail_handles_cut_lines_and_new_logs() {
    let t = Temp::new("tail");
    let log = t.file("anr/a.log", b"");
    let mut monitor = Monitor::new(&[t.0.join("anr")]);
    // It looks for another log twice a second.
    let later = Instant::now() + Duration::from_secs(1);
    let (head, rest) = PACING.split_at(40);
    let mut file = fs::OpenOptions::new().append(true).open(&log).unwrap();
    write!(file, "{head}").unwrap();
    assert_eq!(monitor.poll(Instant::now()).fps_real, None);
    write!(file, "{rest}\r\n").unwrap();
    assert_eq!(monitor.poll(Instant::now()).fps_real, Some(62.5));

    std::thread::sleep(Duration::from_millis(20));
    t.file("anr/b.log", PACING.replace("median 16.00", "median 32.00").as_bytes());
    fs::OpenOptions::new().append(true).open(t.0.join("anr/b.log")).unwrap().write_all(b"\n").unwrap();
    assert_eq!(monitor.poll(later).fps_real, Some(31.25));
}

#[test]
fn telemetry_warns_when_the_game_never_loads_anr() {
    let t = Temp::new("not-loaded");
    let log = t.file("anr/anr-1.log", b"");
    let ago = |secs| std::time::SystemTime::now() - Duration::from_secs(secs);
    fs::File::options().write(true).open(&log).unwrap().set_modified(ago(3600)).unwrap();
    let monitor = |started| Monitor::new(&[t.0.join("anr")]).game_started(started);
    let warning = |m: &mut Monitor| m.poll(Instant::now()).warning;
    let warning_later = |m: &mut Monitor| m.poll(Instant::now() + Duration::from_secs(1)).warning;

    // Still loading, or the start time is unknown.
    assert_eq!(warning(&mut monitor(Some(ago(5)))), None);
    assert_eq!(warning(&mut monitor(None)), None);
    // Only a previous session's log: warn until this one writes.
    let mut silent = monitor(Some(ago(120)));
    assert!(warning(&mut silent).is_some());
    fs::write(&log, b"loaded\n").unwrap();
    assert_eq!(warning_later(&mut silent), None);
}

#[test]
fn telemetry_csv_outranks_the_log() {
    let t = Temp::new("csv");
    let mut rows = String::from("at_ms,real_interval_ms,cpu_ms,index,count\n");
    for i in 0..100 {
        rows += &format!("{},10.0,1,0,2\n{},99.0,1,1,2\n", i * 10, i * 10 + 5);
    }
    t.file("anr/pacing-1.csv", rows.as_bytes());
    t.file("anr/a.log", format!("{PACING}\n").as_bytes());
    let m = Monitor::new(&[t.0.join("anr")]).poll(Instant::now());
    assert_eq!((m.fps_real, m.frame_ms, m.history.len()), (Some(100.), Some(10.), 1));
}

fn exe(t: &Temp, path: &str, size: usize) {
    t.file(path, &vec![0; size]);
}

#[test]
fn game_detects_each_install_kind() {
    let cases = [
        ("none", None, InstallKind::None),
        ("standalone", Some("anr/anr.ini"), InstallKind::Standalone),
        ("opti", Some("OptiScaler/anr_optiscaler_install.json"), InstallKind::OptiScaler),
        (
            "addon",
            Some("OptiScaler/custom/Apex Neural Rendering/anr_optiscaler_addon.json"),
            InstallKind::OptiScalerAddon,
        ),
        ("beta", Some("OptiScaler/nr_fg_install.json"), InstallKind::BetaOptiScaler),
        (
            "beta-addon",
            Some("OptiScaler/custom/Apex Neural Rendering FG/nr_fg_install.json"),
            InstallKind::BetaAddon,
        ),
    ];
    for (name, marker, kind) in cases {
        let t = Temp::new(name);
        exe(&t, "bin/game.exe", 10);
        exe(&t, "bin/launcher.exe", 1000);
        t.file("bin/nvngx_dlss.dll", b"");
        t.file("EasyAntiCheat/x", b"");
        if let Some(marker) = marker {
            t.file(&format!("bin/{marker}"), b"{}");
        }
        let game = Game::inspect(None, name.into(), t.0.clone(), None, true).unwrap();
        assert_eq!(game.exe_dir, t.0.join("bin"), "{name}");
        assert_eq!(game.kind, kind, "{name}");
        assert!(game.has_dlss() && game.anti_cheat, "{name}");
        assert_eq!(game.layout().anr_inis().len(), match kind {
            InstallKind::None => 0,
            InstallKind::Standalone | InstallKind::BetaOptiScaler | InstallKind::BetaAddon => 1,
            _ => 2,
        });
    }
}

/// A `globalgamemanagers` the way Unity writes it, with what precedes the API list cut short.
fn unity_settings(version: u32, apis: &[u32]) -> Vec<u8> {
    let words = |values: &[u32]| values.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
    let mut settings = words(&[10]);
    settings.extend(b"2022.3.8f1\0\0");
    settings.extend(words(&[0, apis.len() as u32]));
    settings.extend(words(apis));

    let wide = version >= 22;
    let mut meta = b"2022.3.8f1\0".to_vec();
    meta.extend(words(&[19]));
    meta.push(0);
    meta.extend(words(&[3]));
    for (class, hashes) in [(129u32, 16), (114, 32), (141, 16)] {
        meta.extend(class.to_le_bytes());
        meta.extend(vec![0xAB; 3 + hashes]);
    }
    meta.extend(words(&[2]));
    let header = if wide { 48 } else { 20 };
    for (start, size, kind) in [(0u32, 8, 0u32), (8, settings.len() as u32, 2)] {
        meta.resize((header + meta.len()).next_multiple_of(4) - header, 0);
        meta.extend(1u64.to_le_bytes());
        meta.extend(start.to_le_bytes());
        meta.extend(if wide { vec![0; 4] } else { vec![] });
        meta.extend(words(&[size, kind]));
    }

    let objects = (header + meta.len()) as u32;
    let mut file = vec![0; header];
    file[8..12].copy_from_slice(&version.to_be_bytes());
    let at = if wide { 36 } else { 12 };
    file[at..at + 4].copy_from_slice(&objects.to_be_bytes());
    file.extend(meta);
    file.extend([0xCD; 8]);
    file.extend(settings);
    file
}

#[test]
fn compat_reads_what_a_unity_game_was_built_for() {
    let t = Temp::new("unity");
    let build = |settings: &[u8]| {
        t.file("Game_Data/globalgamemanagers", settings);
        compat::build(&t.0)
    };
    for version in [21, 22, 23] {
        for (apis, expected) in [
            (&[2][..], Build::Old),
            (&[2, 17], Build::Old),
            (&[18, 2], Build::Modern),
            (&[21], Build::Modern),
            (&[2, 18], Build::Optional("-force-d3d12")),
            (&[2, 21], Build::Optional("-force-vulkan")),
            // The end of this one also reads as the list `[17, 21]`.
            (&[18, 2, 17, 21], Build::Modern),
        ] {
            assert_eq!(build(&unity_settings(version, apis)), Some(expected), "{version} {apis:?}");
        }
    }
    // Damaged or unknown files say nothing, and never panic.
    let good = unity_settings(22, &[2]);
    for end in 0..good.len() {
        assert_eq!(build(&good[..end]), None, "{end}");
    }
    assert_eq!(build(&[0xFF; 400]), None);
    assert_eq!(compat::build(&t.0.join("nowhere")), None);
}

#[test]
fn compat_reads_the_running_game() {
    let api = |names: &[&str]| compat::modern_api(&names.iter().map(|n| n.to_string()).collect::<Vec<_>>());
    assert_eq!(api(&["ntdll.dll"]), None);
    assert_eq!(api(&["dxgi.dll", "D3D11.dll", "nvngx_dlss.dll"]), Some(false));
    assert_eq!(api(&["d3d11.dll", "D3D12.dll"]), Some(true));
    assert_eq!(api(&["vulkan-1.dll"]), Some(true));
    // An overlay's Vulkan, or a Vulkan game with DirectX around: no guess.
    assert_eq!(api(&["d3d11.dll", "vulkan-1.dll"]), None);
}

#[test]
fn compat_warns_about_the_wrong_graphics_api() {
    let t = Temp::new("compat");
    let game = |name: &str, apis: Option<&[u32]>, installed: bool| {
        exe(&t, &format!("{name}/game.exe"), 10);
        exe(&t, &format!("{name}/UnityCrashHandler64.exe"), 20);
        if let Some(apis) = apis {
            t.file(&format!("{name}/game_Data/globalgamemanagers"), &unity_settings(22, apis));
        }
        if installed {
            t.fixture(&format!("{name}/anr/anr.ini"), "anr.ini");
        }
        Game::inspect(Some(name.into()), name.into(), t.0.join(name), None, true).unwrap()
    };
    let games = || {
        vec![
            game("dx11", Some(&[2]), true),
            game("both", Some(&[2, 18]), true),
            game("other", None, true),
            game("bare", None, false),
        ]
    };
    let mut state = AppState::new(t.0.join("config.toml"));
    state.set_games(games());
    assert_eq!(state.compat("dx11"), Compat::Never);
    assert_eq!(state.compat("both"), Compat::Switch(Some("-force-d3d12")));
    assert_eq!(state.compat("other"), Compat::Unknown);

    let run = |state: &mut AppState, name: &str, modern: Option<bool>| {
        let (exe, crash) = (t.0.join(name).join("game.exe"), t.0.join(name).join("UnityCrashHandler64.exe"));
        state.set_processes([].into_iter());
        state.set_processes([(8, crash.as_path()), (7, exe.as_path())].into_iter());
        assert!(!state.set_api(8, &crash, true), "a crash handler is not the game");
        if let Some(modern) = modern {
            state.set_api(7, &exe, modern);
        }
        state.poll_metrics();
        state.metrics.wrong_api
    };
    // Never: from the start, and also when forced into DirectX 12.
    assert!(run(&mut state, "dx11", None));
    assert_eq!(state.current, Some(("dx11".into(), 7)));
    assert!(run(&mut state, "dx11", Some(true)));
    // The others: only once this run showed the wrong one.
    assert!(!run(&mut state, "both", None));
    assert!(run(&mut state, "both", Some(false)));
    assert!(!run(&mut state, "both", Some(true)));
    assert_eq!(state.compat("both"), Compat::Works);
    assert!(run(&mut state, "other", Some(false)));
    assert_eq!(state.compat("other"), Compat::Switch(None));
    assert!(!run(&mut state, "other", None), "last time says nothing about this run");

    // Learned before installing, and remembered.
    assert!(state.set_api(9, &t.0.join("bare/game.exe"), false));
    let mut again = AppState::new(t.0.join("config.toml"));
    again.set_games(games());
    assert_eq!(again.compat("bare"), Compat::Switch(None));
}

#[test]
fn game_prefers_the_shipping_exe() {
    let t = Temp::new("shipping");
    exe(&t, "Engine/big.exe", 1000);
    exe(&t, "G/Binaries/Win64/G-Win64-Shipping.exe", 10);
    assert_eq!(anr_companion::game::find_exe_dir(&t.0), Some(t.0.join("G/Binaries/Win64")));
    let dir = t.0.join("G/Binaries/Win64");
    exe(&t, "G/Binaries/Win64/setup.exe", 2000);
    assert_eq!(anr_companion::game::launch_exe(&dir), Some(dir.join("G-Win64-Shipping.exe")));
    assert_eq!(anr_companion::game::launch_exe(&t.0), None);
}

#[test]
fn added_games_show_what_was_found_and_stay() {
    let t = Temp::new("add");
    // As Hogwarts Legacy keeps it, nine levels down.
    let dlss = t.file("Epic/Wizards/Engine/Plugins/Runtime/Nvidia/DLSS/Binaries/ThirdParty/Win64/nvngx_dlss.dll", b"");
    exe(&t, "Epic/Wizards/Phoenix/Binaries/Win64/Wizards-Win64-Shipping.exe", 10);
    exe(&t, "Epic/Tools/setup.exe", 10);
    exe(&t, "Epic/Retro/bin/retro.exe", 10);
    exe(&t, "game/bin/game.exe", 10);
    let wizards = Game::picked(t.0.join("Epic/Wizards")).unwrap();
    assert_eq!((wizards.name.as_str(), &wizards.dlss), ("Wizards", &vec![dlss]));
    assert_eq!(wizards.exe_dir, t.0.join("Epic/Wizards/Phoenix/Binaries/Win64"));
    assert!(Game::picked(t.0.join("Epic/Tools")).is_none(), "an installer is no game");
    assert!(!Game::picked(t.0.join("Epic/Retro")).unwrap().has_dlss());

    let mut state = one_game(&t);
    let id = state.add_game(wizards);
    assert_eq!(state.game(&id).unwrap().name, "Wizards");
    // The same game by its other folders, and a Steam game by any of its own: nothing new.
    assert_eq!(state.add_game(Game::picked(t.0.join("Epic/Wizards/Phoenix")).unwrap()), id);
    assert_eq!(state.add_game(Game::picked(t.0.join("game/bin")).unwrap()), "g");
    assert_eq!(state.games.len(), 2);
    let saved = AppState::new(t.0.join("config.toml")).manual_games();
    assert_eq!(saved, [("Wizards".into(), t.0.join("Epic/Wizards"), None)]);
}

const STANDALONE: &str = "anr/anr_standalone_install.json";

/// A state with one Steam game in `t`, and what has to change in it.
fn one_game(t: &Temp) -> AppState {
    let mut state = AppState::new(t.0.join("config.toml"));
    let game = Game::inspect(Some("g".into()), "g".into(), t.0.join("game"), None, false).unwrap();
    state.set_games(vec![game]);
    state
}

fn paths(dir: &std::path::Path, names: &[&str]) -> Vec<String> {
    names.iter().map(|n| dir.join(n).display().to_string()).collect()
}

/// Space Marine 2: a big installer sits below the game's folder, and ANR once went there.
#[test]
fn repair_moves_anr_out_of_the_wrong_folder() {
    let t = Temp::new("space-marine");
    let bin = t.0.join("game/client_pc/root/bin/pc");
    exe(&t, "game/client_pc/root/bin/pc/Game 2 - Retail.exe", 10);
    exe(&t, "game/client_pc/root/bin/pc/crash_reporter.exe", 20);
    exe(&t, "game/client_pc/root/bin/pc/EpicOnlineServices/EpicOnlineServicesInstaller.exe", 2000);
    let state = one_game(&t);
    assert_eq!((&state.games[0].exe_dir, state.repair("g")), (&bin, None));

    t.fixture("game/client_pc/root/bin/pc/EpicOnlineServices/anr/anr.ini", "anr.ini");
    t.file(&format!("game/client_pc/root/bin/pc/EpicOnlineServices/{STANDALONE}"), b"{}");
    let state = one_game(&t);
    assert_eq!((&state.games[0].exe_dir, state.games[0].kind), (&bin, InstallKind::None));
    let plan = Plan {
        install: Some((Package::OptiScalerFull, Some("dxgi.dll"))),
        remove: vec![bin.join("EpicOnlineServices")],
    };
    assert_eq!(state.repair("g"), Some(plan));
    assert!(state.repairs_itself("g"));

    // A second ANR in the right place only leaves the stray one to take out.
    t.file("game/client_pc/root/bin/pc/OptiScaler/anr_optiscaler_install.json", b"{}");
    assert_eq!(one_game(&t).repair("g").unwrap().install, None);

    // With an anti-cheat the user decides.
    exe(&t, "game/start_protected_game.exe", 9000);
    let state = one_game(&t);
    assert_eq!(state.games[0].exe_dir, bin);
    assert!(state.games[0].anti_cheat && !state.repairs_itself("g"));
}

/// The Witcher 3: a DirectX 11 build beside the one with DLSS, and ANR alone, which the game turns away.
#[test]
fn repair_replaces_anr_the_game_does_not_accept() {
    let t = Temp::new("witcher");
    let bin = t.0.join("game/bin/x64_dx12");
    exe(&t, "game/bin/x64/witcher3.exe", 200);
    exe(&t, "game/bin/x64_dx12/witcher3.exe", 100);
    t.file("game/bin/x64_dx12/nvngx_dlss.dll", b"");
    t.fixture("game/bin/x64_dx12/anr/anr.ini", "anr.ini");
    t.file(&format!("game/bin/x64_dx12/{STANDALONE}"), b"{}");
    let mut state = one_game(&t);
    assert_eq!((&state.games[0].exe_dir, state.games[0].kind), (&bin, InstallKind::Standalone));
    assert_eq!(state.repair("g"), None, "nobody knows yet what it draws with");

    // The DLSS of the game is up, but NGX is the driver's.
    let exe = bin.join("witcher3.exe");
    let mut modules = paths(&bin, &["witcher3.exe", "nvngx_dlss.dll"]);
    modules.extend([r"C:\Windows\System32\d3d12.dll".into(), r"C:\Windows\DriverStore\_nvngx.dll".into()]);
    state.set_processes([(7, exe.as_path())].into_iter());
    assert!(state.inspect(7, &exe, &modules, false, true));
    assert_eq!(state.silence(), "warning.not_loaded", "too early to tell");
    state.inspect(7, &exe, &modules, true, true);
    assert_eq!(state.silence(), "warning.refused");
    let plan = |name| Some(Plan { install: Some((Package::OptiScalerFull, Some(name))), remove: vec![bin.clone()] });
    assert_eq!(state.repair("g"), plan("dxgi.dll"));
    // Another program's library keeps its name.
    t.file("game/bin/x64_dx12/dxgi.dll", b"reshade");
    assert_eq!(state.repair("g"), plan("winmm.dll"));

    // A game that does take it in keeps it, also once an update deleted the logs.
    let mut lucky = one_game(&t);
    lucky.set_processes([(7, exe.as_path())].into_iter());
    modules.extend(paths(&bin, &["_nvngx.dll"]));
    lucky.inspect(7, &exe, &modules, true, true);
    assert_eq!((lucky.silence(), lucky.repair("g")), ("warning.dlss_off", None));
    let log = t.file("game/bin/x64_dx12/anr/anr-1.log", b"");
    assert_eq!(state.repair("g"), None);
    fs::remove_file(log).unwrap();
    assert!(state.repair("g").is_some());

    // DirectX 11 only: OptiScaler would not help, and would change how the game looks.
    state.config.games.get_mut("g").unwrap().modern_api = Some(false);
    assert_eq!(state.repair("g"), None);
}

#[test]
fn repair_tries_every_name_of_optiscaler() {
    let t = Temp::new("proxies");
    let dir = t.0.join("game");
    exe(&t, "game/game.exe", 10);
    let exe = dir.join("game.exe");
    let mut state = one_game(&t);
    let mut tried = Vec::new();
    loop {
        let name = state.package(&state.games[0], false).and_then(|(_, name)| name);
        let Some(name) = name else { break };
        tried.push(name);
        // As the official script leaves it.
        t.file("game/OptiScaler/anr_optiscaler_install.json", format!(r#"{{"proxy": "{name}"}}"#).as_bytes());
        t.file("game/OptiScaler.ini", b"");
        state.refresh_game("g");
        state.set_processes([(7, exe.as_path())].into_iter());
        let modules = [r"C:\Windows\System32\d3d12.dll".to_owned(), format!(r"C:\Windows\System32\{name}")];
        assert!(!state.inspect(7, &exe, &modules[1..], true, true), "not drawing yet");
        assert_eq!(state.repair("g"), None);
        state.inspect(7, &exe, &modules, true, true);
        // The next name, if there is one, in place of this install.
        let next = state.repair("g");
        assert_eq!(state.silence(), if next.is_some() { "warning.refused" } else { "warning.no_way" });
        assert_eq!(next.map(|p| p.remove), (tried.len() < 3).then(|| vec![dir.clone()]));
        state.set_processes([].into_iter());
    }
    assert_eq!(tried, ["dxgi.dll", "winmm.dll", "version.dll"]);

    // Seen loaded after all, by a path in other letters.
    state.set_processes([(8, exe.as_path())].into_iter());
    let loaded = [paths(&dir, &["VERSION.dll"]), vec!["d3d12.dll".into()]].concat();
    state.inspect(8, &exe, &loaded, false, true);
    assert_eq!((state.silence(), state.repair("g")), ("warning.dlss_off", None));

    // Somebody else's OptiScaler only gets ANR added.
    fs::remove_dir_all(dir.join("OptiScaler")).unwrap();
    state.refresh_game("g");
    assert_eq!(state.package(&state.games[0], false), Some((Package::OptiScalerAddon, None)));
    assert_eq!(state.package(&state.games[0], true), Some((Package::BetaAddon, None)));
}

#[test]
fn running_games_teach_where_they_are() {
    let t = Temp::new("learn");
    exe(&t, "game/tools/editor.exe", 900);
    exe(&t, "game/bin/game.exe", 10);
    exe(&t, "game/launcher.exe", 10);
    let (tools, bin) = (t.0.join("game/tools"), t.0.join("game/bin"));
    let game = bin.join("game.exe");
    let dlss = paths(&bin, &["sl.interposer.dll"]);
    let mut state = one_game(&t);
    assert_eq!(state.games[0].exe_dir, tools);

    // Another program of the game, or its launcher, teaches nothing.
    assert!(!state.inspect(1, &game, &["d3d12.dll".into()], true, true));
    assert!(!state.inspect(2, &t.0.join("game/launcher.exe"), &dlss, true, true));
    assert!(!state.inspect(3, &t.0.join("elsewhere.exe"), &dlss, true, true));
    assert_eq!(state.games[0].exe_dir, tools);
    assert!(state.inspect(1, &game, &dlss, false, false));
    assert_eq!(state.games[0].exe_dir, bin);
    assert_eq!(one_game(&t).games[0].exe_dir, bin, "remembered");

    // An anti-cheat hides the libraries: only a game that stays in front counts, and only once ANR is in it.
    fs::remove_file(t.0.join("config.toml")).unwrap();
    t.file("game/EasyAntiCheat/x", b"");
    assert!(!one_game(&t).inspect(1, &game, &[], true, true), "left alone");
    t.fixture("game/tools/anr/anr.ini", "anr.ini");
    t.file(&format!("game/tools/{STANDALONE}"), b"{}");
    let mut state = one_game(&t);
    assert!(!state.inspect(1, &game, &[], false, true) && !state.inspect(1, &game, &[], true, false));
    assert!(state.inspect(1, &game, &[], true, true));
    assert_eq!((&state.games[0].exe_dir, state.repair("g").unwrap().remove), (&bin, vec![tools]));
    // Once ANR sits in the right place, the anti-cheat is what keeps it out.
    t.file("game/bin/OptiScaler/anr_optiscaler_install.json", b"{}");
    state.refresh_game("g");
    state.set_processes([(1, game.as_path())].into_iter());
    state.inspect(1, &game, &[], true, true);
    assert_eq!(state.silence(), "warning.anti_cheat");
    assert!(state.config.games["g"].refused.is_empty());
}

#[test]
fn settings_survive_a_change_of_package() {
    let t = Temp::new("carry");
    let sr = t.fixture("old/anr/anr.ini", "anr.ini");
    let old = Layout::of(&t.0.join("old"), InstallKind::Standalone);
    IniFile::update(&sr, &[(None, "sr", "0"), (None, "fg", "0"), (None, "max_generated", "2")]).unwrap();
    let base = "new/OptiScaler/custom/Apex Neural Rendering";
    t.fixture(&format!("{base}/dlss/anr_sr.ini"), "anr_sr.ini");
    t.fixture(&format!("{base}/dlssg/nr_fg.ini"), "nr_fg.ini");
    t.fixture("new/OptiScaler.ini", "OptiScaler.ini");
    let (kind, new) = (InstallKind::OptiScaler, Layout::of(&t.0.join("new"), InstallKind::OptiScaler));
    let read = |id| fields(kind).find(|f| f.id == id).unwrap().read(&new).unwrap();
    let upscaler = read("dx12");
    let settings = game::settings(InstallKind::Standalone, &old);
    game::restore(kind, &new, &settings);
    // A limit on its own stays a limit behind OptiScaler.
    assert_eq!(["sr", "rr", "fg", "multiplier", "dx12"].map(read), ["0", "1", "None", "limit2", &upscaler]);
    // Back on, too.
    IniFile::update(&sr, &[(None, "fg", "1")]).unwrap();
    game::restore(kind, &new, &game::settings(InstallKind::Standalone, &old));
    assert_eq!(read("fg"), "Apex Neural Rendering");
}

/// Downloads the real packages and runs the official scripts, on the two broken installs people had:
/// `cargo test --test logic -- --ignored real_packages`, with PowerShell as `powershell`.
#[test]
#[ignore = "downloads ANR and needs PowerShell"]
fn real_packages_repair_real_installs() {
    let t = Temp::new("real");
    exe(&t, "game/bin/game.exe", 10);
    exe(&t, "game/bin/Services/tool.exe", 10);
    t.file("game/bin/nvngx_dlss.dll", b"");
    let (root, bin) = (t.0.join("game"), t.0.join("game/bin"));
    let progress = std::sync::atomic::AtomicU32::new(0);
    let carry_out = |plan: &Plan, dir: &PathBuf| plan.carry_out(dir, &root, &progress).unwrap();
    let standalone = Plan { install: Some((Package::Standalone, None)), remove: vec![] };

    // In the wrong folder, with a setting of the user's.
    carry_out(&standalone, &bin.join("Services"));
    IniFile::update(&bin.join("Services/anr/anr.ini"), &[(None, "sr", "0"), (None, "fg", "0")]).unwrap();
    let mut state = one_game(&t);
    assert_eq!((state.games[0].kind, state.games[0].strays().count()), (InstallKind::None, 1));
    let tag = carry_out(&state.repair("g").unwrap(), &bin).unwrap();
    state.installed("g", tag);
    assert_eq!((state.games[0].kind, state.repair("g")), (InstallKind::OptiScaler, None));
    assert!(!bin.join("Services/anr").exists() && !bin.join("Services/_nvngx.dll").exists());
    assert!(bin.join("dxgi.dll").is_file());
    let read = |state: &AppState, id| {
        let game = &state.games[0];
        fields(game.kind).find(|f| f.id == id).unwrap().read(&game.layout()).unwrap()
    };
    assert_eq!(["sr", "fg", "vulkan"].map(|id| read(&state, id)), ["0", "None", "Apex Neural Rendering"]);

    // The game never loads dxgi.dll: the next name, and the settings stay.
    state.config.games.get_mut("g").unwrap().refused = vec!["dxgi.dll".into()];
    let tag = carry_out(&state.repair("g").unwrap(), &bin).unwrap();
    state.installed("g", tag);
    assert!(!bin.join("dxgi.dll").exists() && bin.join("winmm.dll").is_file());
    assert_eq!((read(&state, "sr"), state.repair("g")), ("0".into(), None));

    // Everything out again.
    carry_out(&Plan { install: None, remove: vec![bin.clone()] }, &bin);
    state.uninstalled("g");
    assert_eq!(state.games[0].kind, InstallKind::None);

    // ANR on its own, in the right folder.
    let tag = carry_out(&standalone, &bin).unwrap();
    state.installed("g", tag);
    state.config.games.get_mut("g").unwrap().modern_api = Some(true);
    state.config.games.get_mut("g").unwrap().refused.clear();
    carry_out(&state.repair("g").unwrap(), &bin);
    state.refresh_game("g");
    assert_eq!((state.games[0].kind, state.repair("g")), (InstallKind::OptiScaler, None));
    assert!(!bin.join("_nvngx.dll").exists() && !bin.join("anr").exists() && bin.join("dxgi.dll").is_file());
}

/// The app reads the libraries of a real process, by full path.
#[cfg(windows)]
#[test]
fn windows_lists_the_libraries_of_a_process() {
    let modules = anr_companion::platform::modules(std::process::id());
    let me = std::env::current_exe().unwrap();
    assert!(modules.iter().any(|m| PathBuf::from(m) == me), "{modules:?}");
    assert!(modules.iter().any(|m| m.to_ascii_lowercase().ends_with(r"\system32\kernel32.dll")), "{modules:?}");
}

#[test]
fn game_fields_write_the_right_files() {
    let t = Temp::new("fields");
    exe(&t, "game.exe", 10);
    t.file("OptiScaler/anr_optiscaler_install.json", b"{}");
    let base = "OptiScaler/custom/Apex Neural Rendering";
    let sr = t.fixture(&format!("{base}/dlss/anr_sr.ini"), "anr_sr.ini");
    let fg = t.fixture(&format!("{base}/dlssg/nr_fg.ini"), "nr_fg.ini");
    let opti = t.fixture("OptiScaler.ini", "OptiScaler.ini");
    let game = Game::inspect(None, "g".into(), t.0.clone(), None, true).unwrap();
    let layout = game.layout();
    let field = |id| fields(game.kind).find(|f| f.id == id).unwrap();

    field("auto_dumps").write(&layout, "0").unwrap();
    for path in [&sr, &fg] {
        assert_eq!(IniFile::load(path).unwrap().get(None, "auto_dumps"), Some("0"));
    }
    let get = |key| IniFile::load(&opti).unwrap().get(Some("FrameGen"), key).map(str::to_owned);
    field("fg").write(&layout, "None").unwrap();
    assert_eq!(get("FGNvngxReplacement").as_deref(), Some("None"));
    field("fg").write(&layout, "Apex Neural Rendering").unwrap();
    assert_eq!(get("FGInput").as_deref(), Some("nvngxfg"));
    assert_eq!(get("FGNvngxReplacement").as_deref(), Some("Apex Neural Rendering"));
    field("fps_limit").write(&layout, "0").unwrap();
    assert_eq!(field("fps_limit").read(&layout).as_deref(), Some("auto"));
}

#[test]
fn a_chosen_multiplier_replaces_what_the_game_asks_for() {
    let t = Temp::new("multiplier");
    let install = |dir: &str| {
        let base = format!("{dir}/OptiScaler/custom/Apex Neural Rendering");
        t.fixture(&format!("{base}/dlss/anr_sr.ini"), "anr_sr.ini");
        let fg = t.fixture(&format!("{base}/dlssg/nr_fg.ini"), "nr_fg.ini");
        let opti = t.fixture(&format!("{dir}/OptiScaler.ini"), "OptiScaler.ini");
        (Layout::of(&t.0.join(dir), InstallKind::OptiScaler), fg, opti)
    };
    let (layout, fg, opti) = install("game");
    let field = fields(InstallKind::OptiScaler).find(|f| f.id == "multiplier").unwrap();
    let read = |layout: &Layout| field.read(layout).unwrap();
    let files = || {
        let forced = IniFile::load(&opti).unwrap();
        let limit = IniFile::load(&fg).unwrap().get(None, "max_generated").unwrap().to_owned();
        // XeSS has a key of the same name.
        assert_eq!(forced.get(Some("XeFG"), "OverrideInterpolationCount"), Some("auto"));
        (forced.get(Some("DLSSG"), "OverrideInterpolationCount").unwrap().to_owned(), limit)
    };
    let both = |forced: &str, limit: &str| (forced.to_owned(), limit.to_owned());

    assert_eq!(read(&layout), "auto");
    for count in ["1", "2", "3", "4", "5"] {
        field.write(&layout, count).unwrap();
        assert_eq!((read(&layout), files()), (count.to_owned(), both(count, "5")));
    }
    field.write(&layout, "auto").unwrap();
    assert_eq!((read(&layout), files()), ("auto".to_owned(), both("auto", "5")));

    // OptiScaler.ini cannot be written: a folder stands where its new text would go first.
    let blocked = opti.with_file_name("OptiScaler.ini.tmp");
    fs::create_dir(&blocked).unwrap();
    assert_eq!(field.write(&layout, "1").unwrap_err().0, opti);
    assert_eq!((read(&layout), files()), ("auto".to_owned(), both("auto", "5")));
    fs::remove_dir(&blocked).unwrap();

    // The limit the app wrote before: the game still chooses, and it shows as that. No number is forced by itself.
    IniFile::update(&fg, &[(None, "max_generated", "1")]).unwrap();
    assert_eq!((read(&layout), files()), ("limit1".to_owned(), both("auto", "1")));
    assert!(!field.offers("limit1", None) && field.offers("1", None) && field.offers("auto", None));
    let (other, ..) = install("again");
    game::restore(InstallKind::OptiScaler, &other, &game::settings(InstallKind::OptiScaler, &layout));
    assert_eq!(read(&other), "limit1");

    // A number forced by an earlier version, with its limit: the same number, and nothing is rewritten.
    IniFile::update(&fg, &[(None, "max_generated", "2")]).unwrap();
    IniFile::update(&opti, &[(Some("DLSSG"), "OverrideInterpolationCount", "2")]).unwrap();
    game::restore(InstallKind::OptiScaler, &layout, &game::settings(InstallKind::OptiScaler, &layout));
    assert_eq!((read(&layout), files()), ("2".to_owned(), both("2", "2")));

    // ANR on its own has only the limit: it goes there and back.
    let ini = t.fixture("alone/anr/anr.ini", "anr.ini");
    let alone = Layout::of(&t.0.join("alone"), InstallKind::Standalone);
    let limit = || IniFile::load(&ini).unwrap().get(None, "max_generated").unwrap().to_owned();
    for (chosen, carried) in [("2", "2"), ("limit3", "3"), ("auto", "5")] {
        field.write(&layout, chosen).unwrap();
        game::restore(InstallKind::Standalone, &alone, &game::settings(InstallKind::OptiScaler, &layout));
        assert_eq!(limit(), carried);
    }
    // OptiScaler's menu also writes off and 7X: they show as they are, and ANR on its own keeps its limit.
    for count in ["0", "6"] {
        IniFile::update(&opti, &[(Some("DLSSG"), "OverrideInterpolationCount", count)]).unwrap();
        assert_eq!(read(&layout), count);
        game::restore(InstallKind::Standalone, &alone, &game::settings(InstallKind::OptiScaler, &layout));
        assert_eq!(limit(), "5");
    }
    field.write(&layout, "2").unwrap();
    game::restore(InstallKind::OptiScaler, &layout, &game::settings(InstallKind::Standalone, &alone));
    assert_eq!((read(&layout), files()), ("auto".to_owned(), both("auto", "5")));
}

#[test]
fn options_follow_the_graphics_card() {
    let field = |id: &str| fields(InstallKind::OptiScaler).find(|f| f.id == id).unwrap();
    for (id, only) in [
        ("sr", None),
        // It falls back to NVIDIA's DLSS.
        ("fallback", Some(gpu::NVIDIA)),
        ("own_dlss", Some(gpu::NVIDIA)),
        ("depth_copy", Some(gpu::AMD)),
        ("unreal_dx12", Some(gpu::INTEL)),
    ] {
        for vendor in [gpu::NVIDIA, gpu::AMD, gpu::INTEL] {
            assert_eq!(field(id).suits(Some(vendor)), only.is_none_or(|o| o == vendor), "{id} {vendor:#x}");
        }
    }
    for (id, choice, only) in [
        ("dx12", game::APEX.0, None),
        ("dx12", "dlss", Some(gpu::NVIDIA)),
        ("dx12", "xess", None),
        ("dx11", "xess", Some(gpu::INTEL)),
        ("dx11", "xess_12", None),
        ("path", "portable-xmx", Some(gpu::INTEL)),
        ("fg_output", "flipmeter", Some(gpu::AMD)),
    ] {
        for vendor in [gpu::NVIDIA, gpu::AMD, gpu::INTEL] {
            assert_eq!(field(id).offers(choice, Some(vendor)), only.is_none_or(|o| o == vendor), "{id} {choice} {vendor:#x}");
        }
        assert!(field(id).offers(choice, None));
    }

    // One switch, every version of FSR.
    let t = Temp::new("radeon");
    let ini = t.fixture("OptiScaler.ini", "OptiScaler.ini");
    let layout = Layout { opti: Some(ini.clone()), ..Layout::default() };
    let before = fs::read_to_string(&ini).unwrap();
    assert_eq!(field("fsr_input").read(&layout).as_deref(), Some("false"));
    field("fsr_input").write(&layout, "true").unwrap();
    for id in ["depth_copy", "own_dlss", "unreal_dx12"] {
        field(id).write(&layout, "true").unwrap();
    }
    let after = fs::read_to_string(&ini).unwrap();
    assert_eq!(
        changed_lines(&before, &after),
        [
            "EnableFsr2Inputs=true",
            "EnableFsr3Inputs=true",
            "EnableFfxInputs=true",
            "MakeDepthCopy=true",
            "UEIntelAtomics=true",
            "DisableOTA=true",
        ]
    );
}

#[test]
fn old_cards_are_told_apart() {
    let card = |vendor, device, name: &str| Card { vendor, device, name: name.into(), driver: String::new() };
    let field = |id: &str| fields(InstallKind::OptiScaler).find(|f| f.id == id).unwrap();
    for (card, old, rtx_20) in [
        (card(gpu::NVIDIA, 0x1C8D, "NVIDIA GeForce GTX 1050"), true, false),
        (card(gpu::NVIDIA, 0x1E04, "NVIDIA GeForce RTX 2080 Ti"), false, true),
        (card(gpu::NVIDIA, 0x1F08, "NVIDIA GeForce RTX 2060"), false, true),
        (card(gpu::NVIDIA, 0x1F82, "NVIDIA GeForce GTX 1650"), false, false),
        (card(gpu::NVIDIA, 0x2184, "NVIDIA GeForce GTX 1660"), false, false),
        (card(gpu::NVIDIA, 0x2D05, "NVIDIA GeForce RTX 5060"), false, false),
        (card(gpu::INTEL, 0x591B, "Intel(R) HD Graphics 630"), true, false),
        (card(gpu::INTEL, 0x4680, "Intel(R) UHD Graphics 770"), true, false),
        (card(gpu::INTEL, 0x46A6, "Intel(R) Iris(R) Xe Graphics"), true, false),
        (card(gpu::INTEL, 0xE20B, "Intel(R) Arc(TM) B580 Graphics"), false, false),
        (card(gpu::INTEL, 0x64A0, "Intel(R) Arc(TM) 140V GPU (16GB)"), false, false),
        (card(gpu::INTEL, 0x7D67, "Intel(R) Graphics"), false, false),
        (card(gpu::AMD, 0x7550, "AMD Radeon RX 9070 XT"), false, false),
    ] {
        assert_eq!(card.least().is_some(), old, "{}", card.name);
        assert_eq!(field("sr").help(Some(&card)).ends_with("help_rtx_20"), rtx_20, "{}", card.name);
        assert_eq!(field("fps_limit").help(Some(&card)).ends_with("help_latency"), card.vendor != gpu::AMD);
    }
    assert_eq!(field("sr").help(None), "field.sr.help");
}

#[test]
fn card_load_skips_missing_sensors() {
    let load = Load { percent: Some(97), celsius: Some(64), watts: Some(231) };
    let text = |load: Load| load.text().map(|(load, name)| format!("{load} | {name}"));
    assert_eq!(text(load).as_deref(), Some("97% · 64 °C | GPU · 231 W"));
    assert_eq!(text(Load { celsius: None, ..load }).as_deref(), Some("97% | GPU · 231 W"));
    assert_eq!(text(Load { percent: Some(5), ..Load::default() }).as_deref(), Some("5% | GPU"));
    assert_eq!(Load::default().text(), None);

    // The sensors change all the time; only the driver's settings are worth drawing a page again.
    let t = Temp::new("reading");
    let mut state = AppState::new(t.0.join("config.toml"));
    assert!(!state.set_driver(Reading { load, clashes: vec![] }));
    assert!(state.set_driver(Reading { load, clashes: vec!["Smooth Motion"] }));
    assert!(!state.set_driver(Reading { load: Load::default(), clashes: vec!["Smooth Motion"] }));
}

#[test]
fn anr_1_installs_keep_their_names_and_are_never_updated() {
    let t = Temp::new("beta-fields");
    exe(&t, "game.exe", 10);
    t.file("OptiScaler/nr_fg_install.json", b"{}");
    t.fixture("OptiScaler/custom/Apex Neural Rendering FG/dlssg/nr_fg.ini", "nr_fg.ini");
    let opti = t.fixture("OptiScaler.ini", "OptiScaler.ini");
    let mut state = AppState::new(t.0.join("config.toml"));
    state.latest = Latest::Ready(install::Release { tag: "v2".into(), files: String::new() }.into());
    state.set_games(vec![Game::inspect(Some("g".into()), "g".into(), t.0.clone(), None, true).unwrap()]);
    assert_eq!(state.outdated("g"), None);

    let layout = state.games[0].layout();
    let ids: Vec<_> = fields(InstallKind::BetaOptiScaler).map(|f| f.id).collect();
    assert!(!ids.contains(&"sr") && ids.contains(&"multiplier") && !ids.contains(&"max_generated") && ids.contains(&"fg"));
    let fg = fields(InstallKind::BetaOptiScaler).find(|f| f.id == "fg").unwrap();
    fg.write(&layout, "Apex Neural Rendering").unwrap();
    let ini = IniFile::load(&opti).unwrap();
    assert_eq!(ini.get(Some("FrameGen"), "FGNvngxReplacement"), Some("Apex Neural Rendering FG"));
    assert_eq!(fg.read(&layout).as_deref(), Some("Apex Neural Rendering"));
    let multiplier = fields(InstallKind::BetaOptiScaler).find(|f| f.id == "multiplier").unwrap();
    multiplier.write(&layout, "1").unwrap();
    let ini = IniFile::load(&opti).unwrap();
    assert_eq!(ini.get(Some("DLSSG"), "OverrideInterpolationCount"), Some("1"));
    assert_eq!(multiplier.read(&layout).as_deref(), Some("1"));
    assert_eq!(IniFile::load(&layout.fg.unwrap()).unwrap().get(None, "max_generated"), Some("5"));
}

fn package(t: &Temp, entries: &[&str]) -> (PathBuf, String) {
    let path = t.0.join("p.zip");
    let mut zip = zip::ZipWriter::new(fs::File::create(&path).unwrap());
    for name in entries {
        zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(b"x").unwrap();
    }
    zip.finish().unwrap();
    let hash = Sha256::digest(fs::read(&path).unwrap()).iter().map(|b| format!("{b:02x}")).collect();
    (path, hash)
}

#[test]
fn install_rejects_bad_downloads() {
    let t = Temp::new("zip");
    let (zip, _) = package(&t, &["install.ps1"]);
    let dest = t.0.join("out");
    assert!(matches!(install::verify_and_extract(&zip, &"0".repeat(64), &dest), Err(install::Error::Hash)));
    assert!(!zip.exists() && !dest.exists());

    let (zip, hash) = package(&t, &["install.ps1", "../x"]);
    assert!(install::verify_and_extract(&zip, &hash, &dest).is_err());
    assert!(!dest.exists() && !t.0.join("x").exists());

    let (zip, hash) = package(&t, &["game/anr/anr.ini"]);
    install::verify_and_extract(&zip, &hash, &dest).unwrap();
    assert!(dest.join("game/anr/anr.ini").is_file());
}

#[test]
fn releases_are_found_without_the_github_api() {
    let t = Temp::new("release");
    let hash: String = Sha256::digest(b"new app").iter().map(|b| format!("{b:02x}")).collect();
    let sums = format!("{hash}  app.exe\n{}  bad.exe\n", "0".repeat(64));
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let releases = format!("http://{}/old/releases", server.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in server.incoming() {
            let mut stream = stream.unwrap();
            let head: Vec<String> =
                BufReader::new(&stream).lines().map(Result::unwrap).take_while(|line| !line.is_empty()).collect();
            let to = |path: &str| format!("302 Found\r\nLocation: {path}\r\nContent-Length: 0\r\n\r\n");
            let ok = |body: &str| format!("200 OK\r\nContent-Length: {}\r\n\r\n{body}", body.len());
            let answer = match head[0].split(' ').nth(1).unwrap() {
                // The repository changed its name.
                "/old/releases/latest" => to("/new/releases/latest"),
                "/new/releases/latest" => to("/new/releases/tag/v2"),
                "/new/releases/tag/v2" => ok("a page"),
                "/new/releases/download/v2/SHA256SUMS.txt" => ok(&sums),
                "/new/releases/download/v2/app.exe" | "/new/releases/download/v2/bad.exe" => ok("new app"),
                "/empty/releases/latest" => to("/empty/releases"),
                "/empty/releases" => ok("a page"),
                _ => "403 Forbidden\r\nContent-Length: 0\r\n\r\n".into(),
            };
            write!(stream, "HTTP/1.1 {}", answer.replacen("\r\n", "\r\nConnection: close\r\n", 1)).unwrap();
        }
    });
    let release = install::Release::newest(&releases).unwrap();
    assert_eq!(release.tag, "v2");
    let dest = t.0.join("app.exe");
    release.fetch_file("app.exe", &dest).unwrap();
    assert_eq!(fs::read(&dest).unwrap(), b"new app");
    assert!(matches!(release.fetch_file("bad.exe", &dest), Err(install::Error::Hash)));
    assert!(!dest.exists());
    assert!(release.fetch_file("other.exe", &dest).is_err());
    assert!(install::Release::newest(&releases.replace("old", "empty")).is_err(), "nothing released yet");
}

#[test]
fn updates_keep_settings_and_undo_failures() {
    let t = Temp::new("update");
    exe(&t, "game.exe", 10);
    t.file("OptiScaler/anr_optiscaler_install.json", b"{}");
    let library = t.file("OptiScaler/custom/lib.dll", b"old");
    let proxy = t.file("dxgi.dll", b"old");
    let opti = t.file("OptiScaler.ini", b"[Upscalers]\nDx12Upscaler=dlss\n[FrameGen]\nFGInput=nvngxfg\nMode=1\n");
    let stock = t.file("stock.ini", b"[Upscalers]\nDx12Upscaler=auto\n[FrameGen]\nFGInput=nvngxfg\nMode=1\n");
    let fresh = "; new\n[Upscalers]\nDx12Upscaler=auto\n[FrameGen]\nFGInput=nvngxfg\nMode=2\nNew=1\n";
    let install = || {
        fs::write(&opti, fresh)?;
        fs::write(&proxy, b"new")?;
        Ok(fs::write(&library, b"new")?)
    };
    let read = |path: &PathBuf| fs::read_to_string(path).unwrap();

    // The script dies after wrecking the install.
    let before = read(&opti);
    let result = install::replace(InstallKind::OptiScaler, &t.0, Some(&stock), || {
        install()?;
        fs::remove_dir_all(t.0.join("OptiScaler"))?;
        Err(install::Error::Script("no".into()))
    });
    assert!(matches!(result, Err(install::Error::Script(_))));
    assert_eq!((read(&opti), read(&proxy), read(&library)), (before, "old".into(), "old".into()));

    // What the user changed stays; what they never touched follows the release.
    install::replace(InstallKind::OptiScaler, &t.0, Some(&stock), install).unwrap();
    assert_eq!(read(&opti), fresh.replace("Dx12Upscaler=auto", "Dx12Upscaler=dlss"));
    assert_eq!((read(&proxy), read(&library)), ("new".into(), "new".into()));
}

#[test]
fn a_game_with_a_risk_is_not_updated_on_its_own() {
    let t = Temp::new("due-risk");
    let ids = ["a-guarded", "b-online", "c-single"];
    for id in ids {
        exe(&t, &format!("{id}/game.exe"), 10);
        t.fixture(&format!("{id}/anr/anr.ini"), "anr.ini");
    }
    let mut state = AppState::new(t.0.join("config.toml"));
    let game = |id: &str| Game::inspect(Some(id.into()), id.into(), t.0.join(id), None, true).unwrap();
    state.set_games(ids.map(game).into());
    state.latest = Latest::Ready(install::Release { tag: "v2".into(), files: String::new() }.into());
    (state.games[0].anti_cheat, state.games[1].play) = (true, Some(Play::Online));
    assert!(ids.iter().all(|id| state.outdated(id) == Some("v2")), "the button is still there");
    // The ones that wait for the user do not hold up the next.
    assert_eq!(state.next_update(), Some("c-single"));
    state.running.insert("c-single".into());
    assert_eq!(state.next_update(), None);
    state.running.clear();
    state.update_failed.insert("c-single".into());
    assert_eq!(state.next_update(), None);
}

#[test]
fn updates_are_due_only_where_anr_is_older() {
    let t = Temp::new("due");
    exe(&t, "old/game.exe", 10);
    t.fixture("old/anr/anr.ini", "anr.ini");
    exe(&t, "plain/game.exe", 10);
    let mut state = AppState::new(t.0.join("config.toml"));
    assert!(state.config.auto_update);
    let game = |id: &str| Game::inspect(Some(id.into()), id.into(), t.0.join(id), None, true).unwrap();
    state.set_games(vec![game("old"), game("plain")]);
    assert_eq!(state.outdated("old"), None, "nothing known yet");
    let saved = state.config.games["old"].saved.clone();
    assert!(!saved.is_empty());

    state.latest = Latest::Ready(install::Release { tag: "v2".into(), files: String::new() }.into());
    assert_eq!((state.outdated("old"), state.outdated("plain")), (Some("v2"), None));
    state.updated("old", "v2".into());
    assert_eq!(state.outdated("old"), None);
    assert_eq!(state.config.games["old"].saved, saved, "the old overlay can still come back");
}

#[test]
fn shortcuts_refuse_conflicts_and_spell_keys() {
    let mut s = Shortcuts::default();
    assert_eq!(s.set(Action::Capture, "F6"), Err(Action::Record));
    assert_eq!(s.capture, "F7");
    assert_eq!(s.set(Action::Record, "F11"), Err(Action::ToggleHud));
    assert_eq!(s.set(Action::ToggleHud, "Ctrl+F11"), Err(Action::OpenMenu));
    assert_eq!(s.set(Action::ToggleHud, "Ctrl+F6"), Ok(()));
    assert_eq!(s.set(Action::Compare, ""), Ok(()));
    // The DLL takes one key: modifiers are dropped.
    assert_eq!(s.set(Action::Compare, "Ctrl+Home"), Ok(()));
    assert_eq!(s.compare, "Home");
    assert_eq!(hotkeys::opti_key("Insert"), "0x2D");
    assert_eq!(hotkeys::opti_key(""), "-1");
    assert_eq!(hotkeys::dll_key("F24"), "F24");
    assert_eq!(hotkeys::dll_key("Home"), "0x24");
    // Pressed for the game, these would otherwise be the numeric pad's.
    let extended = |name| hotkeys::extended(hotkeys::vk(name).unwrap());
    let navigation = ["Insert", "Delete", "Home", "End", "PageUp", "PageDown", "Left", "Up", "Right", "Down"];
    assert!(navigation.into_iter().all(extended));
    assert!(!["F11", "A", "Escape", "Enter", "Space"].into_iter().any(extended));
    assert_eq!(hotkeys::chord(true, false, false, "f11").as_deref(), Some("Ctrl+F11"));
    assert_eq!(hotkeys::chord(false, false, false, "pageup").as_deref(), Some("PageUp"));
    assert_eq!(hotkeys::chord(false, false, false, "f").as_deref(), Some("F"));
    assert_eq!(hotkeys::chord(false, false, false, "shift"), None);
}

#[test]
fn overlay_takeover_is_reversible() {
    let t = Temp::new("overlay");
    exe(&t, "game.exe", 10);
    let ini = t.fixture("anr/anr.ini", "anr.ini");
    let original = fs::read_to_string(&ini).unwrap();
    let game = Game::inspect(None, "g".into(), t.0.clone(), None, true).unwrap();
    let mut saved = Saved::new();
    hotkeys::take_overlay(&game.layout(), &mut saved).unwrap();
    hotkeys::take_overlay(&game.layout(), &mut saved).unwrap();
    let file = IniFile::load(&ini).unwrap();
    for (key, value) in [("overlay", "0"), ("overlay_key", ""), ("profile", "1"), ("summary_seconds", "0.1")] {
        assert_eq!(file.get(None, key), Some(value), "{key}");
    }
    hotkeys::restore_overlay(&game.layout(), &mut saved).unwrap();
    assert_eq!(fs::read_to_string(&ini).unwrap(), original);
    assert_eq!(saved, BTreeMap::new());
}

#[test]
fn config_sets_an_invalid_file_aside() {
    let t = Temp::new("config");
    let path = t.file("config.toml", b"language = 3");
    assert_eq!(Config::load(&path), (Config::default(), true));
    assert!(t.0.join("config.invalid.toml").exists());
    let mut config = Config::default();
    config.games.entry("steam:1".into()).or_default().hud_enabled = false;
    config.save(&path).unwrap();
    assert_eq!(Config::load(&path), (config, false));
    // The tour is for a first run, not for somebody updating from a version without it.
    assert!(!Config::default().onboarded);
    assert_eq!(Config::default().language.locale(), "en");
    fs::write(&path, "start_with_windows = false").unwrap();
    assert!(Config::load(&path).0.onboarded);
}

/// German may lag behind: the app shows the English text instead.
#[test]
fn locales_have_the_same_keys() {
    let text = fs::read_to_string(manifest().join("locales/app.yml")).unwrap();
    let mut keys: Vec<(&str, Vec<&str>)> = Vec::new();
    for line in text.lines().filter(|l| !l.starts_with('_') && !l.trim().is_empty()) {
        match line.strip_prefix("  ") {
            Some(entry) => keys.last_mut().unwrap().1.push(entry.split_once(':').unwrap().0),
            None => keys.push((line.trim_end_matches(':'), Vec::new())),
        }
    }
    for (key, locales) in keys {
        assert!(matches!(locales[..], ["en", "pt-BR"] | ["en", "pt-BR", "de"]), "{key}: {locales:?}");
    }
}

/// A lost `%{name}` would show a sentence with a hole in it.
#[test]
fn translations_keep_the_placeholders() {
    let text = fs::read_to_string(manifest().join("locales/app.yml")).unwrap();
    let marks = |text: &str| {
        let mut found: Vec<_> = text.match_indices("%{").map(|(at, _)| text[at..].split_inclusive('}').next().unwrap())
            .chain(text.matches("\\n"))
            .map(str::to_owned)
            .collect();
        found.sort();
        found
    };
    let mut english = Vec::new();
    for line in text.lines().filter(|l| l.starts_with("  ")) {
        if line.starts_with("  en:") {
            english = marks(line);
        }
        assert_eq!(marks(line), english, "{line}");
    }
}

/// The official scripts on a fake game folder. Run by hand, on each system:
/// `ANR_PACKAGES=<dir with standalone.zip, standalone.sha256, ...> logic --ignored`
#[test]
#[ignore = "needs the release packages"]
fn official_scripts_install_and_uninstall() {
    let packages = PathBuf::from(std::env::var_os("ANR_PACKAGES").expect("ANR_PACKAGES"));
    let read = |path: &std::path::Path| fs::read(path).unwrap();
    for (name, kind) in [
        ("standalone", InstallKind::Standalone),
        ("optiscaler-full", InstallKind::OptiScaler),
        ("optiscaler-addon", InstallKind::OptiScalerAddon),
        ("beta-full", InstallKind::BetaOptiScaler),
        ("beta-addon", InstallKind::BetaAddon),
    ] {
        let t = Temp::new(name);
        let zip = t.file("p.zip", &read(&packages.join(format!("{name}.zip"))));
        let sha = fs::read_to_string(packages.join(format!("{name}.sha256"))).unwrap();
        let package = t.0.join("package");
        install::verify_and_extract(&zip, sha.trim(), &package).unwrap();
        // A space in the path, as in real game folders.
        let dir = t.0.join("Fake Game");
        t.file("Fake Game/game.exe", b"MZ");
        let dll = t.file("Fake Game/_nvngx.dll", b"the original dll");
        if matches!(kind, InstallKind::OptiScalerAddon | InstallKind::BetaAddon) {
            t.fixture("Fake Game/OptiScaler.ini", "OptiScaler.ini");
        }

        // OptiScaler under another name, updated and taken out: the folder ends as it began.
        let began = files(&dir);
        let proxy = matches!(kind, InstallKind::OptiScaler | InstallKind::BetaOptiScaler).then_some("winmm.dll");
        install::run_script(&package, "install", &dir, proxy).unwrap();
        install::update(&package, kind, &dir, None).unwrap();
        if proxy.is_some() {
            assert!(dir.join("winmm.dll").is_file() && !dir.join("dxgi.dll").exists(), "{name}");
        }
        install::run_script(&package, "uninstall", &dir, None).unwrap();
        let mut left = files(&dir);
        // An add-on's scripts edit the `OptiScaler.ini` that was there, and leave it that way.
        if matches!(kind, InstallKind::OptiScalerAddon | InstallKind::BetaAddon) {
            let ini = dir.join("OptiScaler.ini");
            left.insert(ini.clone(), began[&ini].clone());
        }
        assert!(left == began, "{name}: {:?}", left.keys().collect::<Vec<_>>());

        install::run_script(&package, "install", &dir, None).unwrap();
        let game = Game::inspect(None, name.into(), dir.clone(), None, true).unwrap();
        assert_eq!(game.kind, kind, "{name}");
        let layout = game.layout();
        let mut saved = Saved::new();
        hotkeys::adopt(game.kind, &layout, &Shortcuts::default(), &mut saved).unwrap();
        // ANR 1.0 has frame generation only.
        let ini = layout.sr.as_ref().or(layout.fg.as_ref()).unwrap();
        let overlay = || IniFile::load(ini).unwrap().get(None, "overlay").map(str::to_owned);
        assert_eq!(overlay().as_deref(), Some("0"), "{name}");

        // Updating keeps every setting, even those the official script resets.
        let fg = fields(game.kind).find(|f| f.id == "fg").unwrap();
        let off = if kind == InstallKind::Standalone { "0" } else { "None" };
        fg.write(&layout, off).unwrap();
        let library = ini.with_file_name("path_table.json");
        let shipped = fs::read(&library).ok();
        if shipped.is_some() {
            fs::write(&library, b"an older one").unwrap();
        }
        install::update(&package, kind, &dir, None).unwrap();
        assert_eq!(fg.read(&layout).as_deref(), Some(off), "{name}");
        assert_eq!(overlay().as_deref(), Some("0"), "{name}");
        assert_eq!(fs::read(&library).ok(), shipped, "{name}: files replaced");

        // A loaded library stops the update before anything changes. Linux has no share modes.
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt as _;
            let _in_use = fs::OpenOptions::new().read(true).share_mode(1).open(ini).unwrap();
            let before = read(ini);
            assert!(install::update(&package, kind, &dir, None).is_err());
            assert_eq!(read(ini), before, "{name}");
        }

        install::run_script(&package, "uninstall", &dir, None).unwrap();
        assert_eq!(read(&dll), b"the original dll", "{name}");
        assert_eq!(Game::inspect(None, name.into(), dir, None, true).unwrap().kind, InstallKind::None);
        println!("{name}: installed, configured, updated and uninstalled; _nvngx.dll restored");
    }
}

/// Every file below a folder, with its content. The app's own `.ini` backups stay on purpose.
fn files(dir: &std::path::Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    for entry in fs::read_dir(dir).unwrap().flatten() {
        if entry.path().is_dir() {
            found.extend(files(&entry.path()));
        } else if !entry.path().to_string_lossy().ends_with(".companion.bak") {
            found.insert(entry.path(), fs::read(entry.path()).unwrap());
        }
    }
    found
}

/// Black on the left half, white on the right.
fn halves() -> Backdrop {
    let pixels = (0..80 * 40).flat_map(|i| [if i % 80 < 40 { 0 } else { 255 }; 4]).collect();
    Backdrop::new(pixels, 80, 40).unwrap()
}

const LOOK: Look = Look { band: 20., bend: 60., tint: 0.64, rim: 0.4, color: 0.35 };

fn glass_pixel(backdrop: &Backdrop, look: Look, origin: [f32; 2], at: [f32; 2]) -> [u8; 4] {
    let pane = Pane { origin, size: [300., 200.], radius: 24., window: [800., 400.], look };
    let out = Lens::new(backdrop, &pane, [at[0], at[1], 1., 1.], [1, 1]).show(backdrop);
    [out[0], out[1], out[2], out[3]]
}

#[test]
fn glass_bends_light_at_its_edge_only() {
    let backdrop = halves();
    // The pane's left edge sits 30 px left of the white half: its rim shows light from further in.
    let rim = glass_pixel(&backdrop, LOOK, [370., 100.], [1., 100.]);
    // The same spot on screen, seen through the flat middle of a pane further left.
    let flat = glass_pixel(&backdrop, LOOK, [221., 100.], [150., 100.]);
    assert!(rim[1] > flat[1].saturating_add(40), "rim {rim:?}, flat {flat:?}");
}

#[test]
fn glass_keeps_white_text_readable_over_white() {
    let white = Backdrop::new(vec![255; 64 * 64 * 4], 64, 64).unwrap();
    let linear = |c: u8| (f32::from(c) / 255.).powf(2.2);
    for (look, contrast) in [(material::PANEL, 7.)] {
        let pixel = glass_pixel(&white, look, [100., 100.], [150., 100.]);
        let luminance = 0.0722 * linear(pixel[0]) + 0.7152 * linear(pixel[1]) + 0.2126 * linear(pixel[2]);
        assert!(1.05 / (luminance + 0.05) > contrast, "{look:?}: {pixel:?}");
    }
}

#[test]
fn glass_is_neutral_in_the_middle_and_true_at_the_edge() {
    let red = Backdrop::new([0, 0, 255, 255].repeat(64 * 64), 64, 64).unwrap();
    let spread = |at: [f32; 2]| {
        let pixel = glass_pixel(&red, material::PANEL, [100., 100.], at);
        i32::from(pixel[2]) - i32::from(pixel[1])
    };
    assert!(spread([150., 100.]) * 3 < spread([2., 100.]), "{} {}", spread([150., 100.]), spread([2., 100.]));
}

#[test]
fn glass_has_round_corners_and_refuses_bad_buffers() {
    let backdrop = halves();
    let pane = Pane { origin: [300., 80.], size: [300., 200.], radius: 24., window: [800., 400.], look: LOOK };
    let lens = Lens::new(&backdrop, &pane, [0., 0., 300., 200.], [300, 200]);
    let pixels = lens.show(&backdrop);
    // Outside the rounded corner there is no glass; along the edge there is.
    let alpha = |x: usize, y: usize| pixels[(y * 300 + x) * 4 + 3];
    assert_eq!([alpha(0, 0), alpha(299, 199), alpha(150, 0), alpha(150, 100)], [0, 0, 255, 255]);

    // A picture of another shape needs a new lens.
    let other = Backdrop::new(vec![9; 64 * 64 * 4], 64, 64).unwrap();
    assert!(lens.fits(&halves()) && !lens.fits(&other));
    assert!(Backdrop::new(vec![0; 12], 2, 2).is_none());
    assert!(Backdrop::new(vec![0; 64], 64, 64).is_none());
}

/// Bending near the picture's own borders must not read outside it.
#[test]
fn glass_stays_inside_the_picture() {
    for (width, height) in [(16, 16), (1280, 720), (1920, 620), (300, 900)] {
        let backdrop = Backdrop::new(vec![128; width * height * 4], width, height).unwrap();
        for origin in [[-40., -40.], [0., 0.], [700., 300.]] {
            let look = Look { bend: 400., ..material::PANEL };
            let pane = Pane { origin, size: [140., 140.], radius: 24., window: [800., 400.], look };
            let pixels = Lens::new(&backdrop, &pane, [-1., -1., 142., 142.], [142, 142]).show(&backdrop);
            assert_eq!(pixels.len(), 142 * 142 * 4);
        }
    }
}

#[test]
fn glass_ignores_a_paused_game() {
    let still = halves();
    assert!(still.resembles(&halves()));
    let mut pixels: Vec<u8> = (0..80 * 40).flat_map(|i| [if i % 80 < 40 { 0 } else { 255 }; 4]).collect();
    pixels[..80 * 4 * 8].fill(200);
    assert!(!still.resembles(&Backdrop::new(pixels, 80, 40).unwrap()));
}

#[test]
fn release_notes_say_the_same_in_every_language() {
    use anr_companion::selfupdate::notes;
    assert_ne!(notes("en"), notes("pt-BR"));
    let shape = |path: &std::path::Path| {
        let text = fs::read_to_string(path).unwrap();
        text.lines().filter_map(|l| ["### ", "- **"].into_iter().find(|mark| l.starts_with(mark))).collect::<Vec<_>>()
    };
    for entry in fs::read_dir(manifest().join("docs/releases")).unwrap() {
        let path = entry.unwrap().path();
        let name = path.to_str().unwrap();
        if let Some(english) = name.strip_suffix(".pt-BR.md").or_else(|| name.strip_suffix(".de.md")) {
            assert_eq!(shape(&path), shape(format!("{english}.md").as_ref()), "{english}");
        }
    }
}

#[test]
fn app_updates_only_go_forward() {
    use anr_companion::selfupdate::{newer, swap};
    assert!(newer("v0.2.0", "0.1.0"));
    assert!(newer("v0.10.0", "0.9.0"));
    for tag in ["v0.1.0", "v0.0.9", "0.2.0", "v0.2.0-beta", "FG-V.B20"] {
        assert!(!newer(tag, "0.1.0"), "{tag}");
    }

    let dir = std::env::temp_dir().join(format!("anr-swap-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (exe, new) = (dir.join("app.exe"), dir.join("app.new"));
    std::fs::write(&exe, "old").unwrap();
    // A missing download leaves the program where it was.
    assert!(swap(&exe, &new).is_err());
    assert_eq!(std::fs::read_to_string(&exe).unwrap(), "old");
    std::fs::write(&new, "new").unwrap();
    #[cfg(unix)]
    std::fs::set_permissions(&exe, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    swap(&exe, &new).unwrap();
    assert_eq!(std::fs::read_to_string(&exe).unwrap(), "new");
    // A download is not executable; the program it replaces was.
    #[cfg(unix)]
    assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&exe).unwrap().permissions()) & 0o777, 0o755);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_direct3d_11_game_under_wine_is_old_despite_vulkan() {
    let mut modules: Vec<String> =
        ["/proton/lib/wine/x86_64-unix/ntdll.so", r"C:\windows\system32\d3d11.dll", "/pfx/system32/vulkan-1.dll"]
            .map(str::to_owned)
            .into();
    assert_eq!(compat::modern_api(&modules), Some(false));
    modules.push("/pfx/system32/d3d12.dll".into());
    assert_eq!(compat::modern_api(&modules), Some(true));
}

#[cfg(target_os = "linux")]
#[test]
fn linux_finds_the_program_of_a_process() {
    let me = std::env::current_exe().unwrap();
    assert_eq!(anr_companion::platform::exe_of(std::process::id()), Some(me));
}

#[cfg(unix)]
#[test]
fn a_shell_script_that_fails_says_why_and_an_update_keeps_the_proxy_name() {
    let t = Temp::new("sh");
    let game = t.0.join("Fake Game");
    fs::create_dir_all(&game).unwrap();
    t.file("package/install.sh", b"echo \"$2\" > \"$1/proxy\"\n");
    t.file("package/uninstall.sh", b"echo the game is running\nexit 1\n");
    let package = t.0.join("package");
    let failed = install::run_script(&package, "uninstall", &game, None);
    assert_eq!(failed.unwrap_err().to_string(), "the game is running");

    t.file("Fake Game/OptiScaler/anr_optiscaler_install.json", br#"{"proxy": "winmm.dll"}"#);
    t.fixture("Fake Game/OptiScaler.ini", "OptiScaler.ini");
    install::update(&package, InstallKind::OptiScaler, &game, None).unwrap();
    assert_eq!(fs::read_to_string(game.join("proxy")).unwrap(), "winmm.dll\n");
}

#[test]
fn wine_prefixes_learn_the_override_and_forget_it() {
    let t = Temp::new("prefix");
    let section = "[Software\\\\Wine\\\\DllOverrides] 1700000000\n\"d3d11\"=\"native\"\n";
    for before in [format!("WINE REGISTRY Version 2\n\n{section}\n[Software\\\\Zed] 1\n"), "WINE REGISTRY Version 2\n".into()] {
        let reg = t.file("user.reg", before.as_bytes());
        assert!(wine::allow(&t.0, "dxgi").unwrap());
        let after = fs::read_to_string(&reg).unwrap();
        assert!(after.contains("\n\"dxgi\"=\"native,builtin\"\n"), "{after}");
        let new: Vec<_> = after.lines().filter(|l| !before.lines().any(|b| b == *l)).collect();
        assert!(new.iter().all(|l| l.contains("DllOverrides") || l.starts_with("\"dxgi\"")), "{new:?}");
        assert!(before.lines().all(|l| after.lines().any(|a| a == l)), "{after}");
        assert!(!wine::allow(&t.0, "dxgi").unwrap());
        wine::disallow(&t.0, "dxgi").unwrap();
        if before.contains("DllOverrides") {
            assert_eq!(fs::read_to_string(&reg).unwrap(), before);
        }
    }
    assert!(wine::named("dxgi=n;winmm,version=n,b", "version") && !wine::named("dxgi=n", "winmm"));
    assert!(wine::allow(&t.0.join("missing"), "dxgi").is_err(), "no user.reg is made up");
}

#[cfg(target_os = "linux")]
#[test]
fn games_of_other_launchers_come_with_their_prefix_and_how_to_start() {
    use anr_companion::platform;
    let t = Temp::new("launchers");
    let home = t.0.join("home");
    let at = |path: &str| format!("{}/{path}", home.display());
    let program = |path: &str| exe(&t, &format!("home/{path}"), 10);
    let config = |path: &str, text: &str| t.file(&format!("home/{path}"), text.replace("/HOME", &at("")[..at("").len() - 1]).as_bytes());

    // Heroic as a package: Epic, GOG and a game added by hand.
    program("Games/Heroic/Quail/bin/quail.exe");
    program("Games/Heroic/Pack/pack.exe");
    program("Games/Heroic/Witch/witch.exe");
    program("Games/Own/Own/Binaries/Win64/Own-Win64-Shipping.exe");
    program("Games/Own/Engine/Binaries/Win64/CrashReportClient.exe");
    config(".config/heroic/legendaryConfig/legendary/installed.json", r#"{
        "Quail": {"app_name": "Quail", "title": "Quail Quest", "install_path": "/HOME/Games/Heroic/Quail", "is_dlc": false},
        "Pack": {"app_name": "Pack", "title": "A pack", "install_path": "/HOME/Games/Heroic/Pack", "is_dlc": true}}"#);
    config(".config/heroic/gog_store/installed.json", r#"{"installed": [
        {"appName": "1207", "install_path": "/HOME/Games/Heroic/Witch", "platform": "windows", "is_dlc": false},
        {"appName": "9", "install_path": "/HOME/Games/Heroic/Gone", "platform": "windows", "is_dlc": false}]}"#);
    config(".config/heroic/store_cache/gog_library.json", r#"{"games": [{"app_name": "1207", "title": "The Witch", "art_square": "https://gog/witch.jpg"}]}"#);
    config(".config/heroic/store_cache/legendary_library.json", r#"{"library": [{"app_name": "Quail", "art_square": "https://epic/quail"}]}"#);
    // Heroic's own copies: Epic's by the address with a size, the others' by the address alone.
    let cached = |address: &str| at(&format!(".config/heroic/images-cache/{}", covers::hash(address)));
    for address in ["https://epic/quail?h=400&resize=1&w=300", "https://gog/witch.jpg"] {
        fs::create_dir_all(at(".config/heroic/images-cache")).unwrap();
        fs::write(cached(address), b"picture").unwrap();
    }
    config("Pictures/My own.png", "picture");
    config(".config/heroic/sideload_apps/library.json", r#"{"games": [
        {"app_name": "x1", "title": "Own Game", "art_square": "file:///HOME/Pictures/My own.png", "install": {"executable": "/HOME/Games/Own/Own/Binaries/Win64/Own-Win64-Shipping.exe"}},
        {"app_name": "x2", "title": "Native", "install": {"executable": "/HOME/Games/Own/native"}}]}"#);
    config(".config/heroic/GamesConfig/Quail.json", r#"{"Quail": {"winePrefix": "/HOME/Games/Prefixes/Quail"}, "version": "v0"}"#);
    config("Games/Prefixes/Quail/pfx/user.reg", "WINE REGISTRY Version 2\n");
    // Heroic as a Flatpak: a folder of the home it sees is in its own.
    program(".var/app/com.heroicgameslauncher.hgl/Shop/Lark/lark.exe");
    config(".var/app/com.heroicgameslauncher.hgl/config/heroic/nile_config/nile/installed.json",
        r#"[{"id": "amzn1", "version": "1", "path": "/HOME/Shop/Lark"}]"#);
    // Lutris, with a line as long as PyYAML allows, and a game it knows only by its slug.
    program("Games/Some Long Folder With Many Words In It/drive_c/GOG Games/The Long Game/bin/game.exe");
    config(".local/share/lutris/games/long-1700000000.yml", "game:\n  arch: win64\n  exe: /HOME/Games/Some Long Folder With Many Words In It/drive_c/GOG Games/The Long\n    Game/bin/game.exe\n  prefix: /HOME/Games/Some Long Folder With Many Words In It\ngame_slug: the-long-game\nname: 'The Long Game: Director''s Cut'\nwine: {}\nyear: 2077\n");
    config(".local/share/lutris/coverart/the-long-game.jpg", "picture");
    program("Games/pfx/drive_c/Tiny/tiny.exe");
    config(".config/lutris/games/tiny-rpg-2-1700000001.yml", "game:\n  exe: drive_c/Tiny/tiny.exe\n  prefix: ~/Games/pfx\n");
    // Straight in the home folder: the home is not a game.
    program("loose.exe");
    config(".config/lutris/games/loose-1700000002.yml", "game:\n  exe: /HOME/loose.exe\n");
    config(".config/lutris/games/broken-1700000003.yml", "game: [\n");
    // Bottles, whose Flatpak is the usual one.
    let bottle = ".var/app/com.usebottles.bottles/data/bottles/bottles/My-Games";
    program(&format!("{bottle}/drive_c/Games/Old RPG/rpg.exe"));
    program(&format!("{bottle}/drive_c/New/new.exe"));
    program(&format!("{bottle}/drive_c/Gone/gone.exe"));
    config(&format!("{bottle}/user.reg"), "WINE REGISTRY Version 2\n");
    config(&format!("{bottle}/grids/a1.png"), "picture");
    config(".var/app/com.usebottles.bottles/data/bottles/library.yml", "u1:\n  bottle:\n    name: Another\n    path: Another\n  name: Old RPG\n  thumbnail: grid:b2.png\nu2:\n  bottle:\n    name: My Games\n    path: My-Games\n  name: Old RPG\n  thumbnail: grid:a1.png\n");
    config(&format!("{bottle}/bottle.yml"), "External_Programs:\n  a:\n    name: Old RPG\n    path: C:\\Games\\Old RPG\\rpg.exe\n    removed: false\n  b:\n    name: New\n    path: /var/data/bottles/bottles/My-Games/drive_c/New/new.exe\n  c:\n    name: Gone\n    path: C:\\Gone\\gone.exe\n    removed: true\nName: My Games\n");

    let games = platform::games_of(&home, &home.join(".config"), &home.join(".local/share"));
    let mut found: Vec<_> = games.iter().map(|g| (g.name.as_str(), g.launch.join(" "))).collect();
    found.sort();
    let bottles = "flatpak run --command=bottles-cli com.usebottles.bottles run -b My Games -p";
    assert_eq!(found, [
        ("Lark", "heroic://launch/nile/amzn1".to_owned()),
        ("New", format!("{bottles} New")),
        ("Old RPG", format!("{bottles} Old RPG")),
        ("Own Game", "heroic://launch/sideload/x1".into()),
        ("Quail Quest", "heroic://launch/legendary/Quail".into()),
        ("The Long Game: Director's Cut", "lutris:rungame/the-long-game".into()),
        ("The Witch", "heroic://launch/gog/1207".into()),
        ("Tiny Rpg 2", "lutris:rungame/tiny-rpg-2".into()),
    ]);
    let named = |name: &str| games.iter().find(|g| g.name == name).unwrap();
    assert_eq!(named("Own Game").root, home.join("Games/Own"), "all of an Unreal game");
    assert_eq!(wine::prefix(named("Quail Quest"), None), Some(home.join("Games/Prefixes/Quail/pfx")));
    assert_eq!(wine::prefix(named("Old RPG"), None), Some(home.join(bottle)));
    assert_eq!(wine::prefix(named("Tiny Rpg 2"), None), None, "never started");
    for (name, cover) in [
        ("Quail Quest", Some(cached("https://epic/quail?h=400&resize=1&w=300"))),
        ("The Witch", Some(cached("https://gog/witch.jpg"))),
        ("Own Game", Some(at("Pictures/My own.png"))),
        ("The Long Game: Director's Cut", Some(at(".local/share/lutris/coverart/the-long-game.jpg"))),
        ("Old RPG", Some(at(&format!("{bottle}/grids/a1.png")))),
        ("Lark", None),
        ("New", None),
        ("Tiny Rpg 2", None),
    ] {
        assert_eq!(named(name).cover, cover.map(PathBuf::from), "{name}");
    }

    // Added to Steam by hand: the prefix goes by the short number, the address by the long one.
    program("Games/Extra/extra.exe");
    let mut vdf = b"\0shortcuts\0\x000\0".to_vec();
    for (id, name, program) in [(2_786_274_309_u32, "Extra", at("Games/Extra/extra.exe")), (2_492_174_738, "Browser", "firefox".into())] {
        vdf.extend([b"\x02appid\0", &id.to_le_bytes()[..]].concat());
        vdf.extend(format!("\x01AppName\0{name}\0\x01Exe\0\"{program}\"\0\x01StartDir\0\"./\"\0").as_bytes());
    }
    t.file("steam/userdata/7/config/shortcuts.vdf", &vdf);
    let steam = steamlocate::SteamDir::from_dir(&t.0.join("steam")).unwrap();
    let extra = platform::shortcuts(&steam, &home);
    assert_eq!(extra.len(), 1);
    assert_eq!((extra[0].name.as_str(), &extra[0].launch[0]), ("Extra", &"steam://rungameid/11966957034873552896".to_owned()));
    assert_eq!(extra[0].cover, None);
    let chosen = t.file("steam/userdata/7/config/grid/2786274309p.png", b"picture");
    assert_eq!(platform::shortcuts(&steam, &home)[0].cover, Some(chosen));
    t.file("steam/steamapps/compatdata/2786274309/pfx/user.reg", b"");
    assert_eq!(wine::prefix(&extra[0], None), Some(t.0.join("steam/steamapps/compatdata/2786274309/pfx")));

    // One that was added to the library by hand stays as it was, and learns how to start.
    let mut library = vec![Game::picked(home.join("Games/Heroic/Quail")).unwrap()];
    let before = library[0].id.clone();
    game::add_launched(&mut library, games);
    assert_eq!(library.len(), 8);
    assert_eq!((&library[0].id, library[0].name.as_str(), library[0].manual), (&before, "Quail", true));
    assert_eq!(library[0].launch, ["heroic://launch/legendary/Quail"]);
    // It keeps that after an install.
    let mut state = AppState::new(t.0.join("config.toml"));
    state.set_games(library);
    state.refresh_game(&before);
    let game = state.game(&before).unwrap();
    assert!(!game.launch.is_empty() && game.prefix.is_some() && game.cover.is_some());
}

#[cfg(target_os = "linux")]
#[test]
fn a_program_in_a_shared_folder_does_not_make_the_folder_a_game() {
    use anr_companion::platform;
    // The system takes the translated folders from the environment: the test runs again, with a home of its own.
    if let Some(home) = std::env::var_os("ANR_TEST_HOME").map(PathBuf::from) {
        let games = platform::games_of(&home, &home.join(".config"), &home.join(".local/share"));
        let mut found: Vec<_> = games.iter().map(|g| (g.name.as_str(), g.root.clone())).collect();
        found.sort();
        let kept = [("Inside", "Área de Trabalho/Inside"), ("Plain", "Games/Plain"), ("Spare", "Stuff/Spare")];
        assert_eq!(found, kept.map(|(name, root)| (name, home.join(root))));
        return;
    }
    let t = Temp::new("shared-folders");
    let home = t.0.join("home");
    let lutris = |name: &str, path: &str| {
        exe(&t, &format!("home/{path}"), 10);
        let text = format!("game:\n  exe: '{}'\ngame_slug: {name}\n", home.join(path).display());
        t.file(&format!("home/.config/lutris/games/{name}-1700000000.yml"), text.as_bytes());
    };
    lutris("in-games", "Games/a.exe");
    lutris("in-downloads", "Downloads/b.exe");
    lutris("on-desktop", "Desktop/g.exe");
    let translated = "XDG_DESKTOP_DIR=\"$HOME/Área de Trabalho\"\nXDG_DOWNLOAD_DIR=\"$HOME/Transferências\"\n";
    t.file("home/.config/user-dirs.dirs", translated.as_bytes());
    lutris("translated-desktop", "Área de Trabalho/h.exe");
    lutris("translated-downloads", "Transferências/i.exe");
    lutris("inside", "Área de Trabalho/Inside/j.exe");
    lutris("in-program-files", "pfx/drive_c/Program Files/c.exe");
    lutris("in-program-files-x86", "pfx/drive_c/Program Files (x86)/d.exe");
    lutris("unreal-in-games", "Games/Binaries/Win64/e.exe");
    // An Unreal game without its engine's folder: the folder above it is not part of it.
    lutris("plain", "Games/Plain/Binaries/Win64/Plain-Win64-Shipping.exe");
    lutris("spare", "Stuff/Spare/Binaries/WinGDK/Spare-WinGDK-Shipping.exe");
    // The shared folder may live elsewhere, under any name.
    exe(&t, "disk/f.exe", 10);
    std::os::unix::fs::symlink(t.0.join("disk"), home.join("games")).unwrap();
    let text = format!("game:\n  exe: '{}'\n", home.join("games/f.exe").display());
    t.file("home/.config/lutris/games/linked-1700000000.yml", text.as_bytes());

    let mut again = std::process::Command::new(std::env::current_exe().unwrap());
    again.args(["--exact", "a_program_in_a_shared_folder_does_not_make_the_folder_a_game"]);
    again.env("HOME", &home).env("ANR_TEST_HOME", &home).env_remove("XDG_CONFIG_HOME");
    let output = again.output().unwrap();
    let said = String::from_utf8_lossy(&output.stdout);
    // A name that matches no test would pass too.
    assert!(output.status.success() && said.contains("1 passed"), "{said}");
}

/// A game in the Steam library `library` of `t`.
#[cfg(target_os = "linux")]
fn steam_game(t: &Temp, library: &str, id: u32, name: &str) {
    let text = format!("\"AppState\"\n{{\n\"appid\" \"{id}\"\n\"name\" \"{name}\"\n\"installdir\" \"{name}\"\n}}\n");
    t.file(&format!("{library}/steamapps/appmanifest_{id}.acf"), text.as_bytes());
    exe(t, &format!("{library}/steamapps/common/{name}/{name}.exe"), 10);
}

/// The list a Steam keeps of its library folders.
#[cfg(target_os = "linux")]
fn steam_libraries(t: &Temp, steam: &str, libraries: &[&str]) {
    let paths = libraries.iter().enumerate().map(|(i, path)| format!("\"{i}\"\n{{\n\"path\" \"{path}\"\n}}\n"));
    let text = format!("\"libraryfolders\"\n{{\n{}}}\n", paths.collect::<String>());
    t.file(&format!("{steam}/steamapps/libraryfolders.vdf"), text.as_bytes());
}

/// Runs a test again with a home of its own: Steam is looked for in it.
#[cfg(target_os = "linux")]
fn again_at_home(test: &str, home: &std::path::Path) {
    let mut again = std::process::Command::new(std::env::current_exe().unwrap());
    again.args(["--exact", test]).env("HOME", home).env("ANR_TEST_HOME", home);
    for name in ["XDG_CONFIG_HOME", "XDG_DATA_HOME", "SNAP_USER_DATA"] {
        again.env_remove(name);
    }
    let output = again.output().unwrap();
    let said = String::from_utf8_lossy(&output.stdout);
    // A name that matches no test would pass too.
    assert!(output.status.success() && said.contains("1 passed"), "{said}");
}

#[cfg(target_os = "linux")]
#[test]
fn the_flatpak_steam_finds_its_own_library() {
    const DATA: &str = ".var/app/com.valvesoftware.Steam/.local/share/Steam";
    if let Some(home) = std::env::var_os("ANR_TEST_HOME").map(PathBuf::from) {
        let found: Vec<_> = game::discover(&[]).into_iter().map(|g| (g.name, g.root)).collect();
        let disk = home.parent().unwrap().join("disk/steamapps/common/Disk");
        let boxed = home.join(DATA).join("steamapps/common/Boxed");
        let mut expected = vec![("Boxed".to_owned(), boxed), ("Disk".to_owned(), disk)];
        let native = home.join(".local/share/Steam/steamapps/common/Native");
        if native.is_dir() {
            expected.push(("Native".to_owned(), native));
        }
        assert_eq!(found, expected);
        return;
    }
    let t = Temp::new("flatpak-steam");
    let home = t.0.join("home");
    // As the sandbox sees them: its own folder, and a disk it was given.
    let inside = home.join(".local/share/Steam").display().to_string();
    let disk = t.0.join("disk").display().to_string();
    steam_libraries(&t, &format!("home/{DATA}"), &[&inside, &disk]);
    steam_game(&t, &format!("home/{DATA}"), 7, "Boxed");
    steam_game(&t, "disk", 8, "Disk");
    // Written for inside the sandbox: from outside it leads to the system's Steam, when there is one.
    let link = home.join(".var/app/com.valvesoftware.Steam/.steam/steam");
    fs::create_dir_all(link.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&inside, link).unwrap();
    again_at_home("the_flatpak_steam_finds_its_own_library", &home);

    steam_libraries(&t, "home/.local/share/Steam", &[&inside]);
    steam_game(&t, "home/.local/share/Steam", 9, "Native");
    again_at_home("the_flatpak_steam_finds_its_own_library", &home);
}

#[cfg(target_os = "linux")]
#[test]
fn a_linked_game_keeps_its_proton_prefix() {
    if let Some(home) = std::env::var_os("ANR_TEST_HOME").map(PathBuf::from) {
        let games = game::discover(&[]);
        let found: Vec<_> = games.iter().map(|g| (g.name.as_str(), wine::prefix(g, None))).collect();
        let prefix = |library: PathBuf, id: u32| Some(library.join(format!("steamapps/compatdata/{id}/pfx")));
        let (main, other) = (home.join(".local/share/Steam"), home.parent().unwrap().join("other"));
        let expected = [("Linked", prefix(main.clone(), 7)), ("Moved", prefix(other, 9)), ("Plain", prefix(main, 8))];
        assert_eq!(found, expected);
        return;
    }
    let t = Temp::new("linked-games");
    let home = t.0.join("home");
    const MAIN: &str = "home/.local/share/Steam";
    let other = t.0.join("other").display().to_string();
    steam_libraries(&t, MAIN, &[&home.join(".local/share/Steam").display().to_string(), &other]);
    let link = |from: &str, to: &str| {
        let (from, to) = (t.0.join(from), t.0.join(to));
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        fs::rename(&from, &to).unwrap();
        std::os::unix::fs::symlink(to, from).unwrap();
    };
    // The game's folder on another disk, and a whole `common`.
    steam_game(&t, MAIN, 7, "Linked");
    link(&format!("{MAIN}/steamapps/common/Linked"), "disk/Linked");
    steam_game(&t, MAIN, 8, "Plain");
    steam_game(&t, "other", 9, "Moved");
    link("other/steamapps/common", "disk/common");
    for (library, id) in [(MAIN, 7), (MAIN, 8), ("other", 9)] {
        t.file(&format!("{library}/steamapps/compatdata/{id}/pfx/user.reg"), b"");
    }
    // Left behind beside where the linked folder is now.
    t.file("compatdata/7/pfx/user.reg", b"");
    again_at_home("a_linked_game_keeps_its_proton_prefix", &home);
}

#[cfg(target_os = "linux")]
#[test]
fn only_our_own_appimage_is_replaced() {
    use anr_companion::platform::own_appimage;
    let t = Temp::new("appimage");
    let mount = t.0.join("mount");
    let ours = t.file("mount/usr/bin/anr-companion", b"");
    let loose = t.file("loose/anr-companion", b"");
    let image = PathBuf::from("/apps/Some.AppImage");
    let own = |folder: Option<&std::path::Path>, exe: &std::path::Path| {
        own_appimage(Some(image.clone()), folder.map(std::path::Path::to_owned), exe)
    };
    assert_eq!(own(Some(&mount), &ours), Some(image.clone()));
    // Opened from inside another program's AppImage: its variables come along.
    assert_eq!(own(Some(&mount), &loose), None);
    assert_eq!(own(None, &ours), None);
    assert_eq!(own(Some(std::path::Path::new("")), &ours), None);
}

#[test]
fn library_names_are_taken_in_any_case() {
    let t = Temp::new("any-case");
    exe(&t, "game/game.exe", 10);
    t.file("game/DXGI.dll", b"theirs");
    let state = one_game(&t);
    let game = state.game("g").unwrap();
    assert_eq!(state.package(game, false), Some((Package::OptiScalerFull, Some("winmm.dll"))));

    let ini = t.file("game/optiscaler.ini", b"[Upscalers]\n");
    let dir = t.0.join("game");
    assert!(game::other_optiscaler(&dir));
    assert_eq!(state.package(game, false), Some((Package::OptiScalerAddon, None)));
    assert_eq!(Layout::of(&dir, InstallKind::OptiScaler).opti, Some(ini));

    // A failed update puts them back, however they are spelled.
    let failed = install::replace(InstallKind::OptiScaler, &dir, None, || {
        fs::write(dir.join("DXGI.dll"), b"half").unwrap();
        Err(install::Error::Other("failed".into()))
    });
    assert!(failed.is_err());
    assert_eq!(fs::read(dir.join("DXGI.dll")).unwrap(), b"theirs");
}

#[cfg(target_os = "linux")]
#[test]
fn the_game_page_says_why_there_is_no_overlay() {
    let t = Temp::new("hidden");
    exe(&t, "game/game.exe", 10);
    t.fixture("game/anr/anr.ini", "anr.ini");
    let mut state = one_game(&t);
    let (exe, pid) = (t.0.join("game/game.exe"), std::process::id());
    state.set_processes([(pid, exe.as_path())].into_iter());
    state.inspect(pid, &exe, &["/proton/lib/wine/x86_64-unix/winex11.so".into()], false, true);
    assert_eq!(state.hidden, None);
    assert!(state.inspect(pid, &exe, &["/proton/lib/wine/x86_64-unix/winewayland.so".into()], false, false));
    assert_eq!(state.hidden, Some("game.overlay_wayland"));
    state.set_processes(std::iter::empty());
    assert_eq!(state.hidden, None);
}

#[cfg(target_os = "linux")]
#[test]
fn what_to_set_is_said_the_way_the_launcher_wants_it() {
    let t = Temp::new("variables");
    exe(&t, "steamapps/common/game/game.exe", 10);
    t.file("steamapps/common/game/OptiScaler/anr_optiscaler_install.json", br#"{"proxy": "winmm.dll"}"#);
    t.file("steamapps/common/game/OptiScaler.ini", b"");
    let root = t.0.join("steamapps/common/game");
    let game = |address: &str| {
        let game = Game::inspect(Some("steam:7".into()), "Game".into(), root.clone(), None, false).unwrap();
        Game { launch: vec![address.into()], ..game }
    };
    let (steam, heroic) = (game("steam://rungameid/7"), game("heroic://launch/gog/7"));
    let mut state = AppState::new(t.0.join("config.toml"));
    assert!(state.awaits_start(&steam) && state.awaits_start(&heroic));
    assert_eq!(state.variables(&steam), ["WINEDLLOVERRIDES=\"winmm=n,b\""]);
    assert!(state.variables(&heroic).is_empty(), "starting it once is enough");

    // It was started: the app writes to the prefix by itself.
    t.file("steamapps/compatdata/7/pfx/user.reg", b"");
    assert!(!state.awaits_start(&steam) && state.variables(&steam).is_empty());

    // Everything a running game needs goes in one line.
    state.set_games(vec![steam.clone()]);
    let (exe, pid) = (root.join("game.exe"), std::process::id());
    state.card = Some(Card { vendor: gpu::AMD, device: 1, name: String::new(), driver: String::new() });
    state.set_processes([(pid, exe.as_path())].into_iter());
    let loaded = ["d3d12.dll".into(), root.join("winmm.dll").display().to_string(), "/wine/winewayland.so".into()];
    state.inspect(pid, &exe, &loaded, true, true);
    state.metrics.silent = true;
    assert_eq!(state.variables(&steam), ["PROTON_ENABLE_WAYLAND=0", "PROTON_FORCE_NVAPI=1"]);
    state.set_hud_enabled("steam:7", false);
    assert_eq!(state.variables(&steam), ["PROTON_FORCE_NVAPI=1"], "nobody wants the overlay there");
}

#[cfg(target_os = "linux")]
#[test]
fn a_name_is_not_blamed_when_wine_was_never_told_about_it() {
    let t = Temp::new("blocked");
    exe(&t, "game/game.exe", 10);
    t.file("game/OptiScaler/anr_optiscaler_install.json", br#"{"proxy": "winmm.dll"}"#);
    t.file("game/OptiScaler.ini", b"");
    let mut state = one_game(&t);
    let exe = t.0.join("game/game.exe");
    // A process whose environment can be read, and says nothing about Wine.
    let pid = std::process::id();
    state.set_processes([(pid, exe.as_path())].into_iter());
    state.inspect(pid, &exe, &["d3d12.dll".into()], true, true);
    assert_eq!(state.silence(), "warning.override");
    assert_eq!(anr_companion::state::advice(state.silence()), "hud.reopen", "not to turn on DLSS");
    assert!(state.config.games.get("g").is_none_or(|g| g.refused.is_empty()));
}

#[cfg(target_os = "linux")]
#[test]
fn linux_sensors_come_from_sys_and_fdinfo() {
    use anr_companion::platform::Meter;
    let t = Temp::new("sensors");
    let now = Instant::now();
    let later = now + Duration::from_secs(2);
    let write = |path: &str, value: &str| {
        t.file(path, value.as_bytes());
    };

    write("amd/gpu_busy_percent", "97\n");
    write("amd/hwmon/hwmon3/temp1_input", "64000\n");
    write("amd/hwmon/hwmon3/power1_input", "231000000\n");
    let mut amd = Meter::new(gpu::AMD, t.0.join("amd"), t.0.join("proc"));
    assert_eq!(amd.load(1, now), Load { percent: Some(97), celsius: Some(64), watts: Some(231) });
    let mut none = Meter::new(gpu::AMD, t.0.join("nothing"), t.0.join("proc"));
    assert_eq!(none.load(1, now), Load::default());

    // i915: nanoseconds, one client behind two descriptors, and a second client.
    let client = |id: u32, ns: u64| format!("pos:\t0\ndrm-client-id:\t{id}\ndrm-engine-render:\t{ns} ns\n");
    write("i915/hwmon/hwmon0/temp1_input", "55000");
    write("i915/hwmon/hwmon0/energy1_input", "1000000");
    for (fd, id) in [(3, 1), (4, 1), (5, 2)] {
        write(&format!("proc/7/fdinfo/{fd}"), &client(id, 1_000_000));
    }
    let mut intel = Meter::new(gpu::INTEL, t.0.join("i915"), t.0.join("proc"));
    assert_eq!(intel.load(7, now), Load { percent: None, celsius: Some(55), watts: None }, "one look tells no rate");
    write("i915/hwmon/hwmon0/energy1_input", "61000000");
    for (fd, id) in [(3, 1), (4, 1), (5, 2)] {
        write(&format!("proc/7/fdinfo/{fd}"), &client(id, 501_000_000));
    }
    assert_eq!(intel.load(7, later), Load { percent: Some(50), celsius: Some(55), watts: Some(30) });
    assert_eq!(intel.load(7, later + Duration::from_secs(9)).percent, None, "too old to compare with");

    // xe: cycles against the cycles there were, the second temperature, either energy.
    let client = |busy: u64, total: u64| {
        format!("drm-client-id:\t9\ndrm-cycles-rcs:\t{busy}\ndrm-total-cycles-rcs:\t{total}\n")
    };
    fs::create_dir_all(t.0.join("drivers/xe")).unwrap();
    write("xe/hwmon/hwmon1/temp2_input", "70000");
    write("xe/hwmon/hwmon1/energy2_input", "0");
    std::os::unix::fs::symlink(t.0.join("drivers/xe"), t.0.join("xe/driver")).unwrap();
    write("proc/8/fdinfo/3", &client(100, 1000));
    let mut xe = Meter::new(gpu::INTEL, t.0.join("xe"), t.0.join("proc"));
    xe.load(8, now);
    write("xe/hwmon/hwmon1/energy2_input", "90000000");
    write("proc/8/fdinfo/3", &client(900, 2000));
    assert_eq!(xe.load(8, later), Load { percent: Some(80), celsius: Some(70), watts: Some(45) });
}

#[test]
fn an_error_report_carries_no_folders_or_games() {
    for (said, sent) in [
        // Names with quotes, colons and spaces, and what the system said.
        (r"install: C:\Users\Ana\Baldur's Gate 3: Deluxe\bin\_nvngx.dll: Acesso negado. (os error 5)", "install: <path> (os error 5)"),
        ("cp: cannot create regular file '/home/ana/Marvel's Spider-Man/x': Permission denied", "cp: cannot create regular file '<path>"),
        ("updating ANR: timeout (in path:/mnt/d/SteamLibrary/Some Game)", "updating ANR: timeout (in path:<path>"),
        ("updating ANR: timeout (in steam:1091500)", "updating ANR: timeout (in steam:<id>)"),
        // What the official scripts print, as PowerShell breaks it.
        ("close the game first (Cyberpunk2077 is runn\ning); nothing changed\nAt C:\\x.ps1:10", "close the game first"),
        ("folder not found: C:\n\\Users\\Ana\\Some Game", "folder not found: <path>"),
        ("no .exe in ~/Games/x. Found nested game .exe folder(s):\nSome Game/bin", "no .exe in <path>"),
        (r#"panic: Os { path: "C:\\Users\\Ana", code: 5 }"#, r#"panic: Os { path: "<path>"#),
        (r"cannot open \\server\ana\x or file:///home/ana", r"cannot open <path>"),
        ("panic: byte index 1 is not a char boundary; it is inside 'é' of `Pokémon`", "panic: byte index 1 is not a char boundary; it is inside 'é' of <text>"),
        // Nothing to hide.
        ("get https://github.com/a/b and/or retry: status 403", "get https://github.com/a/b and/or retry: status 403"),
    ] {
        assert_eq!(report::scrub(said), sent, "{said}");
    }
}

/// Reports are the user's choice: nobody who did not turn them on sends any.
#[test]
fn error_reports_are_off_until_the_user_turns_them_on() {
    let t = Temp::new("reports");
    let path = t.file("config.toml", b"onboarded = true\nauto_update = false\n");
    let mut state = AppState::new(path.clone());
    assert!(!state.config.send_errors && !Config::default().send_errors);
    assert!(report::send("error", "nobody asked for this", "").is_none());
    state.set_send_errors(true);
    assert!(Config::load(&path).0.send_errors);
    state.set_send_errors(false);
    assert!(!Config::load(&path).0.send_errors);
    assert!(report::send("error", "not any more", "").is_none());
}

/// The tour asks new users. Who comes from a version without reports hears about them once, after the update.
#[test]
fn an_update_from_before_error_reports_asks_about_them() {
    for seen in ["", "0.1.3", "0.1.10"] {
        assert!(report::never_asked(seen), "{seen}");
    }
    for seen in ["0.2.0", "0.2.1", "0.10.0"] {
        assert!(!report::never_asked(seen), "{seen}");
    }
}

#[test]
fn an_error_report_reaches_the_project_the_address_names() {
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let dsn = format!("http://key@{}/42", server.local_addr().unwrap());
    let got = std::thread::spawn(move || {
        let (stream, _) = server.accept().unwrap();
        let mut stream = BufReader::new(stream);
        let (mut head, mut length) = (String::new(), 0);
        loop {
            let mut line = String::new();
            stream.read_line(&mut line).unwrap();
            if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                length = n.trim().parse().unwrap();
            }
            if line.trim().is_empty() {
                break;
            }
            head += &line;
        }
        let mut body = vec![0; length];
        std::io::Read::read_exact(&mut stream, &mut body).unwrap();
        stream.get_mut().write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n").unwrap();
        (head, String::from_utf8(body).unwrap())
    });
    report::post(&dsn, &report::event("error", "it broke")).unwrap();
    let (head, body) = got.join().unwrap();
    assert!(head.starts_with("POST /api/42/envelope/ ") && head.contains("sentry_key=key"), "{head}");
    let lines: Vec<serde_json::Value> = body.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!((&lines[1]["type"], &lines[2]["message"]["formatted"]), (&"event".into(), &"it broke".into()));
    // The address is a blank one, so Sentry does not look the user's up.
    assert_eq!(lines[2]["user"], serde_json::json!({ "ip_address": "0.0.0.0" }));
    assert!(lines[2]["server_name"].is_null(), "{body}");
}

#[test]
fn a_cover_shows_two_letters_of_the_name() {
    for (name, letters) in [
        ("Alan Wake 2", "AW"),
        ("The Witcher 3: Wild Hunt", "W3"),
        ("Baldur's Gate 3", "BG"),
        ("Cyberpunk 2077", "CY"),
        ("Control", "CO"),
        ("2048", "20"),
        ("", ""),
    ] {
        assert_eq!(anr_companion::ui::library::initials(name), letters, "{name}");
    }
}

#[test]
fn steam_covers_are_found_wherever_steam_keeps_them() {
    let t = Temp::new("steam-covers");
    let steam = t.0.join("steam");
    let cover = |id| covers::of_steam(&steam, id);
    assert_eq!(cover(1), None);
    let cache = |path: &str| t.file(&format!("steam/appcache/librarycache/{path}"), b"picture");
    // The three layouts of its cache. What lies beside a cover is not one.
    for other in ["header.jpg", "library_hero.jpg", "logo.png", "0a1b/library_header.jpg"] {
        cache(&format!("1/{other}"));
    }
    assert_eq!(cover(1), None);
    let (own, hashed) = (cache("2/library_600x900.jpg"), cache("3/0a1b/library_capsule.jpg"));
    let (spoken, old) = (cache("4/0a1b/library_600x900_brazilian.jpg"), cache("5_library_600x900.jpg"));
    assert_eq!([2, 3, 4, 5].map(cover), [own, hashed, spoken, old].map(Some));
    // What somebody chose in Steam comes before.
    let chosen = t.file("steam/userdata/42/config/grid/2p.jpg", b"picture");
    assert_eq!(cover(2), Some(chosen));
}

#[test]
fn a_cover_of_the_users_stays_until_it_is_taken_back() {
    let t = Temp::new("own-cover");
    exe(&t, "game/game.exe", 10);
    let mut state = one_game(&t);
    let id = state.games[0].id.clone();
    let theirs = t.0.join("launcher.jpg");
    state.games[0].cover = Some(theirs.clone());
    let shown = |state: &AppState| state.cover(&state.games[0]);
    assert_eq!(shown(&state), Some(theirs.clone()));

    let picture = |name: &str, color: [u8; 3], [width, height]: [u32; 2]| {
        let path = t.0.join(name);
        image::RgbImage::from_pixel(width, height, image::Rgb(color)).save(&path).unwrap();
        path
    };
    let red = covers::copy(&picture("red.png", [255, 0, 0], [1600, 900])).unwrap();
    let blue = covers::copy(&picture("blue.webp", [0, 0, 255], [30, 40])).unwrap();
    assert_eq!(covers::copy(&t.file("notes.png", b"not a picture")), None);
    assert_eq!(covers::copy(&t.0.join("gone.png")), None);

    state.set_cover(&id, Some(&red));
    let first = shown(&state).unwrap();
    // The copy stays when the file goes, and after a start. GPUI wants blue first.
    fs::remove_file(t.0.join("red.png")).unwrap();
    let pixels = covers::load(&first).unwrap();
    let [b, _, r, _] = pixels.get_pixel(0, 0).0;
    assert!((pixels.width(), pixels.height()) == (360, 480) && r > 240 && b < 15, "{r} {b}");
    assert_eq!(Config::load(&t.0.join("config.toml")).0.games[&id].cover, state.config.games[&id].cover);

    // A new one takes the place of the old, unless another game has that too.
    state.set_cover("other", Some(&red));
    state.set_cover(&id, Some(&blue));
    let second = shown(&state).unwrap();
    assert!(first != second && first.is_file() && second.is_file());
    state.set_cover("other", None);
    assert!(!first.exists());
    state.set_cover(&id, None);
    assert!(!second.exists() && state.notices.is_empty());
    assert_eq!(shown(&state), Some(theirs));
}

#[test]
fn a_cover_stays_when_its_replacement_cannot_be_saved() {
    let t = Temp::new("unsaved-cover");
    exe(&t, "game/game.exe", 10);
    let mut state = one_game(&t);
    let id = state.games[0].id.clone();
    state.set_cover(&id, Some(b"first"));
    let first = state.own_cover(&id).unwrap();

    // A folder in the place of the settings: nothing can be written over it.
    let config = t.0.join("config.toml");
    let saved = fs::read(&config).unwrap();
    fs::remove_file(&config).unwrap();
    fs::create_dir(&config).unwrap();
    state.set_cover(&id, Some(b"second"));
    state.set_cover(&id, None);
    assert_eq!(state.notices.len(), 2, "{:?}", state.notices);

    // What the next start reads still has its picture.
    fs::remove_dir(&config).unwrap();
    fs::write(&config, saved).unwrap();
    assert_eq!(AppState::new(config).own_cover(&id), Some(first.clone()));
    assert!(first.is_file());
}

#[test]
fn a_very_long_picture_is_made_small_too() {
    let t = Temp::new("long-cover");
    for (size, kept, shown) in [
        ([3000, 700], (525, 700), (360, 480)),
        ([500, 3000], (500, 666), (360, 480)),
        // Nothing is ever made bigger, however thin.
        ([20, 2000], (20, 26), (20, 26)),
    ] {
        let path = t.0.join("picture.png");
        image::RgbImage::new(size[0], size[1]).save(&path).unwrap();
        let copy = image::load_from_memory(&covers::copy(&path).unwrap()).unwrap();
        let loaded = covers::load(&path).unwrap();
        assert_eq!(((copy.width(), copy.height()), loaded.dimensions()), (kept, shown), "{size:?}");
    }
}

fn logical(x: f32, y: f32, width: f32, height: f32) -> gpui::Bounds<gpui::Pixels> {
    gpui::Bounds { origin: gpui::point(gpui::px(x), gpui::px(y)), size: gpui::size(gpui::px(width), gpui::px(height)) }
}

#[test]
fn the_windows_follow_the_games_window() {
    use anr_companion::platform::{covered, menu_area};
    let (monitor, whole) = ([0, 0, 1920, 1080], logical(0., 0., 1920., 1080.));
    let in_window = covered(Some([320, 211, 1600, 931]), monitor, 1., whole).unwrap();
    assert!(in_window == logical(320., 211., 1280., 720.));

    // A second monitor, to the right of the first or to its left.
    let second = logical(1920., 0., 2560., 1440.);
    let there = covered(Some([2240, 200, 3520, 920]), [1920, 0, 4480, 1440], 1., second).unwrap();
    assert!(there == logical(2240., 200., 1280., 720.));
    let left = covered(Some([-1600, 100, -320, 820]), [-1920, 0, 0, 1080], 1., logical(-1920., 0., 1920., 1080.));
    assert!(left == Some(logical(-1600., 100., 1280., 720.)));

    // At 150% GPUI counts two pixels for every three of the system.
    let (large, scaled) = ([0, 0, 3840, 2160], logical(0., 0., 2560., 1440.));
    let window = covered(Some([300, 150, 2220, 1230]), large, 1.5, scaled).unwrap();
    assert!(window == logical(200., 100., 1280., 720.));

    // Partly off the screen: only what shows.
    let out = covered(Some([-200, 500, 1080, 1220]), monitor, 1., whole).unwrap();
    assert!(out == logical(0., 500., 1080., 580.));

    // A fullscreen game, even one a little bigger than the monitor: exactly the monitor, as before.
    for inside in [monitor, [-8, -8, 1928, 1088]] {
        assert!(covered(Some(inside), monitor, 1., whole) == Some(whole));
    }

    // Minimised, with no size, or nowhere to be seen: nothing to place on.
    for inside in [None, Some([500, 500, 500, 500]), Some([-32000, -32000, -31840, -31972])] {
        assert!(covered(inside, monitor, 1., whole).is_none(), "{inside:?}");
    }

    // The menu goes on the picture only where the app's smallest window fits.
    assert!(menu_area(in_window, whole) == (in_window, true));
    assert!(menu_area(logical(10., 10., 880., 600.), whole).1);
    for small in [logical(10., 10., 879., 900.), logical(10., 10., 1200., 599.), logical(10., 10., 640., 360.)] {
        assert!(menu_area(small, whole) == (whole, false));
    }
    // A monitor smaller than that is still all the game's.
    let tiny = logical(0., 0., 800., 480.);
    assert!(menu_area(tiny, tiny) == (tiny, true));
}

#[test]
fn the_glass_shows_what_lies_under_the_menu() {
    use anr_companion::platform::crop;
    // The picture of a window starts at its frame; the title bar and the borders are not under the menu.
    assert_eq!(crop([321, 211, 1601, 931], [320, 180], [1282, 752]), Some([1, 31, 1281, 751]));
    // Fullscreen: the whole picture.
    assert_eq!(crop([0, 0, 1920, 1080], [0, 0], [1920, 1080]), Some([0, 0, 1920, 1080]));
    // Half off the screen to the left: the half that shows.
    assert_eq!(crop([0, 100, 640, 820], [-640, 100], [1280, 720]), Some([640, 0, 1280, 720]));
    // A picture that has not caught up with the window yet.
    assert_eq!(crop([900, 900, 1000, 1000], [0, 0], [800, 600]), None);
}

/// One name of a binary VDF: written out, or its number in the table of `keys`, as since v41.
fn vdf_name(vdf: &mut Vec<u8>, keys: &mut Option<Vec<String>>, kind: u8, name: &str) {
    vdf.push(kind);
    let Some(keys) = keys else { return vdf.extend(name.bytes().chain([0])) };
    let at = keys.iter().position(|key| key == name).unwrap_or_else(|| {
        keys.push(name.into());
        keys.len() - 1
    });
    vdf.extend((at as u32).to_le_bytes());
}

/// An app's binary VDF, with these store categories.
fn app_vdf(categories: &[u32], keys: &mut Option<Vec<String>>) -> Vec<u8> {
    let mut vdf = Vec::new();
    vdf_name(&mut vdf, keys, 0, "appinfo");
    vdf_name(&mut vdf, keys, 2, "appid");
    vdf.extend(7u32.to_le_bytes());
    vdf_name(&mut vdf, keys, 0, "common");
    vdf_name(&mut vdf, keys, 1, "name");
    vdf.extend(b"Game\0");
    vdf_name(&mut vdf, keys, 0, "category");
    for n in categories {
        vdf_name(&mut vdf, keys, 2, &format!("category_{n}"));
        vdf.extend(1u32.to_le_bytes());
    }
    // The ends of `category`, `common`, `appinfo` and the whole.
    vdf.extend([8u8; 4]);
    vdf
}

/// A table of strings, each closed by a zero.
fn string_table(keys: &[String]) -> Vec<u8> {
    keys.iter().flat_map(|key| key.bytes().chain([0])).collect()
}

/// `appinfo.vdf`: v41 with a table of names, v40 without.
fn appinfo(apps: &[(u32, &[u32])], v41: bool) -> Vec<u8> {
    let mut keys = v41.then(Vec::new);
    let mut entries = Vec::new();
    for &(app, categories) in apps {
        let vdf = app_vdf(categories, &mut keys);
        entries.extend(app.to_le_bytes());
        entries.extend((60 + vdf.len() as u32).to_le_bytes());
        entries.extend([0u8; 60]);
        entries.extend(vdf);
    }
    entries.extend(0u32.to_le_bytes());
    let magic: u32 = if v41 { 0x0756_4429 } else { 0x0756_4428 };
    let mut file = [magic.to_le_bytes(), 1u32.to_le_bytes()].concat();
    if v41 {
        // The table of names comes last.
        file.extend((16 + entries.len() as u64).to_le_bytes());
    }
    file.extend(entries);
    if let Some(keys) = keys {
        file.extend((keys.len() as u32).to_le_bytes());
        file.extend(string_table(&keys));
    }
    file
}

/// A v42 shard: header, index, table of names and data.
fn appinfo_shard(apps: &[(u32, &[u32])]) -> Vec<u8> {
    let mut keys = Some(Vec::new());
    let (mut index, mut data) = (Vec::new(), Vec::new());
    for &(app, categories) in apps {
        let vdf = app_vdf(categories, &mut keys);
        // Four bytes of summary, which are skipped.
        for n in [app, data.len() as u32, 20 + vdf.len() as u32, 4, 0] {
            index.extend(n.to_le_bytes());
        }
        data.extend([0u8; 20]);
        data.extend(vdf);
    }
    let keys = keys.unwrap_or_default();
    let table = string_table(&keys);
    let sizes = [apps.len(), index.len(), keys.len(), table.len(), data.len()].map(|n| n as u32);
    let [count, index_size, strings, strings_size, data_size] = sizes;
    let header = [0x0756_442A, 1, 0, 256, count, index_size, strings, strings_size, data_size, 0, 0];
    header.into_iter().flat_map(u32::to_le_bytes).chain(index).chain(table).chain(data).collect()
}

#[test]
fn the_newest_steam_cache_wins() {
    let t = Temp::new("appinfo-both");
    let shard = format!("appcache/appinfo/appinfo_{:02x}.vdf", steam::shard(10));
    let whole = t.file("appcache/appinfo.vdf", &appinfo(&[(10, &[2]), (20, &[1])], true));
    let shard = t.file(&shard, &appinfo_shard(&[(10, &[2, 36])]));
    let written = |path: &std::path::Path, seconds: u64| {
        let time = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(seconds);
        fs::File::options().write(true).open(path).unwrap().set_modified(time).unwrap();
    };
    let read = || {
        let found = steam::read(&t.0, &HashSet::from([10, 20]));
        [10, 20].map(|app| found.get(&app).and_then(|info| info.play))
    };
    // Each app is taken from the file written last, of the ones that have it.
    written(&whole, 1000);
    written(&shard, 2000);
    assert_eq!(read(), [Some(Play::Both), Some(Play::Online)]);
    written(&whole, 3000);
    assert_eq!(read(), [Some(Play::Single), Some(Play::Online)]);
}

#[test]
fn steam_cache_tells_how_a_game_is_played() {
    let apps: [(u32, &[u32]); 6] = [
        (10, &[2]),
        (20, &[1, 36]),
        (30, &[2, 1, 38, 8]),
        // Multiplayer at the same screen is not online; with no word of a screen it is.
        (40, &[2, 1, 24]),
        (50, &[1]),
        (60, &[]),
    ];
    let info = |play, vac| steam::Info { play, vac };
    let expected = HashMap::from([
        (10, info(Some(Play::Single), false)),
        (20, info(Some(Play::Online), false)),
        (30, info(Some(Play::Both), true)),
        (40, info(Some(Play::Single), false)),
        (50, info(Some(Play::Online), false)),
        (60, info(None, false)),
    ]);
    // 70 is not in the cache.
    let wanted = HashSet::from([10, 20, 30, 40, 50, 60, 70]);

    let t = Temp::new("appinfo");
    for v41 in [false, true] {
        t.file("appcache/appinfo.vdf", &appinfo(&apps, v41));
        assert_eq!(steam::read(&t.0, &wanted), expected, "v41: {v41}");
        assert_eq!(steam::read(&t.0, &HashSet::from([50])), HashMap::from([(50, expected[&50])]));
    }

    // Cut short, or of a version not known here: nothing is known, and nothing fails.
    let whole = appinfo(&apps, true);
    for cut in [0, 3, 8, 12, 16, 40, whole.len() / 2, whole.len() - 1] {
        t.file("appcache/appinfo.vdf", &whole[..cut]);
        assert!(steam::read(&t.0, &wanted).is_empty(), "cut at {cut}");
    }
    let old = appinfo(&apps, false);
    t.file("appcache/appinfo.vdf", &old[..old.len() / 2]);
    let some = steam::read(&t.0, &wanted);
    assert!(some.len() < expected.len() && some.iter().all(|(app, info)| expected[app] == *info));
    let mut newer = whole;
    newer[0] = 0x2B;
    t.file("appcache/appinfo.vdf", &newer);
    assert!(steam::read(&t.0, &wanted).is_empty());
    assert!(steam::read(&t.0.join("nowhere"), &wanted).is_empty());

    // Since v42, each app is in the shard its id hashes to.
    assert_eq!(steam::shard(1), 0xB7);
    let t = Temp::new("appinfo-shards");
    let mut shards: BTreeMap<u8, Vec<(u32, &[u32])>> = BTreeMap::new();
    for app in apps {
        shards.entry(steam::shard(app.0)).or_default().push(app);
    }
    let path = |shard: u8| format!("appcache/appinfo/appinfo_{shard:02x}.vdf");
    for (&shard, apps) in &shards {
        t.file(&path(shard), &appinfo_shard(apps));
    }
    assert_eq!(steam::read(&t.0, &wanted), expected);
    // An empty file left in the old place does not hide them.
    t.file("appcache/appinfo.vdf", b"");
    assert_eq!(steam::read(&t.0, &wanted), expected);
    let cut = appinfo_shard(&shards[&steam::shard(10)]);
    t.file(&path(steam::shard(10)), &cut[..cut.len() - 1]);
    assert!(steam::read(&t.0, &wanted).len() < expected.len());
}

#[test]
fn risk_comes_from_anti_cheat_and_online_play() {
    for (play, anti_cheat, expected) in [
        (None, true, Risk::NotAdvised),
        (Some(Play::Single), true, Risk::NotAdvised),
        (Some(Play::Online), false, Risk::NotAdvised),
        (Some(Play::Both), false, Risk::Careful),
        (Some(Play::Single), false, Risk::Fine),
        (None, false, Risk::Unknown),
    ] {
        assert_eq!(risk::risk(play, anti_cheat), expected, "{play:?}, anti-cheat: {anti_cheat}");
    }

    let t = Temp::new("risk");
    exe(&t, "game.exe", 10);
    let mut game = Game::inspect(Some("steam:7".into()), "No such game".into(), t.0.clone(), None, false).unwrap();
    assert_eq!((game.risk(), game.needs_confirmation()), (Risk::Unknown, false));
    // Only online asks for confirmation, with no anti-cheat at all.
    game.set_steam(steam::Info { play: Some(Play::Online), vac: false });
    assert_eq!((game.needs_confirmation(), game.anti_cheat), (true, false));
    game.set_steam(steam::Info { play: Some(Play::Single), vac: true });
    assert!(game.anti_cheat && game.needs_confirmation());
    assert_eq!(game.anti_cheats, ["VAC"]);

    // Looking at the folder again keeps what Steam said.
    let mut state = AppState::new(t.0.join("config.toml"));
    state.set_games(vec![game]);
    state.refresh_game("steam:7");
    assert_eq!((state.games[0].play, state.games[0].anti_cheat), (Some(Play::Single), true));
    assert_eq!(state.games[0].anti_cheats, ["VAC"]);
}

#[test]
fn anti_cheats_are_named_by_their_files_and_by_the_list() {
    let t = Temp::new("anti-cheats");
    exe(&t, "game.exe", 10);
    t.file("bin/gameguard.des", b"");
    // Elden Ring, by its Steam id.
    let game = Game::inspect(Some("steam:1245620".into()), "Anything".into(), t.0.clone(), None, false).unwrap();
    assert!(game.anti_cheat);
    assert_eq!(game.anti_cheats, ["nProtect GameGuard", "Easy Anti-Cheat"]);

    // Without an id, by the exact name, whatever the marks. An entry for a league is not the game.
    assert_eq!(risk::listed(None, "COUNTER-STRIKE 2™"), ["VAC"]);
    assert!(risk::listed(None, "Counter-Strike 2 (FACEIT)").is_empty());
    // The list has no id under that name: CS2 has the one of Global Offensive.
    assert_eq!(risk::listed(Some(730), "Counter-Strike 2"), ["VAC"]);
    // Another id is another game, even under the same name.
    assert!(risk::listed(Some(7), "Elden Ring").is_empty());
    // Seen loose in a game's folder, away from their own.
    for file in ["ace-base.sys", "ace-core.sys", "ace-base64.dll"] {
        assert_eq!(risk::of_file(file, false), Some("Anti-Cheat Expert"), "{file}");
    }
    // An overlay watches nothing, though the source lists it with the anti-cheats.
    assert_eq!(risk::listed(Some(2215430), "Ghost of Tsushima Director's Cut"), [""; 0]);
    assert_eq!(risk::listed(Some(2698870), "Midnight Murder Club"), [""; 0]);
    assert!(!risk::listed(Some(230410), "Warframe").is_empty());
}

#[test]
fn a_game_only_played_online_is_not_repaired_on_its_own() {
    let t = Temp::new("online-repair");
    exe(&t, "game/game.exe", 10);
    let mut state = one_game(&t);
    for (play, itself) in [(Some(Play::Online), false), (Some(Play::Single), true), (Some(Play::Both), true), (None, true)] {
        state.games[0].play = play;
        assert_eq!(state.repairs_itself("g"), itself, "{play:?}");
    }
}

#[test]
fn compat_guesses_only_until_the_game_is_seen() {
    let t = Temp::new("likely");
    let game = |name: &str, library: &str| {
        exe(&t, &format!("{name}/game.exe"), 10);
        t.file(&format!("{name}/{library}"), b"");
        Game::inspect(Some(name.into()), name.into(), t.0.join(name), None, true).unwrap()
    };
    let mut state = AppState::new(t.0.join("config.toml"));
    state.set_games(vec![
        game("native", "Engine/Plugins/Streamline/nvngx_dlssg.dll"),
        game("agility", "D3D12/D3D12Core.dll"),
        game("optiscaler", "OptiScaler/D3D12_Optiscaler/D3D12Core.dll"),
        game("standalone", "anr/nvngx_dlssg.dll"),
    ]);
    assert_eq!(state.compat("native"), Compat::Likely);
    assert_eq!(state.compat("agility"), Compat::Likely);
    // What ANR and OptiScaler bring says nothing of the game.
    assert_eq!(state.compat("optiscaler"), Compat::Unknown);
    assert_eq!(state.compat("standalone"), Compat::Unknown);
    let native: Vec<bool> = state.games.iter().map(Game::native_frame_generation).collect();
    assert_eq!(native, [true, false, false, false]);

    assert!(state.set_api(7, &t.0.join("native/game.exe"), false));
    assert_eq!(state.compat("native"), Compat::Switch(None));
    assert!(state.set_api(8, &t.0.join("agility/game.exe"), true));
    assert_eq!(state.compat("agility"), Compat::Works);
}

#[test]
fn card_frame_generation_goes_by_the_name() {
    use gpu::FrameGeneration::{Multi, Single};
    for (vendor, name, expected) in [
        (gpu::NVIDIA, "NVIDIA GeForce RTX 4090", Some(Single)),
        (gpu::NVIDIA, "NVIDIA GeForce RTX 4050 Laptop GPU", Some(Single)),
        (gpu::NVIDIA, "NVIDIA GeForce RTX 5060", Some(Multi)),
        (gpu::NVIDIA, "NVIDIA GeForce RTX 5050 Laptop GPU", Some(Multi)),
        (gpu::NVIDIA, "NVIDIA GeForce RTX 3070", None),
        // Made from an RTX 40 chip.
        (gpu::NVIDIA, "NVIDIA GeForce RTX 3050 A Laptop GPU", None),
        // Professional cards of the same chips.
        (gpu::NVIDIA, "NVIDIA RTX 4000 Ada Generation", None),
        (gpu::NVIDIA, "NVIDIA RTX PRO 6000 Blackwell", None),
        (gpu::AMD, "AMD Radeon RX 9070 XT", None),
    ] {
        let card = Card { vendor, device: 0, name: name.into(), driver: String::new() };
        assert_eq!(card.frame_generation(), expected, "{name}");
    }
}

#[test]
fn detection_decisions() {
    use anr_companion::{gpu::FrameGeneration::*, ui::detection::*};
    let t = Temp::new("decisions");
    exe(&t, "game.exe", 10);
    fs::write(t.0.join("nvngx_dlss.dll"), b"x").unwrap();
    let mut g = Game::inspect(Some("steam:8".into()), "Game".into(), t.0.clone(), None, false).unwrap();
    assert_eq!(action(&g, Compat::Works, false), "games.details");
    assert_eq!(verdict(&g, Compat::Unknown).1, "games.not_verified");
    assert_eq!(verdict(&g, Compat::Works).1, "risk.unknown");
    g.play = Some(Play::Single);
    assert_eq!(verdict(&g, Compat::Likely).1, "compat.likely");
    assert_eq!(action(&g, Compat::Likely, false), "game.install");
    assert_eq!(action(&g, Compat::Works, true), "games.details");
    assert_eq!(tip(&g, true, Some(Multi)), None);
    g.native_fg = true;
    for kind in [Single, Multi] {
        assert_eq!(tip(&g, true, Some(kind)), Some(kind));
        assert_eq!(tip(&g, false, Some(kind)), None);
    }
    assert_eq!(tip(&g, true, None), None);
    assert_eq!(tip_text(Single, None), ("game.fg40", None));
    assert_eq!(tip_text(Multi, Some(false)), ("game.fg50", None));
    assert_eq!(tip_text(Multi, Some(true)), ("game.fg50", Some("game.fg_driver")));
    g.kind = InstallKind::Standalone;
    assert_eq!(tip(&g, true, Some(Multi)), None);
    g.kind = InstallKind::None;
    g.play = Some(Play::Both);
    assert_eq!(action(&g, Compat::Works, false), "games.details");
    assert_eq!(verdict(&g, Compat::Unknown).1, "risk.caution");
    assert!(!blocked(g.needs_confirmation(), false, false, false));
    g.play = Some(Play::Online);
    assert_eq!(reason(&g, true).0, "install.online");
    assert!(blocked(g.needs_confirmation(), false, false, false));
    assert!(!blocked(true, false, true, false));
    assert!(!blocked(true, true, false, false));
    assert!(blocked(true, false, true, true));
    g.anti_cheat = true;
    assert_eq!(reason(&g, true).0, "install.anticheat");
    g.anti_cheats = vec![" ".into(), "VAC".into()];
    assert_eq!(reason(&g, false), ("risk.named", "VAC".into()));
    assert_eq!(verdict(&g, Compat::Switch(None)).1, "compat.change");
    assert_eq!(verdict(&g, Compat::Never).1, "compat.no");
    assert_eq!(verdict(&g, Compat::Likely).1, "risk.avoid");
}

#[test]
fn detection_library() {
    use anr_companion::ui::{Filter, library::{Standing, filtered}};
    let t = Temp::new("grouping");
    let game = |name: &str, build, likely| {
        exe(&t, &format!("{name}/game.exe"), 10);
        t.file(&format!("{name}/nvngx_dlss.dll"), b"x");
        let mut g = Game::inspect(Some(name.into()), name.into(), t.0.join(name), None, false).unwrap();
        g.build = build;
        g.likely_modern = likely;
        g
    };
    let mut state = AppState::new(t.0.join("config.toml"));
    state.set_games(vec![
        game("Alpha", None, true),
        game("Beta", Some(Build::Modern), false),
        game("Gamma", Some(Build::Optional("-dx12")), false),
        game("Delta", None, false),
    ]);
    let (counts, cards) = filtered(&state, Filter::All, "");
    assert_eq!(counts, [4, 0, 1, 2, 1]);
    assert_eq!(cards[0].0, Standing::Without);
    assert_eq!(cards[1].0, Standing::Likely);
    assert_eq!(filtered(&state, Filter::Unverified, "alp"), (counts, vec![cards[1]]));
    assert_eq!(filtered(&state, Filter::Incompatible, "").1, [cards[3]]);
    state.running.insert("Alpha".into());
    assert_eq!(filtered(&state, Filter::All, "").1[0].0, Standing::Running);
}

#[test]
fn detection_placeholder_names() {
    use anr_companion::ui::detection::reason;
    let t = Temp::new("placeholders");
    exe(&t, "game.exe", 10);
    let mut g = Game::inspect(None, "Test".into(), t.0.clone(), None, true).unwrap();
    g.anti_cheat = true;
    for name in ["Unknown (Custom)", "Custom (Unknown)"] {
        g.anti_cheats = vec![name.into()];
        assert_eq!(reason(&g, false).0, "risk.cheat");
        assert_eq!(reason(&g, true).0, "install.anticheat");
        g.anti_cheats.insert(0, "Easy Anti-Cheat".into());
        assert_eq!(reason(&g, true), ("install.named", "Easy Anti-Cheat".into()));
    }
}

#[test]
fn detection_manual_without_dlss() {
    use anr_companion::ui::detection::action;
    let t = Temp::new("manual-no-dlss");
    exe(&t, "game.exe", 10);
    let mut g = Game::inspect(None, "Test".into(), t.0.clone(), None, true).unwrap();
    g.play = Some(Play::Single);
    assert_eq!(action(&g, Compat::Works, false), "game.install");
    assert_eq!(action(&g, Compat::Unknown, false), "games.verify");
}

#[test]
fn the_menu_closes_when_another_program_comes_to_the_front() {
    use anr_companion::platform::left_behind;
    let (app, game, browser) = (1, 2, 3);
    let mut shown = false;
    // Opening it may minimise the game and bring up something else before the menu itself is in front.
    for (front, playing) in [(Some(game), true), (None, false), (Some(browser), false)] {
        assert!(!left_behind(front, app, playing, &mut shown), "{front:?}");
    }
    // In front, then nobody for a moment, then the game again: it stays.
    for (front, playing) in [(Some(app), false), (None, false), (Some(game), true)] {
        assert!(!left_behind(front, app, playing, &mut shown), "{front:?}");
    }
    assert!(left_behind(Some(browser), app, false, &mut shown));
}

#[test]
fn the_menu_key_is_not_released_when_the_focus_moves() {
    use anr_companion::{
        hotkeys::{Action, Shortcuts},
        platform::{stays, wanted},
    };
    let keys = Shortcuts::default();
    let (playing, away) = (wanted(&keys, true, false), wanted(&keys, false, false));
    assert!(stays(Action::OpenMenu, &playing, &away) && stays(Action::OpenMenu, &away, &playing));
    // The overlay's key comes and goes with the game.
    assert!(!stays(Action::ToggleHud, &playing, &away) && !stays(Action::ToggleHud, &away, &playing));
    // Another key for the same thing, or while a new one is being typed: released.
    let changed = Shortcuts { open_menu: "Ctrl+F10".into(), ..keys };
    assert!(!stays(Action::OpenMenu, &playing, &wanted(&changed, true, false)));
    assert!(!stays(Action::OpenMenu, &playing, &wanted(&changed, true, true)));
}

#[test]
fn the_tray_menu_shows_the_key_beside_the_line_and_keeps_an_ampersand() {
    use anr_companion::platform::menu_text;
    assert_eq!(menu_text("Open ANR Companion", "Ctrl+F11"), "Open ANR Companion\tCtrl+F11");
    // No key chosen: nothing on the right.
    assert_eq!(menu_text("Show overlay", ""), "Show overlay");
    assert_eq!(menu_text("Ratchet & Clank · ANR active", ""), "Ratchet && Clank · ANR active");
}

/// A report of `size` bytes with square + cross + up-right + L1 + Create + Options held and the left stick right.
fn sony(id: u8, size: usize, sticks: usize, buttons: usize) -> Vec<u8> {
    let mut bytes = vec![0; size];
    bytes[0] = id;
    bytes[sticks..sticks + 4].copy_from_slice(&[255, 128, 128, 128]);
    bytes[buttons..buttons + 2].copy_from_slice(&[0x31, 0x31]);
    bytes
}

const SONY_HELD: Pad =
    Pad { buttons: pad::X | pad::A | pad::LB | pad::VIEW | pad::MENU, dpad: pad::UP | pad::RIGHT, stick: pad::RIGHT };

#[test]
fn every_playstation_report_is_read() {
    use Sony::*;
    for (model, bluetooth, id, size, sticks, buttons) in [
        (DualShock4, false, 0x01, 64, 1, 5),
        (DualShock4, true, 0x01, 10, 1, 5),
        (DualShock4, true, 0x11, 78, 3, 7),
        (DualSense, false, 0x01, 64, 1, 8),
        (DualSense, true, 0x01, 10, 1, 5),
        (DualSense, true, 0x31, 78, 2, 9),
    ] {
        let mut bytes = sony(id, size, sticks, buttons);
        assert_eq!(pad::sony_report(model, bluetooth, &bytes, 0), Some(SONY_HELD), "{model:?} {bluetooth} {id:#x}");
        assert_eq!(pad::sony_report(model, bluetooth, &bytes[..size - 1], 0), None, "cut {id:#x}");
        // Windows may pad a short report: the connection still says which it is.
        bytes.resize(size.max(78), 0);
        assert_eq!(pad::sony_report(model, bluetooth, &bytes, 0), Some(SONY_HELD), "padded {model:?} {id:#x}");
    }
    assert_eq!(pad::sony_report(DualSense, false, &[], 0), None);
    assert_eq!(pad::sony_report(DualSense, false, &sony(0x31, 78, 2, 9), 0), None);
    assert_eq!(pad::sony_report(DualShock4, false, &sony(0x02, 64, 1, 5), 0), None);
    let mut resting = sony(0x01, 64, 1, 8);
    resting[1..5].copy_from_slice(&[128; 4]);
    resting[8..10].copy_from_slice(&[0x08, 0]);
    assert_eq!(pad::sony_report(DualSense, false, &resting, 0), Some(Pad::default()));
    assert_eq!(pad::sony_model(0x054C, 0x0CE6), Some(DualSense));
    assert_eq!(pad::sony_model(0x054C, 0x09CC), Some(DualShock4));
    assert_eq!(pad::sony_model(0x045E, 0x0CE6), None);
}

#[test]
fn xbox_reads_the_same_both_ways_and_counts_once() {
    let read = pad::xinput(0x0020 | 0x0010 | 0x1000 | 0x1, 200, 0, 0, i16::MAX, 0);
    assert_eq!(read, Pad { buttons: pad::A | pad::LT | pad::VIEW | pad::MENU, dpad: pad::UP, stick: pad::UP });
    // Usages A, View and Menu, and the hat starting at 1.
    assert_eq!(pad::xbox_hid_buttons(&[1, 7, 8, 40, 0]), pad::A | pad::VIEW | pad::MENU);
    assert_eq!((pad::hat(1, 1), pad::hat(0, 1), pad::hat(8, 1)), (pad::UP, 0, pad::UP | pad::LEFT));
    // The same controller seen by XInput and by Raw Input, or by Steam Input's copy.
    assert_eq!(read.or(read), read);
}

fn buttons(buttons: u16) -> Pad {
    Pad { buttons, ..Default::default() }
}

fn dpad(dpad: u8) -> Pad {
    Pad { dpad, ..Default::default() }
}

#[test]
fn view_and_menu_held_open_and_close_the_menu() {
    let combo = buttons(pad::VIEW | pad::MENU);
    let mut navigator = Navigator::default();
    assert_eq!(navigator.update(combo, Mode::Closed, 0), []);
    assert_eq!(navigator.update(combo, Mode::Closed, 499), []);
    assert_eq!(navigator.update(combo, Mode::Closed, 500), [Press::Shortcut]);
    // The menu opens with both still down: not closed again until they were let go.
    assert_eq!(navigator.update(combo, Mode::Open, 5000), []);
    assert_eq!(navigator.update(buttons(pad::MENU), Mode::Open, 5100), []);
    assert_eq!(navigator.update(combo, Mode::Open, 6000), []);
    assert_eq!(navigator.update(Pad::default(), Mode::Open, 6100), []);
    // Closing waits for the release, so that the game does not get the buttons.
    assert_eq!(navigator.update(combo, Mode::Open, 7000), []);
    assert_eq!(navigator.update(combo, Mode::Open, 7500), []);
    assert_eq!(navigator.update(buttons(pad::VIEW), Mode::Open, 7600), []);
    assert_eq!(navigator.update(Pad::default(), Mode::Open, 7700), [Press::Shortcut]);
    // One of them alone, or both for a moment, does nothing.
    assert_eq!(navigator.update(buttons(pad::VIEW), Mode::Closed, 8000), []);
    assert_eq!(navigator.update(buttons(pad::VIEW), Mode::Closed, 9000), []);
    assert_eq!(navigator.update(combo, Mode::Closed, 9100), []);
    assert_eq!(navigator.update(Pad::default(), Mode::Closed, 9300), []);
}

#[test]
fn a_and_b_act_when_let_go() {
    let mut navigator = Navigator::default();
    assert_eq!(navigator.update(buttons(pad::A), Mode::Open, 0), []);
    // Nothing moves the selection from under the press.
    assert_eq!(navigator.update(Pad { buttons: pad::A | pad::RB, dpad: pad::DOWN, stick: 0 }, Mode::Open, 50), []);
    assert_eq!(navigator.update(Pad::default(), Mode::Open, 100), [Press::Key("enter")]);
    assert_eq!(navigator.update(Pad::default(), Mode::Open, 200), []);
    // A button held for ever does not block the press.
    assert_eq!(navigator.update(buttons(pad::B), Mode::Open, 300), []);
    assert_eq!(navigator.update(buttons(pad::B), Mode::Open, 2299), []);
    assert_eq!(navigator.update(buttons(pad::B), Mode::Open, 2300), [Press::Key("escape")]);
    assert_eq!(navigator.update(buttons(pad::B), Mode::Open, 9000), []);
    // Gone with the menu, if that closed some other way.
    assert_eq!(navigator.update(Pad::default(), Mode::Open, 9100), []);
    assert_eq!(navigator.update(buttons(pad::A), Mode::Open, 9200), []);
    assert_eq!(navigator.update(Pad::default(), Mode::Closed, 9300), []);
    assert_eq!(navigator.update(Pad::default(), Mode::Open, 9400), []);
}

#[test]
fn directions_repeat_and_bumpers_move_between_items() {
    let mut navigator = Navigator::default();
    let down = dpad(pad::DOWN);
    assert_eq!(navigator.update(down, Mode::Open, 0), [Press::Key("down")]);
    assert_eq!(navigator.update(down, Mode::Open, 399), []);
    assert_eq!(navigator.update(down, Mode::Open, 400), [Press::Key("down")]);
    assert_eq!(navigator.update(down, Mode::Open, 519), []);
    assert_eq!(navigator.update(down, Mode::Open, 520), [Press::Key("down")]);
    assert_eq!(navigator.update(Pad::default(), Mode::Open, 600), []);
    let left = Pad { stick: pad::LEFT, ..Default::default() };
    assert_eq!(navigator.update(left, Mode::Open, 700), [Press::Key("left")]);
    assert_eq!(navigator.update(Pad::default(), Mode::Open, 800), []);
    assert_eq!(navigator.update(buttons(pad::LB), Mode::Open, 900), [Press::Key("shift-tab")]);
    assert_eq!(navigator.update(buttons(pad::LB), Mode::Open, 2000), []);
    assert_eq!(navigator.update(buttons(pad::RB), Mode::Open, 2100), [Press::Key("tab")]);
    // Nothing of this without the menu.
    assert_eq!(navigator.update(down, Mode::Closed, 2200), []);
    assert_eq!(navigator.update(down, Mode::Closed, 3000), []);
}

#[test]
fn while_a_shortcut_is_being_recorded_only_b_gets_through() {
    let mut navigator = Navigator::default();
    let all = Pad { buttons: pad::A | pad::LB | pad::VIEW | pad::MENU, dpad: pad::UP, stick: 0 };
    assert_eq!(navigator.update(all, Mode::Capturing, 0), []);
    assert_eq!(navigator.update(all, Mode::Capturing, 3000), []);
    assert_eq!(navigator.update(Pad::default(), Mode::Capturing, 3100), []);
    assert_eq!(navigator.update(buttons(pad::B), Mode::Capturing, 3200), []);
    assert_eq!(navigator.update(Pad::default(), Mode::Capturing, 3300), [Press::Key("escape")]);
}

/// What the menu is made of: a tile that is on or off, and a button of the component library.
struct Tiles {
    on: bool,
    toggled: u32,
    clicked: u32,
}

impl gpui::Render for Tiles {
    fn render(&mut self, _: &mut gpui::Window, cx: &mut gpui::Context<Self>) -> impl gpui::IntoElement {
        use gpui::{InteractiveElement as _, ParentElement as _, StatefulInteractiveElement as _, Styled as _};
        let tile = gpui::div().id("tile").tab_index(0).w(gpui::px(80.)).h(gpui::px(80.));
        gpui::div()
            .child(tile.on_click(cx.listener(|view, _, _, _| (view.on, view.toggled) = (!view.on, view.toggled + 1))))
            .child(gpui_component::button::Button::new("button").label("ok").on_click(cx.listener(|view, _, _, _| {
                view.clicked += 1;
            })))
    }
}

#[gpui::test]
fn the_controller_presses_once_and_only_a_real_key_hides_it(cx: &mut gpui::TestAppContext) {
    use gpui::AppContext as _;
    let temp = Temp::new("pad-keys");
    let state = cx.update(|cx| {
        gpui_component::init(cx);
        let state = cx.new(|_| AppState::new(temp.0.join("config.toml")));
        pad::watch_keyboard(&state, cx);
        state
    });
    let mut tiles = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|_| Tiles { on: false, toggled: 0, clicked: 0 });
        tiles = Some(view.clone());
        gpui_component::Root::new(view, window, cx)
    });
    let tiles = tiles.unwrap();
    state.update(cx, |state, _| state.pad = Some(PadKind::Xbox));
    let send = |cx: &mut gpui::VisualTestContext, key: &'static str| {
        cx.run_until_parked();
        cx.update(|window, cx| pad::send(key, window, cx));
        cx.run_until_parked();
    };
    send(cx, "tab");
    send(cx, "enter");
    tiles.read_with(cx, |view, _| assert_eq!((view.on, view.toggled, view.clicked), (true, 1, 0)));
    send(cx, "tab");
    send(cx, "enter");
    tiles.read_with(cx, |view, _| assert_eq!((view.on, view.toggled, view.clicked), (true, 1, 1)));
    send(cx, "shift-tab");
    send(cx, "enter");
    tiles.read_with(cx, |view, _| assert_eq!((view.on, view.toggled, view.clicked), (false, 2, 1)));
    // Keys the app pressed for the controller are not the keyboard.
    state.read_with(cx, |state, _| assert_eq!(state.pad, Some(PadKind::Xbox)));
    cx.simulate_keystrokes("down");
    state.read_with(cx, |state, _| assert_eq!(state.pad, None));
}

fn pushed(stick: u8) -> Pad {
    Pad { stick, ..Default::default() }
}

#[test]
fn a_slanted_or_trembling_stick_presses_once() {
    let mut navigator = Navigator::default();
    assert_eq!(navigator.update(pushed(pad::UP), Mode::Open, 0), [Press::Key("up")]);
    assert_eq!(navigator.update(pushed(pad::UP | pad::RIGHT), Mode::Open, 10), []);
    // The stick has moved on: with Steam Input, its virtual controller is a moment behind.
    assert_eq!(navigator.update(pushed(pad::RIGHT), Mode::Open, 20), [Press::Key("right")]);
    assert_eq!(navigator.update(Pad::default(), Mode::Open, 30), []);

    // Trembling right where it starts to count.
    let (mut presses, mut way) = (Vec::new(), 0);
    for (i, x) in [0xC001, 0xBFFF, 0xC001, 0xBFFF, 0xC001].into_iter().enumerate() {
        way = pad::stick(x, 0x8000, 0xFFFF, way);
        presses.extend(navigator.update(pushed(way), Mode::Open, 100 + 10 * i as u64));
    }
    assert_eq!(presses, [Press::Key("right")]);
    assert_eq!(navigator.update(Pad::default(), Mode::Open, 200), []);

    // Turned slowly from up to right, then trembling across the diagonal: one step each.
    let around = [(0x8000, 0), (0xA000, 0x1000), (0xC800, 0x2000), (0xD800, 0x2900), (0xE000, 0x3800)];
    let diagonal = [(0xD800, 0x2700), (0xD800, 0x2900), (0xD800, 0x2700), (0xFFFF, 0x8000)];
    let (mut presses, mut way) = (Vec::new(), 0);
    for (i, (x, y)) in around.into_iter().chain(diagonal).enumerate() {
        way = pad::stick(x, y, 0xFFFF, way);
        presses.extend(navigator.update(pushed(way), Mode::Open, 300 + 10 * i as u64));
    }
    assert_eq!(presses, [Press::Key("up"), Press::Key("right")]);
    // Let go well back, not at the first step towards the centre.
    assert_eq!(pad::stick(0xB400, 0x8000, 0xFFFF, pad::RIGHT), pad::RIGHT);
    assert_eq!(pad::stick(0xB000, 0x8000, 0xFFFF, pad::RIGHT), 0);
    assert_eq!(pad::stick(0xB400, 0x8000, 0xFFFF, 0), 0);
}

#[test]
fn playstation_symbols_stay_while_steam_input_lets_go() {
    let (rest, cross) = (Pad::default(), buttons(pad::A));
    let seen = pad::kind(PadKind::Xbox, rest, cross, true);
    assert_eq!(seen, PadKind::PlayStation);
    // The virtual controller is still down when the real one is up.
    let seen = pad::kind(seen, cross, cross, false);
    assert_eq!(seen, PadKind::PlayStation);
    let seen = pad::kind(seen, cross, rest, false);
    assert_eq!(seen, PadKind::PlayStation);
    // A press from rest on an Xbox controller alone.
    assert_eq!(pad::kind(seen, rest, cross, false), PadKind::Xbox);
}

#[test]
fn the_tray_names_a_game_that_runs_without_anr() {
    let t = Temp::new("tray-game");
    exe(&t, "game/game.exe", 10);
    let path = t.0.join("game/game.exe");
    let mut state = one_game(&t);
    assert_eq!(state.games[0].kind, InstallKind::None);
    assert!(state.tray_game().is_none(), "nothing is running");
    state.set_processes([(7, path.as_path())].into_iter());
    assert_eq!(state.tray_game().map(|(game, active)| (game.id.as_str(), active)), Some(("g", false)));
    state.set_processes([].into_iter());
    assert!(state.tray_game().is_none());
}
