//! Loads fonts from resource pack directories, with the rules of vanilla's `FontManager` (the
//! same rules `ParadoxFontSync` applies in the game, which reads through the `ResourceManager`).
//!
//! Used by tests, benchmarks and offline renders: point it at extracted packs (vanilla's own
//! assets included) and it defines every `assets/<ns>/font/**.json` font in an [`McText`].

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::McText;

/// What a load did.
#[derive(Clone, Debug, Default)]
pub struct LoadReport {
    /// Fonts defined.
    pub fonts: usize,
    /// Providers loaded.
    pub providers: usize,
    /// Files vanilla's codec would reject (whole file skipped).
    pub rejected_files: Vec<String>,
    /// Providers whose asset failed to load.
    pub failed_providers: Vec<String>,
    /// Fonts that reference a font no pack defines.
    pub unresolved: Vec<String>,
}

/// Packs, lowest priority first. Each root contains `assets/`.
pub struct PackSet {
    roots: Vec<PathBuf>,
}

impl PackSet {
    /// Packs from lowest to highest priority.
    pub fn new(roots: impl IntoIterator<Item = PathBuf>) -> Self {
        Self {
            roots: roots.into_iter().collect(),
        }
    }

    /// `ResourceManager.getResource`: the file from the highest pack that has it.
    pub fn read(&self, ns: &str, path: &str) -> Option<Vec<u8>> {
        for root in self.roots.iter().rev() {
            if let Ok(b) = std::fs::read(root.join("assets").join(ns).join(path)) {
                return Some(b);
            }
        }
        None
    }

    /// `listResourceStacks("font")`: font id to the JSON of every pack defining it, lowest first.
    pub fn font_stacks(&self) -> HashMap<String, Vec<Vec<u8>>> {
        let mut out: HashMap<String, Vec<Vec<u8>>> = HashMap::new();
        for root in &self.roots {
            let Ok(namespaces) = std::fs::read_dir(root.join("assets")) else {
                continue;
            };
            for ns in namespaces.flatten() {
                let ns_name = ns.file_name().to_string_lossy().to_string();
                let font_dir = ns.path().join("font");
                let mut files = Vec::new();
                walk(&font_dir, &mut files);
                for f in files {
                    let Ok(rel) = f.strip_prefix(&font_dir) else { continue };
                    let rel = rel.to_string_lossy().replace('\\', "/");
                    let Some(name) = rel.strip_suffix(".json") else { continue };
                    if let Ok(bytes) = std::fs::read(&f) {
                        out.entry(format!("{ns_name}:{name}")).or_default().push(bytes);
                    }
                }
            }
        }
        out
    }
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else {
                out.push(p);
            }
        }
    }
}

fn split_id(id: &str) -> (&str, &str) {
    id.split_once(':').unwrap_or(("minecraft", id))
}

fn valid_id(id: &str) -> bool {
    let (ns, path) = split_id(id);
    !ns.is_empty()
        && ns.bytes().all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-' | b'.'))
        && path.bytes().all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-' | b'.' | b'/'))
}

fn one_codepoint(s: &str) -> Option<u32> {
    let mut it = s.chars();
    let c = it.next()?;
    it.next().is_none().then_some(c as u32)
}

fn int(v: &Value) -> Option<i32> {
    v.as_f64().map(|f| f as i32)
}

/// The checks vanilla's provider codecs make.
fn valid(p: &Value) -> bool {
    if let Some(f) = p.get("filter") {
        let Some(map) = f.as_object() else { return false };
        if map.iter().any(|(k, v)| (k != "uniform" && k != "jp") || !v.is_boolean()) {
            return false;
        }
    }
    let id_ok = |field: &str| p.get(field).and_then(Value::as_str).is_some_and(valid_id);
    match p.get("type").and_then(Value::as_str) {
        Some("bitmap") => {
            let height = p.get("height").map_or(Some(8), int);
            let ascent = p.get("ascent").and_then(int);
            let (Some(height), Some(ascent)) = (height, ascent) else { return false };
            let Some(rows) = p.get("chars").and_then(Value::as_array) else { return false };
            if !id_ok("file") || ascent > height || rows.is_empty() {
                return false;
            }
            let mut width = None;
            for r in rows {
                let Some(s) = r.as_str() else { return false };
                let n = s.chars().count();
                if n == 0 || width.is_some_and(|w| w != n) {
                    return false;
                }
                width = Some(n);
            }
            true
        }
        Some("space") => p
            .get("advances")
            .and_then(Value::as_object)
            .is_some_and(|m| m.iter().all(|(k, v)| one_codepoint(k).is_some() && v.is_number())),
        Some("ttf") => id_ok("file"),
        Some("unihex") => {
            id_ok("hex_file")
                && p.get("size_overrides").is_none_or(|o| {
                    o.as_array().is_some_and(|list| {
                        list.iter().all(|r| {
                            r.get("from").and_then(Value::as_str).and_then(one_codepoint).is_some()
                                && r.get("to").and_then(Value::as_str).and_then(one_codepoint).is_some()
                                && r.get("left").and_then(int).is_some()
                                && r.get("right").and_then(int).is_some()
                        })
                    })
                })
        }
        Some("reference") => id_ok("id"),
        _ => false,
    }
}

struct Walk<'a> {
    mc: &'a mut McText,
    packs: &'a PackSet,
    stacks: HashMap<String, Vec<Vec<u8>>>,
    uniform: bool,
    jp: bool,
    done: HashMap<String, (u32, bool)>,
    in_progress: HashSet<String>,
    report: LoadReport,
}

impl Walk<'_> {
    fn matches(&self, p: &Value) -> bool {
        let Some(f) = p.get("filter") else { return true };
        let ok = |k: &str, cur: bool| f.get(k).and_then(Value::as_bool).is_none_or(|v| v == cur);
        ok("uniform", self.uniform) && ok("jp", self.jp)
    }

    fn define(&mut self, font: &str) -> bool {
        if let Some(&(_, ok)) = self.done.get(font) {
            return ok;
        }
        let Some(files) = self.stacks.get(font).cloned() else {
            return false;
        };
        if !self.in_progress.insert(font.to_owned()) {
            return false;
        }
        let mut parsed: Vec<Vec<Value>> = Vec::new();
        for bytes in files.iter().rev() {
            let root: Value = match serde_json::from_slice(bytes) {
                Ok(v) => v,
                Err(_) => {
                    self.report.rejected_files.push(font.to_owned());
                    continue;
                }
            };
            let Some(list) = root.get("providers").and_then(Value::as_array) else {
                self.report.rejected_files.push(font.to_owned());
                continue;
            };
            if list.iter().all(valid) {
                parsed.push(list.clone());
            } else {
                self.report.rejected_files.push(font.to_owned());
            }
        }
        let mut resolvable = true;
        for file in &parsed {
            for p in file {
                if p.get("type").and_then(Value::as_str) == Some("reference") && self.matches(p) {
                    let id = p["id"].as_str().unwrap_or_default();
                    let id = if id.contains(':') { id.to_owned() } else { format!("minecraft:{id}") };
                    if !self.define(&id) {
                        resolvable = false;
                    }
                }
            }
        }
        self.in_progress.remove(font);
        let id = self.mc.define_font(font);
        self.done.insert(font.to_owned(), (id, resolvable));
        self.report.fonts += 1;
        if !resolvable {
            self.report.unresolved.push(font.to_owned());
            return false;
        }
        for file in &parsed {
            for p in file {
                if self.matches(p) {
                    self.register(id, p);
                }
            }
        }
        true
    }

    fn register(&mut self, font: u32, p: &Value) {
        let ty = p.get("type").and_then(Value::as_str).unwrap_or_default();
        let ok = match ty {
            "space" => {
                let entries: Vec<(u32, f32)> = p["advances"]
                    .as_object()
                    .map(|m| {
                        m.iter()
                            .filter_map(|(k, v)| Some((one_codepoint(k)?, v.as_f64()? as f32)))
                            .collect()
                    })
                    .unwrap_or_default();
                self.mc.add_space(font, &entries);
                true
            }
            "bitmap" => {
                let (ns, path) = split_id(p["file"].as_str().unwrap_or_default());
                match self.packs.read(ns, &format!("textures/{path}")) {
                    Some(png) => {
                        let rows: Vec<&str> = p["chars"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
                        let cols = rows[0].chars().count();
                        let grid: Vec<u32> = rows.iter().flat_map(|r| r.chars().map(|c| c as u32)).collect();
                        let height = p.get("height").and_then(int).unwrap_or(8);
                        let ascent = p.get("ascent").and_then(int).unwrap_or(7);
                        self.mc.add_bitmap(font, &png, &grid, cols, height, ascent).is_ok()
                    }
                    None => false,
                }
            }
            "ttf" => {
                let (ns, path) = split_id(p["file"].as_str().unwrap_or_default());
                match self.packs.read(ns, &format!("font/{path}")) {
                    Some(ttf) => {
                        let skip: Vec<u32> = match p.get("skip") {
                            Some(Value::String(s)) => s.chars().map(|c| c as u32).collect(),
                            Some(Value::Array(a)) => a
                                .iter()
                                .filter_map(Value::as_str)
                                .flat_map(|s| s.chars().map(|c| c as u32))
                                .collect(),
                            _ => Vec::new(),
                        };
                        self.mc.add_ttf(font, &ttf, &skip).is_ok()
                    }
                    None => false,
                }
            }
            "unihex" => {
                let (ns, path) = split_id(p["hex_file"].as_str().unwrap_or_default());
                match self.packs.read(ns, path) {
                    Some(raw) => {
                        let hex = if raw.starts_with(b"PK") { zip_hex(&raw) } else { raw };
                        let overrides: Vec<[i32; 4]> = p
                            .get("size_overrides")
                            .and_then(Value::as_array)
                            .map(|list| {
                                list.iter()
                                    .filter_map(|r| {
                                        Some([
                                            one_codepoint(r["from"].as_str()?)? as i32,
                                            one_codepoint(r["to"].as_str()?)? as i32,
                                            int(&r["left"])?,
                                            int(&r["right"])?,
                                        ])
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();
                        self.mc.add_unihex(font, &hex, &overrides);
                        true
                    }
                    None => false,
                }
            }
            "reference" => {
                let id = p["id"].as_str().unwrap_or_default();
                let id = if id.contains(':') { id.to_owned() } else { format!("minecraft:{id}") };
                if let Some(&(other, true)) = self.done.get(&id) {
                    self.mc.append_font(font, other);
                }
                return;
            }
            _ => false,
        };
        if ok {
            self.report.providers += 1;
        } else {
            self.report.failed_providers.push(format!("{ty} in font {font}"));
        }
    }
}

/// Every `.hex` entry of a zip, concatenated (what `UnihexProvider.Definition.load` reads).
pub fn zip_hex(zip: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut o = 0usize;
    let u16_at = |o: usize| u16::from_le_bytes([zip[o], zip[o + 1]]) as usize;
    let u32_at = |o: usize| u32::from_le_bytes([zip[o], zip[o + 1], zip[o + 2], zip[o + 3]]) as usize;
    while o + 30 <= zip.len() && zip[o..o + 4] == [0x50, 0x4B, 0x03, 0x04] {
        let flags = u16_at(o + 6);
        let method = u16_at(o + 8);
        let mut csize = u32_at(o + 18);
        let name_len = u16_at(o + 26);
        let extra_len = u16_at(o + 28);
        let name = String::from_utf8_lossy(&zip[o + 30..o + 30 + name_len]).to_string();
        let data_at = o + 30 + name_len + extra_len;
        if flags & 8 != 0 && csize == 0 {
            // Size in a data descriptor: find it through the central directory instead.
            csize = central_size(zip, &name).unwrap_or(0);
        }
        let end = (data_at + csize).min(zip.len());
        if name.ends_with(".hex") {
            let data = &zip[data_at..end];
            match method {
                0 => out.extend_from_slice(data),
                8 => {
                    if let Ok(v) = miniz_oxide::inflate::decompress_to_vec(data) {
                        out.extend_from_slice(&v);
                    }
                }
                _ => {}
            }
            out.push(b'\n');
        }
        o = end + if flags & 8 != 0 { 16 } else { 0 };
    }
    out
}

fn central_size(zip: &[u8], name: &str) -> Option<usize> {
    let mut o = zip.windows(4).rposition(|w| w == [0x50, 0x4B, 0x05, 0x06])?;
    let entries = u16::from_le_bytes([zip[o + 10], zip[o + 11]]) as usize;
    o = u32::from_le_bytes([zip[o + 16], zip[o + 17], zip[o + 18], zip[o + 19]]) as usize;
    for _ in 0..entries {
        let csize = u32::from_le_bytes([zip[o + 20], zip[o + 21], zip[o + 22], zip[o + 23]]) as usize;
        let n = u16::from_le_bytes([zip[o + 28], zip[o + 29]]) as usize;
        let e = u16::from_le_bytes([zip[o + 30], zip[o + 31]]) as usize;
        let c = u16::from_le_bytes([zip[o + 32], zip[o + 33]]) as usize;
        if &zip[o + 46..o + 46 + n] == name.as_bytes() {
            return Some(csize);
        }
        o += 46 + n + e + c;
    }
    None
}

impl McText {
    /// Defines every font of `packs` (after [`McText::begin_reload`]) with the given font options
    /// (`uniform` = Force Unicode Font, `jp` = Japanese Glyph Variants).
    pub fn load_packs(&mut self, packs: &PackSet, uniform: bool, jp: bool) -> LoadReport {
        self.begin_reload();
        let stacks = packs.font_stacks();
        let mut names: Vec<String> = stacks.keys().cloned().collect();
        names.sort();
        let mut w = Walk {
            mc: self,
            packs,
            stacks,
            uniform,
            jp,
            done: HashMap::new(),
            in_progress: HashSet::new(),
            report: LoadReport::default(),
        };
        for n in names {
            w.define(&n);
        }
        let report = w.report;
        self.end_reload();
        report
    }
}
