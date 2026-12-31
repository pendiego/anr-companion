//! Renders every screen to `target/screens/*.png` for review. No window system needed.

use std::{
    collections::VecDeque,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

use anr_companion::{
    compat::Build,
    config::{GameConfig, HudStyle, Language},
    game::{Game, InstallKind},
    glass::Backdrop,
    gpu::{self, Card, Load, Reading},
    install::Release,
    state::AppState,
    telemetry::Metrics,
    theme,
    ui::{Menu, Page, hud},
    updater::{Latest, Updating},
};
use gpui::{
    AnyView, AnyWindowHandle, AppContext as _, Context, Entity, HeadlessAppContext, InputEvent as _, IntoElement,
    ParentElement, Render, RenderImage, Styled, Window, div, img, point, px, rgb, size,
};
use gpui_component::Root;

fn out(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/screens");
    fs::create_dir_all(&dir).unwrap();
    dir.join(format!("{name}.png"))
}

/// A bright "game frame" with hard edges, the worst case for glass.
fn scene(width: usize, height: usize) -> Vec<u8> {
    let mut pixels = Vec::with_capacity(width * height * 4);
    for y in 0..height {
        for x in 0..width {
            let t = x as f32 / width as f32;
            let mut color = [242. - 199. * t, 217. - 143. * t, 176. - 56. * t];
            if (x / 90 + y / 90) % 3 == 0 {
                color = color.map(|c| c + (255. - c) * 0.55);
            }
            if (x + 2 * y) % 260 < 26 {
                color = [235., 70., 60.];
            }
            pixels.extend([color[2] as u8, color[1] as u8, color[0] as u8, 255]);
        }
    }
    pixels
}

/// The headless renderer is opaque, so what is behind the window is painted inside it.
struct Over {
    view: AnyView,
    behind: Behind,
}

enum Behind {
    Flat(u32),
    Scene(Arc<RenderImage>),
}

impl Render for Over {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let backdrop = div().size_full().relative();
        let backdrop = match &self.behind {
            Behind::Flat(color) => backdrop.bg(rgb(*color)),
            Behind::Scene(image) => backdrop.child(img(image.clone()).absolute().inset_0().size_full()),
        };
        backdrop.child(div().absolute().inset_0().child(self.view.clone()))
    }
}

fn frame(width: usize, height: usize) -> Arc<Backdrop> {
    Arc::new(Backdrop::new(scene(width, height), width, height, false).unwrap())
}

fn scene_image(width: usize, height: usize) -> Arc<RenderImage> {
    let buffer = image::RgbaImage::from_raw(width as u32, height as u32, scene(width, height)).unwrap();
    Arc::new(RenderImage::new(vec![image::Frame::new(buffer)]))
}

/// A game folder with an install, using the real `.ini` fixtures.
fn fake_game(root: &Path, name: &str, install: &str) -> Game {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let dir = root.join(name);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("game.exe"), b"x").unwrap();
    let copy = |to: &str, from: &str| {
        let to = dir.join(to);
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        fs::copy(fixtures.join(from), to).unwrap();
    };
    match install {
        "standalone" => copy("anr/anr.ini", "anr.ini"),
        "opti" => {
            copy("OptiScaler.ini", "OptiScaler.ini");
            copy("OptiScaler/custom/Apex Neural Rendering/dlss/anr_sr.ini", "anr_sr.ini");
            copy("OptiScaler/custom/Apex Neural Rendering/dlssg/nr_fg.ini", "nr_fg.ini");
            fs::write(dir.join("OptiScaler/anr_optiscaler_install.json"), "{}").unwrap();
        }
        _ => fs::write(dir.join("nvngx_dlss.dll"), b"x").unwrap(),
    }
    Game::inspect(Some(format!("test:{name}")), name.into(), dir, None, true).unwrap()
}

fn release(tag: &str) -> Latest {
    Latest::Ready(Arc::new(Release { tag: tag.into(), files: String::new() }))
}

fn live_metrics() -> Metrics {
    let mut m = anr_companion::ui::overlay_sample();
    m.history = (0..90).map(|i| 16.6 + ((i * 13) % 17) as f32 * 0.2 - 1.6).collect::<VecDeque<_>>();
    m
}

/// The language is global, so the tests take turns.
static TURN: Mutex<()> = Mutex::new(());

struct Harness {
    cx: HeadlessAppContext,
    root: PathBuf,
    _turn: MutexGuard<'static, ()>,
}

impl Harness {
    fn new(name: &str) -> Harness {
        let turn = TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let text = Arc::new(gpui_renderer_wgpu::CosmicTextSystem::new(theme::FONT));
        let mut cx = HeadlessAppContext::with_platform(text, Arc::new(gpui_kit_assets::AllAssets), || {
            gpui_platform::current_headless_renderer()
        });
        cx.update(|cx| {
            gpui_component::init(cx);
            theme::init(cx);
            cx.set_reduce_motion(true);
        });
        let root = std::env::temp_dir().join(format!("anr-screens-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Harness { cx, root, _turn: turn }
    }

    fn state(&mut self, language: Language) -> Entity<AppState> {
        let games = self.root.join(format!("games-{language:?}"));
        let list = vec![
            fake_game(&games, "Alan Wake 2", "standalone"),
            fake_game(&games, "Cyberpunk 2077", "standalone"),
            fake_game(&games, "Hogwarts Legacy", "opti"),
            fake_game(&games, "The Witcher 3: Wild Hunt Complete Edition", "dlss"),
        ];
        let config = games.join("config.toml");
        self.cx.update(|cx| {
            cx.new(|_| {
                let mut state = AppState::new(config);
                state.config.language = language;
                state.config.onboarded = true;
                rust_i18n::set_locale(language.locale());
                gpui_component::set_locale(language.locale());
                for game in list.iter().filter(|g| g.kind != InstallKind::None) {
                    // A game that ran once: its Wine prefix is known, so Linux shows what Windows shows.
                    let prefix = games.join("prefix");
                    fs::create_dir_all(&prefix).unwrap();
                    fs::write(prefix.join("user.reg"), "WINE REGISTRY Version 2\n").unwrap();
                    let known =
                        GameConfig { version: Some("v0.2.0".into()), prefix: Some(prefix), ..Default::default() };
                    state.config.games.insert(game.id.clone(), known);
                }
                state.latest = release("v0.2.0");
                state.set_games(list);
                state
            })
        })
    }

    /// Opens a menu, applies `setup`, and saves what it looks like.
    fn menu(
        &mut self,
        name: &str,
        state: &Entity<AppState>,
        (width, height): (f32, f32),
        over_game: bool,
        setup: impl FnOnce(&mut Menu, &mut Window, &mut Context<Menu>),
    ) {
        let mut menu = None;
        let window = self
            .cx
            .open_window(size(px(width), px(height)), |window, cx| {
                let view = cx.new(|cx| Menu::new(state.clone(), over_game, window, cx));
                menu = Some(view.clone());
                let behind = Behind::Scene(scene_image(width as usize, height as usize));
                let over = cx.new(|_| Over { view: view.into(), behind });
                cx.new(|cx| Root::new(over, window, cx))
            })
            .unwrap();
        let menu = menu.unwrap();
        self.cx.run_until_parked();
        self.cx
            .update_window(window.into(), |_, window, cx| {
                menu.update(cx, |menu, cx| {
                    if over_game {
                        menu.set_backdrop(frame(width as usize, height as usize), cx);
                    }
                    setup(menu, window, cx)
                })
            })
            .unwrap();
        self.cx.run_until_parked();
        self.shot(name, window.into());
        self.cx.update_window(window.into(), |_, window, _| window.remove_window()).unwrap();
        self.cx.run_until_parked();
    }

    fn shot(&mut self, name: &str, window: AnyWindowHandle) {
        // `SCREENS=over-game,overlay` renders only the names that contain one of these.
        if std::env::var("SCREENS").is_ok_and(|only| !only.split(',').any(|part| name.contains(part))) {
            return;
        }
        // Two frames: the first lays out, lazy entities (sliders, dialogs) show in the second.
        for _ in 0..2 {
            self.cx.update_window(window, |_, window, cx| { window.draw(cx).clear(cx); }).unwrap();
            self.cx.run_until_parked();
        }
        let image = self.cx.capture_screenshot(window).unwrap();
        image.save(out(name)).unwrap();
    }

    fn hud(&mut self, name: &str, metrics: &Metrics, cfg: anr_companion::config::Hud, behind: u32) {
        struct Preview(Metrics, anr_companion::config::Hud);
        impl Render for Preview {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().p(px(hud::MARGIN)).child(hud::hud(&self.0, &self.1, Instant::now()))
            }
        }
        let size = hud::window_size(metrics, &cfg, Instant::now());
        let metrics = metrics.clone();
        let window = self
            .cx
            .open_window(size, |_, cx| {
                let view = cx.new(|_| Preview(metrics, cfg));
                cx.new(|_| Over { view: view.into(), behind: Behind::Flat(behind) })
            })
            .unwrap();
        self.cx.run_until_parked();
        self.shot(name, window.into());
        self.cx.update_window(window.into(), |_, window, _| window.remove_window()).unwrap();
    }
}

#[test]
fn screens() {
    let mut h = Harness::new("screens");
    for language in [Language::PtBr, Language::En] {
        let lang = language.locale();
        let state = h.state(language);
        for (w, ht) in [(1200., 800.), (880., 600.)] {
            for (page, name) in [
                (Page::Games, "games"),
                (Page::Overlay, "overlay"),
                (Page::Shortcuts, "shortcuts"),
                (Page::Preferences, "preferences"),
            ] {
                h.menu(&format!("{lang}-{w}-{name}"), &state, (w, ht), false, |menu, _, cx| menu.go(page, cx));
            }
        }
        use anr_companion::selfupdate::{SelfUpdate, VERSION};
        h.cx.update(|cx| state.update(cx, |s, _| s.config.seen_version = "0.0.1".into()));
        h.menu(&format!("{lang}-whats-new"), &state, (880., 600.), false, |_, _, _| {});
        assert_eq!(h.cx.update(|cx| state.read(cx).config.seen_version.clone()), VERSION);
        let Latest::Ready(next) = release("v1.2.3") else { unreachable!() };
        for (name, update) in [("available", SelfUpdate::Available(next)), ("ready", SelfUpdate::Installed("v1.2.3".into()))] {
            h.cx.update(|cx| state.update(cx, |s, _| {
                s.config.auto_update_app = false;
                s.app_update = update;
            }));
            h.menu(&format!("{lang}-companion-{name}"), &state, (880., 600.), false, |_, _, _| {});
        }
        h.cx.update(|cx| state.update(cx, |s, _| s.app_update = SelfUpdate::Current));
        h.menu(&format!("{lang}-error-reports"), &state, (880., 600.), false, |menu, window, cx| {
            menu.go(Page::Preferences, cx);
            Menu::explain_reports(window, cx);
        });
        // Linux only: a game never started has no prefix to write to.
        if cfg!(target_os = "linux") {
            let id = "test:Cyberpunk 2077";
            let known = h.cx.update(|cx| state.update(cx, |s, _| s.config.games.get_mut(id).unwrap().prefix.take()));
            h.menu(&format!("{lang}-launch-options"), &state, (880., 600.), false, |menu, _, cx| {
                menu.select(id.into(), cx)
            });
            h.cx.update(|cx| state.update(cx, |s, _| s.config.games.get_mut(id).unwrap().prefix = known));
        }
        h.menu(&format!("{lang}-game-without-anr"), &state, (1120., 720.), false, |menu, _, cx| {
            menu.select("test:The Witcher 3: Wild Hunt Complete Edition".into(), cx)
        });
        h.menu(&format!("{lang}-install-dialog"), &state, (880., 600.), false, |menu, window, cx| {
            menu.select("test:The Witcher 3: Wild Hunt Complete Edition".into(), cx);
            menu.open_install("test:The Witcher 3: Wild Hunt Complete Edition".into(), window, cx);
        });
        h.menu(&format!("{lang}-optiscaler"), &state, (1120., 720.), false, |menu, _, cx| {
            menu.select("test:Hogwarts Legacy".into(), cx);
            menu.expand_all(cx);
        });
        for (build, name) in [(Build::Modern, "works"), (Build::Optional("-force-d3d12"), "option"), (Build::Old, "never")] {
            h.cx.update(|cx| state.update(cx, |state, _| state.games.iter_mut().for_each(|g| g.build = Some(build))));
            for (game, installed) in [("The Witcher 3: Wild Hunt Complete Edition", "bare"), ("Hogwarts Legacy", "anr")] {
                h.menu(&format!("{lang}-compat-{name}-{installed}"), &state, (880., 600.), false, |menu, _, cx| {
                    menu.select(format!("test:{game}"), cx)
                });
            }
        }
        // ANR on its own, and the game never took it in.
        h.cx.update(|cx| state.update(cx, |state, _| state.games.iter_mut().for_each(|g| g.build = Some(Build::Modern))));
        h.menu(&format!("{lang}-repair"), &state, (880., 600.), false, |menu, _, cx| {
            menu.select("test:Cyberpunk 2077".into(), cx)
        });
        h.cx.update(|cx| state.update(cx, |state, _| {
            for game in &mut state.games {
                (game.build, game.anti_cheat) = (None, true);
            }
        }));
        h.menu(&format!("{lang}-anti-cheat"), &state, (880., 600.), false, |menu, _, cx| {
            menu.select("test:The Witcher 3: Wild Hunt Complete Edition".into(), cx)
        });
        h.cx.update(|cx| state.update(cx, |state, _| state.games.iter_mut().for_each(|g| g.anti_cheat = false)));

        state_running(&mut h, &state);
        h.menu(&format!("{lang}-running-over-game"), &state, (1600., 900.), true, |_, _, _| {});
        h.menu(&format!("{lang}-running-small"), &state, (880., 600.), false, |_, _, _| {});
        h.cx.update(|cx| {
            state.update(cx, |state, cx| {
                state.restart_needed.insert("test:Cyberpunk 2077".into());
                cx.notify();
            })
        });
        h.menu(&format!("{lang}-restart-banner"), &state, (1120., 720.), false, |_, _, _| {});

        h.cx.update(|cx| state.update(cx, |state, _| {
            state.restart_needed.clear();
            state.latest = release("v0.3.0");
        }));
        h.menu(&format!("{lang}-update-after-game"), &state, (1120., 720.), false, |_, _, _| {});
        h.menu(&format!("{lang}-update-available"), &state, (880., 600.), false, |menu, _, cx| {
            menu.select("test:Hogwarts Legacy".into(), cx)
        });
        h.cx.update(|cx| state.update(cx, |state, _| {
            let progress = Arc::new(420.into());
            state.updating = Some(Updating { game: "test:Alan Wake 2".into(), repair: false, progress });
        }));
        h.menu(&format!("{lang}-update-downloading"), &state, (880., 600.), false, |menu, _, cx| {
            menu.select("test:Alan Wake 2".into(), cx)
        });

        h.cx.update(|cx| state.update(cx, |state, _| {
            state.config.hud.style = HudStyle::Card;
            state.config.hud.scale = 160;
        }));
        h.menu(&format!("{lang}-overlay-card"), &state, (880., 600.), false, |menu, _, cx| {
            menu.go(Page::Overlay, cx)
        });

        let data = live_metrics();
        let mut recording = data.clone();
        recording.recording_since = Some(Instant::now());
        let mut warning = data.clone();
        warning.warning = Some("no program".into());
        let mut wrong_api = Metrics::default();
        wrong_api.wrong_api = true;
        let cases = [
            ("data", data),
            ("nodata", Metrics::default()),
            ("recording", recording),
            ("warning", warning),
            ("wrong-api", wrong_api),
        ];
        for (style, style_name) in [(HudStyle::Pill, "pill"), (HudStyle::Card, "card")] {
            for (case, metrics) in &cases {
                for (color, on) in [(0xffffff, "white"), (0x000000, "black")] {
                    let cfg = anr_companion::config::Hud { style, ..Default::default() };
                    h.hud(&format!("{lang}-hud-{style_name}-{case}-{on}"), metrics, cfg, color);
                }
            }
        }
    }
    let _ = fs::remove_dir_all(&h.root);
}

fn state_running(h: &mut Harness, state: &Entity<AppState>) {
    let metrics = live_metrics();
    h.cx.update(|cx| {
        state.update(cx, |state, cx| {
            state.running.insert("test:Cyberpunk 2077".into());
            state.current = Some(("test:Cyberpunk 2077".into(), 1));
            state.metrics = metrics;
            cx.notify();
        })
    });
}

fn click(h: &mut Harness, window: AnyWindowHandle, at: gpui::Point<gpui::Pixels>) {
    h.cx.update_window(window, |_, window, cx| {
        window.dispatch_event(gpui::MouseMoveEvent { position: at, ..Default::default() }.to_platform_input(), cx);
        let (button, click_count) = (gpui::MouseButton::Left, 1);
        let down = gpui::MouseDownEvent { position: at, button, click_count, ..Default::default() };
        window.dispatch_event(down.to_platform_input(), cx);
        let up = gpui::MouseUpEvent { position: at, button, click_count, ..Default::default() };
        window.dispatch_event(up.to_platform_input(), cx);
    })
    .unwrap();
}

/// Frames of the glass moving: opening, the drop between tabs, a switch, closing.
#[test]
fn motion() {
    let mut h = Harness::new("motion");
    h.cx.update(|cx| cx.set_reduce_motion(false));
    let state = h.state(Language::PtBr);
    state_running(&mut h, &state);
    let (width, height) = (1280., 800.);
    let mut menu = None;
    let window = h
        .cx
        .open_window(size(px(width), px(height)), |window, cx| {
            let view = cx.new(|cx| Menu::new(state.clone(), true, window, cx));
            menu = Some(view.clone());
            let behind = Behind::Scene(scene_image(width as usize, height as usize));
            let over = cx.new(|_| Over { view: view.into(), behind });
            cx.new(|cx| Root::new(over, window, cx))
        })
        .unwrap();
    let (window, menu) = (AnyWindowHandle::from(window), menu.unwrap());
    h.cx.update_window(window, |_, _, cx| {
        menu.update(cx, |menu, cx| menu.set_backdrop(frame(width as usize, height as usize), cx))
    })
    .unwrap();
    let film = |h: &mut Harness, name: &str, frames: usize, step: u64, keep: &[usize]| {
        for i in 0..frames {
            h.cx.advance_clock(Duration::from_millis(step));
            h.cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx)).unwrap();
            if keep.contains(&i) {
                h.cx.capture_screenshot(window).unwrap().save(out(&format!("motion-{name}-{i:02}"))).unwrap();
            }
        }
    };
    film(&mut h, "open", 60, 16, &[2, 5, 9, 14, 59]);
    let click = |h: &mut Harness, x: f32, y: f32| click(h, window, point(px(x), px(y)));
    // The third rail item: the drop flows down two places.
    click(&mut h, 66., 430.);
    film(&mut h, "tab", 60, 16, &[2, 5, 9, 14, 59]);
    menu.read_with(&h.cx, |menu, _| assert_eq!(menu.page, Page::Shortcuts));
    click(&mut h, 66., 320.);
    film(&mut h, "back", 60, 16, &[]);
    // Super Resolution: the knob turns into a lens on its way.
    click(&mut h, 1175., 501.);
    film(&mut h, "switch", 60, 16, &[1, 4, 7, 10, 59]);
    let ini = h.root.join("games-PtBr/Cyberpunk 2077/anr/anr.ini");
    assert!(fs::read_to_string(ini).unwrap().contains("\nsr = 0\n"));
    // Closing deflates the glass, then the window goes.
    h.cx.update(|cx| state.update(cx, |state, cx| {
        state.dismiss_menu = true;
        cx.notify();
    }));
    h.cx.run_until_parked();
    film(&mut h, "close", 6, 16, &[1, 4]);
    h.cx.advance_clock(Duration::from_millis(200));
    h.cx.run_until_parked();
    assert!(h.cx.update_window(window, |_, _, _| ()).is_err(), "the window is still open");
    let _ = fs::remove_dir_all(&h.root);
}

/// The first run: every step at rest and on its way, by keyboard, then the menu in its place.
#[test]
fn onboarding() {
    let mut h = Harness::new("onboarding");
    for (language, still) in [(Language::PtBr, false), (Language::En, true)] {
        let state = h.state(language);
        h.cx.update(|cx| {
            cx.set_reduce_motion(still);
            state.update(cx, |state, _| state.config.onboarded = false);
        });
        for (width, height) in [(1200., 800.), (880., 600.)] {
            h.cx.update(|cx| state.update(cx, |state, _| {
                state.config.onboarded = false;
                if still && width < 1000. {
                    state.games.clear();
                }
            }));
            let mut menu = None;
            let window = h
                .cx
                .open_window(size(px(width), px(height)), |window, cx| {
                    let view = cx.new(|cx| Menu::new(state.clone(), false, window, cx));
                    menu = Some(view.clone());
                    let behind = Behind::Flat(0x101014);
                    let over = cx.new(|_| Over { view: view.into(), behind });
                    cx.new(|cx| Root::new(over, window, cx))
                })
                .unwrap();
            let (window, menu) = (AnyWindowHandle::from(window), menu.unwrap());
            h.cx.run_until_parked();
            let film = |h: &mut Harness, name: &str, frames: usize, keep: &[usize]| {
                for i in 0..frames {
                    h.cx.advance_clock(Duration::from_millis(16));
                    h.cx.run_until_parked();
                    h.cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx)).unwrap();
                    if keep.contains(&i) {
                        let name = format!("onboarding-{}-{width}-{name}-{i:03}", language.locale());
                        h.cx.capture_screenshot(window).unwrap().save(out(&name)).unwrap();
                    }
                }
            };
            let press = |h: &mut Harness, key: &'static str| {
                let stroke = gpui::Keystroke::parse(key).unwrap();
                h.cx.update_window(window, |_, window, cx| window.dispatch_keystroke(stroke, cx)).unwrap();
            };
            let keep = |frames: &'static [usize]| if still || width < 1000. { &[319][..] } else { frames };
            film(&mut h, "1-welcome", 320, keep(&[4, 18, 24, 30, 40, 60, 319]));
            // The bright button.
            let at = if width < 1000. { point(px(776.), px(532.)) } else { point(px(936.), px(649.)) };
            click(&mut h, window, at);
            film(&mut h, "2-frames", 320, keep(&[4, 14, 24, 90, 150, 156, 164, 220, 319]));
            press(&mut h, "right");
            film(&mut h, "3-games", 320, keep(&[14, 60, 110, 158, 200, 319]));
            press(&mut h, "right");
            film(&mut h, "4-overlay", 320, keep(&[14, 66, 74, 319]));
            // The real key hides the sample overlay.
            press(&mut h, "f11");
            film(&mut h, "5-hidden", 60, keep(&[6, 59]));
            // The last step stays until it is confirmed.
            press(&mut h, "right");
            film(&mut h, "6-stays", 20, &[]);
            assert!(!h.cx.update(|cx| state.read(cx).config.onboarded));
            // Reading what a report has does not leave the tour, and turns nothing on.
            h.cx.update_window(window, |_, window, cx| Menu::explain_reports(window, cx)).unwrap();
            film(&mut h, "6-reports", 30, &[]);
            press(&mut h, "escape");
            film(&mut h, "6-read", 30, &[]);
            h.cx.update_window(window, |_, window, cx| {
                assert!(!gpui_component::WindowExt::has_active_dialog(window, cx), "Esc closes it");
            })
            .unwrap();
            h.cx.update(|cx| assert!(!state.read(cx).config.onboarded && !state.read(cx).config.send_errors));
            press(&mut h, "enter");
            film(&mut h, "7-menu", 90, keep(&[4, 14, 24, 89]));
            assert!(h.cx.update(|cx| state.read(cx).config.onboarded));
            // Again from the settings, and out with Esc.
            h.cx.update(|cx| menu.update(cx, |menu, cx| {
                menu.go(Page::Preferences, cx);
                menu.start_onboarding(cx);
            }));
            film(&mut h, "8-again", 60, keep(&[59]));
            press(&mut h, "escape");
            film(&mut h, "9-skipped", 90, keep(&[89]));
            menu.read_with(&h.cx, |menu, _| assert_eq!(menu.page, Page::Games));
            h.cx.update_window(window, |_, window, _| window.remove_window()).unwrap();
            h.cx.run_until_parked();
        }
        let saved = fs::read_to_string(h.root.join(format!("games-{language:?}/config.toml"))).unwrap();
        assert!(saved.contains("onboarded = true"));
    }
    let _ = fs::remove_dir_all(&h.root);
}

/// What depends on the card: its load, the driver settings in the way of ANR, and the options for it.
#[test]
fn cards() {
    let mut h = Harness::new("cards");
    let load = Load { percent: Some(97), celsius: Some(64), watts: Some(231) };
    let card = |vendor, device, name: &str| Card { vendor, device, name: name.into(), driver: "32.0.15.9186".into() };
    let vendors = [
        ("geforce", card(gpu::NVIDIA, 0x1F08, "NVIDIA GeForce RTX 2060"), vec!["Smooth Motion"]),
        ("radeon", card(gpu::AMD, 0x7550, "AMD Radeon RX 9070 XT"), vec!["Radeon Anti-Lag", "AMD Fluid Motion Frames"]),
        ("arc", card(gpu::INTEL, 0xE20B, "Intel(R) Arc(TM) B580 Graphics"), vec!["FPS Limiter"]),
    ];
    for (language, (vendor, card, clashes)) in
        [Language::PtBr, Language::En].into_iter().flat_map(|l| vendors.iter().map(move |v| (l, v)))
    {
        let lang = language.locale();
        let state = h.state(language);
        state_running(&mut h, &state);
        h.cx.update(|cx| state.update(cx, |state, _| {
            state.current = Some(("test:Hogwarts Legacy".into(), 1));
            state.card = Some(card.clone());
            state.metrics.load = load;
            state.set_driver(Reading { load, clashes: clashes.clone() });
        }));
        h.menu(&format!("{lang}-{vendor}-game"), &state, (1200., 800.), false, |menu, _, cx| {
            menu.select("test:Hogwarts Legacy".into(), cx)
        });
        h.menu(&format!("{lang}-{vendor}-game-over"), &state, (1280., 720.), true, |menu, _, cx| {
            menu.select("test:Hogwarts Legacy".into(), cx)
        });
        h.menu(&format!("{lang}-{vendor}-options"), &state, (1200., 2400.), false, |menu, _, cx| {
            menu.select("test:Hogwarts Legacy".into(), cx);
            menu.expand_all(cx);
        });
        h.menu(&format!("{lang}-{vendor}-preferences"), &state, (1200., 1000.), false, |menu, _, cx| {
            menu.go(Page::Preferences, cx)
        });
        h.cx.update(|cx| state.update(cx, |state, _| state.config.hud.style = HudStyle::Card));
        h.menu(&format!("{lang}-{vendor}-overlay"), &state, (1200., 1000.), false, |menu, _, cx| menu.go(Page::Overlay, cx));
    }
    for language in [Language::PtBr, Language::En] {
        let lang = language.locale();
        let state = h.state(language);
        h.cx.update(|cx| state.update(cx, |state, _| {
            state.card = Some(card(gpu::NVIDIA, 0x1C8D, "NVIDIA GeForce GTX 1050"));
        }));
        h.menu(&format!("{lang}-old-card"), &state, (1200., 800.), false, |menu, _, cx| {
            menu.select("test:The Witcher 3: Wild Hunt Complete Edition".into(), cx)
        });
        let mut metrics = live_metrics();
        metrics.load = load;
        let cfg = anr_companion::config::Hud { style: HudStyle::Card, ..Default::default() };
        h.hud(&format!("{lang}-card-hud"), &metrics, cfg, 0);
    }
    let _ = fs::remove_dir_all(&h.root);
}

/// Only the rows in view exist, so the keyboard has to bring the others there.
#[test]
fn long_list() {
    let mut h = Harness::new("list");
    let state = h.state(Language::En);
    let root = h.root.join("many");
    let games: Vec<Game> = (0..200).map(|i| fake_game(&root, &format!("Game {i:03}"), "dlss")).collect();
    h.cx.update(|cx| state.update(cx, |state, _| state.set_games(games)));
    let mut menu = None;
    let window = h
        .cx
        .open_window(size(px(1200.), px(800.)), |window, cx| {
            let view = cx.new(|cx| Menu::new(state.clone(), false, window, cx));
            menu = Some(view.clone());
            let over = cx.new(|_| Over { view: view.into(), behind: Behind::Flat(0x101014) });
            cx.new(|cx| Root::new(over, window, cx))
        })
        .unwrap();
    let (window, menu) = (AnyWindowHandle::from(window), menu.unwrap());
    h.cx.run_until_parked();
    let press = |h: &mut Harness, key: &'static str| {
        let stroke = gpui::Keystroke::parse(key).unwrap();
        h.cx.update_window(window, |_, window, cx| window.dispatch_keystroke(stroke, cx)).unwrap();
        h.cx.run_until_parked();
        h.cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx)).unwrap();
    };
    let selected = |h: &Harness| menu.read_with(&h.cx, |menu, _| menu.selected.clone().unwrap());
    assert_eq!(selected(&h), "test:Game 000");
    // A click on the second game gives the list the keyboard.
    click(&mut h, window, point(px(150.), px(300.)));
    h.cx.run_until_parked();
    let clicked = selected(&h);
    assert_ne!(clicked, "test:Game 000", "the click missed the list");
    let first: usize = clicked[clicked.len() - 3..].parse().unwrap();
    for _ in 0..60 {
        press(&mut h, "down");
    }
    assert_eq!(selected(&h), format!("test:Game {:03}", first + 60));
    h.shot("list-walked", window);
    // The row under the pointer is another one now, and it is the one a click picks.
    click(&mut h, window, point(px(150.), px(300.)));
    h.cx.run_until_parked();
    let clicked: usize = selected(&h)[10..].parse().unwrap();
    assert!((first + 30..first + 60).contains(&clicked), "picked game {clicked}");
    for _ in 0..200 {
        press(&mut h, "up");
    }
    assert_eq!(selected(&h), "test:Game 000");
    h.shot("list-top", window);
    let _ = fs::remove_dir_all(&h.root);
}
