//! What Steam's own cache says about a game: how it is played, and whether VAC watches it. Read from disk only, so that
//! no request with a game's id leaves the PC. The formats are the ones of https://github.com/xPaw/SteamAppInfo.

use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::{BufRead, BufReader, Read, Seek, SeekFrom},
    path::Path,
    str,
};

const V40: u32 = 0x0756_4428;
/// Keys are numbers into a table of strings.
const V41: u32 = 0x0756_4429;
/// One of 256 files, each with its own table.
const V42: u32 = 0x0756_442A;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Play {
    /// Nothing online: one player, or several at the same screen.
    Single,
    /// One player and online.
    Both,
    Online,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Info {
    /// `None`: the cache does not tell.
    pub play: Option<Play>,
    pub vac: bool,
}

/// Where Steam's cache keeps an app since v42.
pub fn shard(app: u32) -> u8 {
    let mut h = app;
    h ^= h >> 16;
    h = h.wrapping_mul(0x85EB_CA6B);
    h ^= h >> 13;
    h = h.wrapping_mul(0xC2B2_AE35);
    h ^= h >> 16;
    h as u8
}

/// What the cache of the Steam at `steam` says of `apps`. An app it says nothing of, and any file that is missing, cut
/// short or in a format unknown here, are left out. The cache is big: not for the UI thread.
pub fn read(steam: &Path, apps: &HashSet<u32>) -> HashMap<u32, Info> {
    let mut found = HashMap::new();
    let cache = steam.join("appcache");
    let whole = cache.join("appinfo.vdf");
    read_whole(&whole, apps, &mut found);
    let written = |path: &Path| path.metadata().and_then(|file| file.modified()).ok();
    let mut shards: HashMap<u8, HashSet<u32>> = HashMap::new();
    for &app in apps {
        shards.entry(shard(app)).or_default().insert(app);
    }
    for (index, mut apps) in shards {
        let dir = cache.join("appinfo");
        let mut path = dir.join(format!("appinfo_{index:02x}.vdf"));
        if !path.is_file() {
            path = dir.join(format!("appinfo_{index:02X}.vdf"));
        }
        // For an app in both, the file written last counts: an old one may stay behind.
        if written(&path) <= written(&whole) {
            apps.retain(|app| !found.contains_key(app));
        }
        read_shard(&path, &apps, &mut found);
    }
    found
}

/// The one file of v40 and v41.
fn read_whole(path: &Path, apps: &HashSet<u32>, found: &mut HashMap<u32, Info>) -> Option<()> {
    let mut file = BufReader::new(File::open(path).ok()?);
    let magic = number(&mut file)?;
    let _universe = number(&mut file)?;
    let keys = match magic {
        V40 => None,
        V41 => {
            let mut at = [0; 8];
            file.read_exact(&mut at).ok()?;
            file.seek(SeekFrom::Start(u64::from_le_bytes(at))).ok()?;
            let count = number(&mut file)?;
            let keys = strings(&mut file, count)?;
            file.seek(SeekFrom::Start(16)).ok()?;
            Some(keys)
        }
        _ => return None,
    };
    let mut left = apps.len();
    while left > 0 {
        let app = number(&mut file)?;
        if app == 0 {
            break;
        }
        let size = number(&mut file)?;
        if !apps.contains(&app) {
            file.seek_relative(size.into()).ok()?;
            continue;
        }
        left -= 1;
        // The VDF comes after 60 bytes of state, times, hashes and numbers.
        let entry = bytes(&mut file, size)?;
        if let Some(info) = entry.get(60..).and_then(|vdf| info(vdf, keys.as_deref())) {
            found.insert(app, info);
        }
    }
    Some(())
}

/// A v42 file: header, index, table of strings and data.
fn read_shard(path: &Path, apps: &HashSet<u32>, found: &mut HashMap<u32, Info>) -> Option<()> {
    let mut file = BufReader::new(File::open(path).ok()?);
    let mut header = [0; 11];
    for field in &mut header {
        *field = number(&mut file)?;
    }
    let [magic, _, _, _, count, index_size, string_count, strings_size, ..] = header;
    if magic != V42 {
        return None;
    }
    let index = bytes(&mut file, index_size)?;
    let keys = strings(&mut bytes(&mut file, strings_size)?.as_slice(), string_count)?;
    let data = 44 + u64::from(index_size) + u64::from(strings_size);
    let mut index = index.as_slice();
    for _ in 0..count {
        let app = number(&mut index)?;
        let offset = number(&mut index)?;
        let size = number(&mut index)?;
        let summary = number(&mut index)?;
        take(&mut index, summary as usize)?;
        if !apps.contains(&app) {
            continue;
        }
        file.seek(SeekFrom::Start(data + u64::from(offset))).ok()?;
        // The VDF comes after its 20 bytes of hash.
        let entry = bytes(&mut file, size)?;
        if let Some(info) = entry.get(20..).and_then(|vdf| info(vdf, Some(&keys))) {
            found.insert(app, info);
        }
    }
    Some(())
}

fn number(from: &mut impl Read) -> Option<u32> {
    let mut bytes = [0; 4];
    from.read_exact(&mut bytes).ok()?;
    Some(u32::from_le_bytes(bytes))
}

/// Exactly `len` bytes. Grows as it reads: a broken file can claim any size.
fn bytes(from: &mut impl Read, len: u32) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    from.take(len.into()).read_to_end(&mut bytes).ok()?;
    (bytes.len() == len as usize).then_some(bytes)
}

/// `count` strings, each closed by a zero.
fn strings(from: &mut impl BufRead, count: u32) -> Option<Vec<Vec<u8>>> {
    (0..count)
        .map(|_| {
            let mut string = Vec::new();
            from.read_until(0, &mut string).ok()?;
            (string.pop() == Some(0)).then_some(string)
        })
        .collect()
}

/// The next `len` bytes of `data`.
fn take<'a>(data: &mut &'a [u8], len: usize) -> Option<&'a [u8]> {
    let (head, tail) = data.split_at_checked(len)?;
    *data = tail;
    Some(head)
}

/// The next string of `data`, without its zero.
fn string<'a>(data: &mut &'a [u8]) -> Option<&'a [u8]> {
    let end = data.iter().position(|&b| b == 0)?;
    Some(&take(data, end + 1)?[..end])
}

/// What an app's binary VDF says. `None` when it does not read to its end.
fn info<'a>(mut vdf: &'a [u8], keys: Option<&'a [Vec<u8>]>) -> Option<Info> {
    let mut categories = Vec::new();
    map(&mut vdf, keys, &mut Vec::new(), &mut categories)?;
    Some(judge(&categories))
}

/// Reads one map, and keeps the `N` of every `common/category/category_N`.
fn map<'a>(
    data: &mut &'a [u8],
    keys: Option<&'a [Vec<u8>]>,
    path: &mut Vec<&'a [u8]>,
    categories: &mut Vec<u32>,
) -> Option<()> {
    loop {
        let kind = take(data, 1)?[0];
        // The two marks of a map's end.
        if kind == 0x08 || kind == 0x0B {
            return Some(());
        }
        let key = match keys {
            Some(keys) => keys.get(number(data)? as usize)?.as_slice(),
            None => string(data)?,
        };
        if let [.., common, category] = path.as_slice()
            && common.eq_ignore_ascii_case(b"common")
            && category.eq_ignore_ascii_case(b"category")
            && let Some(n) = str::from_utf8(key).ok().and_then(|key| key.strip_prefix("category_")?.parse::<u32>().ok())
        {
            categories.push(n);
        }
        match kind {
            0x00 => {
                // Far deeper than Steam goes: a broken file, which must not use up the stack.
                if path.len() >= 32 {
                    return None;
                }
                path.push(key);
                map(data, keys, path, categories)?;
                path.pop();
            }
            0x01 => {
                string(data)?;
            }
            // Number, decimal, pointer and colour.
            0x02 | 0x03 | 0x04 | 0x06 => {
                take(data, 4)?;
            }
            0x07 | 0x0A => {
                take(data, 8)?;
            }
            // Text of two bytes a letter.
            0x05 => while take(data, 2)? != [0, 0] {},
            _ => return None,
        }
    }
}

/// Reads Steam's store categories.
fn judge(categories: &[u32]) -> Info {
    let any = |wanted: &[u32]| wanted.iter().any(|n| categories.contains(n));
    let same_screen = any(&[24, 37, 39]);
    // MMO, cross-platform, online PvP and co-op, LAN. "Multi-player" with no word of one screen counts too.
    let online = any(&[20, 27, 36, 38, 47, 48]) || (any(&[1]) && !same_screen);
    let play = match (any(&[2]), online) {
        (true, true) => Some(Play::Both),
        (false, true) => Some(Play::Online),
        (true, false) => Some(Play::Single),
        (false, false) => same_screen.then_some(Play::Single),
    };
    Info { play, vac: any(&[8]) }
}
