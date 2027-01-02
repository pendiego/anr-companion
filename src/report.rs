//! Sends errors to the developer, only when the user turned it on. Everything leaves through here, without the
//! user's folders, computer name or games. No SDK: it would add the computer's name and more on its own.

use std::{
    collections::BTreeSet,
    fs::OpenOptions,
    io::Write as _,
    path::PathBuf,
    sync::{
        LazyLock, Mutex, OnceLock, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use regex::Regex;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::{
    gpu::Card,
    selfupdate::{VERSION, newer},
};

/// Where reports go. It only lets one send, so it can sit in a public program.
const DSN: &str = "https://fa36e0b12f8811612d482afe6f24dae3@o4512697561776128.ingest.us.sentry.io/4512697572851712";
/// In one run: a failure that repeats every tick must not eat the month's quota.
const MOST: usize = 20;

static ENABLED: AtomicBool = AtomicBool::new(false);
static CARD: OnceLock<String> = OnceLock::new();

pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

/// Sent with each report: many failures belong to one card or driver.
pub fn set_card(card: &Card) {
    let _ = CARD.set(format!("{} ({})", card.name, card.driver));
}

/// Whether somebody who last used version `seen` still has to hear about reports: they came in 0.2.0, and only
/// new users take the tour that asks. Settings from before 0.1.2 name no version.
pub fn never_asked(seen: &str) -> bool {
    seen.is_empty() || newer("v0.2.0", seen)
}

/// What a report has, where it goes and how to see it, for the user. The same page is on GitHub.
pub fn explained(locale: &str) -> &'static str {
    let page = match locale {
        "pt-BR" => include_str!("../docs/error-reports.pt-BR.md"),
        "de" => include_str!(env!("GERMAN_REPORTS")),
        _ => include_str!("../docs/error-reports.md"),
    };
    // The window has the title already.
    page.split_once('\n').map_or(page, |(_, text)| text)
}

/// Every report ever sent from this PC, so the user can read them. Missing until there is one.
pub fn copies() -> PathBuf {
    dirs::data_local_dir().unwrap_or_default().join("ANR Companion/error-reports.log")
}

/// Takes out what tells who the user is or what they play. Rather too much than too little.
pub fn scrub(text: &str) -> String {
    static RULES: LazyLock<[(Regex, &str); 3]> = LazyLock::new(|| {
        [
            // The official scripts name the game's program.
            (r"close the game first.*", "close the game first"),
            // A panic about a piece of text quotes the text.
            (r" of `.*", " of <text>"),
            (r"steam:\d+", "steam:<id>"),
        ]
        .map(|(rule, instead)| (Regex::new(rule).expect("a fixed pattern"), instead))
    });
    static PATH: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?:^|[^\w/.])((?:[A-Za-z]:\s?[\\/]|\\\\|~?/[^\s/]|file:/))").expect("a fixed pattern")
    });
    static CODE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\(os error \d+\)").expect("a fixed pattern"));
    // PowerShell breaks its lines anywhere, also inside a path.
    let mut text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    for (rule, instead) in RULES.iter() {
        text = rule.replace_all(&text, *instead).into_owned();
    }
    // Nothing marks where a path ends: names have spaces, quotes and colons. So everything after it goes too,
    // except the system's number for the error.
    let Some(path) = PATH.captures(&text).and_then(|found| found.get(1)) else { return text };
    let code = CODE.find(&text[path.start()..]).map(|code| format!(" {}", code.as_str())).unwrap_or_default();
    format!("{}<path>{code}", &text[..path.start()])
}

/// One report, as Sentry reads it. `message` is already scrubbed.
pub fn event(level: &str, message: &str) -> Value {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let id = Sha256::digest(format!("{}{}{message}", now.as_nanos(), std::process::id()));
    json!({
        "event_id": id.iter().take(16).map(|b| format!("{b:02x}")).collect::<String>(),
        "timestamp": now.as_secs(),
        "platform": "native",
        "level": level,
        "release": format!("anr-companion@{VERSION}"),
        "message": { "formatted": message },
        "tags": { "os": std::env::consts::OS, "card": CARD.get() },
        // Without an address of our own, Sentry takes the connection's and finds the user's city with it.
        "user": { "ip_address": "0.0.0.0" },
    })
}

/// Posts a report to the project `dsn` names: `scheme://key@host/project`.
pub fn post(dsn: &str, event: &Value) -> Result<(), String> {
    let parts = dsn.split_once("://").and_then(|(scheme, rest)| {
        let (key, rest) = rest.split_once('@')?;
        let (host, project) = rest.split_once('/')?;
        Some((format!("{scheme}://{host}/api/{project}/envelope/"), key))
    });
    let (url, key) = parts.ok_or("bad DSN")?;
    let body = format!("{}\n{{\"type\":\"event\"}}\n{event}\n", json!({ "event_id": event["event_id"] }));
    let request = ureq::post(url).config().timeout_global(Some(Duration::from_secs(3))).build();
    let request = request.header("X-Sentry-Auth", format!("Sentry sentry_version=7, sentry_key={key}"));
    request.send(body).map(drop).map_err(|e| e.to_string())
}

/// Sends from a thread of its own, when the user lets it. `place` is where in the app's code it happened.
pub fn send(level: &'static str, message: &str, place: &str) -> Option<JoinHandle<()>> {
    static SENT: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
    if !ENABLED.load(Ordering::Relaxed) {
        return None;
    }
    let message = format!("{} {place}", scrub(message)).trim_end().to_owned();
    let mut sent = SENT.lock().unwrap_or_else(PoisonError::into_inner);
    if sent.len() >= MOST || !sent.insert(message.clone()) {
        return None;
    }
    Some(std::thread::spawn(move || {
        let event = event(level, &message);
        // The user was promised a copy of whatever leaves: without one, nothing does.
        let copy = OpenOptions::new().create(true).append(true).open(copies());
        if let Err(error) = copy.and_then(|mut file| writeln!(file, "{event:#}")) {
            log::warn!("error report not sent: {error}");
            return;
        }
        if let Err(error) = post(DSN, &event) {
            log::warn!("error report: {error}");
        }
    }))
}

/// A panic leaves no trace in a program without a console: writes it to the log, and reports it.
pub fn watch_panics() {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let payload = info.payload();
        let what = payload.downcast_ref::<&str>().copied().or_else(|| payload.downcast_ref::<String>().map(|s| s.as_str()));
        let what = format!("panic: {}", what.unwrap_or("unknown"));
        // A path of the machine that built the app, not of the user's.
        let place = info.location().map(|l| format!("at {}:{}", l.file(), l.line())).unwrap_or_default();
        log::error!(target: "panic", "{what} {place}");
        // The program may be gone before a thread finishes on its own.
        if let Some(sending) = send("fatal", &what, &place) {
            let _ = sending.join();
        }
        before(info);
    }));
}
