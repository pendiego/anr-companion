//! The graphics card, and what its driver says about it.

pub const AMD: u32 = 0x1002;
pub const NVIDIA: u32 = 0x10DE;
pub const INTEL: u32 = 0x8086;

/// The card games run on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    /// PCI vendor.
    pub vendor: u32,
    /// PCI device: grows with each generation of a vendor.
    pub device: u32,
    pub name: String,
    pub driver: String,
}

impl Card {
    /// Where to change this vendor's driver settings.
    pub fn software(&self) -> &'static str {
        match self.vendor {
            NVIDIA => "NVIDIA App",
            INTEL => "Intel Graphics Software",
            _ => "AMD Software",
        }
    }

    /// The oldest cards ANR is made for, when this one is older.
    pub fn least(&self) -> Option<&'static str> {
        match self.vendor {
            // The first Turing chip.
            NVIDIA if self.device < 0x1E00 => Some("GeForce GTX 16 / RTX 20"),
            INTEL if ["HD Graphics", "Iris"].iter().any(|old| self.name.contains(old)) => {
                Some("Intel Arc / Core Ultra")
            }
            _ => None,
        }
    }

    /// GeForce RTX 20: Turing without the GTX 16 chips.
    pub fn is_rtx_20(&self) -> bool {
        self.vendor == NVIDIA && (0x1E00..0x1F80).contains(&self.device)
    }
}

/// How hard the card works, in whole numbers: less than that is noise. A sensor may be missing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Load {
    pub percent: Option<i32>,
    pub celsius: Option<i32>,
    pub watts: Option<i32>,
}

impl Load {
    /// `64 °C · 231 W`
    pub fn heat(&self) -> Option<String> {
        let parts = [self.celsius.map(|v| format!("{v} °C")), self.watts.map(|v| format!("{v} W"))];
        let text = parts.into_iter().flatten().collect::<Vec<_>>().join(" · ");
        (!text.is_empty()).then_some(text)
    }

    /// `97% · 64 °C · 231 W`
    pub fn text(&self) -> Option<String> {
        let parts = [self.percent.map(|v| format!("{v}%")), self.heat()];
        let text = parts.into_iter().flatten().collect::<Vec<_>>().join(" · ");
        (!text.is_empty()).then_some(text)
    }
}

/// One answer from AMD's driver.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reading {
    pub load: Load,
    /// Features turned on in AMD Software that disturb generated frames, by the name they have there.
    pub clashes: Vec<&'static str>,
}
