//! Builds from links. The PoB build-hosting sites are mirrored from Path of Building's own list
//! (vendor/pob/src/Modules/BuildSiteTools.lua): Maxroll, pob.codes, pobb.in, poe.ninja, poe2db, Pastebin, Rentry.
//! Plus: links to in-game planner `.build` files (Mobalytics and others offer them), and any other page — a build
//! guide, a Reddit or forum post — scanned for one of those links, a `.build` link or a PoB code pasted inline.
use anyhow::{bail, Result};
use regex::Regex;
use std::sync::LazyLock;

use crate::assistant::decode_pob;
use crate::buildfile::is_build_file;

struct Site {
    label: &'static str,
    re: &'static str,
    raw: &'static str,
}
const SITES: &[Site] = &[
    Site { label: "Maxroll", re: r"(?i)maxroll\.gg/poe2/pob/([\w-]+)", raw: "https://maxroll.gg/poe2/api/pob/{}" },
    Site { label: "pob.codes", re: r"(?i)pob\.codes/b/([\w-]+)", raw: "https://api.pob.codes/{}/raw" },
    Site { label: "pobb.in", re: r"(?i)pobb\.in/(?:pob/)?([\w-]+)", raw: "https://pobb.in/pob/{}" },
    Site { label: "poe.ninja", re: r"(?i)poe2?\.ninja/(?:poe2/)?pob/(?:raw/)?([\w-]+)", raw: "https://poe.ninja/poe2/pob/raw/{}" },
    Site { label: "poe2db", re: r"(?i)poe2db\.tw/pob/([\w-]+)", raw: "https://poe2db.tw/pob/{}/raw" },
    Site { label: "Pastebin", re: r"(?i)pastebinp?\.com/(?:raw/)?(\w+)", raw: "https://pastebin.com/raw/{}" },
    Site { label: "Rentry", re: r"(?i)rentry\.(?:co|org)/(?:paste/)?(\w+)", raw: "https://rentry.co/paste/{}/raw" },
];
static SITE_RES: LazyLock<Vec<Regex>> = LazyLock::new(|| SITES.iter().map(|s| Regex::new(s.re).unwrap()).collect());

/// What a link gave us: the build text (PoB code / XML / .build contents) and where it came from.
#[derive(Debug, Clone)]
pub struct Fetched {
    pub text: String,
    pub label: String,
}

pub fn is_link(s: &str) -> bool {
    let t = s.trim();
    (t.starts_with("http://") || t.starts_with("https://")) && !t.contains('\n') && !t.contains(' ')
}

/// Names of the sites we know, for messages.
pub fn site_names() -> String {
    let mut v: Vec<&str> = SITES.iter().map(|s| s.label).collect();
    v.dedup();
    v.join(", ")
}

fn get(url: &str) -> Result<String> {
    match ureq::get(url).set("User-Agent", "poe2-assistant/3.0").timeout(std::time::Duration::from_secs(20)).call() {
        Ok(r) => {
            let mut s = String::new();
            std::io::Read::read_to_string(&mut std::io::Read::take(r.into_reader(), 6 << 20), &mut s)?;
            Ok(s)
        }
        Err(ureq::Error::Status(404, _)) => bail!("That build link doesn't exist (404)."),
        Err(ureq::Error::Status(401 | 403 | 429 | 503, _)) => {
            let host = url.split('/').nth(2).unwrap_or("that site").trim_start_matches("www.");
            bail!("{host} doesn't let apps read its pages. On the page, use its \"Copy PoB\" button and paste the code here, or download its .build file and load it.")
        }
        Err(ureq::Error::Status(c, _)) => bail!("The site answered {c}."),
        Err(e) => bail!("Couldn't reach the site: {e}"),
    }
}

/// A PoB code that really decodes to a build.
fn valid_code(t: &str) -> bool {
    t.len() >= 100 && !t.trim_start().starts_with('<') && decode_pob(t).map_or(false, |x| x.contains("<PathOfBuilding"))
}

/// The build inside a response or page: the whole body if it is one, else the first embedded PoB code / XML.
pub fn extract_build(body: &str) -> Option<String> {
    let t = body.trim();
    if is_build_file(t) || (t.starts_with("<PathOfBuilding") || t.starts_with("<?xml") && t.contains("<PathOfBuilding")) || valid_code(t) {
        return Some(t.to_string());
    }
    // JSON wrappers ({"code": "..."}) and HTML pages: try every long base64-ish token
    static TOKEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[A-Za-z0-9_\-+/=]{100,}").unwrap());
    let mut tried = 0;
    for m in TOKEN.find_iter(body) {
        tried += 1;
        if tried > 400 {
            break;
        }
        let tok = m.as_str().replace("\\/", "/");
        if valid_code(&tok) {
            return Some(tok);
        }
    }
    // escaped PoB XML inside a page
    // (PoE2 builds use <PathOfBuilding2>)
    static XML: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<PathOfBuilding2?>.*</PathOfBuilding2?>").unwrap());
    if let Some(m) = XML.find(body) {
        return Some(m.as_str().to_string());
    }
    None
}

/// Fetch a build from a link (see the module docs for what's understood).
pub fn fetch(url: &str) -> Result<Fetched> {
    fetch_depth(url.trim(), 0)
}

fn fetch_depth(url: &str, depth: u8) -> Result<Fetched> {
    for (s, re) in SITES.iter().zip(SITE_RES.iter()) {
        if let Some(c) = re.captures(url) {
            let body = get(&s.raw.replace("{}", &c[1]))?;
            return match extract_build(&body) {
                Some(text) => Ok(Fetched { text, label: format!("Build from {}", s.label) }),
                None => bail!("{} didn't return a Path of Building build for that link.", s.label),
            };
        }
    }
    let body = get(url)?;
    let host = url.split('/').nth(2).unwrap_or("the page").trim_start_matches("www.").to_string();
    // the link itself is a build (a .build file, raw PoB code or XML)
    if let Some(text) = extract_build(&body).filter(|t| is_build_file(t) || !body.trim_start().starts_with('<') || body.trim_start().starts_with("<PathOfBuilding") || body.trim_start().starts_with("<?xml")) {
        return Ok(Fetched { text, label: format!("Build from {host}") });
    }
    if depth == 0 {
        // a page that links to a build site
        for re in SITE_RES.iter() {
            if let Some(m) = re.find(&body) {
                if let Ok(f) = fetch_depth(&format!("https://{}", m.as_str()), 1) {
                    return Ok(Fetched { label: format!("{} (via {host})", f.label), ..f });
                }
            }
        }
        // a page that links to an in-game planner file
        static BUILD_LINK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"https?://[^"'\s<>]+?\.build(?:\?[^"'\s<>]*)?"#).unwrap());
        for m in BUILD_LINK.find_iter(&body).take(5) {
            if let Ok(text) = get(&m.as_str().replace("&amp;", "&")) {
                if is_build_file(&text) {
                    return Ok(Fetched { text, label: format!("Build planner file from {host}") });
                }
            }
        }
    }
    // a PoB code pasted inside the page (guides, posts)
    if let Some(text) = extract_build(&body) {
        return Ok(Fetched { text, label: format!("Build from {host}") });
    }
    bail!("No build found at that link. Links from {} work, as do pages that link to them, .build files and pages with a PoB code in them.", site_names())
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine as _;
    use std::io::Write;
    fn code(xml: &str) -> String {
        let mut e = flate2::write::ZlibEncoder::new(vec![], flate2::Compression::default());
        e.write_all(xml.as_bytes()).unwrap();
        base64::engine::general_purpose::URL_SAFE.encode(e.finish().unwrap())
    }
    #[test]
    fn finds_builds_in_bodies() {
        let xml = format!("<PathOfBuilding2><Build level=\"90\" className=\"Ranger\"/>{}</PathOfBuilding2>", "<Item>x</Item>".repeat(20));
        let c = code(&xml);
        assert_eq!(extract_build(&c).as_deref(), Some(c.as_str()));
        let json = format!("{{\"id\":\"abc\",\"code\":\"{c}\"}}");
        assert_eq!(extract_build(&json).as_deref(), Some(c.as_str()));
        let page = format!("<html><body><p>My build:</p><pre>{c}</pre><img src=\"data:image/png;base64,{}\"></body></html>", "QUJD".repeat(60));
        assert_eq!(extract_build(&page).as_deref(), Some(c.as_str()));
        assert!(extract_build("<html>nothing here</html>").is_none());
        let embedded = format!("<html><script>var b = 1;</script>{xml}<footer/></html>");
        assert_eq!(extract_build(&embedded).as_deref(), Some(xml.as_str()));
    }
    #[test]
    fn recognises_site_links() {
        let hit = |u: &str| SITE_RES.iter().position(|r| r.is_match(u)).map(|i| SITES[i].label);
        assert_eq!(hit("https://maxroll.gg/poe2/pob/abc123"), Some("Maxroll"));
        assert_eq!(hit("https://pobb.in/XyZ-1"), Some("pobb.in"));
        assert_eq!(hit("https://poe.ninja/poe2/pob/1a2b"), Some("poe.ninja"));
        assert_eq!(hit("https://pob.codes/b/k9"), Some("pob.codes"));
        assert_eq!(hit("https://poe2db.tw/pob/q1"), Some("poe2db"));
        assert_eq!(hit("https://pastebin.com/AbCd12"), Some("Pastebin"));
        assert_eq!(hit("https://mobalytics.gg/poe-2/builds/x"), None);
    }

    /// Live check (network): POE2_BUILD_URLS="url1 url2" cargo test live_links -- --ignored --nocapture
    #[test]
    #[ignore]
    fn live_links() {
        for u in std::env::var("POE2_BUILD_URLS").unwrap_or_default().split_whitespace() {
            match fetch(u) {
                Ok(f) => {
                    let xml = if is_build_file(&f.text) { "(.build file)".to_string() } else { decode_pob(&f.text).map(|x| x.chars().skip_while(|c| *c != '<').take(160).collect()).unwrap_or_else(|e| format!("{e}")) };
                    println!("OK   {u}\n     {} — {} chars — {}", f.label, f.text.len(), xml.replace('\n', " "));
                }
                Err(e) => println!("FAIL {u}\n     {e:#}"),
            }
        }
    }
}
