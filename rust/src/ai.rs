//! Optional AI coach (Claude, raw HTTP — there is no official Anthropic SDK for Rust) and the compact analysis text it reads.
use anyhow::{anyhow, bail, Result};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::assess::{build_advice, delta, impact_text, slot_values};
use crate::combat::dps_of;
use crate::model::{Analysis, CompareResult, ItemSummary, Stats};

/// Sonnet is plenty for game coaching and about half the price of Opus; override with POE2_HELPER_MODEL.
pub fn model() -> String {
    std::env::var("POE2_HELPER_MODEL").unwrap_or_else(|_| "claude-sonnet-5-5".into())
}
const API: &str = "https://api.anthropic.com/v1";
const VERSION: &str = "2026-10-21";

const SYSTEM: &str = "You are an expert Path of Exile 2 coach. You receive a player's character and their target build, analysed by
Path of Building (PoE2): exact DPS/EHP/resistance/attribute numbers, the measured impact of passives, supports, gem levels and items,
and realistic upgrade targets built from real item-mod tiers. Trust these numbers — they come from PoB's calculation engine.
Your job is judgment: what matters most right now for this character at this point of the game, in what order, and why.
Be concrete and specific (name the item slot, the mod, the passive, the support). Never invent items, mods, passives or gems that are
not in the data. If there is a Maps section, talk about maps and the place it names, not about levelling zones, and respect what the
player chose there. Prefer cheap, available actions while leveling (vendors, crafting with common currency, runes, gem swaps).
Short sentences.";

#[derive(Clone, Debug, Deserialize)]
pub struct Priority {
    pub area: String,
    pub urgency: String,
    pub action: String,
    pub why: String,
}
#[derive(Clone, Debug, Deserialize)]
pub struct Coach {
    pub headline: String,
    pub priorities: Vec<Priority>,
    #[serde(default)]
    pub where_you_diverge: Vec<String>,
    #[serde(default)]
    pub warnings: Vec<String>,
}
#[derive(Clone, Debug, Deserialize)]
pub struct ItemOpinion {
    pub verdict: String,
    pub confidence: String,
    pub summary: String,
    #[serde(default)]
    pub pros: Vec<String>,
    #[serde(default)]
    pub cons: Vec<String>,
}

fn obj(props: Value) -> Value {
    let req: Vec<String> = props.as_object().unwrap().keys().cloned().collect();
    json!({ "type": "object", "properties": props, "required": req, "additionalProperties": false })
}
fn coach_schema() -> Value {
    let s = json!({ "type": "string" });
    let arr = json!({ "type": "array", "items": { "type": "string" } });
    obj(json!({
        "headline": s,
        "priorities": { "type": "array", "items": obj(json!({
            "area": { "type": "string", "enum": ["gear", "skills", "gems", "passives", "defence", "attributes", "other"] },
            "urgency": { "type": "string", "enum": ["now", "soon", "later"] },
            "action": s, "why": s,
        })) },
        "where_you_diverge": arr,
        "warnings": arr,
    }))
}
fn item_schema() -> Value {
    let s = json!({ "type": "string" });
    let arr = json!({ "type": "array", "items": { "type": "string" } });
    obj(json!({
        "verdict": { "type": "string", "enum": ["equip_now", "equip_when_requirements_met", "keep_for_later", "sidegrade", "skip"] },
        "confidence": { "type": "string", "enum": ["high", "medium", "low"] },
        "summary": s, "pros": arr, "cons": arr,
    }))
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new().timeout(std::time::Duration::from_secs(180)).build()
}

fn ask(key: &str, prompt: &str, schema: Value, effort: &str) -> Result<Value> {
    let body = json!({
        "model": model(),
        "max_tokens": 16000,
        "fallbacks": "default",
        "system": SYSTEM,
        "output_config": { "effort": effort, "format": { "type": "json_schema", "schema": schema } },
        "messages": [{ "role": "user", "content": prompt }],
    });
    let res = agent()
        .post(&format!("{API}/messages"))
        .set("x-api-key", key)
        .set("anthropic-version", VERSION)
        .set("anthropic-beta", "server-side-fallback-2026-07-01")
        .set("content-type", "application/json")
        .send_json(body);
    let v: Value = match res {
        Ok(r) => r.into_json()?,
        Err(ureq::Error::Status(code, r)) => {
            let text = r.into_string().unwrap_or_default();
            let msg = serde_json::from_str::<Value>(&text).ok().and_then(|v| v["error"]["message"].as_str().map(String::from)).unwrap_or(text);
            bail!(match code {
                401 => "Anthropic API key was rejected.".to_string(),
                429 => "Claude is busy. Wait a moment and try again.".to_string(),
                _ => format!("Anthropic API error {code}: {msg}"),
            })
        }
        Err(e) => bail!("Couldn't reach Claude: {e}"),
    };
    match v["stop_reason"].as_str() {
        Some("refusal") => bail!("The model declined this request."),
        Some("max_tokens") => bail!("The AI response was cut off. Try again."),
        _ => {}
    }
    let text: String = v["content"].as_array().into_iter().flatten().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).collect();
    serde_json::from_str(&text).map_err(|_| anyhow!("The AI returned malformed output. Try again."))
}

/// Checks a key by looking up the model.
pub fn verify_key(key: &str) -> Result<()> {
    match agent().get(&format!("{API}/models/{}", model())).set("x-api-key", key).set("anthropic-version", VERSION).call() {
        Ok(_) => Ok(()),
        Err(ureq::Error::Status(401, _)) | Err(ureq::Error::Status(403, _)) => bail!("Anthropic didn't accept that key. Copy it again."),
        Err(e) => bail!("Couldn't check the key: {e}"),
    }
}

pub fn coach(key: &str, context: &str) -> Result<Coach> {
    let prompt = format!("Coach this player. Analysis from Path of Building and the assistant:\n\n{context}\n\nGive the 4-8 most valuable actions across gear, skills/supports, gem levels, passives and defences, ordered by impact for where the player is now, plus where they diverge from the target build in ways that matter (and where divergence is fine while leveling).");
    Ok(serde_json::from_value(ask(key, &prompt, coach_schema(), "medium")?)?)
}
pub fn item(key: &str, context: &str) -> Result<ItemOpinion> {
    let prompt = format!("The player just found this item. Path of Building's comparison is below. Should they equip it?\n\n{context}");
    Ok(serde_json::from_value(ask(key, &prompt, item_schema(), "low")?)?)
}

// ───────── chat: questions + what-ifs answered by PoB through tools ─────────

const CHAT_SYSTEM: &str = "\n\nYou are chatting with the player. Answer their question directly in a few short paragraphs or a short list.
When a question is about a concrete change (an item, supports, a passive), call the tools: they run Path of Building on the
player's real character and return measured numbers. Don't guess numbers you could measure. Plain language, no jargon dumps.
For \"what should I do\" questions start from current_plan: its steps are measured one on top of the other, so its numbers add up.
Separate gains don't add up: to compare or combine several changes, measure them together with what_if before you recommend them.
If you advise something other than the plan, say what it is better for, with the measured numbers of both.";

fn chat_tools() -> Value {
    json!([
        { "name": "try_item", "description": "Equip an item on the character in Path of Building and measure the change. Use the item text as copied from the game (Ctrl+C) or in PoB item format.",
          "input_schema": obj(json!({ "item_text": { "type": "string", "description": "Full item text" } })) },
        { "name": "try_supports", "description": "Put a set of support gems on the character's main skill and measure the change versus the current supports. Use exact gem names (e.g. 'Ice Bite II').",
          "input_schema": obj(json!({ "supports": { "type": "array", "items": { "type": "string" } } })) },
        { "name": "try_passive", "description": "Allocate a passive notable (and the shortest path to it) on the character's tree and measure the change.",
          "input_schema": obj(json!({ "notable": { "type": "string", "description": "Exact passive name" } })) },
        { "name": "current_plan", "description": "The assistant's ordered plan for this character: what to do first, how, and what each step adds on top of the steps before it (free things, then gold, then the next passive points, then items to find), plus what holds the character back. All measured by Path of Building.",
          "input_schema": { "type": "object", "properties": {}, "additionalProperties": false } },
        { "name": "what_if", "description": "Measure several changes together on the real character: passives to take (the path to them is added), passives to refund, items to wear and the main skill's supports. Leave out what doesn't change. Returns the combined effect and each part alone. Use this for combinations; separate results don't add up.",
          "input_schema": { "type": "object", "additionalProperties": false, "properties": {
              "passives": { "type": "array", "items": { "type": "string" }, "description": "Exact names of passives to take, in order" },
              "refund": { "type": "array", "items": { "type": "string" }, "description": "Exact names of passives the character has, to refund (everything that hangs on them goes too)" },
              "items": { "type": "array", "items": { "type": "object", "additionalProperties": false, "required": ["item_text"], "properties": {
                  "slot": { "type": "string", "enum": ["Weapon 1", "Weapon 2", "Helmet", "Body Armour", "Gloves", "Boots", "Amulet", "Ring 1", "Ring 2", "Belt"], "description": "Only needed to choose between two slots" },
                  "item_text": { "type": "string", "description": "Full item text, as copied from the game or in PoB format" } } } },
              "supports": { "type": "array", "items": { "type": "string" }, "description": "All supports the main skill should have (replaces the current ones), exact names" } } } },
        { "name": "turn_down", "description": "Leave a step out of the player's plan, because the player said they don't want it or can't get it. Changes the plan in the app and returns the new one. Never call it on your own idea.",
          "input_schema": obj(json!({
              "step": { "type": "string", "description": "Title of the step in current_plan, or the name of one gem, support or passive in it" },
              "why": { "type": "string", "enum": ["later", "cant_get", "never"], "description": "later = suggest it again in 3 levels; cant_get = only for items: they can't find or afford it, look for other ways and suggest it again in 3 levels; never = until they bring it back" } })) },
        { "name": "bring_back", "description": "Put something the player turned down back into the plan, because they asked for it. Changes the plan in the app and returns the new one.",
          "input_schema": obj(json!({ "what": { "type": "string", "description": "What was turned down, as listed" } })) },
        { "name": "stat_values", "description": "What one good roll of each relevant stat is worth on this character right now (measured).",
          "input_schema": { "type": "object", "properties": {}, "additionalProperties": false } },
    ])
}

/// One chat turn. `history` = earlier (role, text) turns; `run_tool(name, input)` executes a tool and returns text.
pub fn chat(key: &str, context: &str, history: &[(String, String)], question: &str, run_tool: &dyn Fn(&str, &Value) -> String) -> Result<String> {
    let mut messages: Vec<Value> = vec![];
    let ctx_block = json!({ "type": "text", "text": format!("Analysis of my character (Path of Building):\n\n{context}"), "cache_control": { "type": "ephemeral" } });
    let mut first = true;
    for (role, text) in history.iter().chain(std::iter::once(&("user".to_string(), question.to_string()))) {
        let content = if first && role == "user" {
            first = false;
            json!([ctx_block.clone(), { "type": "text", "text": text }])
        } else {
            json!([{ "type": "text", "text": text }])
        };
        messages.push(json!({ "role": if role == "user" { "user" } else { "assistant" }, "content": content }));
    }
    for _ in 0..8 {
        let body = json!({
            "model": model(),
            "max_tokens": 8000,
            "fallbacks": "default",
            "system": [{ "type": "text", "text": format!("{SYSTEM}{CHAT_SYSTEM}"), "cache_control": { "type": "ephemeral" } }],
            "thinking": { "type": "adaptive" },
            "output_config": { "effort": "medium" },
            "tools": chat_tools(),
            "messages": messages,
        });
        let v = post(body)(key)?;
        let content = v["content"].clone();
        match v["stop_reason"].as_str() {
            Some("tool_use") => {
                let results: Vec<Value> = content
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|b| b["type"] == "tool_use")
                    .map(|b| json!({ "type": "tool_result", "tool_use_id": b["id"], "content": run_tool(b["name"].as_str().unwrap_or(""), &b["input"]) }))
                    .collect();
                messages.push(json!({ "role": "assistant", "content": content }));
                messages.push(json!({ "role": "user", "content": results }));
            }
            Some("refusal") => bail!("The model declined this request."),
            _ => {
                let text: String = content.as_array().into_iter().flatten().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).collect::<Vec<_>>().join("\n");
                return Ok(text.trim().to_string());
            }
        }
    }
    bail!("That took the coach too many tries. Ask something more specific.")
}

/// The chat request (system, tools, cached context, question) sent to the free token counter — validates its shape.
pub fn count_chat_tokens(key: &str, context: &str, question: &str) -> Result<u64> {
    let body = json!({
        "model": model(),
        "system": [{ "type": "text", "text": format!("{SYSTEM}{CHAT_SYSTEM}"), "cache_control": { "type": "ephemeral" } }],
        "thinking": { "type": "adaptive" },
        "tools": chat_tools(),
        "messages": [{ "role": "user", "content": [
            { "type": "text", "text": format!("Analysis of my character (Path of Building):\n\n{context}"), "cache_control": { "type": "ephemeral" } },
            { "type": "text", "text": question } ] }],
    });
    let r = agent().post(&format!("{API}/messages/count_tokens")).set("x-api-key", key).set("anthropic-version", VERSION).set("content-type", "application/json").send_json(body);
    match r {
        Ok(r) => Ok(r.into_json::<Value>()?["input_tokens"].as_u64().unwrap_or(0)),
        Err(ureq::Error::Status(c, r)) => bail!("{c}: {}", r.into_string().unwrap_or_default()),
        Err(e) => bail!("{e}"),
    }
}

/// POST /messages with error mapping.
fn post(body: Value) -> impl FnOnce(&str) -> Result<Value> {
    move |key: &str| {
        let res = agent()
            .post(&format!("{API}/messages"))
            .set("x-api-key", key)
            .set("anthropic-version", VERSION)
            .set("anthropic-beta", "server-side-fallback-2026-07-01")
            .set("content-type", "application/json")
            .send_json(body);
        match res {
            Ok(r) => Ok(r.into_json()?),
            Err(ureq::Error::Status(code, r)) => {
                let text = r.into_string().unwrap_or_default();
                let msg = serde_json::from_str::<Value>(&text).ok().and_then(|v| v["error"]["message"].as_str().map(String::from)).unwrap_or(text);
                bail!(match code {
                    401 => "Anthropic API key was rejected.".to_string(),
                    429 => "Claude is busy. Wait a moment and try again.".to_string(),
                    _ => format!("Anthropic API error {code}: {msg}"),
                })
            }
            Err(e) => bail!("Couldn't reach Claude: {e}"),
        }
    }
}

// ───────── compact text of the analysis ─────────

fn r(x: Option<f64>) -> String {
    x.map(|v| format!("{}", v.round())).unwrap_or_else(|| "?".into())
}
pub fn stat_line(s: &Stats) -> String {
    format!(
        "DPS {}, Life {}, ES {}, Mana {}, EHP {}, Spirit unreserved {}, Res F/C/L/Ch {}/{}/{}/{}, Str {}/{} Dex {}/{} Int {}/{}, move {}",
        dps_of(s).round(),
        r(s.get("Life")),
        r(s.get("EnergyShield")),
        r(s.get("Mana")),
        r(s.get("TotalEHP")),
        r(s.get("SpiritUnreserved")),
        r(s.get("FireResist")),
        r(s.get("ColdResist")),
        r(s.get("LightningResist")),
        r(s.get("ChaosResist")),
        r(s.get("Str")),
        r(s.get("ReqStr")),
        r(s.get("Dex")),
        r(s.get("ReqDex")),
        r(s.get("Int")),
        r(s.get("ReqInt")),
        s.get("EffectiveMovementSpeedMod").map(|m| format!("{}%", ((m - 1.0) * 100.0).round())).unwrap_or_else(|| "?".into())
    )
}
pub fn item_line(it: Option<&ItemSummary>) -> String {
    let Some(it) = it else { return "(empty)".into() };
    format!(
        "{} {} ({}, req {}): {}",
        it.rarity,
        it.display_name(),
        it.base_name,
        it.req.level,
        it.lines.iter().map(|l| if l.kind != "explicit" { format!("({}) {}", l.kind, l.text) } else { l.text.clone() }).collect::<Vec<_>>().join("; ")
    )
}

pub fn analysis_context(a: &Analysis) -> String {
    let mut l: Vec<String> = vec![];
    let you = a.you();
    l.push(format!("# Character: {} level {}, main skill {}", you.state.who(), you.state.level, you.state.main_skill.clone().unwrap_or("?".into())));
    l.push(format!("Stats (PoB): {}", stat_line(&you.state.stats)));
    if let Some(t) = crate::army::explain(&you.state.army) {
        let each = you.state.army.iter().map(|m| format!("{:.0} x {} ({:.0} DPS each)", m.count, m.name, m.each)).collect::<Vec<_>>().join(", ");
        l.push(format!("DPS counts all minions together: {each}. {t}"));
    }
    l.push(format!(
        "Skill groups: {}",
        you.details
            .groups
            .iter()
            .filter(|g| !g.gems.is_empty())
            .map(|g| format!(
                "{}{}",
                if g.main { "*" } else { "" },
                g.gems.iter().map(|x| format!("{} {}{}", x.name, x.level, if x.can_level() { format!("(max {})", x.max_level.unwrap()) } else { String::new() })).collect::<Vec<_>>().join(" + ")
            ))
            .collect::<Vec<_>>()
            .join(" | ")
    ));
    l.push("Gear:".into());
    for (slot, it) in &you.details.items {
        l.push(format!("  {slot}: {}", item_line(Some(&it.summary))));
    }
    if let Some(p) = &a.plan {
        l.push(format!("\n# Target build: {} ({}); endgame PoB stats: {}", p.name, p.state.who(), stat_line(&p.state.stats)));
        l.push(format!(
            "Plan skills: {}",
            p.details.groups.iter().filter(|g| !g.gems.is_empty() && !g.from_item).map(|g| g.gems.iter().map(|x| x.name.clone()).collect::<Vec<_>>().join(" + ")).collect::<Vec<_>>().join(" | ")
        ));
        if !p.notes.is_empty() {
            l.push(format!("Guide notes: {}", p.notes.iter().map(|(s, n)| format!("{s}: {n}")).collect::<Vec<_>>().join(" / ")));
        }
        l.push("Plan gear:".into());
        for (slot, it) in &p.details.items {
            l.push(format!("  {slot}: {}", item_line(Some(&it.summary))));
        }
    }
    l.push("\n# Measured by PoB".into());
    for sv in slot_values(a) {
        if let Some(u) = &sv.upgrade {
            l.push(format!(
                "  {}: realistic level-{} rare would give {}; current item is {} of it",
                sv.slot,
                you.state.level,
                impact_text(u),
                sv.efficiency.map(|e| format!("{}%", (e * 100.0).round())).unwrap_or_else(|| "?".into())
            ));
        }
    }
    if let Some(items) = &a.items {
        for (slot, e) in &items.slots {
            if let Some(i) = &e.ideal {
                l.push(format!("  {slot} realistic rare: {} — {}", i.base.n, i.affixes.iter().map(|x| x.text.clone()).collect::<Vec<_>>().join("; ")));
            }
        }
    }
    if let Some(p) = crate::brain::latest(a.key.as_deref()) {
        l.push("\n# The assistant's plan, in order (each step measured on top of the steps before it)".into());
        l.push(crate::brain::plan_text(&p));
    }
    l.push("\n# Assistant findings (ranked, each measured on its own: these gains don't add up)".into());
    for ad in build_advice(a) {
        l.push(format!(
            "- [{}] {}{}{}{}",
            ad.area,
            ad.title,
            ad.impact.as_ref().map(|d| format!(" ({})", impact_text(d))).unwrap_or_default(),
            ad.why.as_ref().map(|w| format!(" — {w}")).unwrap_or_default(),
            ad.how.as_ref().map(|h| format!(" How: {h}")).unwrap_or_default()
        ));
    }
    l.join("\n")
}

pub fn drop_context(a: &Analysis, c: &CompareResult, slot: &str) -> String {
    let Some(res) = c.results.iter().find(|x| x.slot == slot).or(c.results.first()) else { return String::new() };
    let d = delta(&res.stats, &c.base);
    let you = a.you();
    let mut v = vec![
        format!("Character: {} level {}, main skill {}", you.state.who(), you.state.level, you.state.main_skill.clone().unwrap_or_default()),
        format!("Current stats: {}", stat_line(&c.base)),
        format!("New item: {}", item_line(Some(&c.item))),
        format!("Currently in {}: {}", res.slot, item_line(res.current.as_ref())),
        format!("With the new item (PoB): {}", stat_line(&res.stats)),
        format!(
            "Change: {}; life {}, ES {}, res F/C/L/Ch {}/{}/{}/{}. {} {}",
            impact_text(&d),
            d.life.round(),
            d.es.round(),
            d.res[0],
            d.res[1],
            d.res[2],
            d.res[3],
            d.attr_problems.join(" "),
            d.spirit_problem.clone().unwrap_or_default()
        ),
    ];
    if let Some(p) = a.divergence.as_ref().and_then(|d| d.plan_items.get(&res.slot)) {
        v.push(format!("Plan's item for this slot: {}", item_line(Some(&p.item))));
    }
    v.join("\n")
}
