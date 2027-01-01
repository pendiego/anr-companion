//! The graphics card, and what its driver says about it.

pub const AMD: u32 = 0x1002;
pub const NVIDIA: u32 = 0x10DE;
pub const INTEL: u32 = 0x8086;

/// The DLSS Frame Generation a card can run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameGeneration {
    /// RTX 40: one generated frame per drawn one.
    Single,
    /// RTX 50: Multi Frame Generation.
    Multi,
}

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

    /// By the chip: Ada (`AD10x`) for RTX 40, Blackwell (`GB20x`) for RTX 50, laptops included. The ids are the ones
    /// of the driver's list of supported cards and of `pci.ids`.
    pub fn frame_generation(&self) -> Option<FrameGeneration> {
        if self.vendor != NVIDIA {
            return None;
        }
        match self.device {
            // Sold as RTX 3050 A, on an Ada chip.
            0x2822 | 0x28A3 | 0x28E3 => None,
            0x2600..0x2900 => Some(FrameGeneration::Single),
            0x2B80..0x3000 => Some(FrameGeneration::Multi),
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
    /// `97% · 64 °C` and `GPU · 231 W`, as far as there are sensors for it.
    pub fn text(&self) -> Option<(String, String)> {
        let join = |parts: [Option<String>; 2]| parts.into_iter().flatten().collect::<Vec<_>>().join(" · ");
        let load = join([self.percent.map(|v| format!("{v}%")), self.celsius.map(|v| format!("{v} °C"))]);
        let name = join([Some("GPU".into()), self.watts.map(|v| format!("{v} W"))]);
        (!load.is_empty()).then_some((load, name))
    }
}

/// One answer from AMD's driver.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reading {
    pub load: Load,
    /// Features turned on in AMD Software that disturb generated frames, by the name they have there.
    pub clashes: Vec<&'static str>,
}
