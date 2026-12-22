//! Main window: header, tabs, content, toasts.
use gpui_kit::component::button::*;
use gpui_kit::component::input::{InputState, TextareaState};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::*;
use gpui_kit::prelude::FluentBuilder;
#[allow(unused_imports)]
use gpui_kit::component::{Disableable, Selectable, Sizable};

use super::store::Store;
use super::tree::TreeView;
use super::*;
use crate::assess::Tab;
use crate::combat::dps_of;

pub struct MainView {
    pub store: Entity<Store>,
    pub plan_input: Entity<TextareaState>,
    pub char_input: Entity<TextareaState>,
    pub item_input: Entity<TextareaState>,
    pub key_input: Entity<InputState>,
    pub session_input: Entity<InputState>,
    pub log_input: Entity<InputState>,
    pub level_input: Entity<InputState>,
    pub gear_input: Entity<TextareaState>,
    pub tree_view: Entity<TreeView>,
    pub chat_input: Entity<TextareaState>,
    pub profile_input: Entity<InputState>,
    pub update_input: Entity<InputState>,
    pub expanded: std::collections::HashSet<String>,
}

pub const NAV: &[(&str, &[Tab])] = &[
    ("Play", &[Tab::Home, Tab::Item, Tab::Journey, Tab::Coach]),
    ("Character", &[Tab::Gear, Tab::Skills, Tab::Passives, Tab::Combat, Tab::Stats]),
    ("App", &[Tab::Setup]),
];

pub fn tab_icon(t: Tab) -> Ico {
    match t {
        Tab::Home => Ico::House,
        Tab::Item => Ico::ScanSearch,
        Tab::Journey => Ico::Map,
        Tab::Coach => Ico::MessageCircle,
        Tab::Gear => Ico::Shield,
        Tab::Skills => Ico::Sparkles,
        Tab::Passives => Ico::Waypoints,
        Tab::Combat => Ico::Swords,
        Tab::Stats => Ico::ChartColumn,
        Tab::Setup => Ico::Settings,
    }
}
pub fn tab_blurb(t: Tab) -> &'static str {
    match t {
        Tab::Home => "Where your character stands and what to do next.",
        Tab::Item => "Copy an item in game (Ctrl+C) to see if it's an upgrade.",
        Tab::Journey => "Campaign rewards, passive points, what's coming up and your journal.",
        Tab::Coach => "Ask anything — answers are checked with Path of Building on your character.",
        Tab::Gear => "Every slot compared with the build, what each stat is worth, and how to improve it.",
        Tab::Skills => "Your skills and supports against the build, within the sockets you have.",
        Tab::Passives => "Your tree against the build. Highlighted nodes are the best next points.",
        Tab::Combat => "How your damage and defences actually work.",
        Tab::Stats => "Your numbers next to the build's at your level.",
        Tab::Setup => "Your build, your character, the loot filter and app settings.",
    }
}

impl MainView {
    pub fn new(store: Entity<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |_, _, cx| cx.notify()).detach();
        // the component library re-applies its theme when a window opens; put our colours back
        super::apply_theme(cx);
        cx.observe_window_appearance(window, |_, _, cx| super::apply_theme(cx)).detach();
        let st = store.read(cx).st.clone();
        let ta = |ph: &str, v: &str, window: &mut Window, cx: &mut Context<Self>| {
            let (ph, v) = (ph.to_string(), v.to_string());
            cx.new(|cx| TextareaState::new(window, cx).placeholder(ph).default_value(v))
        };
        let plan_input = ta("Paste a Path of Building code or a build link (Maxroll, pobb.in, poe.ninja, …)", "", window, cx);
        let char_input = ta("Paste your character's PoB code (PoB → Import from account → Export)", &st.char_text, window, cx);
        let item_input = ta("Hover an item in game, press Ctrl+C, paste it here (Ctrl+V)", &st.candidate, window, cx);
        let gear_input = ta("Optional: paste items you wear (one Ctrl+C each, separated by an empty line)", "", window, cx);
        let key_input = cx.new(|cx| InputState::new(window, cx).placeholder("sk-ant-…").masked(true));
        let session_input = cx.new(|cx| InputState::new(window, cx).placeholder("POESESSID value").masked(true));
        let log_input = cx.new(|cx| InputState::new(window, cx).placeholder("…\\Path of Exile 2\\logs\\Client.txt"));
        let level_input = cx.new(|cx| InputState::new(window, cx).default_value(format!("{}", st.level)));
        let tree_view = cx.new(|cx| TreeView::new(store.clone(), cx));
        let chat_input = ta("Ask anything about your character, gear, skills or the build — or paste an item and ask about it", "", window, cx);
        let profile_input = cx.new(|cx| InputState::new(window, cx).placeholder("Name for this setup"));
        let update_input = cx.new(|cx| InputState::new(window, cx).placeholder("owner/repo on GitHub, or a folder with a newer build").default_value(crate::selfupdate::source().unwrap_or_default()));
        MainView { store, plan_input, char_input, item_input, key_input, session_input, log_input, level_input, gear_input, tree_view, chat_input, profile_input, update_input, expanded: Default::default() }
    }

    /// Left navigation: brand, character card, grouped pages, status + overlay toggle at the bottom.
    fn sidebar(&self, s: &Store) -> impl IntoElement {
        let store = self.store.clone();
        let you = s.analysis.as_ref().and_then(|a| a.you.as_ref());
        let brand = row()
            .gap_2p5()
            .px_2()
            .child(div().size(px(28.)).rounded(px(7.)).bg(ca(GOLD, 0.16)).flex().items_center().justify_center().child(icon(Ico::Gem, 16., c(GOLD))))
            .child(col().gap_0().child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(c(TEXT)).child("PoE2 Assistant")).child(div().text_xs().text_color(c(FAINT)).child("Levelling companion")));

        let who: AnyElement = match you {
            Some(y) => {
                let plan = s.analysis.as_ref().and_then(|a| a.plan.as_ref()).map(|p| p.name.clone());
                div()
                    .p_3()
                    .rounded(px(R_CARD))
                    .bg(c(PANEL))
                    .border_1()
                    .border_color(c(BORDER))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(row().justify_between().child(div().min_w_0().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(c(TEXT)).child(y.state.who().to_string())).child(pill(format!("Lv {}", y.state.level), Tone::Gold)))
                    .child(
                        row()
                            .gap_3()
                            .child(row().gap_1().child(icon(Ico::Swords, 12., c(MUTED))).child(div().text_xs().text_color(c(MUTED)).child(crate::assess::fmt_num(Some(dps_of(&y.state.stats)), 0))))
                            .child(row().gap_1().child(icon(Ico::Heart, 12., c(MUTED))).child(div().text_xs().text_color(c(MUTED)).child(crate::assess::fmt_num(y.state.stats.get("Life"), 0)))),
                    )
                    .children(plan.map(|p| div().min_w_0().text_xs().text_color(c(FAINT)).truncate().child(format!("Following {p}"))))
                    .into_any_element()
            }
            None => div().px_2().child(muted("No character yet")).into_any_element(),
        };
        // quick switch between saved setups
        let profiles: Option<AnyElement> = (s.st.profiles.len() >= 2).then(|| {
            let mut r = col().gap_0p5().child(div().px_2().pb_1().child(eyebrow("Setups")));
            for p in &s.st.profiles {
                let active = s.st.active_profile == p.name;
                let n = p.name.clone();
                let st2 = store.clone();
                r = r.child(
                    div()
                        .id(SharedString::from(format!("sb-pf-{}", p.name)))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .px_2p5()
                        .py_1()
                        .rounded(px(R_CTRL))
                        .cursor_pointer()
                        .text_xs()
                        .text_color(if active { c(TEXT) } else { c(MUTED) })
                        .when(!active, |d| d.hover(|d| d.bg(c(PANEL))))
                        .child(icon(Ico::Users, 12., if active { c(GOLD) } else { c(FAINT) }))
                        .child(div().flex_1().min_w_0().truncate().child(p.name.clone()))
                        .on_click(move |_, _, cx| st2.update(cx, |s, cx| s.switch_profile(&n, cx))),
                );
            }
            r.into_any_element()
        });

        let mut nav = col().gap_0p5();
        for (group, tabs) in NAV {
            nav = nav.child(div().px_2().pt_4().pb_1().child(eyebrow(*group)));
            for &t in *tabs {
                let active = s.tab == t;
                let st2 = store.clone();
                let badge = match t {
                    Tab::Journey => s.analysis.as_ref().and_then(|a| crate::journey::points_check(a, &s.st.act, &s.rewards_done())).filter(|p| p.unspent > 0).map(|p| p.unspent.to_string()),
                    _ => None,
                };
                nav = nav.child(
                    div()
                        .id(SharedString::from(format!("nav-{}", t.label())))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2p5()
                        .px_2p5()
                        .py(px(7.))
                        .rounded(px(R_CTRL))
                        .cursor_pointer()
                        .text_sm()
                        .when(active, |d| d.bg(ca(GOLD, 0.10)).text_color(c(TEXT)).font_weight(FontWeight::MEDIUM))
                        .when(!active, |d| d.text_color(c(MUTED)).hover(|d| d.bg(c(PANEL)).text_color(c(TEXT))))
                        .child(icon(tab_icon(t), 16., if active { c(GOLD) } else { c(FAINT) }))
                        .child(div().flex_1().min_w_0().child(t.label()))
                        .children(badge.map(|b| pill(b, Tone::Orange)))
                        .on_click(move |_, _, cx| st2.update(cx, |s, cx| s.set_tab(t, cx))),
                );
            }
        }

        let status: AnyElement = if s.busy {
            row().child(Spinner::new().small()).child(div().text_xs().text_color(c(MUTED)).child("Calculating…")).into_any_element()
        } else if let Some(e) = &s.error {
            row().items_start().child(dot(Tone::Red)).child(div().min_w_0().text_xs().text_color(tone(Tone::Red)).child(e.chars().take(90).collect::<String>())).into_any_element()
        } else if s.analysis.is_some() {
            let acct = (s.svc.account.connected() && s.st.use_account).then(|| s.svc.account.poe().last_sync.map(ago)).flatten();
            row().child(dot(Tone::Green)).child(div().min_w_0().text_xs().text_color(c(MUTED)).child(match acct {
                Some(t) => format!("Up to date · synced {t}"),
                None => "Up to date".into(),
            })).into_any_element()
        } else {
            row().child(dot(Tone::Orange)).child(div().text_xs().text_color(c(MUTED)).child("Not set up yet")).into_any_element()
        };
        let st_ov = store.clone();
        let overlay = div()
            .id("nav-overlay")
            .flex()
            .flex_row()
            .items_center()
            .gap_2p5()
            .px_2p5()
            .py(px(7.))
            .rounded(px(R_CTRL))
            .cursor_pointer()
            .text_sm()
            .text_color(c(MUTED))
            .hover(|d| d.bg(c(PANEL)).text_color(c(TEXT)))
            .child(icon(if s.overlay_visible { Ico::Eye } else { Ico::EyeOff }, 16., c(FAINT)))
            .child(div().flex_1().whitespace_nowrap().child(if s.overlay_visible { "Overlay on" } else { "Overlay off" }))
            .child(div().text_xs().text_color(c(FAINT)).child("Ctrl+Shift+Space"))
            .on_click(move |_, _, cx| st_ov.update(cx, |s, cx| s.toggle_overlay(cx)));

        div()
            .id("sidebar")
            .w(px(236.))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .bg(c(SIDEBAR))
            .border_r_1()
            .border_color(c(BORDER))
            .px_3()
            .pt_4()
            .pb_3()
            .gap_4()
            .child(brand)
            .child(who)
            .children(profiles)
            .child(div().id("nav-scroll").flex_1().min_w_0().min_h_0().overflow_y_scroll().child(nav))
            .child(col().gap_2().pt_3().border_t_1().border_color(c(BORDER)).child(overlay).child(div().px_2p5().child(status)))
    }

    /// Page title, one-line description and the page's actions.
    fn page_header(&self, s: &Store) -> impl IntoElement {
        let store = self.store.clone();
        let mut actions = row().flex_none();
        if s.svc.account.connected() && s.st.use_account {
            let st2 = store.clone();
            actions = actions.child(Button::new("sync").cursor_pointer().small().outline().icon(Ico::RefreshCw).label(if s.syncing { "Updating…" } else { "Update from game" }).loading(s.syncing).on_click(move |_, _, cx| st2.update(cx, |s, cx| s.sync_now(cx))));
        }
        let st2 = store.clone();
        actions = actions.child(Button::new("recalc").cursor_pointer().small().ghost().label("Recalculate").loading(s.busy).on_click(move |_, _, cx| st2.update(cx, |s, cx| s.analyze(cx))));
        row()
            .justify_between()
            .items_end()
            .px_8()
            .pt_6()
            .pb_4()
            .child(col().flex_1().gap_1().child(div().min_w_0().text_2xl().font_weight(FontWeight::SEMIBOLD).text_color(c(TEXT)).child(s.tab.label())).child(muted(tab_blurb(s.tab))))
            .child(actions)
    }

    fn toasts(&self, s: &Store) -> impl IntoElement {
        let store = self.store.clone();
        div().absolute().bottom_4().right_4().flex().flex_col().gap_2().w(px(380.)).children(s.toasts.iter().map(|t| {
            // long messages (errors from the trade site, file paths) wrap inside the card and are capped
            let mut msg: String = t.text.chars().take(260).collect();
            if t.text.chars().count() > 260 {
                msg.push('…');
            }
            let id = t.id;
            let st2 = store.clone();
            row()
                .items_start()
                .gap_3()
                .w_full()
                .px_4()
                .py_3()
                .rounded(px(R_CARD))
                .bg(c(PANEL2))
                .border_1()
                .border_color(c(BORDER_STRONG))
                .shadow_lg()
                .overflow_hidden()
                .cursor_pointer()
                .child(div().pt(px(6.)).flex_none().child(dot(t.tone)))
                .child(div().flex_1().min_w_0().text_sm().text_color(c(TEXT)).line_height(px(20.)).child(msg))
                .id(t.id as usize)
                .on_click(move |_, _, cx| {
                    st2.update(cx, |s, cx| {
                        s.toasts.retain(|x| x.id != id);
                        cx.notify();
                    })
                })
        }))
    }
}

/// Screenshots of the lower part of a page: shift the content up (developer builds with `shots` only).
fn shot_scroll(d: Div) -> Div {
    #[cfg(feature = "shots")]
    return d.mt(px(-(super::shots::SCROLL.load(std::sync::atomic::Ordering::Relaxed) as f32)));
    #[cfg(not(feature = "shots"))]
    d
}

pub fn ago(ms: i64) -> String {
    let s = (crate::account::now_ms() - ms) / 1000;
    match s {
        s if s < 60 => "just now".into(),
        s if s < 3600 => format!("{} min ago", s / 60),
        s if s < 86400 => format!("{} h ago", s / 3600),
        s => format!("{} days ago", s / 86400),
    }
}

impl Render for MainView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.clone();
        let s = store.read(cx);
        let tab = s.tab;
        let sidebar = self.sidebar(s).into_any_element();
        let s = store.read(cx);
        let page_header = self.page_header(s).into_any_element();
        let toasts = self.toasts(s).into_any_element();
        let body: AnyElement = match tab {
            Tab::Passives => div().flex_1().min_w_0().min_h_0().px_8().pb_6().child(self.passives(window, cx)).into_any_element(),
            _ => {
                let content = match tab {
                    Tab::Home => self.home(cx),
                    Tab::Item => self.item_tab(cx),
                    Tab::Combat => self.combat_tab(cx),
                    Tab::Gear => self.gear_tab(cx),
                    Tab::Skills => self.skills_tab(cx),
                    Tab::Stats => self.stats_tab(cx),
                    Tab::Setup => self.setup_tab(cx),
                    Tab::Journey => self.journey_tab(cx),
                    Tab::Coach => self.coach_tab(cx),
                    Tab::Passives => unreachable!(),
                };
                div().id("content").flex_1().min_w_0().min_h_0().overflow_y_scrollbar().child(div().px_8().pb_8().max_w(px(1180.)).map(shot_scroll).child(content)).into_any_element()
            }
        };
        div().min_w_0()
            .size_full()
            .relative()
            .flex()
            .flex_row()
            .bg(c(BG))
            .text_color(c(TEXT))
            .child(sidebar)
            .child(div().flex_1().min_w_0().h_full().flex().flex_col().child(page_header).child(body))
            .child(toasts)
    }
}
