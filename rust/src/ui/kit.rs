//! The design system: tokens and the few primitives every page is made of. `use super::*;` brings all of it in.
//!
//! # Rules
//! - **One idea per page.** A page starts with [`page_head`]: one sentence in display type that answers the page's
//!   question ("A better weapon would give +92% damage", no full stop), one quiet line under it that explains once. No page titles:
//!   the rail already says where you are.
//! - **No boxes.** Group with space and a [`section`] heading; separate rows with [`rows`] (hairlines between, none
//!   around). The only filled surface is [`object`]: the one thing on the page to act on. Never put one in another.
//! - **Four sizes**: [`T_DISPLAY`] 34 (one per page), [`T_TITLE`] 20, [`T_BODY`] 15, [`T_SMALL`] 13. Three inks:
//!   [`INK`] (what you read), [`SOFT`] (explanations), [`FAINT`] (labels; still 4.5:1). Emphasis is size or ink, then
//!   medium weight; never capitals, never colour.
//! - **Colour is information.** [`GOOD`] marks one gain per screen: the page's sentence, its main card ([`gain`]) or the
//!   answer to a checked item. In lists the same words are [`INK`] ([`gain_end`], [`gain_or`], [`gain_text`]): the plus
//!   already says it's a gain. [`WARN`]/[`BAD`] only for something wrong, [`ACCENT`] only for the page's one [`primary`]
//!   button.
//! - **Everything on the 4/8 grid.** `gap(px(S16))` etc. Text of rows, sections and the object shares one left edge:
//!   surfaces and hover fills bleed *outwards* past it (see [`press_row`], [`object`]).
//! - **Text wraps.** Anything holding text is `min_w_0()`; numbers, buttons and icons are `flex_none()`.
//! - **Clickable = pointer cursor**, disabled = not-allowed ([`Busy::blocked`]). Hover is immediate; only things that
//!   appear are animated ([`MainView::reveal`], 160 ms, once).
//!
//! # A page
//! ```ignore
//! page()
//!     .child(page_head(says(&[("Better supports give ", INK), ("+11% damage", GOOD)]), "Swap one gem. It costs nothing."))
//!     .child(object().child(title("Swap Ice Bite II for Close Combat II")).child(row().child(primary("go", "Show me").on_click(…))))
//!     .child(section("Your skills", None).child(rows(skills.map(|s| press_row(id).child(body(s.name)).child(gain_end(&s.gain, false))))))
//!     .child(section("Details", None).child(self.fold("why", "How this is measured", Some("One change at a time".into()), None, || small("…").into_any_element(), &cx.entity())))
//! ```
//! `fold` / `is_open` / `toggle` on `MainView` keep what the player opened across re-renders (`MainView.expanded`).
//! Every list has one row pattern: name, a line about it underneath, and at the right the state, the gain or the control.
//! Text is typed on a [`pad`] (a filled surface, no box inside a box); an [`object`] never holds one.
//!
//! Smaller pieces: [`hero`] is only for the answer to a checked item; [`slim_row`] for tables; [`fact`] for the lines inside
//! something that was opened; [`tick`] for checklists; [`pick`] for one of a few; `tabs::switch_row` for a setting that is on or off and
//! `tabs::action_row` for something you can do. Texts from the engine side may say "x — y": show them through [`sentences`].
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Disableable, Sizable, Theme};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::sync::OnceLock;

use crate::assess::{cap, phrases, Delta, Tone};

// ───────── colour ─────────
/// The one background, window caption included. Neutral, a hair above black.
pub const BG: u32 = 0x0b0b0c;
/// An object you can act on.
pub const SURFACE: u32 = 0x161618;
/// Floating things (menus, tooltips, notifications).
pub const RAISED: u32 = 0x202023;
/// Hairlines between rows.
pub const LINE: u32 = 0x232326;
/// Outlines of controls (text fields, empty checkboxes).
pub const EDGE: u32 = 0x3a3a3f;
pub const INK: u32 = 0xf3f3f4;
pub const SOFT: u32 = 0xa4a4ab;
/// (4.5:1 on every fill the app draws, the raised one included)
pub const FAINT: u32 = 0x8b8b94;
/// The primary button, and nothing else on the page.
pub const ACCENT: u32 = 0xe9cb93;
pub const ON_ACCENT: u32 = 0x17130a;
pub const GOOD: u32 = 0x79cf8b;
pub const WARN: u32 = 0xf09a5c;
pub const BAD: u32 = 0xf07167;

// ───────── type ─────────
pub const T_DISPLAY: f32 = 34.;
/// The answer to a checked item: on the page, and over the game.
pub const T_HERO: f32 = 64.;
pub const T_HERO_SMALL: f32 = 40.;
/// Large type is thin: between light and regular.
pub const DISPLAY_WEIGHT: FontWeight = FontWeight(350.);
pub const T_TITLE: f32 = 20.;
pub const T_BODY: f32 = 15.;
pub const T_SMALL: f32 = 13.;

// ───────── space, radius, motion ─────────
pub const S4: f32 = 4.;
pub const S8: f32 = 8.;
pub const S12: f32 = 12.;
pub const S16: f32 = 16.;
pub const S24: f32 = 24.;
pub const S32: f32 = 32.;
pub const S48: f32 = 48.;
/// Width of a page's column, and the least space around it.
pub const COLUMN: f32 = 800.;
pub const MARGIN: f32 = 40.;
/// How far hover fills reach past the text edge.
pub const BLEED: f32 = 12.;
pub const R_CARD: f32 = 14.;
pub const R_CTRL: f32 = 8.;
/// Something appearing: 160 ms, fast out, soft landing.
pub const REVEAL: std::time::Duration = std::time::Duration::from_millis(160);

pub fn c(hex: u32) -> Hsla {
    rgb(hex).into()
}
pub fn ca(hex: u32, alpha: f32) -> Hsla {
    let mut h: Hsla = rgb(hex).into();
    h.a = alpha;
    h
}
/// Hover fill: works on the background and on a surface.
pub fn wash() -> Hsla {
    ca(0xffffff, 0.045)
}

/// (display, text) families: Segoe UI Variable on Windows 11, Segoe UI before that.
static FONTS: OnceLock<(SharedString, SharedString)> = OnceLock::new();
pub fn load_fonts(cx: &App) {
    FONTS.get_or_init(|| {
        let names = cx.text_system().all_font_names();
        let pick = |want: &str| if names.iter().any(|n| n == want) { want.to_string().into() } else { SharedString::from("Segoe UI") };
        (pick("Segoe UI Variable Display"), pick("Segoe UI Variable Text"))
    });
}
pub fn display_font() -> SharedString {
    FONTS.get().map(|f| f.0.clone()).unwrap_or_else(|| "Segoe UI".into())
}
pub fn text_font() -> SharedString {
    FONTS.get().map(|f| f.1.clone()).unwrap_or_else(|| "Segoe UI".into())
}
/// Figures that line up in columns.
pub fn tabular() -> FontFeatures {
    static F: OnceLock<FontFeatures> = OnceLock::new();
    F.get_or_init(|| FontFeatures(std::sync::Arc::new(vec![("tnum".into(), 1)]))).clone()
}

// ───────── layout ─────────
pub fn row() -> Div {
    div().flex().flex_row().items_center().gap(px(S8)).min_w_0()
}
pub fn col() -> Div {
    div().flex().flex_col().gap(px(S8)).min_w_0()
}
/// A page: its sections, one below the other.
pub fn page() -> Div {
    col().gap(px(S48))
}
/// The page's thought in display type, and the line that explains it.
pub fn page_head(lead: impl IntoElement, note: impl Into<SharedString>) -> Div {
    let note: SharedString = note.into();
    col().gap(px(S12)).child(lead).when(!note.is_empty(), |d| d.child(body(note).max_w(px(620.)).text_color(c(SOFT))))
}
/// A group with a heading and, if it needs one, a sentence about it. Add content with `.child`.
pub fn section(heading: impl IntoElement, note: Option<SharedString>) -> Div {
    col().gap(px(S12)).child(col().gap(px(S4)).child(title(heading)).children(note.map(|n| small(n).max_w(px(620.)))))
}
/// Rows with a hairline between them.
pub fn rows(items: impl IntoIterator<Item = impl IntoElement>) -> Div {
    let mut d = col().gap(px(0.));
    for (i, it) in items.into_iter().enumerate() {
        d = d.when(i > 0, |d| d.child(div().h(px(1.)).flex_none().bg(c(LINE)))).child(it);
    }
    d
}
/// A row that isn't clickable.
pub fn plain_row() -> Div {
    row().gap(px(S16)).py(px(14.)).min_h(px(52.))
}
/// A line of a table.
pub fn slim_row() -> Div {
    plain_row().py(px(S8)).min_h(px(38.))
}
/// A clickable row. Its fill reaches past the text edge so the text stays aligned with the page.
pub fn press_row(id: impl Into<ElementId>) -> Stateful<Div> {
    plain_row().id(id).mx(px(-BLEED)).px(px(BLEED)).rounded(px(R_CTRL)).cursor_pointer().hover(|d| d.bg(wash())).active(|d| d.bg(ca(0xffffff, 0.07)))
}
/// The one thing on the page to act on. Its text lines up with the rest of the page; the surface reaches outwards.
pub fn object() -> Div {
    col().gap(px(S16)).mx(px(-S24)).p(px(S24)).bg(c(SURFACE)).rounded(px(R_CARD))
}

// ───────── type ─────────
/// Display type.
pub fn lead(t: impl IntoElement) -> Div {
    lead_box().child(t)
}
fn lead_box() -> Div {
    div().min_w_0().font_family(display_font()).font_weight(DISPLAY_WEIGHT).text_size(px(T_DISPLAY)).line_height(px(44.)).text_color(c(INK)).font_features(tabular())
}
/// One answer, as large as it gets.
pub fn hero(t: impl IntoElement, size: f32, hex: u32) -> Div {
    lead_box().text_size(px(size)).line_height(px((size * 1.15).round())).text_color(c(hex)).child(t)
}
/// Display type in several inks, as one wrapping sentence.
pub fn says<S: AsRef<str>>(parts: &[(S, u32)]) -> Div {
    lead_box().child(inks(parts))
}
/// One wrapping piece of text in several inks.
pub fn inks<S: AsRef<str>>(parts: &[(S, u32)]) -> StyledText {
    let mut s = String::new();
    let mut hl = vec![];
    for (t, h) in parts {
        let a = s.len();
        s.push_str(t.as_ref());
        hl.push((a..s.len(), HighlightStyle { color: Some(c(*h)), ..Default::default() }));
    }
    StyledText::new(s).with_highlights(hl)
}
/// Heading of a section or of the object.
pub fn title(t: impl IntoElement) -> Div {
    div().min_w_0().font_family(display_font()).text_size(px(T_TITLE)).line_height(px(28.)).text_color(c(INK)).child(t)
}
pub fn body(t: impl IntoElement) -> Div {
    div().min_w_0().text_size(px(T_BODY)).line_height(px(22.)).text_color(c(INK)).child(t)
}
/// Explanations and second lines.
pub fn small(t: impl IntoElement) -> Div {
    div().min_w_0().text_size(px(T_SMALL)).line_height(px(19.)).text_color(c(SOFT)).child(t)
}
/// Labels of numbers and columns.
pub fn label(t: impl IntoElement) -> Div {
    small(t).text_color(c(FAINT))
}
/// A line in the details of something: readable, small.
pub fn fact(t: impl IntoElement) -> Div {
    small(t).text_color(c(INK))
}
/// "3 items"
pub fn plural(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}
/// "four", "12"
pub fn count(n: usize) -> String {
    ["no", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten"].get(n).map(|s| s.to_string()).unwrap_or_else(|| n.to_string())
}
/// "Fire 16% — aim for 75%" → "Fire 16%. Aim for 75%".
pub fn sentences(t: &str) -> String {
    let parts: Vec<String> = t.split(" — ").enumerate().map(|(i, p)| if i == 0 { p.trim_end_matches('.').to_string() } else { cap(p) }).collect();
    if parts.len() == 1 { t.to_string() } else { parts.join(". ") }
}
/// A number with its label underneath.
pub fn figure(value: impl IntoElement, what: impl IntoElement, hex: u32) -> Div {
    col()
        .gap(px(2.))
        .flex_none()
        .child(div().font_family(display_font()).font_weight(DISPLAY_WEIGHT).text_size(px(28.)).line_height(px(36.)).font_features(tabular()).text_color(c(hex)).child(value))
        .child(label(what))
}
/// Figures side by side; they wrap when the window is narrow.
pub fn figures(items: impl IntoIterator<Item = Div>) -> Div {
    div().flex().flex_row().flex_wrap().gap_x(px(S32)).gap_y(px(S24)).min_w_0().children(items)
}
/// What the page's main thing is worth: gains in green, what it costs after them. Short form: damage, tankiness and
/// speed, without the crumbs. `all`: resistances and requirements too.
pub fn gain(d: &Delta, all: bool) -> Div {
    changes(d, all, "", GOOD, "")
}
/// `gain` (`main`) or `gain_end`, with quiet words before the first part: "up to +96% damage".
pub fn gain_led(d: &Delta, lead: &'static str, main: bool) -> Div {
    if main { changes(d, false, "", GOOD, lead) } else { changes(d, false, "", INK, lead).flex_none().max_w(px(290.)).justify_end().text_right() }
}
/// The same inside a list, in ink; or a few quiet words when nothing measurable changes.
pub fn gain_or(d: &Delta, all: bool, none: &'static str) -> Div {
    changes(d, all, none, INK, "")
}
/// Next to a big change, a percent or two is noise.
pub const CRUMB: f64 = 2.5;
fn changes(d: &Delta, all: bool, none: &'static str, good_ink: u32, lead: &'static str) -> Div {
    let (good, bad) = if all {
        phrases(d, true)
    } else {
        let mut k = Delta { attr_problems: vec![], spirit_problem: None, ..d.clone() };
        let top = k.dps_pct.abs().max(k.ehp_pct.abs());
        for v in [&mut k.dps_pct, &mut k.ehp_pct, &mut k.ms_pct] {
            if v.abs() < CRUMB && top >= 10.0 {
                *v = 0.0;
            }
        }
        let (g, b) = phrases(&k, false);
        // resistances are all it changes: say so
        if g.is_empty() && b.is_empty() { phrases(&k, true) } else { (g, b) }
    };
    // each part stays whole; parts wrap, on the side the text is aligned to
    let base = div().flex().flex_row().flex_wrap().gap_x(px(S12)).min_w_0().text_size(px(T_BODY)).line_height(px(22.)).font_features(tabular());
    if good.is_empty() && bad.is_empty() {
        return base.text_color(c(FAINT)).child(none);
    }
    let (mut parts, bad): (Vec<_>, Vec<_>) = (good.into_iter().map(|t| (t, good_ink)).collect(), bad.into_iter().map(|t| (t, SOFT)).collect());
    // a change for the worse says so first
    parts.splice(if d.value < 0.0 { 0..0 } else { parts.len()..parts.len() }, bad);
    base.children(parts.into_iter().enumerate().map(|(i, (t, h))| div().min_w_0().child(inks(&[(if i == 0 { lead } else { "" }, SOFT), (minus_sign(&t).as_str(), h)]))))
}
/// "-2% damage" → "−2% damage"
pub fn minus_sign(t: &str) -> String {
    if t.starts_with('-') { t.replacen('-', "−", 1) } else { t.to_string() }
}
/// The parts of a stored change ("damage +12%, tankiness -2%"), biggest first and without the crumbs: "+12% damage".
pub fn change_parts(t: &str) -> Vec<String> {
    let mut v: Vec<(f64, String)> = t
        .split(", ")
        .filter(|p| !p.is_empty() && *p != "no real change")
        .map(|p| {
            // "damage +12%" or "+12% damage"
            let p = match p.rsplit_once(' ').filter(|(_, n)| n.starts_with(['+', '-'])) {
                Some((what, n)) => format!("{n} {what}"),
                None => p.to_string(),
            };
            let p = if p.ends_with(" movement") { p + " speed" } else { p };
            let n = p.split('%').next().and_then(|n| n.parse::<f64>().ok()).unwrap_or(0.0);
            (n, p)
        })
        .collect();
    let top = v.iter().map(|x| x.0.abs()).fold(0.0, f64::max);
    v.retain(|x| top < 10.0 || x.0.abs() >= CRUMB);
    v.sort_by(|a, b| b.0.abs().total_cmp(&a.0.abs()));
    v.into_iter().map(|x| x.1).collect()
}
/// A stored change as text in a list: small, gains in ink.
pub fn gain_text(t: &str) -> Div {
    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .gap_x(px(S12))
        .min_w_0()
        .text_size(px(T_SMALL))
        .line_height(px(19.))
        .font_features(tabular())
        .children(change_parts(t).into_iter().map(|p| div().min_w_0().text_color(c(if p.starts_with('+') { INK } else { SOFT })).child(minus_sign(&p))))
}
/// A gain at the end of a row, aligned right, in ink.
pub fn gain_end(d: &Delta, all: bool) -> Div {
    gain_or(d, all, "").flex_none().max_w(px(236.)).justify_end().text_right()
}
/// What to do, line by line. Numbered only when the order matters.
pub fn how_lines(lines: &[String], in_order: bool) -> Div {
    let numbered = in_order && lines.len() > 1;
    let wide = if lines.len() > 9 { 20. } else { 12. };
    col().gap(px(S4)).children(lines.iter().enumerate().map(|(i, h)| {
        row().items_start().gap(px(S12)).when(numbered, |r| r.child(body(format!("{}", i + 1)).w(px(wide)).flex_none().text_color(c(FAINT)).font_features(tabular()))).child(body(h.clone()).flex_1())
    }))
}
/// Somewhere to type or paste: the surface itself is the field, its button at the bottom left. A focus ring is all it needs.
pub fn pad(input: &Entity<gpui_kit::component::input::TextareaState>, h: f32, focused: bool, actions: impl IntoElement) -> Div {
    use gpui_kit::component::input::Textarea;
    col()
        .gap(px(S16))
        .mx(px(-S24))
        // (one less than the page's 24: the ring takes a pixel)
        .p(px(S24 - 1.))
        .pt(px(S16))
        .bg(c(SURFACE))
        .rounded(px(R_CARD))
        .border_1()
        .border_color(if focused { ca(INK, 0.28) } else { ca(INK, 0.0) })
        // the library's own padding is taken back, so what you type starts on the page's left edge
        .child(div().mx(px(-10.)).child(Textarea::new(input).appearance(false).bordered(false).h(px(h))))
        .child(actions)
}
/// One line that needs attention: a small mark, then text that wraps.
pub fn note(tn: Tone, t: impl IntoElement) -> Div {
    row().items_start().gap(px(S12)).child(div().size(px(6.)).mt(px(8.5)).rounded_full().flex_none().bg(tone(tn))).child(div().flex_1().min_w_0().text_size(px(T_BODY)).line_height(px(22.)).text_color(c(INK)).child(t))
}
/// `note` in small type, for the card over the game and for lists of points.
pub fn caution(tn: Tone, t: impl IntoElement) -> Div {
    row().items_start().gap(px(S8)).child(div().size(px(6.)).mt(px(6.5)).rounded_full().flex_none().bg(tone(tn))).child(div().flex_1().min_w_0().child(t))
}
/// Work in progress, said quietly.
pub fn working(t: impl IntoElement) -> Div {
    row().gap(px(S8)).child(gpui_kit::component::spinner::Spinner::new().small()).child(small(t))
}
/// Share of something, 0..1.
pub fn progress(frac: f32, width: f32) -> Div {
    let f = frac.clamp(0.0, 1.0);
    div().w(px(width)).h(px(3.)).flex_none().rounded_full().bg(c(LINE)).child(div().h_full().w(px((width * f).max(if f > 0.0 { 3.0 } else { 0.0 }))).rounded_full().bg(c(SOFT)))
}

// ───────── controls ─────────
/// The page's one main action.
pub fn primary(id: impl Into<ElementId>, text: impl Into<SharedString>) -> Button {
    Button::new(id).primary().label(text).cursor_pointer().h(px(36.)).px(px(S16)).font_weight(FontWeight::MEDIUM)
}
/// Any other action.
pub fn quiet(id: impl Into<ElementId>, text: impl Into<SharedString>) -> Button {
    Button::new(id).secondary().label(text).cursor_pointer().h(px(36.)).px(px(S16))
}
/// An action that reads like text. Lines up with the text around it.
pub fn link(id: impl Into<ElementId>, text: impl Into<SharedString>) -> Button {
    Button::new(id).text().label(text).cursor_pointer().h(px(36.))
}
/// Button states with the right cursor.
pub trait Busy: Sized {
    /// Working: shows it, ignores clicks.
    fn busy(self, on: bool) -> Self;
    /// Can't be used now.
    fn blocked(self, on: bool) -> Self;
}
impl Busy for Button {
    fn busy(self, on: bool) -> Self {
        self.loading(on).when(on, |b| b.cursor_default())
    }
    fn blocked(self, on: bool) -> Self {
        self.disabled(on).when(on, |b| b.cursor_not_allowed())
    }
}
/// A few choices of one thing.
pub fn segmented<K: Clone + PartialEq + 'static>(id: &str, options: &[(K, &str)], current: &K, pick: impl Fn(&K, &mut Window, &mut App) + 'static) -> Div {
    let pick = std::rc::Rc::new(pick);
    // (see-through, so the track shows on the background and on a surface alike)
    div().flex().flex_row().flex_none().p(px(2.)).gap(px(2.)).rounded(px(R_CTRL + 2.)).bg(ca(0xffffff, 0.05)).children(options.iter().enumerate().map(|(i, (k, text))| {
        let on = k == current;
        let (k, pick) = (k.clone(), pick.clone());
        div()
            .id(SharedString::from(format!("{id}-{i}")))
            .h(px(32.))
            .min_w(px(36.))
            .px(px(S12))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(R_CTRL))
            .text_size(px(14.))
            .font_features(tabular())
            .cursor_pointer()
            .whitespace_nowrap()
            .when(on, |d| d.bg(ca(0xffffff, 0.10)).text_color(c(INK)))
            .when(!on, |d| d.text_color(c(SOFT)).hover(|d| d.text_color(c(INK))))
            .child(text.to_string())
            .on_click(move |_, w, cx| pick(&k, w, cx))
    }))
}
/// The box of a checklist.
pub fn tick(on: bool) -> Div {
    div()
        .size(px(18.))
        .flex_none()
        .rounded(px(5.))
        .flex()
        .items_center()
        .justify_center()
        .when(on, |d| d.bg(c(EDGE)).child(icon(Ico::Check, 13., c(INK))))
        .when(!on, |d| d.border_1().border_color(c(EDGE)))
}
/// Mark at the end of a row that is one of a few to choose from: a ring, filled for the one in use.
pub fn pick(on: bool) -> Div {
    let ring = div().size(px(18.)).flex_none().rounded_full().flex().items_center().justify_center().border_1();
    if on { ring.border_color(c(SOFT)).child(div().size(px(8.)).rounded_full().bg(c(INK))) } else { ring.border_color(c(EDGE)) }
}
/// Mark at the end of a row that opens.
pub fn chevron(open: bool) -> gpui_kit::component::Icon {
    icon(if open { Ico::ChevronUp } else { Ico::ChevronDown }, 16., c(FAINT))
}
/// Mark at the end of a row that leads to another page.
pub fn arrow() -> gpui_kit::component::Icon {
    icon(Ico::ArrowRight, 16., c(FAINT))
}
/// Nothing here yet: what this page will do, and the way to get there.
pub fn empty(heading: impl IntoElement, text: impl Into<SharedString>) -> Div {
    page_head(lead(heading), text)
}
/// Longer explanation on hover.
pub struct TipView(pub SharedString);
impl Render for TipView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().max_w(px(320.)).px(px(S12)).py(px(S8)).rounded(px(R_CTRL)).bg(c(RAISED)).shadow_lg().text_size(px(T_SMALL)).line_height(px(19.)).text_color(c(INK)).font_family(text_font()).child(self.0.clone())
    }
}

// ───────── icons and pictures ─────────
gpui_kit::assets::icon_assets!(pub AppIcons, [
    Shield, Gem, Swords, RefreshCw, Sparkles, Footprints, ArrowRight, HardHat, Shirt, Hand, Ribbon, CircleDot,
    FlaskConical, Star, Hexagon, Diamond, ExternalLink, ArrowLeftRight, ChevronDown, ChevronUp, Check
]);
pub use gpui_kit::assets::IconName as Ico;
/// A Lucide icon at `size` px in `color`.
pub fn icon(name: Ico, size: f32, color: Hsla) -> gpui_kit::component::Icon {
    gpui_kit::component::Icon::new(name).size(px(size)).text_color(color)
}
/// Game art on a quiet tile, else a glyph.
pub fn art_tile(p: Option<std::path::PathBuf>, fallback: Ico, size: f32) -> Div {
    let d = div().size(px(size)).flex_none().rounded(px((size * 0.2).max(4.))).bg(c(SURFACE)).flex().items_center().justify_center().overflow_hidden();
    match p {
        Some(p) => d.child(img(p).size(px(size - 6.)).object_fit(ObjectFit::Contain)),
        None => d.child(icon(fallback, size * 0.45, c(FAINT))),
    }
}
/// Glyph for an equipment slot (engine slot names: "Weapon 1", "Helmet", "Ring 1", …).
pub fn slot_icon(slot: &str) -> Ico {
    let s = slot.to_lowercase();
    if s.starts_with("weapon 2") || s.contains("offhand") {
        Ico::Shield
    } else if s.starts_with("weapon") {
        Ico::Swords
    } else if s.contains("helm") {
        Ico::HardHat
    } else if s.contains("body") {
        Ico::Shirt
    } else if s.contains("glove") {
        Ico::Hand
    } else if s.contains("boot") {
        Ico::Footprints
    } else if s.contains("belt") {
        Ico::Ribbon
    } else if s.contains("amulet") {
        Ico::Gem
    } else if s.contains("ring") {
        Ico::CircleDot
    } else if s.contains("flask") || s.contains("charm") {
        Ico::FlaskConical
    } else {
        Ico::Diamond
    }
}

/// Map the component library's theme (inputs, switches, buttons, scrollbars, menus) onto our tokens.
pub(crate) fn apply_theme(cx: &mut App) {
    load_fonts(cx);
    let white = |a: f32| ca(0xffffff, a);
    let t = Theme::global_mut(cx);
    t.font_family = text_font();
    t.radius = px(R_CTRL);
    t.radius_lg = px(R_CARD);
    t.shadow = false;
    let k = &mut t.colors;
    k.background = c(BG);
    k.foreground = c(INK);
    k.border = c(LINE);
    k.input = c(EDGE);
    k.ring = ca(INK, 0.55);
    k.caret = c(INK);
    k.selection = white(0.18);
    k.muted = c(SURFACE);
    k.muted_foreground = c(SOFT);
    k.accent = white(0.09);
    k.accent_foreground = c(INK);
    k.popover = c(RAISED);
    k.popover_foreground = c(INK);
    let (hover, down) = (c(0xf1d8a8), c(0xd9ba80));
    // switches and checkboxes: a lighter track is all they need; the accent is for the page's one button
    k.primary = c(0x84848d);
    k.primary_hover = c(0x92929b);
    k.primary_active = c(0x75757e);
    k.primary_foreground = c(BG);
    k.button_primary = c(ACCENT);
    k.button_primary_hover = hover;
    k.button_primary_active = down;
    k.button_primary_foreground = c(ON_ACCENT);
    // fills are white at low opacity, so a button sits on the background and on a surface alike
    k.secondary = white(0.08);
    k.secondary_hover = white(0.12);
    k.secondary_active = white(0.16);
    k.secondary_foreground = c(INK);
    k.button = white(0.08);
    k.button_hover = white(0.12);
    k.button_active = white(0.16);
    k.button_foreground = c(INK);
    k.button_secondary = white(0.08);
    k.button_secondary_hover = white(0.12);
    k.button_secondary_active = white(0.16);
    k.button_secondary_foreground = c(INK);
    k.switch = c(EDGE);
    k.switch_thumb = c(0xffffff);
    k.scrollbar = ca(BG, 0.0);
    k.scrollbar_thumb = white(0.14);
    k.scrollbar_thumb_hover = white(0.26);
    k.list_hover = white(0.045);
    k.list_active = white(0.09);
    k.list_active_border = white(0.0);
    k.link = c(INK);
    k.link_hover = c(INK);
    k.window_border = c(LINE);
    k.progress_bar = c(SOFT);
    k.slider_bar = c(SOFT);
    k.slider_thumb = c(INK);
    k.success = c(GOOD);
    k.danger = c(BAD);
    k.warning = c(WARN);
    k.info = c(SOFT);
    // components read these derived tokens, not the colours directly
    t.tokens = gpui_kit::component::ThemeTokens::from(&t.colors);
}

/// Colour of a small mark. Only problems and gains have one.
pub fn tone(t: Tone) -> Hsla {
    c(match t {
        Tone::Red => BAD,
        Tone::Orange => WARN,
        Tone::Teal | Tone::Green => GOOD,
        _ => FAINT,
    })
}

#[cfg(test)]
mod tests {
    use super::change_parts;
    #[test]
    fn stored_changes_lead_with_what_matters() {
        assert_eq!(change_parts("damage -24%, tankiness +1%"), ["-24% damage"]);
        assert_eq!(change_parts("+14% fire resistance, -2% damage, -11% tankiness"), ["+14% fire resistance", "-11% tankiness"]);
        assert_eq!(change_parts("tankiness +2%, damage +3%"), ["+3% damage", "+2% tankiness"]);
        assert!(change_parts("no real change").is_empty());
    }
}
