//! Whether ANR can work in a game: it needs DirectX 12 or Vulkan, and in any other game it never even loads.
//! Two sources: the files of a Unity game list its graphics APIs, and any running game shows the one in use. Before
//! either, the libraries a game ships with allow a guess.

use std::{fs, path::Path};

/// The graphics APIs a game was built for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Build {
    /// Starts in DirectX 12 or Vulkan.
    Modern,
    /// Starts in something else but has one of them, behind this launch option.
    Optional(&'static str),
    /// Has neither: its shaders are missing, so forcing one shows a black screen.
    Old,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compat {
    /// Nothing known until the game runs once.
    Unknown,
    /// Never run nor read, but it ships what only a DirectX 12 game has.
    Likely,
    Works,
    /// The game has to change its graphics API first, with this launch option when it is known to work.
    Switch(Option<&'static str>),
    Never,
}

/// `seen` is whether the game used DirectX 12 or Vulkan the last time it ran.
pub fn judge(build: Option<Build>, seen: Option<bool>) -> Compat {
    match (build, seen) {
        // Even when it was forced to start in DirectX 12.
        (Some(Build::Old), _) => Compat::Never,
        (_, Some(true)) | (Some(Build::Modern), None) => Compat::Works,
        (Some(Build::Optional(option)), _) => Compat::Switch(Some(option)),
        (_, Some(false)) => Compat::Switch(None),
        (None, None) => Compat::Unknown,
    }
}

/// The last part of a Windows path, wherever this runs.
pub fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or_default()
}

/// Whether a process with these modules draws with DirectX 12 or Vulkan. `None` when they do not tell.
pub fn modern_api(modules: &[String]) -> Option<bool> {
    let has = |name: &str| modules.iter().any(|m| file_name(m).eq_ignore_ascii_case(name));
    let old = ["d3d11.dll", "d3d10.dll", "d3d9.dll", "opengl32.dll"].into_iter().any(has);
    match (has("d3d12.dll"), has("vulkan-1.dll")) {
        (true, _) => Some(true),
        // Under Wine, DXVK brings Vulkan into every DirectX 11 game, so only DirectX 12 counts next to it.
        _ if old && has("ntdll.so") => Some(false),
        // Overlays bring Vulkan into DirectX 11 games, and drivers bring DirectX 11 into Vulkan ones.
        (_, true) => (!old).then_some(true),
        _ => old.then_some(false),
    }
}

/// Reads what a Unity game was built for. `None` for other engines and formats this does not know.
pub fn build(exe_dir: &Path) -> Option<Build> {
    let mut folders = fs::read_dir(exe_dir).ok()?.flatten();
    let settings = folders.find_map(|e| fs::read(e.path().join("globalgamemanagers")).ok())?;
    let apis = unity_apis(&settings)?;
    // `UnityEngine.Rendering.GraphicsDeviceType`. The game starts in the first one.
    const D3D12: u32 = 18;
    const VULKAN: u32 = 21;
    Some(match apis.first() {
        Some(&(D3D12 | VULKAN)) => Build::Modern,
        _ if apis.contains(&D3D12) => Build::Optional("-force-d3d12"),
        _ if apis.contains(&VULKAN) => Build::Optional("-force-vulkan"),
        _ => Build::Old,
    })
}

struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn bytes<const N: usize>(&mut self) -> Option<[u8; N]> {
        let end = self.at.checked_add(N)?;
        let bytes = self.data.get(self.at..end)?.try_into().ok()?;
        self.at = end;
        Some(bytes)
    }

    fn u32(&mut self) -> Option<u32> {
        self.bytes().map(u32::from_le_bytes)
    }
}

/// `BuildSettings.m_GraphicsAPIs` of a serialized file, the format of Unity 5.5 and later.
fn unity_apis(data: &[u8]) -> Option<Vec<u32>> {
    const BUILD_SETTINGS: u32 = 141;
    const MONO_BEHAVIOUR: u32 = 114;
    let mut r = Reader { data, at: 8 };
    // The header is big-endian, unlike the rest.
    let version = u32::from_be_bytes(r.bytes()?);
    if version < 17 {
        return None;
    }
    let wide = version >= 22;
    let objects_at = if wide {
        r.at = 32;
        let offset = usize::try_from(u64::from_be_bytes(r.bytes()?)).ok()?;
        r.at = 48;
        offset
    } else {
        let offset = u32::from_be_bytes(r.bytes()?) as usize;
        r.at = 20;
        offset
    };
    // The Unity version, NUL-terminated, and the platform.
    r.at += data.get(r.at..)?.iter().position(|&b| b == 0)? + 1 + 4;
    let [type_trees] = r.bytes()?;
    if type_trees != 0 {
        return None;
    }
    let mut build_settings = None;
    for index in 0..r.u32()? {
        let class = r.u32()?;
        if class == BUILD_SETTINGS {
            build_settings = Some(index);
        }
        // Stripped flag, script index, script id and type hash.
        r.at += 1 + 2 + if class == MONO_BEHAVIOUR { 16 } else { 0 } + 16;
    }
    let build_settings = build_settings?;
    for _ in 0..r.u32()? {
        r.at = r.at.next_multiple_of(4);
        let _path_id: [u8; 8] = r.bytes()?;
        let start = if wide { usize::try_from(u64::from_le_bytes(r.bytes()?)).ok()? } else { r.u32()? as usize };
        let size = r.u32()? as usize;
        if r.u32()? == build_settings {
            let start = objects_at.checked_add(start)?;
            return last_array(data.get(start..start.checked_add(size)?)?);
        }
    }
    None
}

/// The API list ends the object, and what comes before it changes between Unity versions: found from the end, as
/// the longest run of plausible values with its own length in front.
fn last_array(object: &[u8]) -> Option<Vec<u32>> {
    let words: Vec<u32> = object.rchunks_exact(4).take(17).map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]])).collect();
    let plausible = words.iter().take_while(|w| **w < 64).count();
    let length = (1..words.len()).rev().find(|&n| n <= plausible && words[n] as usize == n)?;
    Some(words[..length].iter().rev().copied().collect())
}
