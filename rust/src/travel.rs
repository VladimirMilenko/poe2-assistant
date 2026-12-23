//! What the trade site's own buttons on a listing do, pressed from here: "Travel to Hideout" on something sold for a fixed
//! price, "Direct Whisper" on something sold in person. The site acts through the character that is in the game.
//!
//! The request (from the site's page script and tools that press the same buttons; the site doesn't document it):
//!   POST /api/trade2/whisper {"token": …} with the website session, `Content-Type: application/json` and
//!   `X-Requested-With: XMLHttpRequest` (without that header the site answers 403).
//!   {"success": true}   done
//!   {"success": false}  "In demand": the site's page then asks "Teleport anyway?" and sends `"continue": true` along
//!   {"error": {"code", "message"}}  400/2 "Invalid query; Your account must be in-game to use this feature", 404/1 "Item no
//!   longer available", 401/8 "Unauthorized", 403/6 "Forbidden", 429 with `Retry-After`
//! A token is a JWT that lasts about five minutes. A listing asked for again with its search id brings a new one, and says
//! `gone` when it's sold; without a valid session it comes without a token.
//!
//! One press sends one request; `continue` only goes along when the player pressed again.
use base64::Engine as _;
use serde_json::{json, Value};

use crate::shop::Buy;

const URL: &str = "https://www.pathofexile.com/api/trade2/whisper";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Travel,
    Whisper,
}
/// A seller's button, with what it takes to press it.
#[derive(Clone)]
pub struct Press {
    pub act: Act,
    token: String,
    /// the listing, and the search it came from (for a new token)
    pub listing: String,
    search: String,
    seller: String,
    cost: String,
    /// where it lies in the shop, and its name to search for there
    place: Option<String>,
    pub call: String,
    /// the site said "in demand" and the player pressed again
    anyway: bool,
}
impl Press {
    pub fn of(b: &Buy) -> Option<Press> {
        let (act, token) = match (&b.hideout_token, &b.whisper_token) {
            (Some(t), _) => (Act::Travel, t),
            (None, Some(t)) => (Act::Whisper, t),
            _ => return None,
        };
        let price = crate::trade::price_words(b.price, "exalted");
        Some(Press {
            act,
            token: token.clone(),
            listing: b.listing.clone(),
            search: b.url.rsplit('/').next().unwrap_or_default().to_string(),
            seller: if b.seller.is_empty() { "the seller".into() } else { b.seller.clone() },
            cost: match b.fee {
                Some(g) if g > 0.0 => format!("{price} and {} gold", crate::assess::fmt_num(Some(g), 0)),
                _ => price,
            },
            anyway: b.again,
            place: b.exact.place.clone(),
            call: b.exact.call.clone(),
        })
    }
}

/// What the site made of it.
#[derive(Clone, Debug, PartialEq)]
pub enum Said {
    Done,
    /// others are after the same item: the site wants a second press
    InDemand,
    NotInGame,
    SignedOut,
    /// sold or taken down
    Gone,
    /// it doesn't take the token
    Stale,
    /// seconds to wait
    Busy(u64),
    /// a security check instead of an answer
    Blocked,
    /// the site has trouble (its status)
    Down(u16),
    NoConnection,
    /// a no with a reason this app doesn't know
    No(String),
    /// nothing this app understands
    Unknown,
}

/// The site's answer, as far as it's known. `retry`: its `Retry-After`.
pub fn read(act: Act, status: u16, body: &str, retry: Option<&str>) -> Said {
    if status == 429 {
        return Said::Busy(retry.and_then(|r| r.trim().parse().ok()).unwrap_or(60));
    }
    let v: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    let e = &v["error"];
    // (also comes with a 200)
    if e.is_object() {
        let msg = e["message"].as_str().unwrap_or_default();
        let m = msg.to_lowercase();
        return match (status, e["code"].as_i64()) {
            // starts with "Invalid query" too: look for this first
            _ if m.contains("in-game") || m.contains("in game") => Said::NotInGame,
            (401, _) | (_, Some(8)) | (403, _) | (_, Some(6)) => Said::SignedOut,
            (404, _) | (_, Some(1)) => Said::Gone,
            _ if m.contains("no longer available") => Said::Gone,
            _ if m.contains("invalid query") || m.contains("token") || m.contains("expired") => Said::Stale,
            (500.., _) => Said::Down(status),
            _ if msg.is_empty() => Said::Unknown,
            _ => Said::No(clean(msg)),
        };
    }
    match (status, v["success"].as_bool()) {
        (200..=299, Some(true)) => Said::Done,
        (200..=299, Some(false)) if act == Act::Travel => Said::InDemand,
        (200..=299, Some(false)) => Said::Gone,
        (401, _) => Said::SignedOut,
        (403, _) => Said::Blocked,
        (500.., _) => Said::Down(status),
        _ => Said::Unknown,
    }
}

/// What to tell the player.
pub fn words(p: &Press, s: &Said) -> String {
    let button = if p.act == Act::Travel { "Travel" } else { "Whisper" };
    let by_hand = format!("Open the listing with the arrow next to it and press {} there.", if p.act == Act::Travel { "Travel to Hideout" } else { "Direct Whisper" });
    let secs = |n: u64| match n {
        90.. => format!("{} minutes", n.div_ceil(60)),
        1 => "1 second".into(),
        _ => format!("{n} seconds"),
    };
    match s {
        Said::Done if p.act == Act::Travel => {
            let place = p.place.as_ref().map(|t| format!(" It's {t}.")).unwrap_or_default();
            let call = if p.call.is_empty() { String::new() } else { format!(" Its name, {}, is copied: paste it in the shop's search box.", p.call) };
            format!("You're on the way to {}'s hideout. Buy it from the merchant there, for {}.{place}{call}", p.seller, p.cost)
        }
        Said::Done => format!("Message sent. {} can invite you to a party now.", crate::assess::cap(&p.seller)),
        Said::InDemand => "Others want this one too, so it may be gone when you get there. Press Go anyway to travel.".into(),
        Said::NotInGame => format!("The trade site can't see your character in the game. Log in with the same account, then press {button} again."),
        Said::SignedOut => "The trade site didn't accept your sign-in. It has probably ended: paste a new one in Setup, Trade in one click.".into(),
        Said::Gone => "This one is sold or taken down. Search again to see what's there now.".into(),
        Said::Stale => format!("The trade site doesn't take this button's pass, not even a new one. {by_hand}"),
        Said::Busy(n) => format!("The trade site asks for a pause. Try again in {}.", secs(*n)),
        Said::Blocked => format!("The trade site wants to check that you're a person, and the app can't do that for you. {by_hand}"),
        Said::Down(n) => format!("The trade site has trouble right now (error {n}). Try again in a minute."),
        Said::NoConnection => "Couldn't reach the trade site. Check your internet connection.".into(),
        Said::No(why) => format!("The trade site said no: {}. {by_hand}", why.trim_end_matches('.')),
        Said::Unknown => format!("The trade site gave an answer the app doesn't know. See if anything happened in the game. If not: o{}", &by_hand[1..]),
    }
}

/// Text from the site, fit for the log and the screen: short, one line, without anything that could be a token or a session.
pub fn clean(t: &str) -> String {
    let words: Vec<&str> = t
        .split_whitespace()
        .map(|w| {
            let run = w.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_')).map(str::len).max().unwrap_or(0);
            if run >= 24 { "[left out]" } else { w }
        })
        .collect();
    words.join(" ").chars().take(200).collect()
}

/// When a token stops working (Unix seconds), if it says so.
fn expires(token: &str) -> Option<i64> {
    let part = token.split('.').nth(1)?.trim_end_matches('=');
    let v: Value = serde_json::from_slice(&base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(part).ok()?).ok()?;
    v["exp"].as_i64()
}

/// A listing asked for again.
#[derive(Clone, Debug, PartialEq)]
pub enum Again {
    Token(String),
    Gone,
    /// it's there, but without a token: the site took the request for one of someone who isn't signed in
    NoToken,
    /// what the player should be told
    Failed(String),
}
pub fn again(act: Act, result: &[Value]) -> Again {
    let Some(l) = result.first().filter(|l| !l.is_null()) else { return Again::Gone };
    if l["gone"] == true {
        return Again::Gone;
    }
    let key = if act == Act::Travel { "hideout_token" } else { "whisper_token" };
    match l["listing"][key].as_str().filter(|t| !t.is_empty()) {
        Some(t) => Again::Token(t.into()),
        None => Again::NoToken,
    }
}

/// How the site is reached; made up in the tests, which never send anything.
pub trait Site {
    /// status, body, Retry-After; None: no connection
    fn press(&mut self, token: &str, anyway: bool) -> Option<(u16, String, Option<String>)>;
    fn look_again(&mut self, p: &Press) -> Again;
}

/// Press it. A token that has run out is replaced first; one the site refuses is replaced once.
pub fn run(p: &Press, now: i64, site: &mut dyn Site, log: &mut dyn FnMut(String)) -> Result<Said, String> {
    let what = if p.act == Act::Travel { "travel" } else { "whisper" };
    let mut token = p.token.clone();
    let mut renewed = false;
    loop {
        let old = !renewed && expires(&token).is_some_and(|e| e - now < 10);
        if !old {
            let Some((status, body, retry)) = site.press(&token, p.anyway) else {
                log(format!("trade site, {what}: no connection"));
                return Ok(Said::NoConnection);
            };
            let said = read(p.act, status, &body, retry.as_deref());
            let left = expires(&token).map_or("an unknown time".to_string(), |e| format!("{} s", e - now));
            log(format!("trade site, {what}: status {status}, \"{}\", read as {said:?} (token good for {left}{}{})", clean(&body), if renewed { ", a new one" } else { "" }, if p.anyway { ", pressed again" } else { "" }));
            if said != Said::Stale || renewed {
                return Ok(said);
            }
        }
        let next = site.look_again(p);
        let got = match &next {
            Again::Token(_) => "a new token".to_string(),
            Again::Gone => "gone".into(),
            Again::NoToken => "no token, so not signed in".into(),
            Again::Failed(why) => clean(why),
        };
        log(format!("trade site, {what}: the token {}, asked for the listing again: {got}", if old { "ran out" } else { "was refused" }));
        token = match next {
            Again::Token(t) => t,
            Again::Gone => return Ok(Said::Gone),
            Again::NoToken => return Ok(Said::SignedOut),
            Again::Failed(why) => return Err(why),
        };
        renewed = true;
    }
}

struct Live;
impl Site for Live {
    fn press(&mut self, token: &str, anyway: bool) -> Option<(u16, String, Option<String>)> {
        use crate::trade::pace;
        // a pause the site asked for isn't over: don't ask again before
        let locked = pace::locked_for("whisper").as_secs();
        if locked > 0 {
            return Some((429, "still paused, nothing sent".into(), Some(locked.to_string())));
        }
        pace::wait("whisper");
        let mut body = json!({ "token": token });
        if anyway {
            body["continue"] = json!(true);
        }
        // the session must not follow a redirect to somewhere else
        let req = ureq::AgentBuilder::new().redirects(0).build().post(URL);
        let sent = crate::trade::trade_call(req)
            .set("Content-Type", "application/json")
            .set("Accept", "application/json")
            .set("X-Requested-With", "XMLHttpRequest")
            .set("Origin", "https://www.pathofexile.com")
            .send_string(&body.to_string());
        let r = match sent {
            Ok(r) | Err(ureq::Error::Status(_, r)) => r,
            Err(ureq::Error::Transport(_)) => return None,
        };
        // this address is limited by account, not by IP
        let rule = r.header("x-rate-limit-rules").and_then(|x| x.split(',').next()).unwrap_or("Account").trim().to_lowercase();
        let (rules, state, retry) = (r.header(&format!("x-rate-limit-{rule}")), r.header(&format!("x-rate-limit-{rule}-state")), r.header("retry-after").map(String::from));
        pace::learn("whisper", rules, state, retry.as_deref());
        Some((r.status(), r.into_string().unwrap_or_default(), retry))
    }
    fn look_again(&mut self, p: &Press) -> Again {
        match crate::trade::fetch(&p.search, std::slice::from_ref(&p.listing)) {
            Ok(v) => again(p.act, &v),
            Err(e) => Again::Failed(format!("{e:#}")),
        }
    }
}

/// Really press it, on the trade site.
pub fn press(p: &Press) -> Result<Said, String> {
    if crate::config::trade_session().is_none() {
        return Ok(Said::SignedOut);
    }
    run(p, chrono::Utc::now().timestamp(), &mut Live, &mut |t| crate::logfile::log(t))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    fn token(exp: i64) -> String {
        let b = |v: Value| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(v.to_string());
        format!("{}.{}.c2lnbmF0dXJl", b(json!({ "alg": "HS256" })), b(json!({ "tok": "hideout", "iat": exp - 300, "exp": exp })))
    }
    fn go(token: String, anyway: bool) -> Press {
        Press { act: Act::Travel, token, listing: "abc".into(), search: "Q1".into(), seller: "Kala".into(), cost: "6 exalted and 1,200 gold".into(), anyway, place: None, call: String::new() }
    }
    struct Fake {
        answers: VecDeque<(u16, String)>,
        fresh: Again,
        sent: Vec<(String, bool)>,
        looked: usize,
    }
    impl Site for Fake {
        fn press(&mut self, token: &str, anyway: bool) -> Option<(u16, String, Option<String>)> {
            self.sent.push((token.into(), anyway));
            self.answers.pop_front().map(|(s, b)| (s, b, None))
        }
        fn look_again(&mut self, _: &Press) -> Again {
            self.looked += 1;
            self.fresh.clone()
        }
    }
    fn fake(answers: &[(u16, &str)], fresh: Again) -> Fake {
        Fake { answers: answers.iter().map(|(s, b)| (*s, b.to_string())).collect(), fresh, sent: vec![], looked: 0 }
    }
    fn quiet(p: &Press, now: i64, s: &mut Fake) -> Said {
        run(p, now, s, &mut |_| {}).unwrap()
    }
    const YES: &str = r#"{"success":true}"#;
    const IN_GAME: &str = r#"{"error":{"code":2,"message":"Invalid query; Your account must be in-game to use this feature"}}"#;
    const INVALID: &str = r#"{"error":{"code":2,"message":"Invalid query"}}"#;

    #[test]
    fn reads_the_answers() {
        let t = |s, b| read(Act::Travel, s, b, None);
        assert_eq!(t(200, YES), Said::Done);
        assert_eq!(t(200, r#"{"success":false}"#), Said::InDemand);
        assert_eq!(t(400, IN_GAME), Said::NotInGame);
        assert_eq!(t(200, IN_GAME), Said::NotInGame);
        assert_eq!(t(400, INVALID), Said::Stale);
        assert_eq!(t(404, r#"{"error":{"code":1,"message":"Item no longer available"}}"#), Said::Gone);
        assert_eq!(t(401, r#"{"error":{"code":8,"message":"Unauthorized"}}"#), Said::SignedOut);
        assert_eq!(t(403, r#"{"error":{"code":6,"message":"Forbidden"}}"#), Said::SignedOut);
        assert_eq!(t(403, "<!DOCTYPE html><title>Just a moment...</title>"), Said::Blocked);
        assert_eq!(t(502, "Bad Gateway"), Said::Down(502));
        assert_eq!(t(400, r#"{"error":{"code":99,"message":"You can't trade yet"}}"#), Said::No("You can't trade yet".into()));
        assert_eq!(t(200, "<html>"), Said::Unknown);
        assert_eq!(t(302, ""), Said::Unknown);
        assert_eq!(t(404, "<html>Not found</html>"), Said::Unknown);
        assert_eq!(read(Act::Travel, 429, "", Some("120")), Said::Busy(120));
        assert_eq!(read(Act::Travel, 429, "", None), Said::Busy(60));
        assert_eq!(read(Act::Whisper, 200, r#"{"success":false}"#, None), Said::Gone);
    }
    #[test]
    fn a_good_token_takes_one_request() {
        let mut s = fake(&[(200, YES)], Again::Gone);
        assert_eq!(quiet(&go(token(1_000), false), 800, &mut s), Said::Done);
        assert_eq!((s.sent.len(), s.sent[0].1, s.looked), (1, false, 0));
        assert_eq!(quiet(&go(token(1_000), false), 800, &mut fake(&[], Again::Gone)), Said::NoConnection);
    }
    #[test]
    fn an_old_token_is_replaced_before_it_is_sent() {
        let mut s = fake(&[(200, YES)], Again::Token(token(2_000)));
        assert_eq!(quiet(&go(token(1_000), false), 1_500, &mut s), Said::Done);
        assert_eq!((s.sent.len(), s.sent[0].0.clone(), s.looked), (1, token(2_000), 1));
        // sold meanwhile, or signed out: nothing is sent
        for (fresh, said) in [(Again::Gone, Said::Gone), (Again::NoToken, Said::SignedOut)] {
            let mut s = fake(&[], fresh);
            assert_eq!(quiet(&go(token(1_000), false), 1_500, &mut s), said);
            assert!(s.sent.is_empty());
        }
        let mut s = fake(&[], Again::Failed("The trade site asks for a pause.".into()));
        assert_eq!(run(&go(token(1_000), false), 1_500, &mut s, &mut |_| {}), Err("The trade site asks for a pause.".into()));
    }
    #[test]
    fn a_refused_token_is_replaced_once() {
        let mut s = fake(&[(400, INVALID), (200, YES)], Again::Token("new".into()));
        assert_eq!(quiet(&go("odd".into(), false), 0, &mut s), Said::Done);
        assert_eq!((s.sent.len(), s.looked), (2, 1));
        let mut s = fake(&[(400, INVALID), (400, INVALID), (400, INVALID)], Again::Token("new".into()));
        assert_eq!(quiet(&go("odd".into(), false), 0, &mut s), Said::Stale);
        assert_eq!((s.sent.len(), s.looked), (2, 1));
        // the character not being in the game is no reason to ask again
        let mut s = fake(&[(400, IN_GAME)], Again::Gone);
        assert_eq!(quiet(&go("odd".into(), false), 0, &mut s), Said::NotInGame);
        assert_eq!((s.sent.len(), s.looked), (1, 0));
    }
    #[test]
    fn continues_only_when_pressed_again() {
        let mut s = fake(&[(200, r#"{"success":false}"#)], Again::Gone);
        assert_eq!(quiet(&go(token(1_000), false), 0, &mut s), Said::InDemand);
        assert_eq!(s.sent.iter().map(|x| x.1).collect::<Vec<_>>(), [false]);
        let mut s = fake(&[(200, YES)], Again::Gone);
        assert_eq!(quiet(&go(token(1_000), true), 0, &mut s), Said::Done);
        assert!(s.sent[0].1);
    }
    #[test]
    fn the_log_has_the_answer_but_no_secrets() {
        let mut log = String::new();
        let t = token(1_000);
        let odd = r#"{"error":{"code":2,"message":"Invalid query: eyJhbGciOiJIUzI1NiJ9.eyJleHAiOjEyMzQ1Njc4OTB9.c2ln session 0123456789abcdef0123456789abcdef"}}"#;
        let mut s = fake(&[(400, INVALID), (400, odd)], Again::Token(token(2_000)));
        let _ = run(&go(t.clone(), false), 800, &mut s, &mut |l| log += &(l + "\n"));
        assert!(log.contains("status 400") && log.contains("Invalid query") && log.contains("was refused"));
        for secret in [t.as_str(), "eyJhbGci", "0123456789abcdef"] {
            assert!(!log.contains(secret), "{log}");
        }
    }
    #[test]
    fn looks_at_a_listing_again() {
        assert_eq!(again(Act::Travel, &[]), Again::Gone);
        assert_eq!(again(Act::Travel, &[Value::Null]), Again::Gone);
        assert_eq!(again(Act::Travel, &[json!({ "gone": true, "listing": { "hideout_token": "t" } })]), Again::Gone);
        assert_eq!(again(Act::Travel, &[json!({ "listing": { "fee": 5 } })]), Again::NoToken);
        assert_eq!(again(Act::Travel, &[json!({ "listing": { "hideout_token": "t" } })]), Again::Token("t".into()));
        assert_eq!(again(Act::Whisper, &[json!({ "listing": { "whisper_token": "w" } })]), Again::Token("w".into()));
    }
    #[test]
    fn every_answer_says_what_to_do() {
        let p = go("t".into(), false);
        assert_eq!(words(&p, &Said::Done), "You're on the way to Kala's hideout. Buy it from the merchant there, for 6 exalted and 1,200 gold.");
        assert_eq!(words(&p, &Said::Busy(1)), "The trade site asks for a pause. Try again in 1 second.");
        assert_eq!(words(&p, &Said::Busy(130)), "The trade site asks for a pause. Try again in 3 minutes.");
        assert_eq!(words(&p, &Said::No("You can't trade yet.".into())), "The trade site said no: You can't trade yet. Open the listing with the arrow next to it and press Travel to Hideout there.");
        assert!(words(&p, &Said::Unknown).ends_with("If not: open the listing with the arrow next to it and press Travel to Hideout there."));
        for s in [Said::InDemand, Said::NotInGame, Said::SignedOut, Said::Gone, Said::Stale, Said::Blocked, Said::Down(502), Said::NoConnection] {
            let w = words(&p, &s);
            assert!(w.ends_with('.') && w.len() < 210, "{w}");
        }
    }
}
