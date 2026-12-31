//! What the graphics driver says about the card. Each vendor's driver installs a library for that, so nothing is
//! bundled. The app only reads: it never changes a setting.

use std::{
    mem::transmute_copy,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        mpsc::{Receiver, SyncSender, sync_channel},
    },
};

use windows::{
    Win32::{
        Foundation::HMODULE,
        System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
    },
    core::{PCSTR, PCWSTR},
};

use super::{intel::Intel, nvidia::Nvidia, radeon::Radeon};
use crate::gpu::{AMD, Card, INTEL, Load, NVIDIA, Reading};

/// Answers between two looks at the settings: they rarely change, and take the longest to read.
const SETTINGS: u32 = 20;

/// One vendor's library.
pub(super) trait Library {
    fn load(&mut self) -> Load;
    /// Features that disturb generated frames, in the game of this `.exe` or, without one, in every game.
    fn clashes(&mut self, exe: Option<&Path>) -> Vec<&'static str>;
}

/// From System32 only: this program often sits in Downloads, next to who knows what.
pub(super) fn library(name: PCWSTR) -> Option<HMODULE> {
    // SAFETY: the name is NUL-terminated.
    unsafe { LoadLibraryExW(name, None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok() }
}

/// # Safety
/// `F` must be a function pointer with the signature the library gives to `name`.
pub(super) unsafe fn function<F: Copy>(library: HMODULE, name: PCSTR) -> Option<F> {
    // SAFETY: promised by the caller.
    unsafe { GetProcAddress(library, name).map(|f| transmute_copy(&f)) }
}

fn open(card: &Card) -> Option<Box<dyn Library>> {
    Some(match card.vendor {
        AMD => Box::new(Radeon::open()?),
        NVIDIA => Box::new(Nvidia::open()?),
        INTEL => Box::new(Intel::open(card.device)?),
        _ => return None,
    })
}

/// Asks the driver from a thread of its own: it may take its time.
pub struct Driver {
    ask: SyncSender<Option<PathBuf>>,
    last: Arc<Mutex<Reading>>,
}

impl Driver {
    /// Loads nothing until the first [`Driver::poll`].
    pub fn start(card: Card) -> Driver {
        let (ask, asked) = sync_channel(1);
        let last = Arc::new(Mutex::default());
        let answer = last.clone();
        std::thread::spawn(move || run(&card, &asked, &answer));
        Driver { ask, last }
    }

    /// The latest answer. Also asks for the next one, about the game that is running.
    pub fn poll(&self, game: Option<(u32, &Path)>) -> Reading {
        let _ = self.ask.try_send(game.map(|(_, exe)| exe.to_owned()));
        self.last.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

fn run(card: &Card, asked: &Receiver<Option<PathBuf>>, answer: &Mutex<Reading>) {
    let Ok(mut game) = asked.recv() else { return };
    let Some(mut library) = open(card) else {
        log::warn!("no sensors from the driver of {}", card.name);
        return;
    };
    let mut reading = Reading { clashes: library.clashes(game.as_deref()), ..Reading::default() };
    for turn in 1_u32.. {
        // Without a game nobody sees the numbers, and asking would wake a laptop's second card.
        reading.load = if game.is_some() { library.load() } else { Load::default() };
        *answer.lock().unwrap_or_else(PoisonError::into_inner) = reading.clone();
        let Ok(now) = asked.recv() else { return };
        if now != game || turn.is_multiple_of(SETTINGS) {
            reading.clashes = library.clashes(now.as_deref());
            game = now;
        }
    }
}
