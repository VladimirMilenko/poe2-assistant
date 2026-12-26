//! Setup: two things to give (a build, a character), then settings as one line each. Every line says what it is now and
//! opens to change it; nothing optional takes room until it's asked for.
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::store::Store;
use super::tabs::{action_row, on, switch_row};
use super::view::{ago, MainView};
use super::*;
use crate::combat::Balance;
use crate::assess::Tone;

/// A text field with its button. The field takes the room there is; both are as high as the library draws a field.
fn field(input: &Entity<InputState>, buttons: impl IntoIterator<Item = Button>) -> Div {
    row().flex_wrap().gap(px(S8)).max_w(px(560.)).child(div().flex_1().min_w(px(240.)).child(Input::new(input))).children(buttons.into_iter().map(|b| b.h(px(32.))))
}
/// The content of something opened: explanation first.
fn inside(t: impl IntoElement) -> Div {
    col().gap(px(S16)).child(small(t).max_w(px(620.)))
}

impl MainView {
    pub fn setup_tab(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let me = cx.entity();
        let store = self.store.clone();
        let s = store.read(cx);
        let has_build = !s.st.plan_text.is_empty();
        let build_name = s.analysis.as_ref().and_then(|a| a.plan.as_ref()).map(|p| p.name.clone()).unwrap_or_else(|| if s.st.plan_label.is_empty() { "Your build".into() } else { s.st.plan_label.clone() });
        let who = s.analysis.as_ref().and_then(|a| a.you.as_ref()).map(|y| format!("{}, level {}", y.state.who(), y.state.level));
        let has_char = s.st.use_account || !s.st.char_text.trim().is_empty() || !s.st.gear.is_empty();

        let head = if !has_char {
            page_head(lead("Connect your character"), "That's all the app needs to say what helps you most.")
        } else if s.error.is_some() && s.analysis.is_none() {
            page_head(lead("Your character couldn't be read"), "Open your character below and connect it again, or paste a new code.")
        } else if s.waiting() {
            page_head(lead("Reading your character"), "Everything below is optional, or already done.")
        } else {
            page_head(lead("You're ready"), "Everything below is optional, or already done.")
        };
        let mut start = col().gap(px(S32)).child(head);
        // what's missing is open, with the page's one main button; what's done is a line
        let mut done: Vec<Div> = vec![];
        let typing = |i: &Entity<gpui_kit::component::input::TextareaState>| i.focus_handle(cx).is_focused(window);
        let (typing_build, typing_char) = (typing(&self.plan_input), typing(&self.char_input));
        if has_char {
            let about = who.unwrap_or_else(|| if s.busy || s.waiting() { "Reading it…".into() } else if s.error.is_some() { "Couldn't be read".into() } else { "Loaded".into() });
            let inside = || col().gap(px(S24)).child(self.account_part(s, &store, false)).child(self.paste_part(s, &store, typing_char)).into_any_element();
            done.push(self.fold("setup-char", "Your character", Some(about.into()), None, inside, &me));
        } else {
            start = start.child(object().child(self.account_part(s, &store, true))).child(self.paste_part(s, &store, typing_char));
        }
        let build_part = || self.build_part(s, &store, typing_build).into_any_element();
        done.push(if has_build {
            self.fold("setup-build", "Your build", Some(build_name.into()), None, build_part, &me)
        } else {
            self.fold("setup-build", "Follow a build", Some("Compares you with a guide and shows what it takes next. The app works without one.".into()), None, build_part, &me)
        });
        if has_char {
            let proven = s.analysis.as_ref().map_or(0, |a| crate::journey::proven_act(a));
            let st2 = store.clone();
            let acts = segmented("act", &[("1", "1"), ("2", "2"), ("3", "3"), ("4", "4"), ("5", "5"), ("6", "6"), ("endgame", "Maps")].map(|(v, t)| (v.to_string(), t)), &s.st.act, move |v: &String, _, cx| {
                st2.update(cx, |s, cx| {
                    s.st.act = v.clone();
                    s.save(cx);
                    s.analyze(cx);
                })
            });
            done.push(plain_row().flex_wrap().gap_y(px(S8)).child(col().gap(px(0.)).flex_1().min_w(px(200.)).child(body("The act you're in")).child(small(if proven > 1 { format!("Later acts lower your resistances. Your character shows it got to act {proven}.") } else { "Later acts lower your resistances.".into() }))).child(acts));
        }
        if !done.is_empty() {
            start = start.child(rows(done));
        }

        page()
            .child(start)
            .child(section("While you play", None).child(rows(self.playing(s, &store, &me))))
            .child(section("Extras", None).child(rows(self.extras(s, &store, &me))))
            .child(section("This app", None).child(rows(self.this_app(s, &store, &me))))
            .into_any_element()
    }

    fn build_part(&self, s: &Store, store: &Entity<Store>, typing: bool) -> Div {
        let input = self.plan_input.clone();
        let st2 = store.clone();
        let load = quiet("plan-file", "Load a build file");
        let has = !s.st.plan_text.is_empty();
        inside("A .build file from the game's own planner. The game keeps them in Documents, My Games, Path of Exile 2, BuildPlanner.")
            .child(row().gap(px(S16)).child(load.on_click(on(store, |s, cx| s.load_build_file(cx)))).when(has, |r| r.child(link("plan-clear", "Stop following it").on_click(on(store, |s, cx| s.set_plan_text(String::new(), String::new(), cx))))))
            .child(small("Or paste a link or a code: Maxroll, pobb.in, poe.ninja, Path of Building."))
            .child(pad(
                &self.plan_input,
                52.,
                typing,
                row().child(quiet("plan-apply", "Use what I pasted").busy(s.plan_busy).on_click(move |_, window, cx| {
                    let t = input.read(cx).value().to_string();
                    input.update(cx, |i, cx| i.set_value("", window, cx));
                    st2.update(cx, |s, cx| s.set_plan_text(t, "Path of Building code".into(), cx));
                })),
            ))
    }

    /// The game account: the way that keeps itself up to date.
    fn account_part(&self, s: &Store, store: &Entity<Store>, main: bool) -> Div {
        let poe = s.svc.account.poe();
        let mut d = col().gap(px(S16));
        if poe.refresh_token.is_some() {
            d = d.child(row().gap(px(S16)).child(body("Your Path of Exile account is connected").flex_1()).child(link("logout", "Disconnect").on_click(on(store, |s, cx| s.logout(cx)))));
            if s.chars.is_empty() {
                d = d.child(row().child(quiet("chars", "Show my characters").busy(s.chars_busy).on_click(on(store, |s, cx| s.load_characters(cx)))));
            } else {
                d = d.child(rows(s.chars.iter().take(24).map(|ch| {
                    let name = ch.name.clone();
                    let mine = poe.character.as_deref() == Some(&ch.name) && s.st.use_account;
                    press_row(SharedString::from(format!("ch-{}", ch.name)))
                        .child(col().gap(px(0.)).flex_1().child(body(ch.name.clone())).child(label(format!("{} {}, {}", ch.class, ch.level, ch.league))))
                        .when(mine, |r| r.child(icon(Ico::Check, 16., c(SOFT))))
                        .on_click(on(store, move |s, cx| s.pick_character(name.clone(), cx)))
                })));
            }
            if s.st.use_account {
                let last = match (s.svc.account.blocked_until(), poe.last_sync) {
                    (Some(t), _) => format!("The game's website asks for a pause. Next update in {} s.", ((t - crate::account::now_ms()) / 1000).max(0)),
                    (_, Some(t)) => format!("When you level up, change zones, and every few minutes. Last time: {}.", ago(t)),
                    _ => "When you level up, change zones, and every few minutes.".into(),
                };
                d = d
                    .child(switch_row("autosync", "Keep it up to date", Some(last.into()), poe.auto_sync, store, |s, cx| {
                        let v = !s.svc.account.poe().auto_sync;
                        s.svc.account.set_poe(serde_json::json!({ "autoSync": v }));
                        cx.notify();
                    }))
                    .children(poe.last_error.clone().map(|e| note(Tone::Red, sentences(&e))));
            }
        } else {
            let b = if main { primary("login", "Connect my account") } else { quiet("login", "Connect my account") };
            d = d
                .child(small("Sign in on the game's own website. The app can only read your characters, and the sign-in stays on this PC.").max_w(px(620.)))
                .child(row().gap(px(S16)).child(b.on_click(on(store, |s, cx| s.login(cx)))).when(s.svc.account.login_pending(), |r| r.child(small("Waiting for your browser…"))));
        }
        d
    }

    /// Without an account: a code from Path of Building.
    fn paste_part(&self, s: &Store, store: &Entity<Store>, typing: bool) -> Div {
        let (input, st2) = (self.char_input.clone(), store.clone());
        let mut d = col().gap(px(S16)).child(small("Or paste your character's Path of Building code.")).child(pad(
            &self.char_input,
            52.,
            typing,
            row()
                .gap(px(S16))
                .child(quiet("char-apply", "Use what I pasted").on_click(move |_, _, cx| {
                    let t = input.read(cx).value().to_string();
                    st2.update(cx, |s, cx| {
                        s.st.char_text = t;
                        s.st.use_account = false;
                        s.save(cx);
                        s.analyze(cx);
                    });
                }))
                .when(s.st.use_account && !s.st.char_text.is_empty(), |r| r.child(small("Your account's character is in use now."))),
        ));
        if !s.st.use_account && !(s.st.char_text.trim().is_empty() && s.st.gear.is_empty()) {
            let (input, st2) = (self.level_input.clone(), store.clone());
            d = d.child(row().gap(px(S8)).child(small("Your level")).child(div().w(px(72.)).flex_none().child(Input::new(&self.level_input))).child(quiet("lvl", "Set").h(px(32.)).on_click(move |_, _, cx| {
                let v: f64 = input.read(cx).value().trim().parse().unwrap_or(1.0);
                st2.update(cx, |s, cx| {
                    s.st.level = v.clamp(1.0, 100.0);
                    s.save(cx);
                    s.analyze(cx);
                });
            })));
        }
        if !s.st.gear.is_empty() {
            d = d.child(row().gap(px(S16)).child(small(format!("{} you pasted worn on top of it.", plural(s.st.gear.len(), "item"))).flex_1()).child(link("gear-clear", "Take off").on_click(on(store, |s, cx| {
                s.st.gear.clear();
                s.save(cx);
                s.analyze(cx);
            }))));
        }
        d
    }

    /// Settings that matter during play.
    fn playing(&self, s: &Store, store: &Entity<Store>, me: &Entity<Self>) -> Vec<AnyElement> {
        let mut v: Vec<AnyElement> = vec![
            switch_row("setup-watch", "Check what I copy in the game", Some("Press Ctrl+C on any item for an answer over the game. Ctrl+Shift+X asks again.".into()), s.st.watch, store, |s, cx| {
                let v = !s.st.watch;
                s.set_watch(v, cx)
            })
            .into_any_element(),
            switch_row("up-alert", "Chime when it's an upgrade", None, s.st.upgrade_alert, store, |s, cx| {
                s.st.upgrade_alert = !s.st.upgrade_alert;
                s.save(cx);
            })
            .into_any_element(),
            switch_row("game-ov", "Overlay only while the game runs", Some(if s.game_running { "Path of Exile 2 is running." } else { "Path of Exile 2 isn't running." }.into()), s.st.overlay_with_game, store, |s, cx| {
                s.st.overlay_with_game = !s.st.overlay_with_game;
                s.save(cx);
            })
            .into_any_element(),
        ];
        let f = &s.st.filter;
        let about = match (f.enabled, f.last_written) {
            (true, Some(t)) => format!("Lights up what your build wants on the ground. Updated {}.", ago(t)),
            _ => "Lights up what your build wants on the ground.".into(),
        };
        v.push(self.fold("loot-filter", "Loot filter", Some(about.into()), Some(small(if f.enabled { "On" } else { "Off" })), || self.filter_part(s, store).into_any_element(), me).into_any_element());
        v.push(self.fold("play-mode", "How you play", Some("Trading or solo self-found, what a death costs, and damage or staying alive.".into()), Some(small(format!("{}, {}{}", if s.ssf_mode() { "Solo" } else { "Trading" }, if s.hc_mode() { "hardcore" } else { "softcore" }, match s.st.balance { Balance::Build => "", Balance::Damage => ", more damage", Balance::Even => ", balanced", Balance::Safer => ", safer" }))), || self.mode_part(s, store).into_any_element(), me).into_any_element());
        v
    }

    fn filter_part(&self, s: &Store, store: &Entity<Store>) -> Div {
        let f = &s.st.filter;
        let d = inside("It marks good base items, the gear you wear, uncut gems, runes and useful currency. It sits on top of the filter you already use and follows your level.");
        let keep = switch_row("filter-on", "Keep a filter for my build", None, f.enabled, store, |s, cx| {
            let v = !s.st.filter.enabled;
            s.set_filter(move |f| f.enabled = v, cx)
        });
        if !f.enabled {
            return d.child(keep);
        }
        let hide = switch_row("filter-hide", "Hide plain and magic gear my build never wears", None, f.hide_clutter, store, |s, cx| {
            let v = !s.st.filter.hide_clutter;
            s.set_filter(move |f| f.hide_clutter = v, cx)
        });
        let pick = |id: String, name: String, value: Option<String>| {
            let on_ = f.base == value;
            press_row(SharedString::from(id)).py(px(S8)).min_h(px(38.)).child(body(name).flex_1().when(!on_, |d| d.text_color(c(SOFT)))).when(on_, |r| r.child(icon(Ico::Check, 16., c(SOFT)))).on_click(on(store, move |s, cx| {
                let v = value.clone();
                s.set_filter(move |f| f.base = v, cx)
            }))
        };
        let mut bases = vec![pick("fb-none".into(), "Nothing, show everything else as usual".into(), None)];
        bases.extend(crate::filter::existing_filters().into_iter().take(12).map(|n| pick(format!("fb-{n}"), n.trim_end_matches(".filter").to_string(), Some(n.clone()))));
        d.child(rows([keep, hide]))
            .child(col().gap(px(S4)).child(label("On top of")).child(rows(bases)))
            .child(small("Pick \"PoE2 Assistant\" once in the game, under Options, Game, Item Filter. After a change, reload the filter there or enter another zone."))
            .children(s.filter_error.clone().map(|e| note(Tone::Red, sentences(&e))))
            .child(
                row().gap(px(S16)).child(quiet("filter-now", "Update the filter now").on_click(on(store, |s, cx| s.refresh_filter(true, cx)))).child(
                    link("filter-dir", "Open the folder")
                        .tooltip(format!("{}\\{}", crate::filter::filter_dir().display(), crate::filter::FILE_NAME))
                        .on_click(|_, _, cx| cx.open_url(&format!("file:///{}", crate::filter::filter_dir().display().to_string().replace('\\', "/")))),
                ),
            )
    }

    fn mode_part(&self, s: &Store, store: &Entity<Store>) -> Div {
        let league = s.league_name.as_ref().map(|l| format!(" ({l})")).unwrap_or_default();
        let (ssf, hc) = (s.st.ssf, s.st.hardcore);
        let choice = |id: &'static str, what: &'static str, names: [&'static str; 2], cur: Option<bool>, set: fn(&mut Store, Option<bool>, &mut Context<Store>)| {
            let st2 = store.clone();
            let ctl = segmented(id, &[(None, "By league"), (Some(false), names[0]), (Some(true), names[1])], &cur, move |v: &Option<bool>, _, cx| st2.update(cx, |s, cx| set(s, *v, cx)));
            row().flex_wrap().gap_x(px(S16)).gap_y(px(S8)).child(body(what).w(px(96.)).flex_none()).child(ctl)
        };
        inside(format!("Your league{league} decides unless you pick. Solo self-found hides everything about trading. Hardcore makes staying alive count twice as much, whatever you pick below."))
            .child(choice("pm-ssf", "Trading", ["Trade", "Solo self-found"], ssf, |s, v, cx| {
                let hc = s.st.hardcore;
                s.set_play_mode(v, hc, cx)
            }))
            .child(choice("pm-hc", "Deaths", ["Softcore", "Hardcore"], hc, |s, v, cx| {
                let ssf = s.st.ssf;
                s.set_play_mode(ssf, v, cx)
            }))
            .child({
                let st2 = store.clone();
                let of = [(Balance::Build, "By build"), (Balance::Damage, "More damage"), (Balance::Even, "Balanced"), (Balance::Safer, "Safer")];
                let ctl = segmented("pm-balance", &of, &s.st.balance, move |v: &Balance, _, cx| {
                    let v = *v;
                    st2.update(cx, |s, cx| s.set_balance(v, cx))
                });
                col()
                    .gap(px(S4))
                    .child(row().flex_wrap().gap_x(px(S16)).gap_y(px(S8)).child(body("What counts").w(px(96.)).flex_none()).child(ctl))
                    .when(s.st.balance == Balance::Build, |d| d.child(small(crate::lean::says(s.analysis.as_deref()))))
            })
    }

    /// Things you can add: the coach, trading in one click, several setups.
    fn extras(&self, s: &Store, store: &Entity<Store>, me: &Entity<Self>) -> Vec<Div> {
        let coach = || {
            let (input, st2) = (self.key_input.clone(), store.clone());
            let save = quiet("key", "Save").on_click(move |_, window, cx| {
                let k = input.read(cx).value().to_string();
                input.update(cx, |i, cx| i.set_value("", window, cx));
                st2.update(cx, |s, cx| s.set_api_key(k, cx));
            });
            let rm = s.key_present.then(|| link("key-rm", "Remove").px(px(S8)).on_click(on(store, |s, cx| s.set_api_key(String::new(), cx))));
            inside("It runs on Claude and needs a key: a password you create on Anthropic's website. You pay them for what you use. The key stays on this PC.")
                .child(field(&self.key_input, [save].into_iter().chain(rm)))
                .child(row().child(link("get-key", "Get a key").on_click(|_, _, cx| cx.open_url(super::coach::KEY_PAGE))))
                .into_any_element()
        };
        let trade = || {
            let (input, st2) = (self.session_input.clone(), store.clone());
            let save = quiet("sess", "Save").on_click(move |_, window, cx| {
                let v = input.read(cx).value().to_string();
                input.update(cx, |i, cx| i.set_value("", window, cx));
                st2.update(cx, |s, cx| s.set_trade_session(v, cx));
            });
            let rm = s.session_present.then(|| link("sess-rm", "Remove").px(px(S8)).on_click(on(store, |s, cx| s.set_trade_session(String::new(), cx))));
            let step = |n: &str, t: &str| row().items_start().gap(px(S12)).child(fact(n.to_string()).w(px(12.)).flex_none().text_color(c(FAINT))).child(fact(t.to_string()).flex_1());
            inside("With your trade site sign-in, a found upgrade is one click away: the game writes to the seller, or takes you to their hideout.")
                .child(
                    col()
                        .gap(px(S4))
                        .max_w(px(620.))
                        .child(step("1", "Open pathofexile.com in your browser and log in."))
                        .child(step("2", "Press F12. Open Application (Chrome, Edge) or Storage (Firefox), then Cookies, then www.pathofexile.com."))
                        .child(step("3", "Copy the value next to POESESSID and paste it here.")),
                )
                .child(field(&self.session_input, [save].into_iter().chain(rm)))
                .child(small("Treat it like a password. It stays on this PC and is only sent to pathofexile.com. Logging out on the website ends it.").max_w(px(620.)))
                .into_any_element()
        };
        let page = || {
            let step = |n: &str, t: &str| row().items_start().gap(px(S12)).child(fact(n.to_string()).w(px(12.)).flex_none().text_color(c(FAINT))).child(fact(t.to_string()).flex_1());
            let on_ = s.st.trade_page;
            inside("On pathofexile.com's trade site, every item then shows what it would do for your character, under its price. For Chrome, Edge, Brave and the like.")
                .child(
                    col()
                        .gap(px(S4))
                        .max_w(px(620.))
                        .child(step("1", "Press the button below. It turns this on and copies a folder's path."))
                        .child(step("2", "In your browser's address bar, type chrome://extensions (Edge: edge://extensions) and turn on Developer mode."))
                        .child(step("3", "Press Load unpacked, paste the path into the window's address bar, press Enter, then Select Folder."))
                        .child(step("4", "Load the trade site again.")),
                )
                .child(
                    row()
                        .gap(px(S16))
                        .child(quiet("page-on", if on_ { "Copy the path again" } else { "Turn on and copy the path" }).on_click(on(store, |s, cx| s.use_trade_page(true, cx))))
                        .when(on_, |r| r.child(link("page-off", "Turn off").on_click(on(store, |s, cx| s.use_trade_page(false, cx))))),
                )
                .child(small(match s.svc.page.seen() {
                    _ if !on_ => "The app has to be running while you shop. The extension talks to nothing but this app, and asks nothing extra of the trade site.".to_string(),
                    Some(t) => format!("It works. The extension last asked: {}.", ago(t)),
                    None => "The extension hasn't asked anything since the app started.".to_string(),
                }).max_w(px(620.)))
                .into_any_element()
        };
        let setups = || {
            let (input, st2) = (self.profile_input.clone(), store.clone());
            let save = quiet("pf-save", "Save what I have now").on_click(move |_, window, cx| {
                let n = input.read(cx).value().to_string();
                input.update(cx, |i, cx| i.set_value("", window, cx));
                st2.update(cx, |s, cx| s.save_profile(n, cx));
            });
            inside("A build and a character together, for an alt or a second build. With two or more, click your name at the top left to switch.")
                .when(!s.st.profiles.is_empty(), |d| {
                    d.child(rows(s.st.profiles.iter().map(|p| {
                        let (n, n2) = (p.name.clone(), p.name.clone());
                        let on_ = s.st.active_profile == p.name;
                        press_row(SharedString::from(format!("pf-{}", p.name)))
                            .child(col().gap(px(0.)).flex_1().child(body(p.name.clone())).children(p.character.clone().filter(|_| p.use_account).map(label)))
                            .when(on_, |r| r.child(icon(Ico::Check, 16., c(SOFT))))
                            .child(link(SharedString::from(format!("pfx-{}", p.name)), "Forget").on_click(on(store, move |s, cx| {
                                cx.stop_propagation(); // not a click on the row, which switches to it
                                s.delete_profile(&n2, cx)
                            })))
                            .on_click(on(store, move |s, cx| s.switch_profile(&n, cx)))
                    })))
                })
                .child(field(&self.profile_input, [save]))
                .into_any_element()
        };
        let state = |on_: bool| small(if on_ { "On" } else { "Off" });
        vec![
            self.fold("ai-key", "The coach", Some("Answers questions about your character in plain words.".into()), Some(state(s.key_present)), coach, me),
            self.fold("trade-session", "Trade in one click", Some("Reach a seller from here, without the trade site.".into()), Some(state(s.session_present)), trade, me),
            self.fold("trade-page", "On the trade site", Some("See in your browser what each item would do for you.".into()), Some(state(s.st.trade_page)), page, me),
            self.fold("saved-setups", "Saved setups", Some("Switch between characters or builds.".into()), Some(small(if s.st.profiles.is_empty() { "None".into() } else { s.st.profiles.len().to_string() })), setups, me),
        ]
    }

    /// Windows, updates, files.
    fn this_app(&self, s: &Store, store: &Entity<Store>, me: &Entity<Self>) -> Vec<AnyElement> {
        let autostart = crate::winsys::autostart_enabled();
        let menu = crate::winsys::start_menu_exists();
        let mut v: Vec<AnyElement> = vec![
            switch_row("autostart", "Start with Windows", Some("Quietly, next to the clock.".into()), autostart, store, move |s, cx| {
                match crate::winsys::set_autostart(!autostart) {
                    Ok(()) => s.toast(if autostart { "The app no longer starts with Windows." } else { "The app starts with Windows." }, Tone::Green, cx),
                    Err(e) => s.toast(format!("{e:#}"), Tone::Red, cx),
                }
                cx.notify();
            })
            .into_any_element(),
            switch_row("to-tray", "Keep running when I close the window", Some("The overlay and item checks go on.".into()), s.st.close_to_tray, store, |s, cx| {
                s.st.close_to_tray = !s.st.close_to_tray;
                s.save(cx);
            })
            .into_any_element(),
            switch_row("startmenu", "Show in the Start menu", None, menu, store, move |s, cx| {
                if menu {
                    crate::winsys::remove_start_menu();
                    s.toast("Removed from the Start menu.", Tone::Gray, cx);
                } else {
                    match crate::winsys::add_start_menu() {
                        Ok(()) => s.toast("Added to the Start menu.", Tone::Green, cx),
                        Err(e) => s.toast(format!("{e:#}"), Tone::Red, cx),
                    }
                }
                cx.notify();
            })
            .into_any_element(),
        ];

        // updates: the app itself, and the game data that comes with Path of Building
        let u = &s.update;
        let pob_new = matches!(&u.status, Some(Ok(x)) if x.available);
        let state = if s.app_update.is_some() || pob_new { small("Something new").text_color(c(INK)) } else { small(format!("Version {}", crate::selfupdate::VERSION)) };
        let updates = || {
            let app = match &s.app_update {
                Some(r) => action_row(format!("PoE2 Assistant {} is available", r.version), "Restarts the app. Your settings and history stay.", quiet("app-up", "Update").busy(s.app_update_busy).on_click(on(store, |s, cx| s.apply_app_update(cx)))),
                None if s.app_update_busy => action_row(format!("PoE2 Assistant {}", crate::selfupdate::VERSION), "Looking for a newer one…", div()),
                None => action_row(format!("PoE2 Assistant {}", crate::selfupdate::VERSION), if crate::selfupdate::source().is_some() { "No newer version found." } else { "Say below where updates come from." }, div()),
            };
            let status = match (&u.status, u.checking) {
                (_, true) => "Looking for a newer one…".to_string(),
                (Some(Ok(x)), _) if x.available => format!("New: {} replaces {}. Takes about a minute.", x.latest, x.current),
                (Some(Ok(x)), _) => format!("Up to date ({}).", x.current),
                (Some(Err(e)), _) => sentences(e),
                (None, _) => "Usually changes after a patch.".to_string(),
            };
            let b = if pob_new { quiet("pob-up", "Update").busy(u.applying).on_click(on(store, |s, cx| s.apply_update(cx))) } else { quiet("pob-check", "Check now").busy(u.checking).on_click(on(store, |s, cx| s.check_update(cx))) };
            let (input, st2) = (self.update_input.clone(), store.clone());
            let save = quiet("app-src", "Save and check").on_click(move |_, _, cx| {
                let v = input.read(cx).value().to_string();
                crate::selfupdate::set_source(&v);
                st2.update(cx, |s, cx| s.check_app_update(true, cx));
            });
            col()
                .gap(px(S16))
                .child(rows([app, action_row("Game data", status, b)]))
                .child(small("Where the app's updates come from: a GitHub project, or a folder."))
                .child(field(&self.update_input, [save]))
                .into_any_element()
        };
        v.push(self.fold("updates", "Updates", Some("The app, and the game data it calculates with.".into()), Some(state), updates, me).into_any_element());

        // the game's log: levels, deaths, zones
        let log = s.svc.log.status.lock().unwrap().clone();
        let found = log.file.clone().filter(|_| log.watching);
        let logs = || {
            let (input, st2) = (self.log_input.clone(), store.clone());
            let b = quiet("log", "Use this file").on_click(move |_, _, cx| {
                let p = input.read(cx).value().to_string();
                st2.update(cx, |s, cx| {
                    s.svc.set_log_path(p.trim());
                    cx.notify();
                });
            });
            inside("The game writes down level-ups, deaths and zones. The app reads along to know where you are.")
                .child(fact(match &found {
                    // (a path has no spaces to wrap at)
                    Some(f) => f.display().to_string().replace('\\', "\\\u{200b}"),
                    None => "Not found yet. Start the game once, or say where the file is.".into(),
                }))
                .child(field(&self.log_input, [b]))
                .into_any_element()
        };
        v.push(self.fold("game-log", "The game's log", Some("Tells the app about level-ups, deaths and zones.".into()), Some(if found.is_some() { small("Reading along") } else { small("Not found").text_color(c(WARN)) }), logs, me).into_any_element());

        // when something is wrong
        let pob = &s.svc.pob;
        let err = pob.last_error.lock().unwrap().clone();
        let help = || {
            let engine = format!(
                "Path of Building {}, {}{}.",
                crate::paths::pob_version().or_else(crate::paths::pob_commit).unwrap_or("?".into()),
                if pob.running() { "running" } else { "not running" },
                pob.boot_ms.lock().unwrap().map(|m| format!(", started in {:.1} s", m as f64 / 1000.0)).unwrap_or_default()
            );
            rows([
                action_row("A report for someone who can help", "Version, status and the last log lines. No keys, no passwords.", quiet("diag", "Copy").on_click(on(store, |s, cx| s.copy_diagnostics(cx)))),
                action_row("The app's own log", "Opens the folder.", quiet("logdir", "Open").on_click(|_, _, cx| cx.open_url(&format!("file:///{}", crate::paths::state_dir().display().to_string().replace('\\', "/"))))),
                action_row("Item data", if s.data_ready { "Loaded. Build it again if items look wrong." } else { "Not loaded yet." }, quiet("data", "Build again").busy(s.data_busy).on_click(on(store, |s, cx| s.rebuild_data(cx)))),
                plain_row().child(col().gap(px(0.)).flex_1().child(body("The numbers")).child(small(engine)).children(err.clone().map(|e| small(e).text_color(c(BAD))))),
            ])
            .into_any_element()
        };
        v.push(self.fold("help", "When something is wrong", Some("A report to send, the log, the item data.".into()), err.is_some().then(|| small("There was a problem").text_color(c(WARN))), help, me).into_any_element());
        v
    }
}
