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
    ini::IniFile,
    gpu::{self, Card, Load, Reading},
    install::Release,
    state::AppState,
    telemetry::Metrics,
    theme,
    ui::{
        Filter, Menu, Page, Tab,
        hud::{self, Tip},
    },
    updater::{Latest, Updating},
};
use gpui::{
    AnyView, AnyWindowHandle, AppContext as _, Context, Entity, HeadlessAppContext, InputEvent as _, IntoElement,
    ParentElement, Render, RenderImage, Styled, Window, div, img, point, px, rgb, size,
};
use gpui_component::{Root, WindowExt as _};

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
    Arc::new(Backdrop::new(scene(width, height), width, height).unwrap())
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
                let windows = cfg!(windows) || name.ends_with("-fix-overlay");
                let view = cx.new(|cx| Menu::for_platform(state.clone(), over_game, window, cx, windows));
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
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                div().p(px(hud::MARGIN)).child(hud::hud(&self.0, &self.1, Instant::now(), cx))
            }
        }
        let size = self.cx.update(|cx| hud::window_size(metrics, &cfg, Instant::now(), cx));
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

    fn tip(&mut self, name: &str, state: &Entity<AppState>, tip: Tip) {
        let size = self.cx.update(|cx| tip.window_size(cx));
        let state = state.clone();
        let window = self
            .cx
            .open_window(size, |_, cx| {
                let view = cx.new(|cx| hud::HudView::new(state, Some(tip), cx));
                cx.new(|_| Over { view: view.into(), behind: Behind::Flat(0xffffff) })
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
    for language in [Language::PtBr, Language::De, Language::En] {
        let lang = language.locale();
        let state = h.state(language);
        for (w, ht) in [(1200., 800.), (880., 600.)] {
            for (page, name) in [
                (Page::Games, "games"),
                (Page::Overlay, "overlay"),
                (Page::Shortcuts, "shortcuts"),
                (Page::Preferences, "preferences"),
            ] {
                h.menu(&format!("{lang}-{w}-{name}"), &state, (w, ht), false, |menu, _, cx| {
                    if menu.page != page {
                        menu.go(page, cx)
                    }
                });
            }
            for (tab, name) in
                [(Tab::Essential, "essential"), (Tab::Advanced, "advanced"), (Tab::OptiScaler, "optiscaler")]
            {
                h.menu(&format!("{lang}-{w}-game-{name}"), &state, (w, ht), false, |menu, _, cx| {
                    menu.select("test:Hogwarts Legacy".into(), cx);
                    menu.show_tab(tab, cx);
                });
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
        h.menu(&format!("{lang}-game-without-anr"), &state, (1120., 720.), false, |menu, _, cx| {
            menu.select("test:The Witcher 3: Wild Hunt Complete Edition".into(), cx)
        });
        h.menu(&format!("{lang}-install-dialog"), &state, (880., 600.), false, |menu, window, cx| {
            menu.select("test:The Witcher 3: Wild Hunt Complete Edition".into(), cx);
            menu.open_install("test:The Witcher 3: Wild Hunt Complete Edition".into(), window, cx);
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
        let running = "test:Cyberpunk 2077";
        h.menu(&format!("{lang}-running-over-game"), &state, (1280., 720.), true, |_, _, _| {});
        h.menu(&format!("{lang}-running-all-settings"), &state, (1280., 720.), true, |menu, _, cx| {
            menu.show_everything(cx)
        });
        // Behind OptiScaler with a lower limit and no number forced: the most the quick panel has to hold.
        h.cx.update(|cx| {
            state.update(cx, |state, _| {
                let layout = state.games.iter().find(|game| game.name == "Hogwarts Legacy").unwrap().layout();
                IniFile::update(&layout.fg.unwrap(), &[(None, "max_generated", "1")]).unwrap();
                state.current = Some(("test:Hogwarts Legacy".into(), 1));
            })
        });
        h.menu(&format!("{lang}-running-over-game-limit"), &state, (1280., 720.), true, |_, _, _| {});
        h.cx.update(|cx| state.update(cx, |state, _| state.current = Some((running.into(), 1))));
        h.menu(&format!("{lang}-running-library"), &state, (1200., 800.), false, |_, _, _| {});
        h.menu(&format!("{lang}-running-small"), &state, (880., 600.), false, |menu, _, cx| {
            menu.select(running.into(), cx)
        });
        // The same change, in the words of each launcher.
        for (launcher, address) in [("steam", "steam://rungameid/1"), ("heroic", "heroic://launch/gog/1")] {
            h.cx.update(|cx| {
                state.update(cx, |state, _| {
                    state.hidden = Some("game.overlay_wayland");
                    state.games.iter_mut().for_each(|game| game.launch = vec![address.into()]);
                })
            });
            h.menu(&format!("{lang}-no-overlay-{launcher}"), &state, (880., 600.), false, |menu, _, cx| {
                menu.select(running.into(), cx)
            });
            // A game never started has no prefix to write to.
            let id = "test:Hogwarts Legacy";
            let known = h.cx.update(|cx| state.update(cx, |s, _| s.config.games.get_mut(id).unwrap().prefix.take()));
            h.menu(&format!("{lang}-first-start-{launcher}"), &state, (880., 600.), false, |menu, _, cx| {
                menu.select(id.into(), cx)
            });
            h.cx.update(|cx| state.update(cx, |s, _| s.config.games.get_mut(id).unwrap().prefix = known));
        }
        h.cx.update(|cx| state.update(cx, |state, _| state.hidden = None));
        h.cx.update(|cx| {
            state.update(cx, |state, cx| {
                state.restart_needed.insert("test:Cyberpunk 2077".into());
                cx.notify();
            })
        });
        h.menu(&format!("{lang}-restart-banner"), &state, (1120., 720.), false, |menu, _, cx| {
            menu.select(running.into(), cx)
        });

        h.cx.update(|cx| state.update(cx, |state, _| {
            state.restart_needed.clear();
            state.latest = release("v0.3.0");
        }));
        h.menu(&format!("{lang}-update-after-game"), &state, (1120., 720.), false, |menu, _, cx| {
            menu.select(running.into(), cx)
        });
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

        h.cx.update(|cx| state.update(cx, |state, _| state.config.hud.style = HudStyle::Minimal));
        h.menu(&format!("{lang}-overlay-minimal"), &state, (880., 600.), false, |menu, _, cx| {
            menu.go(Page::Overlay, cx)
        });

        let data = live_metrics();
        let mut recording = data.clone();
        recording.recording_since = Some(Instant::now());
        let mut warning = data.clone();
        warning.warning = Some("no program".into());
        let mut advice = warning.clone();
        advice.advice = Some("hud.reopen");
        let mut wrong_api = Metrics::default();
        wrong_api.wrong_api = true;
        let cases = [
            ("data", data),
            ("nodata", Metrics::default()),
            ("recording", recording),
            ("warning", warning),
            ("advice", advice),
            ("wrong-api", wrong_api),
        ];
        for (name, tip) in [
            ("keys", Tip::Keys { menu: "Ctrl+F11".into(), overlay: "F11".into() }),
            ("recording", Tip::Recording("F6".into())),
            ("saved", Tip::Saved),
            ("tray", Tip::Closed { tray: true }),
            ("no-tray", Tip::Closed { tray: false }),
        ] {
            h.tip(&format!("{lang}-tip-{name}"), &state, tip);
        }
        for (style, style_name) in
            [(HudStyle::Minimal, "minimal"), (HudStyle::Pill, "pill"), (HudStyle::Card, "card")]
        {
            let cfg = anr_companion::config::Hud {
                style, fps: false, cost: false, multiplier: false, resolution: false, gpu: false, chart: false,
                ..Default::default()
            };
            let mut sample = live_metrics();
            for case in ["off", "no-fps"] {
                let size = h.cx.update(|cx| hud::hud_size(&sample, &cfg, Instant::now(), cx));
                assert!(size.width > px(28.) && (style != HudStyle::Card || size.height > px(32.)));
                h.hud(&format!("{lang}-hud-{style_name}-{case}"), &sample, cfg, 0);
                sample.fps_real = None;
                sample.fps_shown = None;
            }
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
    // Super Resolution, in the panel at the side.
    click(&mut h, 940., 314.);
    film(&mut h, "switch", 20, 16, &[1, 19]);
    let ini = h.root.join("games-PtBr/Cyberpunk 2077/anr/anr.ini");
    assert!(fs::read_to_string(ini).unwrap().contains("\nsr = 0\n"));
    // Everything else, in the middle. The third tab: the drop flows over two places.
    click(&mut h, 1064., 696.);
    film(&mut h, "everything", 60, 16, &[59]);
    click(&mut h, 695., 67.);
    film(&mut h, "tab", 60, 16, &[2, 5, 9, 14, 59]);
    menu.read_with(&h.cx, |menu, _| assert_eq!(menu.page, Page::Shortcuts));
    click(&mut h, 475., 67.);
    film(&mut h, "back", 60, 16, &[]);
    menu.read_with(&h.cx, |menu, _| assert_eq!(menu.page, Page::Games));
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
    for (language, still) in [(Language::PtBr, false), (Language::De, true), (Language::En, true)] {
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
            let at = if width < 1000. { point(px(786.), px(554.)) } else { point(px(1082.), px(738.)) };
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
        [Language::PtBr, Language::De, Language::En].into_iter().flat_map(|l| vendors.iter().map(move |v| (l, v)))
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
        for (tab, name) in [(Tab::Advanced, "advanced"), (Tab::OptiScaler, "optiscaler")] {
            h.menu(&format!("{lang}-{vendor}-{name}"), &state, (1200., 1000.), false, |menu, _, cx| {
                menu.select("test:Hogwarts Legacy".into(), cx);
                menu.show_tab(tab, cx);
            });
        }
        h.menu(&format!("{lang}-{vendor}-preferences"), &state, (1200., 1000.), false, |menu, _, cx| {
            menu.go(Page::Preferences, cx)
        });
        h.cx.update(|cx| state.update(cx, |state, _| state.config.hud.style = HudStyle::Card));
        h.menu(&format!("{lang}-{vendor}-overlay"), &state, (1200., 1000.), false, |menu, _, cx| menu.go(Page::Overlay, cx));
    }
    for language in [Language::PtBr, Language::De, Language::En] {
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

/// Adding a game: how the search works, what comes of each kind of folder, and the game in the library.
#[test]
fn add_game() {
    let mut h = Harness::new("add");
    let picks = h.root.join("Epic Games");
    let file = |path: &str| {
        let path = picks.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"x").unwrap();
    };
    file("Wizards/Phoenix/Binaries/Win64/Wizards-Win64-Shipping.exe");
    let plugins = "Wizards/Engine/Plugins/Runtime/Nvidia";
    for dll in ["DLSS/Binaries/ThirdParty/Win64/nvngx_dlss.dll", "DLSS/Binaries/ThirdParty/Win64/nvngx_dlssd.dll",
        "Streamline/Binaries/ThirdParty/Win64/nvngx_dlssg.dll", "Streamline/Binaries/ThirdParty/Win64/sl.interposer.dll"]
    {
        file(&format!("{plugins}/{dll}"));
    }
    file("Retro/retro.exe");
    file("Tools/setup.exe");
    for language in [Language::PtBr, Language::De, Language::En] {
        let lang = language.locale();
        let state = h.state(language);
        let known = h.root.join(format!("games-{language:?}/Cyberpunk 2077"));
        let small = (880., 600.);
        h.menu(&format!("{lang}-add-guide"), &state, small, false, |menu, window, cx| drop(menu.open_add(window, cx)));
        for (name, root) in [
            ("found", picks.join("Wizards")),
            ("no-dlss", picks.join("Retro")),
            ("no-exe", picks.join("Tools")),
            ("known", known),
        ] {
            h.menu(&format!("{lang}-add-{name}"), &state, small, false, |menu, window, cx| {
                menu.open_add(window, cx).update(cx, |form, cx| form.look(root, cx))
            });
        }
        h.menu(&format!("{lang}-add-over-game"), &state, (1280., 720.), true, |menu, window, cx| {
            menu.open_add(window, cx).update(cx, |form, cx| form.look(picks.join("Wizards"), cx))
        });
    }

    let state = h.state(Language::En);
    let mut menu = None;
    let window = h
        .cx
        .open_window(size(px(880.), px(600.)), |window, cx| {
            let view = cx.new(|cx| Menu::new(state.clone(), false, window, cx));
            menu = Some(view.clone());
            let over = cx.new(|_| Over { view: view.into(), behind: Behind::Flat(0x101014) });
            cx.new(|cx| Root::new(over, window, cx))
        })
        .unwrap();
    let (window, menu) = (AnyWindowHandle::from(window), menu.unwrap());
    h.cx.run_until_parked();
    let draw = |h: &mut Harness| {
        for _ in 0..2 {
            h.cx.run_until_parked();
            h.cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx)).unwrap();
        }
    };
    draw(&mut h);
    // "Add game" explains first. Nothing is in the library until the last button says so.
    click(&mut h, window, point(px(120.), px(545.)));
    draw(&mut h);
    let open = |h: &mut Harness| {
        h.cx.update_window(window, |_, window, cx| gpui_component::WindowExt::has_active_dialog(window, cx)).unwrap()
    };
    assert!(open(&mut h), "the click missed the button");
    h.cx.update_window(window, |_, window, cx| {
        gpui_component::WindowExt::close_dialog(window, cx);
        menu.update(cx, |menu, cx| menu.open_add(window, cx).update(cx, |form, cx| form.look(picks.join("Wizards"), cx)));
    })
    .unwrap();
    draw(&mut h);
    let names = |h: &mut Harness| h.cx.update(|cx| state.read(cx).games.iter().map(|g| g.name.clone()).collect::<Vec<_>>());
    assert_eq!(names(&mut h).len(), 4);
    click(&mut h, window, point(px(626.), px(478.)));
    draw(&mut h);
    assert!(!open(&mut h) && names(&mut h).last().is_some_and(|name| name == "Wizards"), "{:?}", names(&mut h));
    let selected = menu.read_with(&h.cx, |menu, _| menu.selected.clone().unwrap());
    assert!(selected.ends_with("Phoenix/Binaries/Win64"), "{selected}");
    h.shot("en-add-done", window);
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
    let selected = |h: &Harness| menu.read_with(&h.cx, |menu, _| menu.selected.clone());
    // The first arrow goes to the covers, the next ones move by a line of six.
    for _ in 0..21 {
        press(&mut h, "down");
    }
    press(&mut h, "right");
    h.shot("list-walked", window);
    assert_eq!(selected(&h), None);
    press(&mut h, "enter");
    assert_eq!(selected(&h).as_deref(), Some("test:Game 121"));
    // Escape goes back to the same place, where a click picks what is there now.
    press(&mut h, "escape");
    assert_eq!(selected(&h), None);
    click(&mut h, window, point(px(100.), px(400.)));
    h.cx.run_until_parked();
    let clicked: usize = selected(&h).expect("the click missed the covers")[10..].parse().unwrap();
    assert!((100..=121).contains(&clicked), "picked game {clicked}");
    let _ = fs::remove_dir_all(&h.root);
}

/// The library with a game of each kind, its filters, and with nothing in it.
#[test]
fn library() {
    let mut h = Harness::new("library");
    for language in [Language::PtBr, Language::De, Language::En] {
        let lang = language.locale();
        let state = h.state(language);
        h.cx.update(|cx| state.update(cx, |state, _| state.set_games(Vec::new())));
        h.menu(&format!("{lang}-library-empty"), &state, (1200., 800.), false, |_, _, _| {});
        let root = h.root.join(format!("more-{language:?}"));
        let game = |name: &str, build: Option<Build>, anti_cheat: bool, install: &str| {
            let mut game = fake_game(&root, name, install);
            (game.build, game.anti_cheat, game.manual) = (build, anti_cheat, false);
            game
        };
        let mut games = vec![
            game("Alan Wake 2", None, false, "standalone"),
            game("Baldur's Gate 3", None, false, "opti"),
            game("Cyberpunk 2077", None, false, "standalone"),
            game("Disco Elysium", Some(Build::Old), false, "dlss"),
            game("Elden Ring", Some(Build::Modern), true, "dlss"),
            game("Forza Horizon 5", Some(Build::Modern), false, "dlss"),
            game("Hogwarts Legacy", None, false, "opti"),
            game("Silent Hill 2", Some(Build::Modern), false, "dlss"),
            game("Starfield", None, false, "opti"),
            game("The Witcher 3: Wild Hunt Complete Edition", None, false, "dlss"),
        ];
        games[7].dlss.clear();
        h.cx.update(|cx| {
            state.update(cx, |state, _| {
                for name in ["Baldur's Gate 3", "Starfield"] {
                    let version = Some(if name == "Starfield" { "v0.1.9" } else { "v0.2.0" }.into());
                    state.config.games.insert(format!("test:{name}"), GameConfig { version, ..Default::default() });
                }
                state.set_games(games);
            })
        });
        state_running(&mut h, &state);
        for (w, ht) in [(1200., 800.), (880., 600.)] {
            h.menu(&format!("{lang}-library-{w}"), &state, (w, ht), false, |_, _, _| {});
        }
        h.menu(&format!("{lang}-library-incompatible"), &state, (1200., 800.), false, |menu, _, cx| {
            menu.show(Filter::Incompatible, cx)
        });
        h.menu(&format!("{lang}-library-no-match"), &state, (1200., 800.), false, |menu, window, cx| {
            menu.look_for("zelda", window, cx)
        });
        for (name, shot) in [("Disco Elysium", "never"), ("Elden Ring", "anti-cheat"), ("Forza Horizon 5", "ready")] {
            h.menu(&format!("{lang}-game-{shot}"), &state, (1200., 800.), false, |menu, _, cx| {
                menu.select(format!("test:{name}"), cx)
            });
        }
    }
    let _ = fs::remove_dir_all(&h.root);
}

/// A key that is taken stays with who has it, and the page says so.
#[test]
fn shortcuts() {
    let mut h = Harness::new("shortcuts");
    let state = h.state(Language::PtBr);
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
    h.cx.update(|cx| menu.update(cx, |menu, cx| menu.go(Page::Shortcuts, cx)));
    let record = |h: &mut Harness, key: &'static str, shot: &str| {
        h.cx.run_until_parked();
        h.cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx)).unwrap();
        click(h, window, point(px(990.), px(290.)));
        h.shot(&format!("pt-BR-shortcuts-{shot}-waiting"), window);
        let stroke = gpui::Keystroke::parse(key).unwrap();
        h.cx.update_window(window, |_, window, cx| window.dispatch_keystroke(stroke, cx)).unwrap();
        h.shot(&format!("pt-BR-shortcuts-{shot}"), window);
        h.cx.update(|cx| state.read(cx).config.shortcuts.record.clone())
    };
    assert_eq!(record(&mut h, "f11", "conflict"), "F6");
    assert_eq!(record(&mut h, "f8", "changed"), "F8");
    let _ = fs::remove_dir_all(&h.root);
}

/// Bright, dark and wide pictures: names, marks and buttons have to be readable over each. A file that is not a
/// picture leaves the letters.
#[test]
fn covers() {
    let mut h = Harness::new("covers");
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let wide = assets.join("horizon.jpg");
    let paint = |name: &str, [top, bottom]: [[f32; 3]; 2]| {
        let path = h.root.join(name);
        image::RgbImage::from_fn(600, 900, |x, y| {
            // Stripes: what is thin must not get lost among them.
            let (t, stripe) = (y as f32 / 900., if (x + y) / 40 % 2 == 0 { 1. } else { 0.86 });
            image::Rgb([0, 1, 2].map(|i| ((top[i] + (bottom[i] - top[i]) * t) * stripe) as u8))
        })
        .save(&path)
        .unwrap();
        path
    };
    let white = paint("white.png", [[255., 255., 255.], [235., 240., 245.]]);
    let dark = paint("dark.png", [[20., 20., 30.], [5., 5., 8.]]);
    let vivid = paint("vivid.png", [[250., 190., 40.], [200., 30., 70.]]);
    let broken = h.root.join("broken.jpg");
    fs::write(&broken, b"not a picture").unwrap();
    for language in [Language::PtBr, Language::De, Language::En] {
        let lang = language.locale();
        let state = h.state(language);
        state_running(&mut h, &state);
        h.cx.update(|cx| {
            state.update(cx, |state, _| {
                let pictures = [&vivid, &white, &wide, &dark];
                for (game, picture) in state.games.iter_mut().zip(pictures) {
                    game.cover = Some(picture.clone());
                }
            })
        });
        h.menu(&format!("{lang}-covers-1200"), &state, (1200., 800.), false, |_, _, _| {});
        h.menu(&format!("{lang}-covers-880"), &state, (880., 600.), false, |_, _, _| {});
        h.menu(&format!("{lang}-covers-page"), &state, (1200., 800.), false, |menu, _, cx| {
            menu.select("test:Cyberpunk 2077".into(), cx)
        });
        let hogwarts = "test:Hogwarts Legacy";
        h.menu(&format!("{lang}-covers-chosen"), &state, (880., 600.), false, |menu, _, cx| {
            menu.select(hogwarts.into(), cx);
            menu.take_cover(hogwarts.into(), white.clone(), cx);
        });
        assert!(h.cx.update(|cx| state.read(cx).own_cover(hogwarts).is_some_and(|path| path.is_file())));
        h.menu(&format!("{lang}-covers-refused"), &state, (880., 600.), false, |menu, _, cx| {
            menu.select("test:Alan Wake 2".into(), cx);
            menu.take_cover("test:Alan Wake 2".into(), broken.clone(), cx);
        });
        assert!(h.cx.update(|cx| state.read(cx).own_cover("test:Alan Wake 2").is_none()));
        h.cx.update(|cx| state.update(cx, |state, _| state.games.iter_mut().for_each(|game| game.anti_cheat = true)));
        h.menu(&format!("{lang}-covers-risky"), &state, (880., 600.), false, |_, _, _| {});
        h.cx.update(|cx| {
            state.update(cx, |state, _| state.games.iter_mut().for_each(|game| game.cover = Some(broken.clone())))
        });
        h.menu(&format!("{lang}-covers-broken"), &state, (880., 600.), false, |_, _, _| {});
    }
    let _ = fs::remove_dir_all(&h.root);
}

#[test]
fn detection() {
    use anr_companion::steam::Play;
    let mut h = Harness::new("detection");
    for language in [Language::PtBr, Language::De, Language::En] {
        let lang = language.locale();
        let state = h.state(language);
        for case in [
            "library-risk", "library-risk-scroll", "game-likely-both", "game-switch-option",
            "game-installed-named", "game-fg50-driver", "install-named", "install-missing",
        ] {
            let wide = matches!(case, "library-risk-scroll" | "game-likely-both" | "install-missing");
            if lang == "en" && (wide || case == "library-risk") {
                continue;
            }
            let root = h.root.join(format!("{lang}-{case}"));
            let installed = case == "game-installed-named";
            let mut game = fake_game(&root, "The Witcher 3: Wild Hunt Complete Edition",
                if installed { "opti" } else { "dlss" });
            game.manual = false;
            game.build = match case {
                "game-likely-both" => None,
                "game-switch-option" => Some(Build::Optional("-force-d3d12")),
                _ => Some(Build::Modern),
            };
            game.likely_modern = game.build.is_none();
            game.play = match case {
                "install-missing" => None,
                "game-switch-option" => Some(Play::Online),
                _ => Some(Play::Both),
            };
            if case.ends_with("named") || case.starts_with("library") {
                game.anti_cheat = true;
                game.anti_cheats = vec!["Easy Anti-Cheat".into(), "nProtect GameGuard".into()];
            }
            let id = game.id.clone();
            let mut list = vec![game];
            if case == "library-risk" {
                list.push(fake_game(&root, "Alan Wake 2", "opti"));
                list.push(fake_game(&root, "Control", "standalone"));
            } else if case == "library-risk-scroll" {
                for (name, build) in [("Control", Build::Old), ("Portal", Build::Optional("-dx12")),
                    ("Myst", Build::Modern)] {
                    let mut other = fake_game(&root, name, "dlss");
                    other.manual = false;
                    other.build = Some(build);
                    other.play = Some(Play::Online);
                    if name == "Myst" {
                        other.dlss.clear();
                    }
                    list.push(other);
                }
            }
            h.cx.update(|cx| state.update(cx, |s, _| {
                s.running.clear();
                s.set_games(list);
                if case == "library-risk" {
                    s.running.insert("test:Control".into());
                }
            }));
            let size = if wide { (1200., 800.) } else { (880., 600.) };
            h.menu(&format!("{lang}-{}-{case}", size.0), &state, size, false, |menu, window, cx| {
                if !case.starts_with("library") {
                    menu.select(id.clone(), cx);
                    if case == "game-fg50-driver" {
                        menu.fg_tip = Some((gpu::FrameGeneration::Multi, Some(true)));
                    }
                    if case.starts_with("install") {
                        menu.open_install(id, window, cx);
                    }
                }
            });
        }
    }
}

#[test]
fn detection_fixes() {
    use anr_companion::steam::Play;
    let mut h = Harness::new("fixes");
    for language in [Language::PtBr, Language::De, Language::En] {
        let lang = language.locale();
        for case in ["old-card", "never", "protected", "single", "overlay"] {
            let state = h.state(language);
            let root = h.root.join(format!("{lang}-{case}"));
            let installed = matches!(case, "protected" | "single");
            let mut game = fake_game(&root, "Test", if installed { "opti" } else { "dlss" });
            game.anti_cheat = case == "protected";
            game.play = (case != "never").then_some(Play::Single);
            game.native_fg = case == "overlay";
            game.build = Some(if matches!(case, "never" | "protected") { Build::Old } else { Build::Modern });
            let id = game.id.clone();
            h.cx.update(|cx| state.update(cx, |s, _| {
                s.set_games(vec![game]);
                s.config.auto_update = true;
                if installed || case == "overlay" {
                    s.running.insert(id.clone());
                    s.current = Some((id.clone(), 1));
                    s.metrics.warning = Some("silent".into());
                }
                if matches!(case, "old-card" | "overlay") {
                    s.card = Some(Card {
                        vendor: gpu::NVIDIA,
                        device: if case == "old-card" { 0x1B80 } else { 0x2700 },
                        name: if case == "old-card" { "GTX 1080" } else { "GeForce RTX 4080" }.into(),
                        driver: String::new(),
                    });
                }
            }));
            h.menu(&format!("{lang}-fix-{case}"), &state, (880., 600.), case == "overlay", |menu, window, cx| {
                if case == "overlay" {
                    assert_eq!(menu.fg_tip.map(|tip| tip.0), Some(gpu::FrameGeneration::Single));
                    menu.show_everything(cx);
                } else if case != "old-card" {
                    menu.select(id.clone(), cx);
                    if case == "never" {
                        menu.open_install(id, window, cx);
                    }
                }
            });
        }
    }
}

#[test]
fn tip_returns_after_uninstall() {
    let mut h = Harness::new("uninstall-tip");
    let state = h.state(Language::En);
    let id = "test:Hogwarts Legacy";
    h.cx.update(|cx| state.update(cx, |s, _| {
        s.games.iter_mut().find(|g| g.id == id).unwrap().native_fg = true;
        s.card = Some(Card {
            vendor: gpu::NVIDIA, device: 0x2700, name: "GeForce RTX 4080".into(), driver: String::new(),
        });
    }));
    let mut view = None;
    let window = h.cx.open_window(size(px(880.), px(600.)), |window, cx| {
        let menu = cx.new(|cx| Menu::for_platform(state.clone(), false, window, cx, true));
        menu.update(cx, |menu, cx| menu.select(id.into(), cx));
        view = Some(menu.clone());
        cx.new(|cx| Root::new(menu, window, cx))
    }).unwrap();
    let menu = view.unwrap();
    h.cx.run_until_parked();
    h.cx.update(|cx| {
        assert!(menu.read(cx).fg_tip.is_none());
        state.update(cx, |s, cx| {
            s.games.iter_mut().find(|g| g.id == id).unwrap().kind = InstallKind::None;
            cx.notify();
        });
    });
    h.cx.run_until_parked();
    h.cx.update(|cx| assert_eq!(menu.read(cx).fg_tip.map(|t| t.0), Some(gpu::FrameGeneration::Single)));
    h.cx.update_window(window.into(), |_, window, _| window.remove_window()).unwrap();
}

#[test]
fn live_adjustment() {
    let mut h = Harness::new("live-adjustment");
    for language in [Language::PtBr, Language::De, Language::En] {
        let state = h.state(language);
        state_running(&mut h, &state);
        h.cx.update(|cx| state.update(cx, |s, _| {
            s.current = Some(("test:Hogwarts Legacy".into(), 1));
        }));
        h.menu(&format!("{}-live-adjustment", language.locale()), &state, (880., 600.), true, |_, _, _| {});
    }
}

#[test]
fn controller_panel() {
    use anr_companion::pad::{PadKind, send};
    let mut h = Harness::new("controller");
    for lang in [Language::En, Language::PtBr, Language::De] {
        let state = h.state(lang);
        state_running(&mut h, &state);
        for pad in [PadKind::Xbox, PadKind::PlayStation] {
            h.cx.update(|cx| state.update(cx, |s, _| {
                s.current = Some(("test:Hogwarts Legacy".into(), 1));
                s.pad = Some(pad);
            }));
            let window = h.cx.open_window(size(px(880.), px(600.)), |window, cx| {
                let view = cx.new(|cx| Menu::for_platform(state.clone(), true, window, cx, true));
                view.update(cx, |menu, cx| menu.set_backdrop(frame(880, 600), cx));
                let behind = Behind::Scene(scene_image(880, 600));
                let over = cx.new(|_| Over { view: view.into(), behind });
                cx.new(|cx| Root::new(over, window, cx))
            }).unwrap();
            let window = AnyWindowHandle::from(window);
            h.cx.run_until_parked();
            let mut stops = Vec::new();
            for i in 0..=10 {
                let focus = h.cx.update_window(window, |_, window, cx| {
                    window.draw(cx).clear(cx);
                    if i > 0 {
                        send("down", window, cx);
                    }
                    window.focused(cx).unwrap()
                }).unwrap();
                h.cx.run_until_parked();
                if i == 2 {
                    h.shot(&format!("{}-pad-{pad:?}", lang.locale()), window);
                }
                if i == 10 {
                    assert!(focus == stops[0], "after ten items the focus returns to Close");
                } else {
                    assert!(!stops.contains(&focus), "repeated focus at {i}");
                    stops.push(focus);
                }
            }
            for key in ["down", "down", "down", "down", "enter"] {
                h.cx.update_window(window, |_, window, cx| send(key, window, cx)).unwrap();
                h.cx.run_until_parked();
            }
            h.cx.update(|cx| state.update(cx, |s, _| {
                assert_eq!(s.press.take(), Some(s.config.shortcuts.opti_menu.clone()));
            }));
        }
    }
}

#[test]
fn controller_settings() {
    use anr_companion::pad::{PadKind, send};
    let mut h = Harness::new("controller-settings");
    for language in [Language::En, Language::PtBr, Language::De] {
        let state = h.state(language);
        state_running(&mut h, &state);
        h.cx.update(|cx| state.update(cx, |s, _| {
            s.current = Some(("test:Hogwarts Legacy".into(), 1));
            s.pad = Some(PadKind::Xbox);
        }));
        for page in [Page::Shortcuts, Page::Games, Page::Overlay, Page::Preferences] {
            let window = h.cx.open_window(size(px(880.), px(600.)), |window, cx| {
                let view = cx.new(|cx| Menu::for_platform(state.clone(), true, window, cx, true));
                view.update(cx, |menu, cx| {
                    menu.set_backdrop(frame(880, 600), cx);
                    menu.show_everything(cx);
                    if page != Page::Games {
                        menu.go(page, cx);
                    }
                });
                cx.new(|cx| Root::new(view, window, cx))
            }).unwrap();
            let window = AnyWindowHandle::from(window);
            let name = format!("{}-settings-pad-{page:?}", language.locale());
            h.cx.run_until_parked();
            h.shot(&name, window);
            let mut stops = Vec::new();
            for _ in 0..60 {
                let focus = h.cx.update_window(window, |_, window, cx| {
                    send("down", window, cx);
                    window.focused(cx).unwrap()
                }).unwrap();
                h.cx.run_until_parked();
                h.cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx)).unwrap();
                if stops.first() == Some(&focus) {
                    break;
                }
                assert!(!stops.contains(&focus), "{page:?} focus stuck at {}", stops.len());
                stops.push(focus);
            }
            assert!((10..60).contains(&stops.len()), "{page:?}");
            for _ in 0..2 {
                h.cx.update_window(window, |_, window, cx| send("up", window, cx)).unwrap();
            }
            h.cx.run_until_parked();
            h.shot(&format!("{name}-last"), window);
            if page == Page::Preferences {
                h.keys(window, &["up"]);
                h.shot(&format!("{name}-follow"), window);
            }
            h.cx.update_window(window, |_, window, _| window.remove_window()).unwrap();
        }
    }
}

enum PadCase {
    Advanced,
    Install,
    UnknownMultiplier,
}

impl Harness {
    fn pad_menu(&mut self, case: PadCase) -> AnyWindowHandle {
        let game = match case {
            PadCase::Advanced => "Cyberpunk 2077",
            PadCase::Install => "The Witcher 3: Wild Hunt Complete Edition",
            PadCase::UnknownMultiplier => "Hogwarts Legacy",
        };
        let state = self.state(Language::En);
        let id = format!("test:{game}");
        self.cx.update(|cx| state.update(cx, |s, _| {
            s.current = Some((id.clone(), 1));
            s.pad = Some(anr_companion::pad::PadKind::Xbox);
        }));
        let mut menu = None;
        let install = matches!(case, PadCase::Install);
        let advanced = matches!(case, PadCase::Advanced);
        if matches!(case, PadCase::UnknownMultiplier) {
            let path = self.root.join("games-En/Hogwarts Legacy/OptiScaler.ini");
            IniFile::update(&path, &[(Some("DLSSG"), "OverrideInterpolationCount", "99")]).unwrap();
        }
        let window = self.cx.open_window(size(px(880.), px(600.)), |window, cx| {
            let view = cx.new(|cx| Menu::for_platform(state, true, window, cx, true));
            view.update(cx, |menu, cx| menu.set_backdrop(frame(880, 600), cx));
            if advanced || install {
                view.update(cx, |menu, cx| {
                    menu.show_everything(cx);
                    menu.select(id.clone(), cx);
                    if advanced {
                        menu.show_tab(Tab::Advanced, cx);
                    }
                });
            }
            menu = Some(view.clone());
            cx.new(|cx| Root::new(view, window, cx))
        }).unwrap().into();
        self.keys(window, &[]);
        if install {
            self.cx.update_window(window, |_, window, cx| {
                menu.unwrap().update(cx, |menu, cx| menu.open_install(id, window, cx));
            }).unwrap();
            self.keys(window, &[]);
        }
        window
    }

    fn keys(&mut self, w: AnyWindowHandle, keys: &[&'static str]) {
        for key in keys.iter().copied().map(Some).chain([None]) {
            self.cx.run_until_parked();
            self.cx.update_window(w, |_, window, cx| {
                window.draw(cx).clear(cx);
                if let Some(key) = key {
                    anr_companion::pad::send(key, window, cx);
                }
            }).unwrap();
        }
        self.cx.run_until_parked();
    }

    fn focus(&mut self, w: AnyWindowHandle) -> gpui::FocusHandle {
        self.cx.update_window(w, |_, window, cx| window.focused(cx).expect("lost focus")).unwrap()
    }
}

#[test]
fn pad_slider() {
    let mut h = Harness::new("slider");
    let w = h.pad_menu(PadCase::Advanced);
    h.keys(w, &["up"]);
    let next = h.focus(w);
    h.keys(w, &["up"]);
    h.shot("pad-slider", w);
    let ini = h.root.join("games-En/Cyberpunk 2077/anr/anr.ini");
    let before = fs::read(&ini).unwrap();
    h.keys(w, &["right", "down"]);
    assert!(fs::read(ini).unwrap() != before, "slider did not write");
    assert!(h.focus(w) == next);
    h.cx.update_window(w, |_, window, cx| anr_companion::pad::send("escape", window, cx)).unwrap();
    assert!(h.cx.update_window(w, |_, _, _| ()).is_err());
}

#[test]
fn pad_popup() {
    let mut h = Harness::new("popup");
    let w = h.pad_menu(PadCase::Advanced);
    h.keys(w, &["up"; 5]);
    let trigger = h.focus(w);
    h.shot("pad-trigger", w);
    h.keys(w, &["enter"]);
    let popup = h.focus(w);
    assert!(popup != trigger, "popup did not open");
    h.keys(w, &["left"]);
    assert!(h.focus(w) == popup, "left escaped");
    h.keys(w, &["right", "escape"]);
    assert!(h.focus(w) == trigger);
}

#[test]
fn pad_version() {
    let mut h = Harness::new("version");
    let w = h.pad_menu(PadCase::Install);
    h.keys(w, &["tab", "shift-tab"]);
    h.shot("pad-version", w);
    h.keys(w, &["enter"]);
    assert!(h.cx.update_window(w, |_, window, cx| window.has_active_dialog(cx)).unwrap());
}

#[test]
fn pad_dialog() {
    let mut h = Harness::new("dialog");
    let w = h.pad_menu(PadCase::Install);
    h.keys(w, &["tab"]);
    let first = h.focus(w);
    h.keys(w, &["tab"]);
    let second = h.focus(w);
    assert!(first != second);
    h.keys(w, &["shift-tab", "down"]);
    assert!(h.focus(w) == second);
    h.keys(w, &["up"]);
    assert!(h.focus(w) == first);
    // Version, folder, cancel and install. The fifth stop must be back inside the dialog.
    h.keys(w, &["down"; 4]);
    assert!(h.focus(w) == first);
}

#[test]
fn pad_unknown() {
    let mut h = Harness::new("unknown");
    let w = h.pad_menu(PadCase::UnknownMultiplier);
    h.shot("ring-glass", w);
    h.keys(w, &["down", "enter"]);
    h.shot("ring-tile", w);
    h.keys(w, &["up"]);
    let ini = h.root.join("games-En/Hogwarts Legacy/OptiScaler.ini");
    let before = fs::read(&ini).unwrap();
    h.keys(w, &["up"; 3]);
    h.shot("pad-unknown", w);
    h.keys(w, &["left"]);
    assert!(fs::read(&ini).unwrap() == before, "left changed unknown value");
    h.keys(w, &["right"]);
    assert_eq!(IniFile::load(&ini).unwrap().get(Some("DLSSG"), "OverrideInterpolationCount"), Some("auto"));
}

#[test]
fn radio_choices() {
    struct Choice(bool);
    impl Render for Choice {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let view = cx.entity();
            anr_companion::ui::widgets::segmented(
                "language", "Language".into(),
                &[(false, "English".into()), (true, "Português".into())], Some(self.0), true,
                move |choice, _, cx| view.update(cx, |this, cx| {
                    this.0 = choice;
                    cx.notify();
                }),
                &Default::default(), cx,
            )
        }
    }

    let _turn = TURN.lock().unwrap_or_else(|p| p.into_inner());
    let mut app = gpui::TestAppContext::single();
    app.update(|cx| {
        rust_i18n::set_locale("en");
        gpui_component::init(cx);
        theme::init(cx);
    });
    let (_, cx) = app.add_window_view(|_, _| Choice(false));
    cx.simulate_accessibility_activation();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.focus_next(cx);
    });
    for value in ["English", "Português"] {
        let json = cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.debug_a11y_tree_json().unwrap()
        });
        let tree: serde_json::Value = serde_json::from_str(&json).unwrap();
        let nodes = tree["nodes"].as_object().unwrap();
        let group = &nodes[tree["gpui_focus"].as_str().unwrap()];
        assert_eq!(group["aria"]["role"], "RadioGroup");
        assert_eq!(group["aria"]["label"], "Language");
        assert_eq!(group["aria"]["value"], value);
        for name in ["English", "Português"] {
            let option = nodes.values().find(|n| n["aria"]["role"] == "RadioButton" && n["aria"]["label"] == name);
            assert_eq!(option.unwrap()["aria"]["toggled"], if name == value { "True" } else { "False" });
        }
        assert!(nodes.values().any(|n| n["aria"]["role"] == "Status" && n["aria"]["label"] == value));
        cx.update(|window, cx| anr_companion::pad::send("right", window, cx));
    }
}

#[test]
fn switch_focus_ring() {
    use anr_companion::ui::material::Toggle;
    struct Switches;
    impl Render for Switches {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().bg(rgb(0x202020)).flex().items_center().justify_center().gap(px(30.))
                .child(Toggle::new("off", false, "Off", |_, _, _| {}))
                .child(Toggle::new("on", true, "On", |_, _, _| {}))
        }
    }
    let mut h = Harness::new("switch-ring");
    let w = h.cx.open_window(size(px(240.), px(96.)), |window, cx| {
        let view = cx.new(|_| Switches);
        cx.new(|cx| Root::new(view, window, cx))
    }).unwrap().into();
    let mut tracks = Vec::new();
    for name in ["off", "on"] {
        h.keys(w, &["tab"]);
        h.shot(&format!("ring-{name}"), w);
        let image = h.cx.capture_screenshot(w).unwrap();
        let scale = image.width() / 240;
        tracks.push(image.get_pixel(94 * scale, 48 * scale)[0]);
    }
    assert!(tracks[0].abs_diff(tracks[1]) < 5, "focus filled the off switch: {tracks:?}");
}

#[test]
fn filter_hover() {
    let mut h = Harness::new("filter-hover");
    let state = h.state(Language::En);
    let mut bare = fake_game(&h.root, "New game", "dlss");
    bare.build = Some(Build::Modern);
    let installed = fake_game(&h.root, "Installed", "standalone");
    h.cx.update(|cx| state.update(cx, |s, _| s.set_games(vec![installed, bare])));
    let mut shades = Vec::new();
    for (name, filter) in [("selected", Filter::Without), ("idle", Filter::All)] {
        let w = h.cx.open_window(size(px(1200.), px(800.)), |window, cx| {
            let view = cx.new(|cx| Menu::new(state.clone(), false, window, cx));
            view.update(cx, |menu, cx| menu.show(filter, cx));
            cx.new(|cx| Root::new(view, window, cx))
        }).unwrap().into();
        let position = point(px(250.), px(152.));
        for phase in ["rest", "hover", "pressed"] {
            h.keys(w, &[]);
            h.cx.update_window(w, |_, window, cx| {
                let event = match phase {
                    "hover" => gpui::MouseMoveEvent { position, ..Default::default() }.to_platform_input(),
                    "pressed" => gpui::MouseDownEvent {
                        position, button: gpui::MouseButton::Left, click_count: 1, ..Default::default()
                    }.to_platform_input(),
                    _ => return,
                };
                window.dispatch_event(event, cx);
            }).unwrap();
            h.keys(w, &[]);
            if phase != "rest" {
                h.shot(&format!("filter-{name}-{phase}"), w);
            }
            let image = h.cx.capture_screenshot(w).unwrap();
            let scale = image.width() / 1200;
            // Sample the fill just above the letters of Without ANR.
            shades.push(image.get_pixel(250 * scale, 141 * scale)[0]);
        }
        h.cx.update_window(w, |_, window, _| window.remove_window()).unwrap();
    }
    assert!(shades[..3].iter().all(|&v| v >= 250), "selected fill: {shades:?}");
    assert!(shades[4] > shades[3] && shades[5] == shades[4], "idle fill: {shades:?}");
}

/// The wheel moves the list with the pointer on a cover's button or on the notice, which still keep their clicks.
#[test]
fn library_wheel() {
    let mut h = Harness::new("library-wheel");
    let state = h.state(Language::En);
    let games = (0..25).map(|i| {
        let name = format!("Game {i:02}");
        let game = fake_game(&h.root, &name, "standalone");
        // Play shows a notice instead of starting anything.
        fs::remove_file(h.root.join(name).join("game.exe")).unwrap();
        game
    }).collect();
    h.cx.update(|cx| state.update(cx, |s, _| {
        s.set_games(games);
        for i in 0..25 {
            s.config.games.entry(format!("test:Game {i:02}")).or_default().version = Some("v0.2.0".into());
        }
        s.running.insert("test:Game 00".into());
        s.current = Some(("test:Game 00".into(), 1));
        s.metrics = live_metrics();
    }));
    let mut menu = None;
    let w = h.cx.open_window(size(px(1200.), px(800.)), |window, cx| {
        let view = cx.new(|cx| Menu::new(state.clone(), false, window, cx));
        menu = Some(view.clone());
        cx.new(|cx| Root::new(view, window, cx))
    }).unwrap().into();
    let menu = menu.unwrap();
    let selected = |h: &Harness| menu.read_with(&h.cx, |m, _| m.selected.clone());
    let wheel = |h: &mut Harness, x, y, dy| {
        h.cx.update_window(w, |_, window, cx| {
            let position = point(px(x), px(y));
            window.dispatch_event(gpui::MouseMoveEvent { position, ..Default::default() }.to_platform_input(), cx);
            window.dispatch_event(gpui::ScrollEvent {
                position, delta: gpui::ScrollDelta::Pixels(point(px(0.), px(dy))),
                modifiers: Default::default(), touch_phase: gpui::TouchPhase::Moved,
                source: gpui::ScrollSource::Pointer,
            }.to_platform_input(), cx);
        }).unwrap();
        h.keys(w, &[]);
    };
    // Watch the third column, away from the pointer, live numbers, new cover and the shadow of the notice.
    let strip = |h: &mut Harness| {
        h.keys(w, &[]);
        let image = h.cx.capture_screenshot(w).unwrap();
        let scale = image.width() / 1200;
        (190..700).map(|y| image.get_pixel(450 * scale, y * scale)[0]).collect::<Vec<_>>()
    };
    h.keys(w, &[]);
    let start = strip(&mut h);
    wheel(&mut h, 300., 280., -90.);
    let moved = strip(&mut h);
    assert!(moved != start, "wheel blocked over cover");
    wheel(&mut h, 300., 280., 90.);
    assert!(strip(&mut h) == start);
    wheel(&mut h, 300., 395., -90.);
    let over_button = strip(&mut h) == moved;
    wheel(&mut h, 300., 280., 90.);
    click(&mut h, w, point(px(300.), px(395.)));
    h.shot("wheel-notice", w);
    assert_eq!(selected(&h), None);
    wheel(&mut h, 600., 756., -90.);
    let over_note = strip(&mut h) == moved;
    assert!(over_button && over_note, "scroll over button={over_button}, notice={over_note}");
    h.cx.update(|cx| state.update(cx, |s, cx| {
        s.metrics.fps_shown = Some(99.);
        s.games[1].cover = Some(Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/horizon.jpg"));
        cx.notify();
    }));
    h.shot("wheel-updated", w);
    assert!(strip(&mut h) == moved, "list jumped on refresh");
    wheel(&mut h, 100., 300., -5000.);
    h.shot("wheel-end", w);
    click(&mut h, w, point(px(100.), px(600.)));
    assert_eq!(selected(&h).as_deref(), Some("test:Game 24"));
}
