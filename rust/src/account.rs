//! PoE account access the same way Path of Building does it (Classes/PoEAPI.lua + LaunchServer.lua):
//! OAuth 2 authorization-code flow with PKCE, client "pob", redirect to http://localhost:49082-49084,
//! then api.pathofexile.com/character/poe2[/<name>]. Personal use; tokens stay in config.local.json.
use anyhow::{anyhow, bail, Result};
use base64::Engine as _;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::Digest;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::config;

const CLIENT_ID: &str = "pob";
const SCOPES: [&str; 4] = ["account:profile", "account:leagues", "account:characters", "account:trade"];
const AUTH_URL: &str = "https://www.pathofexile.com/oauth/authorize";
const TOKEN_URL: &str = "https://www.pathofexile.com/oauth/token";
const API: &str = "https://api.pathofexile.com";
const PORTS: [u16; 3] = [49082, 49083, 49084];

fn b64url(b: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b)
}
pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PoeSettings {
    #[serde(default)]
    pub access_token: Option<String>,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub expiry: Option<i64>,
    #[serde(default)]
    pub character: Option<String>,
    #[serde(default)]
    pub auto_sync: bool,
    #[serde(default)]
    pub interval_min: Option<u32>,
    #[serde(default)]
    pub last_sync: Option<i64>,
    #[serde(default)]
    pub last_error: Option<String>,
    #[serde(default)]
    pub log_path: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct CharEntry {
    pub name: String,
    #[serde(default)]
    pub class: String,
    #[serde(default)]
    pub level: u32,
    #[serde(default)]
    pub league: String,
    #[serde(default)]
    pub current: bool,
}

pub struct PoeAccount {
    user_agent: String,
    login_pending: Arc<Mutex<Option<String>>>, // state of the login in progress
    blocked: Mutex<HashMap<&'static str, i64>>,
}

impl PoeAccount {
    pub fn new(user_agent: String) -> Self {
        PoeAccount { user_agent, login_pending: Arc::new(Mutex::new(None)), blocked: Mutex::new(HashMap::new()) }
    }
    pub fn poe(&self) -> PoeSettings {
        config::read().get("poe").cloned().and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default()
    }
    pub fn set_poe(&self, patch: Value) -> PoeSettings {
        let mut c = config::read();
        let mut cur = c.get("poe").cloned().unwrap_or(json!({}));
        if let (Some(o), Some(p)) = (cur.as_object_mut(), patch.as_object()) {
            for (k, v) in p {
                o.insert(k.clone(), v.clone());
            }
        }
        c.insert("poe".into(), cur);
        config::write(&c);
        self.poe()
    }
    pub fn connected(&self) -> bool {
        self.poe().refresh_token.is_some()
    }
    pub fn login_pending(&self) -> bool {
        self.login_pending.lock().unwrap().is_some()
    }
    pub fn blocked_until(&self) -> Option<i64> {
        let m = self.blocked.lock().unwrap().values().copied().max().unwrap_or(0);
        (m > now_ms()).then_some(m)
    }

    /// Starts the login: returns the URL to open; tokens arrive in the background when the browser redirects back.
    pub fn begin_login(&self, on_done: impl Fn(Result<()>) + Send + 'static) -> Result<String> {
        let mut verifier = [0u8; 32];
        rand::thread_rng().fill_bytes(&mut verifier);
        let verifier = b64url(&verifier);
        let challenge = b64url(&sha2::Sha256::digest(verifier.as_bytes()));
        let mut st = [0u8; 8];
        rand::thread_rng().fill_bytes(&mut st);
        let state = hex::encode(st);
        let mut server = None;
        for p in PORTS {
            if let Ok(s) = tiny_http::Server::http(("127.0.0.1", p)) {
                server = Some((s, p));
                break;
            }
        }
        let Some((server, port)) = server else { bail!("Another program is signing in right now (Path of Building?). Close it and try again.") };
        // Same as PoB: LaunchServer.lua appends the redirect for the port it managed to bind.
        let url = format!(
            "{AUTH_URL}?client_id={CLIENT_ID}&response_type=code&scope={}&state={state}&code_challenge={challenge}&code_challenge_method=S256&redirect_uri=http://localhost:{port}",
            SCOPES.join("%20")
        );
        *self.login_pending.lock().unwrap() = Some(state.clone());
        let pending = self.login_pending.clone();
        let ua = self.user_agent.clone();
        std::thread::spawn(move || {
            let deadline = std::time::Instant::now() + Duration::from_secs(300);
            let result = loop {
                if std::time::Instant::now() > deadline {
                    break None;
                }
                if pending.lock().unwrap().as_deref() != Some(&state) {
                    return; // superseded by another login
                }
                let Ok(Some(req)) = server.recv_timeout(Duration::from_millis(500)) else { continue };
                let u = url_params(req.url());
                let code = u.get("code").cloned();
                let ok = code.is_some() && u.get("state") == Some(&state);
                let page = format!(
                    "<!doctype html><meta charset=\"utf-8\"><title>PoE2 Assistant</title><body style=\"font:16px system-ui;background:#0f0d0b;color:#e6ddd0;display:grid;place-items:center;height:100vh;margin:0\"><div>{}</div></body>",
                    if ok { "✔ Account connected. You can close this tab and return to the assistant." } else { "✖ Login failed or was cancelled. Try again from the assistant." }
                );
                let _ = req.respond(tiny_http::Response::from_string(page).with_header("Content-Type: text/html; charset=utf-8".parse::<tiny_http::Header>().unwrap()));
                if code.is_none() {
                    continue;
                }
                break Some((code.unwrap(), ok));
            };
            *pending.lock().unwrap() = None;
            let res = match result {
                None => Err(anyhow!("The sign-in took too long. Try again.")),
                Some((_, false)) => Err(anyhow!("The sign-in didn't match. Try again.")),
                Some((code, true)) => {
                    let redirect = format!("http://localhost:{port}");
                    let scope = SCOPES.join(" ");
                    token_request(
                        &ua,
                        &[
                            ("client_id", CLIENT_ID),
                            ("grant_type", "authorization_code"),
                            ("code", &code),
                            ("redirect_uri", &redirect),
                            ("scope", &scope),
                            ("code_verifier", &verifier),
                        ],
                    )
                    .map(|tok| {
                        let acc = PoeAccount::new(ua.clone());
                        acc.set_poe(json!({
                            "accessToken": tok["access_token"], "refreshToken": tok["refresh_token"],
                            "expiry": now_ms() + tok["expires_in"].as_i64().unwrap_or(3600) * 1000, "lastError": null
                        }));
                    })
                }
            };
            if let Err(e) = &res {
                PoeAccount::new(ua.clone()).set_poe(json!({ "lastError": format!("Login failed: {e}") }));
            }
            on_done(res);
        });
        Ok(url)
    }

    pub fn logout(&self) {
        self.set_poe(json!({ "accessToken": null, "refreshToken": null, "expiry": 0, "character": null, "autoSync": false }));
    }

    fn token(&self) -> Result<String> {
        let p = self.poe();
        let Some(refresh) = p.refresh_token.clone() else { bail!("Your Path of Exile account isn't connected.") };
        if let (Some(at), Some(exp)) = (&p.access_token, p.expiry) {
            if exp > now_ms() + 60_000 {
                return Ok(at.clone());
            }
        }
        let tok = token_request(&self.user_agent, &[("client_id", CLIENT_ID), ("grant_type", "refresh_token"), ("refresh_token", &refresh)])?;
        let access = tok["access_token"].as_str().ok_or_else(|| anyhow!("no access token"))?.to_string();
        self.set_poe(json!({
            "accessToken": access, "refreshToken": tok["refresh_token"].as_str().unwrap_or(&refresh),
            "expiry": now_ms() + tok["expires_in"].as_i64().unwrap_or(3600) * 1000
        }));
        Ok(access)
    }

    // GGG rate limits are per policy (PoB: "character-list-request-limit-poe2" vs "character-request-limit-poe2").
    fn policy_of(endpoint: &str) -> &'static str {
        if endpoint.len() > "/character/poe2/".len() && endpoint.starts_with("/character/poe2/") {
            "character"
        } else {
            "list"
        }
    }
    fn read_limits(&self, policy: &'static str, r: &ureq::Response) {
        // X-Rate-Limit-Rules: "Ip,Account"; X-Rate-Limit-Account: "hits:period:restrict,..."; ...-State: "hits:period:active,..."
        let mut until = 0i64;
        let parse = |h: Option<&str>| -> Vec<Vec<f64>> {
            h.unwrap_or("").split(',').filter(|x| !x.is_empty()).map(|x| x.split(':').map(|n| n.trim().parse().unwrap_or(0.0)).collect()).collect()
        };
        for rule in r.header("x-rate-limit-rules").unwrap_or("").split(',').map(|x| x.trim()).filter(|x| !x.is_empty()) {
            let rl = rule.to_lowercase();
            let limits = parse(r.header(&format!("x-rate-limit-{rl}")));
            let states = parse(r.header(&format!("x-rate-limit-{rl}-state")));
            for (i, s) in states.iter().enumerate() {
                let (hits, period, active) = (s.first().copied().unwrap_or(0.0), s.get(1).copied().unwrap_or(0.0), s.get(2).copied().unwrap_or(0.0));
                if active > 0.0 {
                    until = until.max(now_ms() + (active * 1000.0) as i64);
                } else if limits.get(i).map_or(false, |l| hits >= l.first().copied().unwrap_or(f64::MAX)) {
                    until = until.max(now_ms() + (period * 1000.0) as i64);
                }
            }
        }
        self.blocked.lock().unwrap().insert(policy, until);
    }

    fn get(&self, endpoint: &str, retried: bool) -> Result<Value> {
        let policy = Self::policy_of(endpoint);
        let wait = self.blocked.lock().unwrap().get(policy).copied().unwrap_or(0) - now_ms();
        if wait > 30_000 {
            bail!("The game's website asks for a pause. Try again in {} seconds.", (wait + 999) / 1000);
        }
        if wait > 0 {
            std::thread::sleep(Duration::from_millis(wait as u64 + 250)); // short waits: just wait them out
        }
        let res = ureq::get(&format!("{API}{endpoint}")).set("Authorization", &format!("Bearer {}", self.token()?)).set("User-Agent", &self.user_agent).call();
        match res {
            Ok(r) => {
                self.read_limits(policy, &r);
                Ok(r.into_json()?)
            }
            Err(ureq::Error::Status(401, _)) if !retried => {
                self.set_poe(json!({ "expiry": 0 }));
                self.get(endpoint, true)
            }
            Err(ureq::Error::Status(429, r)) => {
                self.read_limits(policy, &r);
                let wait: i64 = r.header("retry-after").and_then(|x| x.parse().ok()).unwrap_or(60);
                let mut b = self.blocked.lock().unwrap();
                let cur = b.get(policy).copied().unwrap_or(0);
                b.insert(policy, cur.max(now_ms() + wait * 1000));
                bail!("The game's website asks for a pause. Try again in {wait} seconds.")
            }
            Err(ureq::Error::Status(code, r)) => {
                let t = r.into_string().unwrap_or_default();
                bail!("PoE API {code}: {}", t.chars().take(200).collect::<String>())
            }
            Err(e) => bail!("Couldn't reach pathofexile.com: {e}"),
        }
    }

    pub fn characters(&self) -> Result<Vec<CharEntry>> {
        let j = self.get("/character/poe2", false)?;
        Ok(serde_json::from_value(j["characters"].clone()).unwrap_or_default())
    }
    pub fn character(&self, name: &str) -> Result<Value> {
        self.get(&format!("/character/poe2/{}", urlencoding::encode(name)), false)
    }
}

fn token_request(ua: &str, form: &[(&str, &str)]) -> Result<Value> {
    match ureq::post(TOKEN_URL).set("User-Agent", ua).send_form(form) {
        Ok(r) => Ok(r.into_json()?),
        Err(ureq::Error::Status(code, r)) => bail!("token endpoint {code}: {}", r.into_string().unwrap_or_default().chars().take(200).collect::<String>()),
        Err(e) => bail!("token endpoint: {e}"),
    }
}

fn url_params(u: &str) -> HashMap<String, String> {
    let q = u.split_once('?').map(|x| x.1).unwrap_or("");
    q.split('&')
        .filter_map(|kv| {
            let (k, v) = kv.split_once('=')?;
            Some((k.to_string(), urlencoding::decode(&v.replace('+', " ")).map(|s| s.into_owned()).unwrap_or_default()))
        })
        .collect()
}
