//! Controllers are read on Windows only so far.

use crate::pad::Event;

pub struct PadReader;

impl PadReader {
    pub fn start() -> Option<PadReader> {
        None
    }

    /// What happened since the last call.
    pub fn events(&self) -> impl Iterator<Item = Event> + '_ {
        std::iter::empty()
    }
}
