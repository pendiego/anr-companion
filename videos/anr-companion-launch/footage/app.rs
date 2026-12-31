//! Films the real app for the launch video: the views, clicks and motion are the app's own.
//! It runs as an integration test in a copy of the repository, see `pc.sh`.
//! Frames go to `target/film/<take>/00000.jpg`. `PROBE=0,90` renders only those frames, as PNG.

use std::{
    fs,
    io::BufWriter,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

use anr_companion::{
    compat::Build,
    config::{GameConfig, Hud, HudStyle, Language},
    game::Game,
    glass::Backdrop,
    install::Release,
    state::AppState,
    telemetry::Metrics,
    theme,
    ui::{Menu, hud},
    updater::Latest,
};
use gpui::{
    AnyView, AnyWindowHandle, AppContext as _, Context, Entity, HeadlessAppContext, InputEvent as _, IntoElement,
    ParentElement, Render, RenderImage, Styled, Window, div, img, point, px, rgb, size,
};
use gpui_component::Root;
use serde_json::Value;

const FRAME: Duration = Duration::from_nanos(16_666_667);
const FAVORITE: &str = "My favorite game";
const SALE: &str = "The one from the sale";
const UNFINISHED: &str = "The one I never finished";

static TURN: Mutex<()> = Mutex::new(());

enum Behind {
    Flat(u32),
    Game(Arc<RenderImage>),
}

/// The headless renderer is opaque: what is behind the window is painted inside it.
struct Over {
    view: AnyView,
    behind: Behind,
}

impl Render for Over {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let back = div().size_full().relative();
        let back = match &self.behind {
            Behind::Flat(color) => back.bg(rgb(*color)),
            Behind::Game(image) => back.child(img(image.clone()).absolute().inset_0().size_full()),
        };
        back.child(div().absolute().inset_0().child(self.view.clone()))
    }
}

fn work(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(path)
}

fn probe() -> Option<Vec<usize>> {
    std::env::var("PROBE").ok().map(|v| v.split(',').map(|n| n.parse().unwrap()).collect())
}

struct Film {
    cx: HeadlessAppContext,
    name: &'static str,
    probe: Option<Vec<usize>>,
    _turn: MutexGuard<'static, ()>,
}

impl Film {
    fn new(name: &'static str) -> Film {
        let turn = TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let text = Arc::new(gpui_renderer_wgpu::CosmicTextSystem::new(theme::FONT));
        let mut cx = HeadlessAppContext::with_platform(text, Arc::new(gpui_kit_assets::AllAssets), || {
            gpui_renderer_wgpu::WgpuHeadlessRenderer::new().map(|r| Some(Box::new(r) as Box<dyn gpui::PlatformHeadlessRenderer>))
        });
        cx.update(|cx| {
            gpui_component::init(cx);
            theme::init(cx);
            cx.set_reduce_motion(false);
        });
        fs::create_dir_all(work("target/film").join(name)).unwrap();
        Film { cx, name, probe: probe(), _turn: turn }
    }

    /// One tick of the app's clock, drawn, and saved when wanted. Nothing once the window has closed itself.
    fn tick(&mut self, window: AnyWindowHandle, frame: usize) {
        self.cx.advance_clock(FRAME);
        self.cx.run_until_parked();
        if self.cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx)).is_err() {
            return;
        }
        let dir = work("target/film").join(self.name);
        match &self.probe {
            Some(only) if !only.contains(&frame) => {}
            Some(_) => self.cx.capture_screenshot(window).unwrap().save(dir.join(format!("probe-{frame:05}.png"))).unwrap(),
            None => {
                let image = image::DynamicImage::ImageRgba8(self.cx.capture_screenshot(window).unwrap()).into_rgb8();
                let file = BufWriter::new(fs::File::create(dir.join(format!("{frame:05}.jpg"))).unwrap());
                image::codecs::jpeg::JpegEncoder::new_with_quality(file, 98).encode_image(&image).unwrap();
            }
        }
    }
}

fn game(name: &str, installed: bool) -> Game {
    // The dialog shows it without the copy's own folder: C:\Games\….
    let dir = work("Games").join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("game.exe"), b"x").unwrap();
    fs::write(dir.join("nvngx_dlss.dll"), b"x").unwrap();
    if installed {
        fs::create_dir_all(dir.join("anr")).unwrap();
        fs::copy(work("tests/fixtures/anr.ini"), dir.join("anr/anr.ini")).unwrap();
    }
    Game::inspect(Some(format!("test:{name}")), name.into(), dir, None, true).unwrap()
}

fn state(cx: &mut HeadlessAppContext, installed: bool) -> Entity<AppState> {
    let mut list = vec![game(SALE, true), game(UNFINISHED, true), game(FAVORITE, installed)];
    list[2].build = Some(Build::Modern);
    let config = work("target/film/config.toml");
    let _ = fs::remove_file(&config);
    cx.update(|cx| {
        cx.new(|_| {
            let mut state = AppState::new(config);
            state.config.language = Language::En;
            state.config.onboarded = true;
            rust_i18n::set_locale("en");
            gpui_component::set_locale("en");
            for name in [SALE, UNFINISHED, FAVORITE].iter().take(if installed { 3 } else { 2 }) {
                let known = GameConfig { version: Some("v0.2.0".into()), ..Default::default() };
                state.config.games.insert(format!("test:{name}"), known);
            }
            state.latest = Latest::Ready(Arc::new(Release { tag: "v0.2.0".into(), assets: Vec::new() }));
            state.set_games(list);
            state
        })
    })
}

/// The app's own sample numbers, moving a little, as they do in a game.
fn metrics(step: usize) -> Metrics {
    let wave = |seed: f32| ((step as f32 * 0.9 + seed).sin() + (step as f32 * 2.3 + seed * 3.).sin()) * 0.5;
    let mut m = anr_companion::ui::overlay_sample();
    let real = 60. + 0.45 * wave(0.4);
    m.fps_real = Some(real);
    m.fps_shown = Some(real * 4.);
    m.low_1 = Some(45. + 0.9 * wave(2.));
    m.history = (step..step + 90).map(|i| 16.6 + ((i * 13) % 17) as f32 * 0.2 - 1.6).collect();
    m
}

/// Position at `t` on a path of `[time, x, y]`: still between moves, eased on them.
/// The composition moves the drawn cursor with the same function.
fn along(path: &[Value], t: f64) -> (f32, f32) {
    let at = |i: usize, k: usize| path[i][k].as_f64().unwrap();
    let mut i = 0;
    while i + 1 < path.len() && t >= at(i + 1, 0) {
        i += 1;
    }
    if i + 1 == path.len() || t <= at(0, 0) {
        return (at(i, 1) as f32, at(i, 2) as f32);
    }
    let u = (t - at(i, 0)) / (at(i + 1, 0) - at(i, 0));
    let u = if u < 0.5 { 4. * u * u * u } else { 1. - (2. - 2. * u).powi(3) / 2. };
    let mix = |k| (at(i, k) + (at(i + 1, k) - at(i, k)) * u) as f32;
    (mix(1), mix(2))
}

/// The desktop window: pick the game, install ANR, switch the features on, reach for Play.
#[test]
fn desktop() {
    let mut film = Film::new("desktop");
    let take: Value = serde_json::from_str(&fs::read_to_string(work("take.json")).unwrap()).unwrap();
    let path = take["cursor"].as_array().unwrap();
    let frame_of = |v: &Value| (v.as_f64().unwrap() * 60.).round() as usize;
    let clicks: Vec<usize> = take["clicks"].as_array().unwrap().iter().map(frame_of).collect();
    let press = frame_of(&take["press"]);
    let state = state(&mut film.cx, false);
    let window = film
        .cx
        .open_window(size(px(1200.), px(800.)), |window, cx| {
            let view = cx.new(|cx| {
                let mut menu = Menu::new(state.clone(), false, window, cx);
                menu.select(format!("test:{SALE}"), cx);
                menu
            });
            let over = cx.new(|_| Over { view: view.into(), behind: Behind::Flat(0x101820) });
            cx.new(|cx| Root::new(over, window, cx))
        })
        .unwrap();
    let window = AnyWindowHandle::from(window);
    film.cx.run_until_parked();
    // Let the opening settle before the first frame.
    for _ in 0..90 {
        film.cx.advance_clock(FRAME);
        film.cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx)).unwrap();
    }
    for frame in 0..frame_of(&take["length"]) {
        let (x, y) = along(path, frame as f64 / 60.);
        let at = point(px(x), px(y));
        film.cx
            .update_window(window, |_, window, cx| {
                window.dispatch_event(gpui::MouseMoveEvent { position: at, ..Default::default() }.to_platform_input(), cx);
                let (button, click_count) = (gpui::MouseButton::Left, 1);
                if clicks.contains(&frame) || frame == press {
                    let down = gpui::MouseDownEvent { position: at, button, click_count, ..Default::default() };
                    window.dispatch_event(down.to_platform_input(), cx);
                }
                // Play is pressed but never released: there is no game here to start.
                if clicks.contains(&frame) {
                    let up = gpui::MouseUpEvent { position: at, button, click_count, ..Default::default() };
                    window.dispatch_event(up.to_platform_input(), cx);
                }
            })
            .unwrap();
        film.tick(window, frame);
    }
}

/// The menu over the running game: the glass refracts the film's own frames, one by one.
#[test]
fn over_game() {
    let mut film = Film::new("menu");
    let take: Value = serde_json::from_str(&fs::read_to_string(work("take.json")).unwrap()).unwrap();
    let first = take["menu"]["ride"].as_u64().unwrap() as usize;
    let length = take["menu"]["frames"].as_u64().unwrap() as usize;
    let close = take["menu"]["close"].as_u64().unwrap() as usize;
    let state = state(&mut film.cx, true);
    let id = format!("test:{FAVORITE}");
    film.cx.update(|cx| {
        state.update(cx, |state, _| {
            state.running.insert(id.clone());
            state.current = Some((id.clone(), 1));
            state.metrics = metrics(0);
        })
    });
    let game = |frame: usize| {
        let file = Path::new(&std::env::var("FRAMES").unwrap()).join(format!("ride/{:05}.jpg", first + frame));
        let mut pixels = image::open(file).unwrap().into_rgba8();
        pixels.pixels_mut().for_each(|p| p.0.swap(0, 2));
        let (w, h) = pixels.dimensions();
        let small = image::imageops::thumbnail(&pixels, 1280, 720);
        let glass = Arc::new(Backdrop::new(small.into_raw(), 1280, 720, false).unwrap());
        assert_eq!((w, h), (1920, 1080));
        (Arc::new(RenderImage::new(vec![image::Frame::new(pixels)])), glass)
    };
    let (mut menu, mut over) = (None, None);
    let (image, glass) = game(0);
    let window = film
        .cx
        .open_window(size(px(1280.), px(720.)), |window, cx| {
            let view = cx.new(|cx| {
                let mut menu = Menu::new(state.clone(), true, window, cx);
                menu.set_backdrop(glass, cx);
                menu
            });
            menu = Some(view.clone());
            let entity = cx.new(|_| Over { view: view.into(), behind: Behind::Game(image) });
            over = Some(entity.clone());
            cx.new(|cx| Root::new(entity, window, cx))
        })
        .unwrap();
    let (window, menu, over) = (AnyWindowHandle::from(window), menu.unwrap(), over.unwrap());
    for frame in 0..length {
        let (image, glass) = game(frame);
        let gone = film.cx.update_window(window, |_, window, cx| {
            menu.update(cx, |menu, cx| menu.set_backdrop(glass, cx));
            let old = over.update(cx, |over, cx| {
                cx.notify();
                std::mem::replace(&mut over.behind, Behind::Game(image))
            });
            if let Behind::Game(old) = old {
                cx.drop_image(old, Some(window));
            }
        });
        if gone.is_err() {
            break; // The menu has closed its window.
        }
        film.cx.update(|cx| {
            state.update(cx, |state, cx| {
                state.metrics = metrics(frame / 6);
                state.dismiss_menu = frame >= close;
                cx.notify();
            })
        });
        film.tick(window, frame);
    }
}

/// The overlay, on black and on white: `cut.mjs` takes its transparency from the difference.
#[test]
fn overlay() {
    let mut film = Film::new("hud");
    let cfg = Hud { style: HudStyle::Card, scale: 160, ..Default::default() };
    struct Live(Metrics, Hud);
    impl Render for Live {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().p(px(hud::MARGIN)).child(hud::hud(&self.0, &self.1, Instant::now()))
        }
    }
    for step in 0..80 {
        for (color, on) in [(0x000000, "black"), (0xffffff, "white")] {
            let (data, cfg) = (metrics(step), cfg.clone());
            let window = film
                .cx
                .open_window(hud::window_size(&data, &cfg, Instant::now()), |_, cx| {
                    let view = cx.new(|_| Live(data, cfg));
                    cx.new(|_| Over { view: view.into(), behind: Behind::Flat(color) })
                })
                .unwrap();
            film.cx.run_until_parked();
            let window = AnyWindowHandle::from(window);
            for _ in 0..2 {
                film.cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx)).unwrap();
                film.cx.run_until_parked();
            }
            let file = work("target/film/hud").join(format!("{on}-{step:03}.png"));
            film.cx.capture_screenshot(window).unwrap().save(file).unwrap();
            film.cx.update_window(window, |_, window, _| window.remove_window()).unwrap();
        }
    }
}
