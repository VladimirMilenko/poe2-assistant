//! Game art, cached as PNGs under `.cache/art`:
//!  - item and skill-gem pictures from the official PoE image CDN (links come with your synced character);
//!  - passive-tree node icons decoded from Path of Building's texture sheets (zstd-compressed BC1 DDS arrays).
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use anyhow::{bail, Result};

use crate::{config, paths};

fn dir(kind: &str) -> PathBuf {
    let d = paths::state_dir().join("art").join(kind);
    let _ = std::fs::create_dir_all(&d);
    d
}

fn hash(s: &str) -> String {
    use sha1::Digest;
    hex::encode(&sha1::Sha1::digest(s.as_bytes())[..10])
}

// ───────── items & gems (CDN) ─────────

/// Name (lower case) → picture URL, from the synced character: worn items by name/type/base, skills by gem name, supports.
pub fn character_index() -> HashMap<String, String> {
    let mut m = HashMap::new();
    let Some(v) = config::stored_character().and_then(|c| serde_json::from_str::<serde_json::Value>(&c.json).ok()) else { return m };
    let ch = if v.get("character").is_some() { &v["character"] } else { &v };
    let mut put = |k: Option<&str>, url: Option<&str>| {
        if let (Some(k), Some(u)) = (k.filter(|k| !k.is_empty()), url.filter(|u| u.starts_with("https://"))) {
            m.entry(k.to_lowercase()).or_insert_with(|| u.to_string());
        }
    };
    for it in ch["equipment"].as_array().into_iter().flatten() {
        let icon = it["icon"].as_str();
        put(it["name"].as_str(), icon);
        put(it["typeLine"].as_str(), icon);
        put(it["baseType"].as_str(), icon);
        if let Some(slot) = it["inventoryId"].as_str() {
            put(Some(&format!("slot:{slot}")), icon);
        }
    }
    for sk in ch["skills"].as_array().into_iter().flatten() {
        // the skill's own art (gemSkill) reads better than the generic gem stone
        put(sk["typeLine"].as_str(), sk["gemSkill"].as_str().or(sk["icon"].as_str()));
        for s in sk["socketedItems"].as_array().into_iter().flatten() {
            put(s["typeLine"].as_str(), s["gemSkill"].as_str().or(s["icon"].as_str()));
        }
    }
    m
}

fn url_file(url: &str) -> PathBuf {
    dir("cdn").join(format!("{}.png", hash(url)))
}

/// Cached picture for a CDN url, if it's already on disk.
pub fn cached(url: &str) -> Option<PathBuf> {
    let p = url_file(url);
    p.is_file().then_some(p)
}

/// Download every url not cached yet (blocking; run it in the background). Returns how many were fetched.
pub fn prefetch(urls: Vec<String>) -> usize {
    static TRIED: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    let tried = TRIED.get_or_init(Default::default);
    let mut n = 0;
    for u in urls {
        if cached(&u).is_some() || !tried.lock().unwrap().insert(u.clone()) {
            continue;
        }
        let ok = (|| -> Result<()> {
            let r = ureq::get(&u).set("User-Agent", "poe2-assistant/3.0").timeout(std::time::Duration::from_secs(15)).call()?;
            let mut b = vec![];
            std::io::Read::read_to_end(&mut r.into_reader().take(4 << 20), &mut b)?;
            // (kept under the same name either way: what a picture is, is read from its first bytes)
            if b.len() < 12 || (&b[1..4] != b"PNG" && &b[8..12] != b"WEBP") {
                bail!("not a picture");
            }
            let tmp = url_file(&u).with_extension("part");
            std::fs::write(&tmp, &b)?;
            std::fs::rename(&tmp, url_file(&u))?;
            Ok(())
        })();
        match ok {
            Ok(()) => n += 1,
            Err(e) => crate::logfile::log(format!("art download failed: {e:#}")),
        }
    }
    n
}
use std::io::Read as _;

// ───────── passive tree icons (PoB texture sheets) ─────────

struct Sheet {
    file: PathBuf,
    /// icon path → 1-based layer
    layers: HashMap<String, usize>,
}
struct TreeArt {
    sheets: Vec<Sheet>,
    decoded: Mutex<HashMap<usize, (u32, Vec<u8>, usize)>>, // sheet idx → (side, raw BC1 layers, layer size)
}

fn tree_art() -> Option<&'static TreeArt> {
    static T: OnceLock<Option<TreeArt>> = OnceLock::new();
    T.get_or_init(|| {
        let root = paths::pob_src().join("TreeData");
        // newest tree version folder
        let mut vers: Vec<PathBuf> = std::fs::read_dir(&root).ok()?.flatten().map(|e| e.path()).filter(|p| p.join("tree.lua").is_file()).collect();
        vers.sort();
        let ver = vers.pop()?;
        let lua = std::fs::read_to_string(ver.join("tree.lua")).ok()?;
        let sheet_re = regex::Regex::new(r#"\["(skills_(\d+)_\d+_BC1\.dds\.zst)"\]=\{"#).unwrap();
        let entry_re = regex::Regex::new(r#"^\s*\["([^"]+)"\]=(\d+),?\s*$"#).unwrap();
        let mut sheets = vec![];
        for m in sheet_re.captures_iter(&lua) {
            let side: u32 = m[2].parse().unwrap_or(0);
            if side != 64 && side != 128 {
                continue;
            }
            let file = ver.join(&m[1]);
            if !file.is_file() {
                continue;
            }
            let start = m.get(0).unwrap().end();
            let mut layers = HashMap::new();
            for line in lua[start..].lines().skip(1) {
                match entry_re.captures(line) {
                    Some(c) => {
                        layers.insert(c[1].to_string(), c[2].parse().unwrap_or(0));
                    }
                    None => break,
                }
            }
            sheets.push(Sheet { file, layers });
        }
        (!sheets.is_empty()).then(|| TreeArt { sheets, decoded: Default::default() })
    })
    .as_ref()
}

/// Decompress a sheet: (side, BC1 data of all layers, bytes per layer incl. mipmaps).
fn load_sheet(file: &PathBuf) -> Result<(u32, Vec<u8>, usize)> {
    let z = std::fs::read(file)?;
    let mut d = vec![];
    ruzstd::decoding::StreamingDecoder::new(&z[..]).map_err(|e| anyhow::anyhow!("{e}"))?.read_to_end(&mut d)?;
    if d.len() < 148 || &d[0..4] != b"DDS " {
        bail!("not a DDS");
    }
    let u32at = |o: usize| u32::from_le_bytes(d[o..o + 4].try_into().unwrap());
    let (h, w, mips) = (u32at(12), u32at(16), u32at(28).max(1));
    let four = &d[84..88];
    let (header, layers) = if four == b"DX10" { (148, u32at(128 + 12).max(1) as usize) } else { (128, 1) };
    let mut layer = 0usize;
    let (mut mw, mut mh) = (w, h);
    for _ in 0..mips {
        layer += (mw.div_ceil(4).max(1) * mh.div_ceil(4).max(1) * 8) as usize;
        mw = (mw / 2).max(1);
        mh = (mh / 2).max(1);
    }
    let data = d[header..].to_vec();
    if data.len() < layer * layers {
        bail!("DDS shorter than expected");
    }
    Ok((w, data, layer))
}

/// PNG for a passive node icon ("Art/2DArt/SkillIcons/passives/....dds"), decoded on first use.
pub fn passive_icon(icon: &str) -> Option<PathBuf> {
    if icon.is_empty() {
        return None;
    }
    let out = dir("passive").join(format!("{}.png", hash(icon)));
    if out.is_file() {
        return Some(out);
    }
    let t = tree_art()?;
    // prefer the big sheet
    let mut best: Option<(usize, usize)> = None;
    for (i, s) in t.sheets.iter().enumerate() {
        if let Some(&l) = s.layers.get(icon) {
            let side = s.file.file_name()?.to_string_lossy().split('_').nth(1)?.parse::<u32>().ok()?;
            if best.map_or(true, |(bi, _)| side > t.sheets[bi].file.file_name().unwrap().to_string_lossy().split('_').nth(1).unwrap().parse::<u32>().unwrap_or(0)) {
                best = Some((i, l));
            }
        }
    }
    let (si, layer) = best?;
    let mut cache = t.decoded.lock().unwrap();
    if !cache.contains_key(&si) {
        match load_sheet(&t.sheets[si].file) {
            Ok(v) => {
                cache.insert(si, v);
            }
            Err(e) => {
                crate::logfile::log(format!("passive art: {e:#}"));
                return None;
            }
        }
    }
    let (side, data, lsize) = cache.get(&si)?;
    let idx = layer.checked_sub(1)?; // tree.lua layers are 1-based
    let raw = data.get(idx * lsize..idx * lsize + (side.div_ceil(4) * side.div_ceil(4) * 8) as usize)?;
    let mut px = vec![0u32; (side * side) as usize];
    texture2ddecoder::decode_bc1(raw, *side as usize, *side as usize, &mut px).ok()?;
    // decoder gives 0xAARRGGBB as u32 (BGRA in memory) → RGBA
    let mut rgba = Vec::with_capacity(px.len() * 4);
    for p in px {
        rgba.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, p as u8, (p >> 24) as u8]);
    }
    let img = image::RgbaImage::from_raw(*side, *side, rgba)?;
    // 64 px is plenty for the UI
    let img = if *side > 64 { image::imageops::resize(&img, 64, 64, image::imageops::FilterType::Triangle) } else { img };
    img.save(&out).ok()?;
    Some(out)
}

#[cfg(test)]
mod tests {
    #[test]
    fn decodes_a_passive_icon() {
        if !crate::paths::pob_installed() {
            return;
        }
        std::env::set_var("POE2_STATE_DIR", std::env::temp_dir().join("poe2-art-test"));
        let p = super::passive_icon("Art/2DArt/SkillIcons/passives/2handeddamage.dds").expect("icon");
        let img = image::open(p).unwrap().to_rgba8();
        assert_eq!(img.width(), 64);
        // not blank
        assert!(img.pixels().filter(|p| p[3] > 0 && (p[0] as u32 + p[1] as u32 + p[2] as u32) > 60).count() > 300);
    }
}

/// A PNG as a GPUI image (BGRA), for painting on canvases.
pub fn render_image(p: &std::path::Path) -> Option<std::sync::Arc<gpui_kit::RenderImage>> {
    let mut img = image::open(p).ok()?.to_rgba8();
    for px in img.pixels_mut() {
        px.0.swap(0, 2);
    }
    Some(std::sync::Arc::new(gpui_kit::RenderImage::new(smallvec_one(image::Frame::new(img)))))
}
fn smallvec_one(f: image::Frame) -> Vec<image::Frame> {
    vec![f]
}
