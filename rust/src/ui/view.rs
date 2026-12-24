//! Main window: the rail, the page, toasts, and what's opened on a page.
use gpui_kit::component::button::*;
use gpui_kit::component::input::{InputState, TextareaState};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::*;
use gpui_kit::prelude::FluentBuilder;
#[allow(unused_imports)]
use gpui_kit::component::{Disableable, Selectable, Sizable};

use super::store::Store;
use super::tree::TreeView;
use super::*;
use crate::assess::Tab;

pub struct MainView {
    pub store: Entity<Store>,
    pub plan_input: Entity<TextareaState>,
    pub char_input: Entity<TextareaState>,
    pub item_input: Entity<TextareaState>,
    pub key_input: Entity<InputState>,
    pub session_input: Entity<InputState>,
    pub log_input: Entity<InputState>,
    pub level_input: Entity<InputState>,
    pub tree_view: Entity<TreeView>,
    pub chat_input: Entity<TextareaState>,
    pub profile_input: Entity<InputState>,
    pub update_input: Entity<InputState>,
    /// what the player opened, by key: a slot name, "step-…", "shop", … (survives re-renders and page changes)
    pub expanded: std::collections::HashSet<String>,
    opened_at: std::collections::HashMap<String, std::time::Instant>,
    /// how far each page is scrolled
    scroll: std::collections::HashMap<Tab, ScrollHandle>,
    /// the row a click elsewhere leads to: brought to the top of its page the next time it's drawn
    target: Option<(Tab, String)>,
    /// Home's choice between resistances and damage as it was drawn last (rows, or one line), and since when
    pub(super) way_shown: (Option<(bool, bool)>, std::time::Instant),
    /// the check the paste field shows (`Store::check_no`)
    pasted_no: u64,
}

const RAIL: f32 = 208.;
/// The rail: what you do while playing, then your character, then the app.
const NAV: &[&[Tab]] = &[&[Tab::Home, Tab::Item, Tab::Journey, Tab::Coach], &[Tab::Gear, Tab::Skills, Tab::Passives, Tab::Stats], &[Tab::Setup]];

impl MainView {
    pub fn new(store: Entity<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |_, _, cx| cx.notify()).detach();
        // the component library re-applies its theme when a window opens; put our colours back
        super::apply_theme(cx);
        // nothing moves while another window is in front: a spinner behind the game would draw this whole window again and again
        cx.set_reduce_motion(!window.is_window_active());
        cx.observe_window_activation(window, |_, window, cx| cx.set_reduce_motion(!window.is_window_active())).detach();
        cx.observe_window_appearance(window, |_, _, cx| super::apply_theme(cx)).detach();
        let st = store.read(cx).st.clone();
        let ta = |ph: &str, v: &str, window: &mut Window, cx: &mut Context<Self>| {
            let (ph, v) = (ph.to_string(), v.to_string());
            cx.new(|cx| TextareaState::new(window, cx).placeholder(ph).default_value(v))
        };
        let plan_input = ta("Link or code", "", window, cx);
        let char_input = ta("Path of Building: Import from account, then Export", &st.char_text, window, cx);
        let item_input = ta("Paste an item here", "", window, cx);
        let key_input = cx.new(|cx| InputState::new(window, cx).placeholder("sk-ant-…").masked(true));
        let session_input = cx.new(|cx| InputState::new(window, cx).placeholder("POESESSID").masked(true));
        let log_input = cx.new(|cx| InputState::new(window, cx).placeholder("…\\Path of Exile 2\\logs\\Client.txt"));
        let level_input = cx.new(|cx| InputState::new(window, cx).default_value(format!("{}", st.level)));
        let tree_view = cx.new(|cx| TreeView::new(store.clone(), cx));
        let chat_input = ta("Your question", "", window, cx);
        let profile_input = cx.new(|cx| InputState::new(window, cx).placeholder("A name for it"));
        let update_input = cx.new(|cx| InputState::new(window, cx).placeholder("owner/repo, or a folder").default_value(crate::selfupdate::source().unwrap_or_default()));
        MainView { store, plan_input, char_input, item_input, key_input, session_input, log_input, level_input, tree_view, chat_input, profile_input, update_input, expanded: Default::default(), opened_at: Default::default(), scroll: Default::default(), target: None, way_shown: (None, std::time::Instant::now()), pasted_no: 0 }
    }

    // ───────── what's open ─────────
    pub fn is_open(&self, key: &str) -> bool {
        self.expanded.contains(key)
    }
    pub fn toggle(&mut self, key: &str, cx: &mut Context<Self>) {
        if !self.expanded.remove(key) {
            self.open(key);
        }
        cx.notify();
    }
    pub fn open(&mut self, key: &str) {
        self.expanded.insert(key.to_string());
        self.opened_at.insert(key.to_string(), std::time::Instant::now());
    }
    /// Go to a page: to the row `key`, opened, or to the top.
    pub fn go_to(&mut self, tab: Tab, key: Option<&str>, cx: &mut Context<Self>) {
        self.scroll.entry(tab).or_default().set_offset(Point::default());
        self.target = key.map(|k| (tab, k.to_string()));
        if let Some(k) = key {
            self.open(k);
        }
        self.store.update(cx, |s, cx| s.set_tab(tab, cx));
        cx.notify();
    }
    /// Put this inside the row `key` (which must be `relative`): when a click led here, it scrolls the page to the row.
    pub fn landing(&self, key: &str) -> Option<impl IntoElement> {
        let (tab, _) = self.target.as_ref().filter(|t| t.1 == key)?;
        let page = self.scroll.get(tab)?.clone();
        let to_row = move |b: Bounds<Pixels>, window: &mut Window, _: &mut App| {
            let (now, view) = (page.offset(), page.bounds());
            let y = (now.y - (b.top() - view.top() - px(MARGIN))).clamp(-page.max_offset().y, px(0.));
            if (y - now.y).abs() > px(1.) {
                page.set_offset(point(now.x, y));
                window.on_next_frame(|w, _| w.refresh());
            }
        };
        Some(canvas(to_row, |_, _, _, _| {}).absolute().top_0().left_0().size_full())
    }
    /// Put this inside something new on a page: when it comes in above what you're looking at, the page follows, so nothing moves.
    pub fn keep_still(&self, tab: Tab) -> Option<impl IntoElement> {
        let page = self.scroll.get(&tab)?.clone();
        let follow = move |b: Bounds<Pixels>, window: &mut Window, _: &mut App| {
            if b.top() < page.bounds().top() {
                page.set_offset(page.offset() - point(px(0.), b.size.height + px(S32)));
                window.on_next_frame(|w, _| w.refresh());
            }
        };
        Some(canvas(follow, |_, _, _, _| {}).absolute().top_0().left_0().size_full())
    }
    /// Click handler that opens / closes `key`. `me` is `cx.entity()`.
    pub fn toggler(me: &Entity<Self>, key: &str) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let (me, key) = (me.clone(), key.to_string());
        move |_, _, cx| me.update(cx, |this, cx| this.toggle(&key, cx))
    }
    /// Content that was just opened fades in; content that was already open is simply there.
    pub fn reveal(&self, key: &str, content: impl IntoElement) -> AnyElement {
        let d = div().min_w_0().child(content);
        match self.opened_at.get(key) {
            Some(t) if t.elapsed() < REVEAL * 2 => d.with_animation(SharedString::from(format!("reveal-{key}")), Animation::new(REVEAL).with_easing(ease_out_quint()), |d, t| d.opacity(t)).into_any_element(),
            _ => d.into_any_element(),
        }
    }
    /// A row that opens: its name, a line about it underneath, how it stands now at the right, and the content under it.
    pub fn fold(&self, key: &str, name: impl IntoElement, about: Option<SharedString>, state: Option<Div>, content: impl FnOnce() -> AnyElement, me: &Entity<Self>) -> Div {
        let open = self.is_open(key);
        self.opening(
            key,
            press_row(SharedString::from(format!("fold-{key}")))
                .child(col().gap(px(0.)).flex_1().child(body(name)).children(about.map(small)))
                .children(state.map(|s| s.flex_none().max_w(px(280.)).text_right()))
                .child(chevron(open)),
            content,
            me,
        )
    }
    /// The same as a line of a two-column table: what, then what about it.
    pub fn fold_line(&self, key: &str, name: impl IntoElement, about: impl IntoElement, content: impl FnOnce() -> AnyElement, me: &Entity<Self>) -> Div {
        let open = self.is_open(key);
        self.opening(key, press_row(SharedString::from(format!("fold-{key}"))).child(body(name).w(px(160.)).flex_none()).child(div().flex_1().min_w_0().child(about)).child(chevron(open)), content, me)
    }
    fn opening(&self, key: &str, head: Stateful<Div>, content: impl FnOnce() -> AnyElement, me: &Entity<Self>) -> Div {
        col().gap(px(0.)).relative().children(self.landing(key)).child(head.on_click(Self::toggler(me, key))).when(self.is_open(key), |d| d.child(self.reveal(key, div().pt(px(S8)).pb(px(S24)).child(content()))))
    }

    /// The rail: who you are, the pages, and at the bottom the overlay and whether the numbers are current.
    fn rail(&self, s: &Store, me: &Entity<Self>) -> impl IntoElement {
        let store = self.store.clone();
        let item = |id: SharedString| div().id(id).flex().flex_row().items_center().gap(px(S8)).h(px(32.)).px(px(BLEED)).rounded(px(R_CTRL)).cursor_pointer().text_size(px(T_BODY)).hover(|d| d.bg(wash()).text_color(c(INK)));

        // who you are; with several saved setups, also the way to switch between them
        let several = s.st.profiles.len() >= 2;
        let (name, about) = match s.analysis.as_ref().and_then(|a| a.you.as_ref()) {
            Some(y) => {
                let plan = s.analysis.as_ref().and_then(|a| a.plan.as_ref()).map(|p| format!(", following {}", p.name)).unwrap_or_default();
                (y.state.who().to_string(), format!("Level {}{plan}", y.state.level))
            }
            // (while it's being read, the page says so)
            None if s.error.is_some() => ("PoE2 Assistant".to_string(), "Couldn't read your character".to_string()),
            None => ("PoE2 Assistant".to_string(), if s.busy || s.syncing || s.waiting() { "" } else { "No character yet" }.to_string()),
        };
        let open = several && self.is_open("setups");
        let who = div()
            .id("who")
            .px(px(BLEED))
            .py(px(S8))
            .rounded(px(R_CTRL))
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(row().justify_between().child(body(name).flex_1().font_weight(FontWeight::MEDIUM)).when(several, |r| r.child(chevron(open))))
            // two lines are kept free, so the pages below don't move when the character arrives
            .child(label(about).min_h(px(38.)))
            .when(several, |d| d.cursor_pointer().hover(|d| d.bg(wash())).on_click(Self::toggler(me, "setups")));
        let setups = open.then(|| {
            self.reveal(
                "setups",
                col().gap(px(0.)).children(s.st.profiles.iter().map(|p| {
                    let (n, st2) = (p.name.clone(), store.clone());
                    let on = s.st.active_profile == p.name;
                    item(SharedString::from(format!("setup-{}", p.name)))
                        .h_auto()
                        .py(px(5.))
                        .text_color(if on { c(INK) } else { c(SOFT) })
                        .child(div().flex_1().min_w_0().text_size(px(T_SMALL)).line_height(px(20.)).child(p.name.clone()))
                        .when(on, |d| d.child(icon(Ico::Check, 14., c(SOFT))))
                        .on_click(move |_, _, cx| st2.update(cx, |s, cx| s.switch_profile(&n, cx)))
                })),
            )
        });

        let mut nav = col().gap(px(20.));
        for group in NAV {
            nav = nav.child(col().gap(px(1.)).children(group.iter().map(|&t| {
                // Stats and Combat are two views of one page
                let active = s.tab == t || (t == Tab::Stats && s.tab == Tab::Combat);
                let st2 = store.clone();
                let badge = match t {
                    Tab::Journey => s.analysis.as_ref().and_then(|a| crate::journey::points_check(a, &s.st.act, &s.rewards_done())).filter(|p| p.unspent > 0).map(|p| p.unspent.to_string()),
                    _ => None,
                };
                item(SharedString::from(format!("nav-{}", t.label())))
                    .text_color(if active { c(INK) } else { c(SOFT) })
                    .when(active, |d| d.bg(ca(0xffffff, 0.07)))
                    .child(div().flex_1().min_w_0().child(t.label()))
                    .when_some(badge, |d, b| {
                        d.child(div().flex_none().text_size(px(T_SMALL)).text_color(c(INK)).child(b)).tooltip(|_, cx| cx.new(|_| TipView("Passive points you can still spend".into())).into())
                    })
                    .on_click(move |_, _, cx| st2.update(cx, |s, cx| s.set_tab(t, cx)))
            })));
        }

        let linked = s.svc.account.connected() && s.st.use_account;
        let working = s.busy || s.syncing;
        let status = if s.syncing || (s.waiting() && s.svc.account.poe().last_error.is_none()) {
            "Reading your character…".to_string()
        } else if s.waiting() {
            "Couldn't read your character".to_string()
        } else if s.busy {
            "Calculating…".to_string()
        } else if s.error.is_some() {
            if s.analysis.is_some() { "Out of date" } else { "Couldn't calculate" }.to_string()
        } else if s.brain_busy {
            "Planning…".to_string()
        } else if s.analysis.is_none() {
            "Not set up yet".to_string()
        } else {
            match linked.then(|| s.svc.account.poe().last_sync.map(ago)).flatten() {
                Some(t) => format!("Updated {t}"),
                None => "Up to date".to_string(),
            }
        };
        let refresh = Button::new("refresh")
            .ghost()
            .icon(icon(Ico::RefreshCw, 15., c(SOFT)))
            .cursor_pointer()
            .busy(working)
            .tooltip(if linked { "Update from the game and recalculate" } else { "Recalculate" })
            .on_click(super::tabs::on(&store, move |s, cx| {
                if linked {
                    s.sync_now(cx);
                }
                s.analyze(cx);
            }));
        let overlay = row()
            .px(px(BLEED))
            .justify_between()
            .child(col().gap(px(0.)).child(body("Overlay").text_color(c(SOFT))).child(label("Ctrl+Shift+Space")))
            .child(gpui_kit::component::switch::Switch::new("nav-overlay").cursor_pointer().checked(s.overlay_on()).on_click(super::tabs::on(&store, |s, cx| s.toggle_overlay(cx))));
        let foot = col()
            .gap(px(S8))
            .child(overlay)
            .child(row().h(px(32.)).pl(px(BLEED)).pr(px(S4)).justify_between().child(label(status).when(s.error.is_some(), |d| d.text_color(c(BAD)))).when(s.st.configured(), |d| d.child(refresh)));

        div()
            .id("rail")
            .w(px(RAIL))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .pl(px(S16))
            .pr(px(S8))
            .pt(px(S32))
            .pb(px(S16))
            .gap(px(S24))
            .child(col().gap(px(S4)).flex_none().child(who).children(setups))
            .child(div().id("nav-scroll").flex_1().min_w_0().min_h_0().overflow_y_scroll().child(nav))
            .child(foot.flex_none())
    }

    fn toasts(&self, s: &Store) -> impl IntoElement {
        let store = self.store.clone();
        // in the middle of the page's foot: the numbers and buttons of the rows are on the right
        div().absolute().bottom(px(S24)).left(px(RAIL)).right_0().flex().flex_col().items_center().gap(px(S8)).children(s.toasts.iter().map(|t| {
            // long messages (errors from the trade site, file paths) wrap inside the card and are capped
            let mut msg: String = t.text.chars().take(260).collect();
            if t.text.chars().count() > 260 {
                msg.push('…');
            }
            let id = t.id;
            let st2 = store.clone();
            let undo = t.undo.clone().map(|what| {
                link(("undo", id as usize), "Undo").h(px(22.)).flex_none().on_click(super::tabs::on(&store, move |s, cx| {
                    s.toasts.retain(|x| x.id != id);
                    s.bring_back(&what, cx);
                }))
            });
            let toast = note(t.tone, sentences(&msg))
                .children(undo)
                .max_w(px(440.))
                .px(px(S16))
                .py(px(S12))
                .rounded(px(R_CARD))
                .bg(c(RAISED))
                .shadow_lg()
                .cursor_pointer()
                .id(t.id as usize)
                .on_click(move |_, _, cx| {
                    st2.update(cx, |s, cx| {
                        s.toasts.retain(|x| x.id != id);
                        cx.notify();
                    })
                });
            toast.with_animation(SharedString::from(format!("toast-{id}")), Animation::new(REVEAL).with_easing(ease_out_quint()), |d, t| d.opacity(t))
        }))
    }
}

/// Screenshots of the lower part of a page: shift the content up (developer builds with `shots` only).
pub fn shot_scroll(d: Div) -> Div {
    #[cfg(feature = "shots")]
    return d.mt(px(-(super::shots::SCROLL.load(std::sync::atomic::Ordering::Relaxed) as f32)));
    #[cfg(not(feature = "shots"))]
    d
}

pub fn ago(ms: i64) -> String {
    ago_words(((crate::account::now_ms() - ms) / 1000).max(0) as u64)
}
/// The same for seconds.
pub fn ago_words(s: u64) -> String {
    match s {
        s if s < 60 => "just now".into(),
        s if s < 3600 => format!("{} min ago", s / 60),
        s if s < 86400 => format!("{} h ago", s / 3600),
        s if s < 2 * 86400 => "yesterday".into(),
        s => format!("{} days ago", s / 86400),
    }
}

impl MainView {
    /// The first start: what the app calculates with is on its way, or didn't arrive.
    fn engine_note(&self) -> Option<AnyElement> {
        use crate::update::Stage;
        let store = &self.store;
        Some(match crate::update::stage() {
            Stage::Idle => return None,
            Stage::Getting(got, of) => {
                let far = if of > 0 { format!("{}% of it is here.", got * 100 / of) } else { "It has just started.".into() };
                note(Tone::Blue, format!("Getting Path of Building, which works out all the numbers. {far} It's about 30 MB, and only needed this once. You can set things up meanwhile.")).into_any_element()
            }
            Stage::Failed(e) => col()
                .gap(px(S12))
                .child(note(Tone::Orange, format!("Path of Building isn't here yet, so there are no numbers. {}", sentences(&e))))
                .child(row().child(quiet("engine-again", "Try again").on_click(super::tabs::on(store, |s, _| {
                    let svc = s.svc.clone();
                    std::thread::spawn(move || svc.start_engine());
                }))))
                .into_any_element(),
        })
    }
}

impl Render for MainView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.clone();
        let tab = store.read(cx).tab;
        // the paste field holds the item the answer is about
        let (no, raw) = (store.read(cx).check_no, store.read(cx).st.candidate.clone());
        if no != self.pasted_no {
            self.pasted_no = no;
            self.item_input.update(cx, |i, cx| i.set_value(raw, window, cx));
        }
        let content = match tab {
            Tab::Home => self.home(cx),
            Tab::Item => self.item_tab(window, cx),
            Tab::Combat => self.combat_tab(cx),
            Tab::Gear => self.gear_tab(cx),
            Tab::Skills => self.skills_tab(cx),
            Tab::Stats => self.stats_tab(cx),
            Tab::Setup => self.setup_tab(window, cx),
            Tab::Journey => self.journey_tab(cx),
            Tab::Coach => self.coach_tab(window, cx),
            Tab::Passives if crate::update::missing() => empty("The passive tree comes next", "It's drawn as soon as Path of Building is here.").into_any_element(),
            Tab::Passives => self.passives(window, cx),
        };
        let body: AnyElement = if tab == Tab::Passives && !crate::update::missing() {
            // the tree goes to the edges of the window; its page places the rest
            div().flex_1().min_w_0().h_full().child(content).into_any_element()
        } else {
            // two views of one page, the current one underlined
            let views = matches!(tab, Tab::Stats | Tab::Combat).then(|| {
                row().gap(px(S24)).children([(Tab::Stats, "Your numbers"), (Tab::Combat, "In a fight")].map(|(t, name)| {
                    let st2 = store.clone();
                    let on = t == tab;
                    body(name)
                        .id(name)
                        .pb(px(6.))
                        .border_b_2()
                        .border_color(if on { c(INK) } else { ca(INK, 0.0) })
                        .cursor_pointer()
                        .text_color(c(if on { INK } else { SOFT }))
                        .hover(|d| d.text_color(c(INK)))
                        .on_click(move |_, _, cx| st2.update(cx, |s, cx| s.set_tab(t, cx)))
                }))
            });
            // each page has its own scroll position
            let scroll = self.scroll.entry(tab).or_default().clone();
            div()
                .relative()
                .flex_1()
                .min_w_0()
                .h_full()
                .child(
                    div().id(SharedString::from(format!("page-{}", tab.label()))).size_full().overflow_y_scroll().track_scroll(&scroll).child(
                        div()
                            .w_full()
                            .max_w(px(COLUMN + 2. * MARGIN))
                            .mx_auto()
                            .px(px(MARGIN))
                            .pt(px(MARGIN))
                            .pb(px(80.))
                            .map(shot_scroll)
                            .child(col().gap(px(S32)).children(self.engine_note()).children(views).child(content)),
                    ),
                )
                .vertical_scrollbar(&scroll)
                .into_any_element()
        };
        self.target = None; // the row, if it's there, has been drawn
        let s = store.read(cx);
        let rail = self.rail(s, &cx.entity()).into_any_element();
        let toasts = self.toasts(store.read(cx)).into_any_element();
        div().size_full().min_w_0().relative().flex().flex_row().bg(c(BG)).text_color(c(INK)).font_family(text_font()).child(rail).child(body).child(toasts)
    }
}
