//! The app on a real X server with a window manager and a real Wine program as the game. By hand:
//! `IMAGE=linux dev/run.sh dev/e2e.sh`
#![cfg(target_os = "linux")]

use std::{
    fs,
    io::Write as _,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use anr_companion::platform;

/// Kills what the test started, also when it fails.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn wait_for<T>(what: &str, mut look: impl FnMut() -> Option<T>) -> T {
    let started = Instant::now();
    loop {
        if let Some(found) = look() {
            return found;
        }
        assert!(started.elapsed() < Duration::from_secs(60), "no {what}");
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn xdotool(arguments: &[&str]) -> String {
    let output = Command::new("xdotool").args(arguments).output().expect("xdotool");
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

fn screenshot(name: &str) {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/screens");
    fs::create_dir_all(&folder).unwrap();
    let file = folder.join(format!("linux-{name}.png"));
    assert!(Command::new("import").args(["-window", "root"]).arg(file).status().unwrap().success());
}

/// Left, top, right and bottom of the inside of a window.
fn inside(window: u32) -> [i32; 4] {
    let output = Command::new("xwininfo").args(["-id", &window.to_string()]).output().expect("xwininfo");
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    let value = |key: &str| -> i32 {
        let found = text.lines().find_map(|l| l.trim().strip_prefix(key));
        found.unwrap_or_else(|| panic!("{text}")).trim().parse().unwrap()
    };
    let (x, y) = (value("Absolute upper-left X:"), value("Absolute upper-left Y:"));
    [x, y, x + value("Width:"), y + value("Height:")]
}

/// The process whose window has the keyboard.
fn focused_pid() -> Option<u32> {
    xdotool(&["getwindowfocus", "getwindowpid"]).parse().ok()
}

#[test]
#[ignore = "needs an X server, a window manager and Wine"]
fn the_overlay_and_the_menu_work_over_a_wine_game() {
    let temp = std::env::temp_dir().join(format!("anr-companion-e2e-{}", std::process::id()));
    let _ = fs::remove_dir_all(&temp);
    let game = temp.join("Fake Game");
    fs::create_dir_all(game.join("anr")).unwrap();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    fs::copy(fixtures.join("anr.ini"), game.join("anr/anr.ini")).unwrap();
    let exe = game.join("game.exe");
    fs::copy("/usr/lib/x86_64-linux-gnu/wine/x86_64-windows/notepad.exe", &exe).unwrap();

    let prefix = temp.join("prefix");
    let wine = Command::new("wine").arg(&exe).env("WINEPREFIX", &prefix).env("WINEDEBUG", "-all").env("WINEDLLOVERRIDES", "mscoree,mshtml=").spawn();
    let _notepad = Running(wine.expect("wine"));
    let (first_window, pid) = wait_for("Wine window in front", || {
        platform::foreground().filter(|&(_, pid)| platform::exe_of(pid).as_deref() == Some(&exe))
    });
    let modules = platform::modules(pid);
    assert!(modules.iter().any(|m| m.ends_with("/ntdll.so")), "{modules:?}");
    assert!(modules.iter().any(|m| Path::new(m) == exe), "{modules:?}");

    let config = temp.join("config");
    fs::create_dir_all(config.join("ANR Companion")).unwrap();
    fs::write(
        config.join("ANR Companion/config.toml"),
        format!(
            "onboarded = true\nauto_update = false\nauto_update_app = false\n\
             seen_version = \"{}\"\n[[manual_games]]\nname = \"Fake Game\"\nroot = \"{}\"\n",
            anr_companion::selfupdate::VERSION,
            game.display()
        ),
    )
    .unwrap();
    let app = || {
        let mut app = Command::new(env!("CARGO_BIN_EXE_anr-companion"));
        app.env("XDG_CONFIG_HOME", &config)
            .env("XDG_DATA_HOME", temp.join("data"))
            // A Wayland session: the app must still be an X11 one.
            .env("WAYLAND_DISPLAY", "no-such-compositor");
        app
    };
    let mut first = Running(app().arg("--background").spawn().expect("app"));
    let app_pid = first.0.id();

    // What ANR writes while the game draws.
    std::thread::sleep(Duration::from_secs(3));
    let mut log = fs::File::create(game.join("anr/anr-test.log")).unwrap();
    let pacing =
        "[12:00:01.000] [info] pacing: 600 real frames in 10.0 s, interval median 16.00 p99 25.00 max 30.00 ms";
    writeln!(log, "{pacing}").unwrap();

    // The only window yet: the app started in the background.
    let windows = || -> Vec<String> {
        xdotool(&["search", "--onlyvisible", "--class", platform::APP_ID]).lines().map(str::to_owned).collect()
    };
    let geometry_of = |window: &str| xdotool(&["getwindowgeometry", "--shell", window]);
    let place_of = |window: &str| -> [i32; 4] {
        let geometry = geometry_of(window);
        let value = |key: &str| -> i32 {
            geometry.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix('=')).unwrap().parse().unwrap()
        };
        [value("X"), value("Y"), value("WIDTH"), value("HEIGHT")]
    };
    // GPUI rounds a window up to an even width, and starts it two pixels to the right.
    let in_corner = |window: &str, [_, top, right, _]: [i32; 4]| {
        let [x, y, width, _] = place_of(window);
        (x + width - right).abs() <= 2 && y == top
    };
    // With its first numbers the overlay gets another window. The other one there is a tip, at the bottom.
    std::thread::sleep(Duration::from_secs(1));
    // Wine may put another window in the first one's place within a few seconds: read it again after the waits.
    let (window, _) = wait_for("game still in front", || platform::foreground().filter(|front| front.1 == pid));
    if window != first_window {
        println!("the game's window changed: {first_window} -> {window}");
    }
    let first_window = window;
    // The game is in a window: the overlay goes in the corner of its picture, not of the screen.
    let picture = inside(first_window);
    assert!(picture != [0, 0, 1280, 800], "notepad is not in a window");
    let hud = wait_for("overlay", || windows().into_iter().find(|w| in_corner(w, picture)));
    screenshot("tip");
    let [x, y, width, height] = place_of(&hud);
    std::thread::sleep(Duration::from_secs(1));
    screenshot("overlay");
    let drawn = |name: &str, crop: &str| -> u32 {
        let file = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("target/screens/linux-{name}.png"));
        let colors = Command::new("convert").arg(file).args(["-crop", crop, "-format", "%k", "info:"]).output();
        String::from_utf8_lossy(&colors.expect("convert").stdout).trim().parse().unwrap()
    };
    // A blank window has one colour; the pill and its text have many.
    assert!(drawn("overlay", &format!("{width}x{height}+{x}+{y}")) > 16, "the overlay drew nothing");
    // A click on the overlay lands on what is under it.
    xdotool(&["mousemove", &(x + width / 2).to_string(), &(y + height / 2).to_string()]);
    let under = xdotool(&["getmouselocation", "--shell"]);
    assert!(!under.lines().any(|l| l == format!("WINDOW={hud}")), "the overlay takes the pointer: {under}");

    // The game's window moves and changes size: the same overlay window goes with it.
    let game_window = first_window.to_string();
    let shape_game = |x: &str, y: &str, width: &str, height: &str| {
        xdotool(&["windowsize", &game_window, width, height]);
        xdotool(&["windowmove", &game_window, x, y]);
        std::thread::sleep(Duration::from_secs(2));
        inside(first_window)
    };
    let moved = shape_game("60", "90", "700", "420");
    assert!(moved != picture, "the game did not move");
    wait_for("overlay on the moved game", || in_corner(&hud, moved).then_some(()));
    screenshot("moved");

    // Big enough for the menu: it opens over the game's picture, and stays where it opened.
    let big = shape_game("100", "60", "1000", "660");
    xdotool(&["key", "ctrl+F11"]);
    wait_for("menu with the keyboard", || (focused_pid() == Some(app_pid)).then_some(()));
    std::thread::sleep(Duration::from_secs(2));
    let covers = |picture: [i32; 4]| {
        let [left, top, right, bottom] = picture;
        windows().into_iter().any(|w| {
            let [x, y, width, height] = place_of(&w);
            (x - left).abs() <= 2 && y == top && (x + width - right).abs() <= 2 && y + height == bottom
        })
    };
    wait_for("menu on the game", || covers(big).then_some(()));
    screenshot("windowed");
    shape_game("180", "100", "960", "640");
    assert!(covers(big), "the menu moved");
    // Another program comes to the front: the menu goes, and the game does not get the keyboard.
    let other = Running(Command::new("xev").stdout(Stdio::null()).spawn().expect("xev"));
    wait_for("menu closed behind another program", || (!covers(big)).then_some(()));
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(platform::foreground().map(|front| front.1), Some(other.0.id()));
    drop(other);
    wait_for("game with the keyboard again", || {
        (platform::foreground()?.1 == pid && focused_pid() != Some(app_pid)).then_some(())
    });
    // Too small for the menu: the rest goes as on a fullscreen game.
    shape_game("60", "90", "700", "420");

    xdotool(&["key", "ctrl+F11"]);
    wait_for("menu with the keyboard", || (focused_pid() == Some(app_pid)).then_some(()));
    std::thread::sleep(Duration::from_secs(2));
    screenshot("panel");
    // Everything, back to the library, then the search box and letters: the screenshot shows them.
    for (x, y) in [("1064", "696"), ("150", "123"), ("1040", "126")] {
        xdotool(&["mousemove", x, y, "click", "1"]);
        std::thread::sleep(Duration::from_secs(1));
    }
    xdotool(&["type", "--delay", "100", "fake"]);
    std::thread::sleep(Duration::from_secs(1));
    screenshot("menu");
    assert!(drawn("menu", "1280x800+0+0") > 256, "the menu drew nothing");
    xdotool(&["key", "Escape"]);
    wait_for("game with the keyboard again", || {
        // By its process: Wine may have put another window in the place of the first.
        (platform::foreground()?.1 == pid && focused_pid() != Some(app_pid)).then_some(())
    });

    let mut second = app().spawn().expect("second start");
    assert!(wait_for("second copy to leave", || second.try_wait().unwrap()).success());
    wait_for("desktop window", || {
        let named = xdotool(&["search", "--onlyvisible", "--name", "^ANR Companion$"]);
        (!named.is_empty()).then_some(())
    });
    std::thread::sleep(Duration::from_secs(2));
    screenshot("desktop");
    assert!(drawn("desktop", "1280x800+0+0") > 256, "the window drew nothing");
    // The first time it closes, a tip says how to come back: there is no tray here.
    xdotool(&["key", "Escape"]);
    wait_for("word about the way back", || windows().iter().any(|w| geometry_of(w).contains("WIDTH=404")).then_some(()));
    std::thread::sleep(Duration::from_secs(1));
    screenshot("tray");

    // The game closes: its prefix now prefers ANR's library.
    drop(_notepad);
    assert!(Command::new("wineserver").arg("-k").env("WINEPREFIX", &prefix).status().is_ok());
    wait_for("override in the prefix", || {
        let registry = fs::read_to_string(prefix.join("user.reg")).ok()?;
        registry.contains("\"_nvngx\"=\"native,builtin\"").then_some(())
    });

    // Gamescope has an X server of its own, so its game never comes to the front of this one.
    let other = temp.join("other");
    assert!(Command::new("cp").arg("-a").args([&prefix, &other]).status().unwrap().success());
    let _server = Running(Command::new("Xvfb").args([":77", "-screen", "0", "800x600x24"]).spawn().expect("Xvfb"));
    std::thread::sleep(Duration::from_secs(1));
    let mut wine = Command::new("wine");
    wine.arg(&exe).env("WINEPREFIX", &other).env("WINEDEBUG", "-all").env("WINEDLLOVERRIDES", "mscoree,mshtml=");
    let _game = Running(wine.env("DISPLAY", ":77").env("GAMESCOPE_WAYLAND_DISPLAY", "gamescope-0").spawn().expect("wine"));
    wait_for("game on another X server", || {
        let config = fs::read_to_string(config.join("ANR Companion/config.toml")).ok()?;
        config.contains(&format!("prefix = \"{}\"", other.display())).then_some(())
    });
    std::thread::sleep(Duration::from_secs(1));
    screenshot("gamescope");
    // Without a tray, this is the only way out: Settings, then Quit.
    assert!(app().status().expect("another start").success());
    std::thread::sleep(Duration::from_secs(2));
    for (x, y) in [("779", "63"), ("573", "496")] {
        xdotool(&["mousemove", x, y, "click", "1"]);
        std::thread::sleep(Duration::from_secs(1));
    }
    assert!(wait_for("end of the app", || first.0.try_wait().unwrap()).success());
    let _ = Command::new("wineserver").arg("-k").env("WINEPREFIX", &other).status();
    let _ = fs::remove_dir_all::<PathBuf>(temp);
}

/// What **Record** in the panel over the game does: ANR has nothing but its keys.
#[test]
#[ignore = "needs an X server and a window manager"]
fn a_key_reaches_the_game_and_no_other_window() {
    use std::io::Read as _;
    let listen = || {
        let mut xev = Command::new("xev").args(["-event", "keyboard"]).stdout(Stdio::piped()).spawn().expect("xev");
        let out = xev.stdout.take().unwrap();
        let xev = Running(xev);
        let window = wait_for("window in front", || platform::foreground().filter(|front| front.1 == xev.0.id())).0;
        (xev, window, out)
    };
    let press = |key: &str| platform::press(anr_companion::hotkeys::vk(key).unwrap());
    let heard = |xev: Running, mut out: std::process::ChildStdout| {
        drop(xev);
        let mut text = String::new();
        out.read_to_string(&mut text).unwrap();
        text
    };

    let (game, window, out) = listen();
    platform::restore_foreground(window);
    press("F6");
    press("Insert");
    std::thread::sleep(Duration::from_secs(1));
    // The user moved on to another program: the key is not for it.
    let (other, _, other_out) = listen();
    platform::restore_foreground(window);
    press("F7");
    std::thread::sleep(Duration::from_secs(1));

    let (game, other) = (heard(game, out), heard(other, other_out));
    for key in ["F6", "Insert"] {
        assert_eq!(game.matches(&format!(", {key})")).count(), 2, "{key} goes down and up: {game}");
    }
    assert!(!game.contains(", F7)") && !other.contains(", F7)"), "{game}{other}");
}
