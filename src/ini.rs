//! Line-by-line `.ini` editing: comments, order, BOM and line endings survive.
//! INI crates drop comments, and ANR's files are mostly comments.

use std::{fs, io, path::{Path, PathBuf}};

pub struct IniFile {
    path: PathBuf,
    lines: Vec<String>,
    newline: &'static str,
    bom: bool,
}

/// `(section, key, value)`; `None` is the unsectioned head of the file.
pub type Change<'a> = (Option<&'a str>, &'a str, &'a str);

fn section_of(line: &str) -> Option<&str> {
    line.trim().strip_prefix('[')?.split_once(']').map(|(name, _)| name)
}

fn key_of(line: &str) -> Option<(&str, usize)> {
    let trimmed = line.trim_start();
    if trimmed.starts_with([';', '#', '[']) {
        return None;
    }
    let eq = line.find('=')?;
    Some((line[..eq].trim(), eq))
}

impl IniFile {
    pub fn load(path: &Path) -> io::Result<IniFile> {
        let mut text = String::from_utf8(fs::read(path)?)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        let bom = text.starts_with('\u{feff}');
        if bom {
            text.drain(..'\u{feff}'.len_utf8());
        }
        let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
        let lines = text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l).to_owned()).collect();
        Ok(IniFile { path: path.to_owned(), lines, newline, bom })
    }

    /// Line range of a section's body.
    fn body(&self, section: Option<&str>) -> Option<(usize, usize)> {
        let start = match section {
            None => 0,
            Some(name) => {
                self.lines.iter().position(|l| section_of(l).is_some_and(|s| s.eq_ignore_ascii_case(name)))? + 1
            }
        };
        let end = self.lines[start..]
            .iter()
            .position(|l| section_of(l).is_some())
            .map_or(self.lines.len(), |i| start + i);
        Some((start, end))
    }

    fn find(&self, section: Option<&str>, key: &str) -> Option<(usize, usize)> {
        let (start, end) = self.body(section)?;
        (start..end).find_map(|i| {
            let (k, eq) = key_of(&self.lines[i])?;
            k.eq_ignore_ascii_case(key).then_some((i, eq))
        })
    }

    pub fn get(&self, section: Option<&str>, key: &str) -> Option<&str> {
        let (line, eq) = self.find(section, key)?;
        Some(self.lines[line][eq + 1..].trim())
    }

    pub fn set(&mut self, section: Option<&str>, key: &str, value: &str) {
        if let Some((i, eq)) = self.find(section, key) {
            let line = &self.lines[i];
            let after = &line[eq + 1..];
            let spacing = if after.trim().is_empty() {
                if line[..eq].ends_with(' ') { " " } else { "" }
            } else {
                &after[..after.len() - after.trim_start().len()]
            };
            let spacing = if value.is_empty() { "" } else { spacing };
            self.lines[i] = format!("{}{spacing}{value}", &line[..=eq]);
            return;
        }
        let spaced = self.lines.iter().any(|l| key_of(l).is_some_and(|(_, eq)| l[..eq].ends_with(' ')));
        let new = if spaced { format!("{key} = {value}").trim_end().to_owned() } else { format!("{key}={value}") };
        // The file's final "" element is its trailing newline: stay above it.
        let tail = self.lines.len() - usize::from(self.lines.last().is_some_and(String::is_empty));
        match self.body(section) {
            Some((start, end)) => {
                // After the section's last key: comments above the next header belong to that header.
                let at = (start..end)
                    .rev()
                    .find(|&i| key_of(&self.lines[i]).is_some())
                    .map_or(if section.is_none() { tail } else { start }, |i| i + 1);
                self.lines.insert(at, new);
            }
            None => {
                let name = section.expect("the unsectioned head always exists");
                self.lines.splice(tail..tail, [format!("[{name}]"), new]);
            }
        }
    }

    /// Every value that differs from `stock`, or every value without one.
    pub fn changes_from(&self, stock: Option<&IniFile>) -> Vec<Change<'_>> {
        let mut section = None;
        let mut changes = Vec::new();
        for line in &self.lines {
            if let Some(name) = section_of(line) {
                section = Some(name);
            } else if let Some((key, eq)) = key_of(line) {
                let value = line[eq + 1..].trim();
                if stock.is_none_or(|s| s.get(section, key) != Some(value)) {
                    changes.push((section, key, value));
                }
            }
        }
        changes
    }

    fn save(&self) -> io::Result<()> {
        let backup = sibling(&self.path, ".companion.bak");
        if !backup.exists() {
            fs::copy(&self.path, &backup)?;
        }
        let mut text = if self.bom { String::from("\u{feff}") } else { String::new() };
        text.push_str(&self.lines.join(self.newline));
        write_atomic(&self.path, text.as_bytes())
    }

    /// Takes one line out, and leaves the file alone when there is none.
    pub fn remove(path: &Path, section: Option<&str>, key: &str) -> io::Result<()> {
        let mut file = IniFile::load(path)?;
        let Some((line, _)) = file.find(section, key) else { return Ok(()) };
        file.lines.remove(line);
        file.save()
    }

    /// Re-reads the file right before writing (OptiScaler saves into it too) and changes only `changes`.
    pub fn update(path: &Path, changes: &[Change<'_>]) -> io::Result<()> {
        let mut file = IniFile::load(path)?;
        let before = file.lines.clone();
        for &(section, key, value) in changes {
            file.set(section, key, value);
        }
        if file.lines == before { Ok(()) } else { file.save() }
    }
}

fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}

/// Writes `<path>.tmp` and renames it over `path`.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = sibling(path, ".tmp");
    let result = fs::write(&tmp, bytes).and_then(|()| fs::rename(&tmp, path));
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}
