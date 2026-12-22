//! Ask the coach: one field, the newest answer right under it. The coach (Claude) tries things on your character before it
//! answers. Without a key the page says what it would do and how to turn it on.
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::store::Store;
use super::tabs::on;
use super::view::MainView;
use super::*;
use crate::assess::{build_advice, cap, stat_values, summary, Tab, Tone};

/// Where a key for the coach is made.
pub const KEY_PAGE: &str = "https://console.anthropic.com/settings/keys";

impl MainView {
    pub fn coach_tab(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let store = self.store.clone();
        let s = store.read(cx);
        if !s.key_present {
            // the questions lead to the one step that's missing, like the button
            let me = cx.entity();
            let to_key = move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                me.update(cx, |this, cx| {
                    this.open("ai-key");
                    this.store.update(cx, |s, cx| s.set_tab(Tab::Setup, cx));
                })
            };
            let ask = |i: usize, t: &'static str| press_row(("ex", i)).child(body(format!("“{t}”")).flex_1()).child(arrow()).on_click(to_key.clone());
            return page()
                .child(
                    col()
                        .gap(px(S32))
                        .child(empty("Ask anything about your character", "The coach tries things on your character before it answers, so you get your numbers and not general advice."))
                        .child(rows([ask(0, "Is this ring better than mine?"), ask(1, "Which support should I drop?"), ask(2, "What should I take next on the tree?")])),
                )
                .child(
                    col()
                        .gap(px(S16))
                        .child(body("The coach is Claude, and needs a key once. A key is a password you create on Anthropic's website; you pay them for what you use. Everything else in the app works without it.").max_w(px(620.)).text_color(c(SOFT)))
                        .child(row().gap(px(S16)).child(primary("to-setup", "Add your key").on_click(to_key.clone())).child(link("get-key", "Get a key").on_click(|_, _, cx| cx.open_url(KEY_PAGE)))),
                )
                .into_any_element();
        }

        let input = self.chat_input.clone();
        let st2 = store.clone();
        let send = primary("chat-send", "Ask").busy(s.chat_busy).on_click(move |_, window, cx| {
            let q = input.read(cx).value().to_string();
            input.update(cx, |i, cx| i.set_value("", window, cx));
            st2.update(cx, |s, cx| s.chat_send(q, cx));
        });
        let ask = pad(&self.chat_input, 72., self.chat_input.focus_handle(cx).is_focused(window), row().gap(px(S16)).child(send).when(s.chat_busy, |r| r.child(small("Trying things on your character…"))));
        let mut out = page().child(col().gap(px(S32)).child(page_head(lead("Ask anything"), "Answers are tried on your own character first. Paste an item to ask about it.")).child(ask));

        // the newest question and its answer first
        let chat = &s.st.coach_chat;
        if !chat.is_empty() {
            let mut turns: Vec<Div> = vec![];
            for l in chat.iter() {
                if l.role == "user" {
                    turns.push(col().gap(px(S12)).child(title(l.text.clone())));
                } else {
                    let t = turns.pop().unwrap_or_else(|| col().gap(px(S12)));
                    turns.push(t.child(prose(&l.text)));
                }
            }
            if s.chat_busy {
                if let Some(t) = turns.pop() {
                    turns.push(t.child(working("Thinking")));
                }
            }
            out = out.children(turns.into_iter().rev());
            out = out.child(row().child(link("chat-clear", "Start over").on_click(on(&store, |s, cx| s.chat_clear(cx)))));
        }

        // a few questions from what was found, one click each
        let mut qs: Vec<(String, String)> = vec![];
        if let Some(a) = s.analysis.as_ref().filter(|a| a.you.is_some()) {
            qs.extend(build_advice(a).into_iter().take(3).map(|x| (x.title.clone(), format!("Explain this and how to do it step by step: {}", x.title))));
            if let Some((sv, d)) = stat_values(a).into_iter().next() {
                qs.push(("Get more of my best stat".into(), format!("My best stat seems to be \"{}\" ({}). Where and how do I get more of it?", sv.roll_text, summary(&d))));
            }
            if chat.is_empty() {
                qs.push(("Fix my biggest weakness".into(), "What's my biggest weakness right now?".into()));
            }
        }
        if !qs.is_empty() {
            out = out.child(section("Ask how to", None).child(rows(qs.into_iter().enumerate().map(|(i, (t, q))| {
                press_row(("q", i)).child(body(t).flex_1()).child(arrow()).on_click(on(&store, move |s, cx| s.chat_send(q.clone(), cx)))
            }))));
        }
        out.children(self.game_plan(s)).into_any_element()
    }

    /// The coach's own written plan, on request.
    fn game_plan(&self, s: &Store) -> Option<Div> {
        if s.analysis.as_ref().map_or(true, |a| a.you.is_none()) {
            return None;
        }
        let ask = |t: &'static str| quiet("coach-plan", t).busy(s.coach_busy).on_click(on(&self.store, |s, cx| s.ask_coach(cx)));
        Some(match &s.coach {
            Some(Ok(co)) if !s.coach_busy => section(co.headline.clone(), None)
                .child(rows(co.priorities.iter().map(|p| plain_row().items_start().child(label(cap(&p.urgency)).w(px(48.)).flex_none().pt(px(2.))).child(col().gap(px(2.)).flex_1().child(body(p.action.clone())).child(small(p.why.clone()))))))
                .when(!co.where_you_diverge.is_empty(), |d| d.child(col().gap(px(S4)).pt(px(S12)).child(label("Where you differ from the build")).children(co.where_you_diverge.iter().map(|x| fact(x.clone())))))
                .children(co.warnings.iter().map(|w| note(Tone::Orange, w.clone())))
                .child(row().child(ask("Write a new one"))),
            Some(Err(e)) if !s.coach_busy => section("A game plan", None).child(note(Tone::Red, format!("The coach couldn't answer. {e}"))).child(row().child(ask("Try again"))),
            _ => section("A game plan", Some(if s.coach_busy { "Reading your character…" } else { "A short plan in plain words, from everything the app knows about you." }.into())).child(row().child(ask("Write me one"))),
        })
    }
}

/// An answer as the coach writes it (light Markdown): paragraphs, bullets, numbered lines, bold.
fn prose(t: &str) -> Div {
    let mut d = col().gap(px(S8)).max_w(px(640.));
    for line in t.lines().map(str::trim).filter(|l| !l.is_empty() && !l.chars().all(|c| c == '-')) {
        let bullet = line.strip_prefix("- ").or(line.strip_prefix("* ")).or(line.strip_prefix("• "));
        let number = line.split_once(". ").filter(|(n, _)| !n.is_empty() && n.len() <= 2 && n.chars().all(|c| c.is_ascii_digit()));
        let (mark, rest) = match (bullet, number) {
            (Some(r), _) => (Some("•".to_string()), r),
            (_, Some((n, r))) => (Some(n.to_string()), r),
            _ => (None, line.trim_start_matches('#').trim_start()),
        };
        let text = body(bold(rest));
        d = d.child(match mark {
            Some(m) => row().items_start().gap(px(S12)).child(body(m).w(px(16.)).flex_none().text_color(c(FAINT)).font_features(tabular())).child(text.flex_1()),
            None => text,
        });
    }
    d
}
/// "take **Full Salvo** first" with the marked part in medium weight.
fn bold(t: &str) -> StyledText {
    let mut s = String::new();
    let mut hl = vec![];
    for (i, part) in t.split("**").enumerate() {
        let a = s.len();
        s.push_str(&part.replace(['`', '*'], ""));
        if i % 2 == 1 {
            hl.push((a..s.len(), HighlightStyle { font_weight: Some(FontWeight::MEDIUM), ..Default::default() }));
        }
    }
    StyledText::new(s).with_highlights(hl)
}
