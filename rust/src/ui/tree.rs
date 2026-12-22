//! Passive tree: PoB's tree layout drawn on a canvas, with pan (drag) and zoom (wheel), and next to it what to take next
//! and what to give back. Bright: what you have. Grey: what the build adds. Green: what to take next. Orange: what to give
//! back. Everything else stays in the dark.
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use super::store::Store;
use super::tabs::gold;
use crate::assess::RefundBranch;
use super::view::MainView;
use super::*;
use crate::assess::{delta, list, refund_plan, summary, Delta};
use crate::brain::{BrainPlan, Step, StepKind};
use crate::model::{Analysis, TreeLayout};

#[derive(Default)]
struct Cam {
    zoom: f32,
    cx: f32,
    cy: f32,
    bounds: Option<Bounds<Pixels>>,
    /// you (or a "show me") chose the view; until then the whole tree is kept in view, whatever the window's size
    chosen: bool,
}

pub struct TreeView {
    store: Entity<Store>,
    cam: Rc<RefCell<Cam>>,
    hover: Option<(i64, Point<Pixels>)>,
    selected: Option<i64>,
    drag: Option<(Point<Pixels>, f32, f32, bool)>,
    pending_focus: Option<i64>,
    /// passives a step of the plan asks for: lit up and brought into view
    asked: Vec<i64>,
    pending_fit: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Cls {
    Other,
    Plan,
    Yours,
    Win,
    Refund,
}

struct Marks {
    cls: HashMap<i64, Cls>,
    info: HashMap<i64, String>,
}

/// The plan's next step on the tree.
fn tree_step(p: Option<&BrainPlan>) -> Option<&Step> {
    p.and_then(|p| p.steps.iter().find(|s| matches!(s.kind, StepKind::Points | StepKind::Respec)))
}
/// The passives a step is about. A step that doesn't list them is matched by the goal it names ("Spend 4 points toward Full
/// Salvo"), so there is always something to show on the tree. The goal comes last: it's the one that gets the label.
pub fn step_nodes(a: &Analysis, s: &Step) -> Vec<i64> {
    if !s.nodes.is_empty() || !matches!(s.kind, StepKind::Points | StepKind::Respec) {
        return s.nodes.clone();
    }
    let names = |n: &str| s.title.ends_with(n) || s.how.last().map_or(false, |h| h.ends_with(n));
    next_wins(a).into_iter().filter(|w| names(&w.1)).max_by_key(|w| w.1.len()).map(|w| goal_last(w.4, w.0)).unwrap_or_default()
}
fn goal_last(path: Vec<i64>, goal: i64) -> Vec<i64> {
    path.into_iter().filter(|x| *x != goal).chain([goal]).collect()
}
/// Passives of the build (or nearby, without one) worth going for: (id, name, points, gain), best value per point first.
fn next_wins(a: &Analysis) -> Vec<(i64, String, f64, Delta, Vec<i64>)> {
    let mut v: Vec<(i64, String, f64, Delta, Vec<i64>)> = match (&a.divergence, &a.nearby) {
        (Some(dv), _) => dv
            .missing_nodes
            .iter()
            .filter(|n| n.path_len.unwrap_or(0.0) > 0.0 && n.node.ascendancy.is_none())
            .filter_map(|n| Some((n.node.id, n.node.name.clone(), n.path_len?, delta(n.path_stats.as_ref()?, &dv.base), n.path_ids.clone().unwrap_or_default())))
            .collect(),
        (_, Some(nb)) => nb.notables.iter().map(|n| (n.id, n.name.clone(), n.path_len.max(1.0), delta(&n.path_stats, &nb.base), n.path_ids.clone())).collect(),
        _ => vec![],
    };
    v.sort_by(|x, y| (y.3.value / y.2).total_cmp(&(x.3.value / x.2)));
    v
}

fn marks(a: Option<&Analysis>, plan: Option<&BrainPlan>) -> Marks {
    let mut cls = HashMap::new();
    let mut info = HashMap::new();
    let Some(a) = a else { return Marks { cls, info } };
    let Some(you) = &a.you else { return Marks { cls, info } };
    if let Some(p) = &a.plan {
        for id in &p.details.node_ids {
            cls.insert(*id, Cls::Plan);
        }
    }
    for id in &you.details.node_ids {
        cls.insert(*id, Cls::Yours);
    }
    let step = tree_step(plan).map(|s| step_nodes(a, s)).filter(|n| !n.is_empty());
    for (i, (id, _, points, d, path)) in next_wins(a).into_iter().enumerate() {
        // the plan's own points are what to take next; without a plan, the way to the best few
        if step.is_none() && i < 3 {
            for id in &path {
                if cls.get(id) != Some(&Cls::Yours) {
                    cls.insert(*id, Cls::Win);
                }
            }
        }
        info.insert(id, format!("{points} points to get here: {}", summary(&d).replace('-', "−")));
    }
    for id in step.iter().flatten() {
        cls.insert(*id, if cls.get(id) == Some(&Cls::Yours) { Cls::Refund } else { Cls::Win });
    }
    let (branches, connectors) = refund_plan(a);
    for b in &branches {
        // useful ones stay as they are: the page says to keep them for now
        if b.give_back() {
            for id in &b.ids {
                cls.insert(*id, Cls::Refund);
            }
        }
        info.insert(b.id, format!("Not in the build. {} here. Losing it: {}", plural(b.points, "point"), summary(&b.loss).replace('-', "−")));
    }
    for x in connectors {
        info.insert(x.id, format!("Not in the build, but the way to {}", list(&x.keeps)));
    }
    // campaign rewards sit loose in the middle of the tree: nothing to do with them, so they don't light up
    for (id, _) in crate::journey::QUEST_NODES {
        if cls.get(id) == Some(&Cls::Yours) {
            info.insert(*id, "A campaign reward. You have it.".into());
        }
        cls.remove(id);
    }
    Marks { cls, info }
}

fn tone_hex_of(k: Cls) -> u32 {
    match k {
        Cls::Other => 0x3a3a40,
        Cls::Plan => 0x8a8a93,
        Cls::Yours => INK,
        Cls::Win => GOOD,
        Cls::Refund => WARN,
    }
}

/// World-space polyline for a connection, following PoB: arcs along a cluster orbit, or across a circle of the
/// connection's own orbit radius (PoE2 `connection.orbit`, sign = which side), else a straight line.
fn edge_points(a: &crate::model::TreeNode, b: &crate::model::TreeNode, orb: f64, radii: &[f64]) -> Vec<(f64, f64)> {
    use std::f64::consts::PI;
    let arc = |cx: f64, cy: f64, r: f64| -> Vec<(f64, f64)> {
        let a1 = (a.y - cy).atan2(a.x - cx);
        let mut d = (b.y - cy).atan2(b.x - cx) - a1;
        while d > PI {
            d -= 2.0 * PI;
        }
        while d < -PI {
            d += 2.0 * PI;
        }
        let n = ((d.abs() * r) / 18.0).ceil().clamp(2.0, 48.0) as usize;
        (0..=n).map(|i| {
            let t = a1 + d * i as f64 / n as f64;
            (cx + r * t.cos(), cy + r * t.sin())
        }).collect()
    };
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let dist = (dx * dx + dy * dy).sqrt();
    if orb != 0.0 {
        if let Some(&r) = radii.get(orb.abs() as usize) {
            if dist > 0.0 && dist < r * 2.0 {
                let perp = (r * r - dist * dist / 4.0).sqrt() * orb.signum();
                let cx = a.x + dx / 2.0 + perp * (dy / dist);
                let cy = a.y + dy / 2.0 - perp * (dx / dist);
                return arc(cx, cy, r);
            }
        }
    } else if a.o > 0.0 && a.o == b.o && (a.gx - b.gx).abs() < 0.5 && (a.gy - b.gy).abs() < 0.5 {
        if let Some(&r) = radii.get(a.o as usize) {
            return arc(a.gx, a.gy, r);
        }
    }
    vec![(a.x, a.y), (b.x, b.y)]
}

impl TreeView {
    pub fn new(store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |_, _, cx| cx.notify()).detach();
        TreeView { store, cam: Default::default(), hover: None, selected: None, drag: None, pending_focus: None, asked: vec![], pending_fit: false }
    }
    pub fn focus(&mut self, id: i64, cx: &mut Context<Self>) {
        self.selected = Some(id);
        self.pending_focus = Some(id);
        cx.notify();
    }
    /// Light up these passives and bring them into view (a step of the plan: "Show on the tree").
    pub fn show(&mut self, ids: Vec<i64>, cx: &mut Context<Self>) {
        self.selected = ids.last().copied();
        self.asked = ids;
        self.pending_fit = true;
        cx.notify();
    }
    fn to_screen(cam: &Cam, b: &Bounds<Pixels>, x: f64, y: f64) -> Point<Pixels> {
        let o = b.center();
        point(o.x + px((x as f32 - cam.cx) * cam.zoom), o.y + px((y as f32 - cam.cy) * cam.zoom))
    }
    fn node_at(&self, tree: &TreeLayout, pos: Point<Pixels>) -> Option<i64> {
        let cam = self.cam.borrow();
        let b = cam.bounds?;
        let mut best: Option<(i64, f32)> = None;
        for n in &tree.nodes {
            if n.a.is_some() {
                continue;
            }
            let p = Self::to_screen(&cam, &b, n.x, n.y);
            let d = f32::from(p.x - pos.x).powi(2) + f32::from(p.y - pos.y).powi(2);
            if d < 100.0 && best.map_or(true, |x| d < x.1) {
                best = Some((n.id, d));
            }
        }
        best.map(|x| x.0)
    }
}

impl Render for TreeView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = self.store.read(cx);
        let Some(tree) = s.tree.clone() else { return div().into_any_element() };
        let mut m = marks(s.analysis.as_deref(), s.brain.as_deref());
        for id in &self.asked {
            if m.cls.get(id) != Some(&Cls::Yours) {
                m.cls.insert(*id, Cls::Win);
            }
        }
        let m = Rc::new(m);
        // all asked-for passives in view, as large as fits (needs the size measured by an earlier frame)
        if self.pending_fit {
            let pts: Vec<(f32, f32)> = tree.nodes.iter().filter(|n| self.asked.contains(&n.id)).map(|n| (n.x as f32, n.y as f32)).collect();
            let mut cam = self.cam.borrow_mut();
            match (cam.bounds, pts.is_empty()) {
                (_, true) => self.pending_fit = false,
                (None, _) => window.request_animation_frame(),
                (Some(b), _) => {
                    let (x0, x1) = pts.iter().fold((f32::MAX, f32::MIN), |a, p| (a.0.min(p.0), a.1.max(p.0)));
                    let (y0, y1) = pts.iter().fold((f32::MAX, f32::MIN), |a, p| (a.0.min(p.1), a.1.max(p.1)));
                    cam.cx = (x0 + x1) / 2.0;
                    cam.cy = (y0 + y1) / 2.0;
                    let fit = (f32::from(b.size.width) / (x1 - x0 + 1200.0)).min(f32::from(b.size.height) / (y1 - y0 + 1200.0));
                    cam.zoom = fit.clamp(0.05, 0.4);
                    cam.chosen = true;
                    self.pending_fit = false;
                }
            }
        }
        if let Some(id) = self.pending_focus.take() {
            if let Some(n) = tree.nodes.iter().find(|n| n.id == id) {
                let mut cam = self.cam.borrow_mut();
                cam.cx = n.x as f32;
                cam.cy = n.y as f32;
                cam.zoom = cam.zoom.max(0.32);
                cam.chosen = true;
            }
        }
        let cam = self.cam.clone();
        let tree2: Arc<TreeLayout> = tree.clone();
        let m2 = m.clone();
        let selected = self.selected;
        let art = s.tree_art.clone();
        let canvas_el = canvas(
            {
                let cam = cam.clone();
                let tree = tree.clone();
                move |b, _, _| {
                    let mut cam = cam.borrow_mut();
                    cam.bounds = Some(b);
                    if !cam.chosen {
                        let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
                        for n in tree.nodes.iter().filter(|n| n.a.is_none()) {
                            x0 = x0.min(n.x);
                            y0 = y0.min(n.y);
                            x1 = x1.max(n.x);
                            y1 = y1.max(n.y);
                        }
                        if x1 > x0 {
                            cam.cx = ((x0 + x1) / 2.0) as f32;
                            cam.cy = ((y0 + y1) / 2.0) as f32;
                            cam.zoom = (f32::from(b.size.width) / (x1 - x0) as f32).min(f32::from(b.size.height) / (y1 - y0) as f32) * 0.95;
                        }
                    }
                }
            },
            move |b, _, window, _| {
                let cam = cam.borrow();
                let idx: HashMap<i64, &crate::model::TreeNode> = tree2.nodes.iter().map(|n| (n.id, n)).collect();
                window.paint_quad(fill(b, c(BG)));
                let z = cam.zoom;
                let w0 = (z * 7.0).clamp(0.7, 3.2);

                // ── connections: arcs and lines, batched per style ──
                let rank = |k: Cls| match k {
                    Cls::Other => 0u8,
                    Cls::Plan => 1,
                    Cls::Refund => 2,
                    Cls::Win => 3,
                    Cls::Yours => 4,
                };
                let mut batches: HashMap<(u8, bool), PathBuilder> = HashMap::new();
                for (i, (a_, b_)) in tree2.edges.iter().enumerate() {
                    let (Some(na), Some(nb)) = (idx.get(a_), idx.get(b_)) else { continue };
                    if na.a.is_some() || nb.a.is_some() || na.t == "mastery" || nb.t == "mastery" {
                        continue;
                    }
                    let ka = m2.cls.get(a_).copied().unwrap_or(Cls::Other);
                    let kb = m2.cls.get(b_).copied().unwrap_or(Cls::Other);
                    // an edge takes the weaker of its two ends (a path into the build is blue, not gold)
                    let k = if rank(ka) <= rank(kb) { ka } else { kb };
                    let k = if k == Cls::Yours && !(ka == Cls::Yours && kb == Cls::Yours) { Cls::Plan } else { k };
                    let pts = edge_points(na, nb, tree2.eo.get(i).copied().unwrap_or(0.0), &tree2.radii);
                    // cull edges fully off-screen
                    let sp: Vec<Point<Pixels>> = pts.iter().map(|(x, y)| Self::to_screen(&cam, &b, *x, *y)).collect();
                    if !sp.iter().any(|p| b.dilate(px(40.)).contains(p)) {
                        continue;
                    }
                    let lit = k != Cls::Other && k != Cls::Plan;
                    let mut add = |glow: bool| {
                        let w = match (k, glow) {
                            (_, true) => w0 * 4.5,
                            (Cls::Other, _) => w0,
                            (Cls::Plan, _) => w0 * 1.3,
                            _ => w0 * 1.8,
                        };
                        let pb = batches.entry((rank(k), glow)).or_insert_with(|| PathBuilder::stroke(px(w)));
                        pb.move_to(sp[0]);
                        for p in &sp[1..] {
                            pb.line_to(*p);
                        }
                    };
                    if lit {
                        add(true);
                    }
                    add(false);
                }
                let style = |r: u8, glow: bool| -> Hsla {
                    let (hex, a) = match r {
                        0 => (0x2a2a2e, if z < 0.08 { 0.6 } else { 0.9 }),
                        1 => (tone_hex_of(Cls::Plan), 0.6),
                        2 => (WARN, 0.95),
                        3 => (GOOD, 0.95),
                        _ => (INK, 0.9),
                    };
                    ca(hex, if glow { 0.10 } else { a })
                };
                for glow in [true, false] {
                    for r in 0..=4u8 {
                        if let Some(pb) = batches.remove(&(r, glow)) {
                            if let Ok(p) = pb.build() {
                                window.paint_path(p, style(r, glow));
                            }
                        }
                    }
                }

                // ── nodes ──
                for n in &tree2.nodes {
                    if n.a.is_some() || n.t == "mastery" || n.t == "classstart" || n.t == "ascendstart" {
                        continue;
                    }
                    let p = Self::to_screen(&cam, &b, n.x, n.y);
                    if !b.dilate(px(30.)).contains(&p) {
                        continue;
                    }
                    let (base, min) = match n.t.as_str() {
                        "keystone" => (58.0, 3.5),
                        "notable" => (40.0, 2.4),
                        "jewel" => (36.0, 2.2),
                        _ => (25.0, 1.1),
                    };
                    let cls = m2.cls.get(&n.id).copied().unwrap_or(Cls::Other);
                    // on a small tree the unlit ones shrink with it, or they'd run together into a grey mass
                    let min = if cls == Cls::Other { min * (z / 0.045).clamp(0.45, 1.0) } else { min };
                    let r = (base * z).max(min);
                    let big = n.t == "notable" || n.t == "keystone" || n.t == "jewel";
                    let ring_col = match cls {
                        Cls::Other => if big { c(0x4a4a51) } else { c(0x333338) },
                        k => c(tone_hex_of(k)),
                    };
                    let disc = |rr: f32| Bounds::new(point(p.x - px(rr), p.y - px(rr)), size(px(2.0 * rr), px(2.0 * rr)));
                    let art_ = art.get(&n.id).filter(|_| r >= 5.0);
                    if let Some((_, ri)) = art_ {
                        // soft halo for lit nodes
                        if matches!(cls, Cls::Yours | Cls::Win | Cls::Refund) {
                            let hr = r * 1.45;
                            window.paint_quad(fill(disc(hr), ca(tone_hex_of(cls), 0.16)).corner_radii(px(hr)));
                        }
                        window.paint_quad(fill(disc(r), c(BG)).corner_radii(px(r)));
                        let ir = r * 0.84;
                        let _ = window.paint_image(disc(ir), disc(ir), Corners::all(px(ir)), ri.clone(), 0, cls == Cls::Other);
                        if cls == Cls::Other {
                            // dim unrelated art so the build reads first
                            window.paint_quad(fill(disc(ir), ca(BG, 0.45)).corner_radii(px(ir)));
                        }
                        let bw = (r * 0.13).clamp(1.0, 3.5);
                        window.paint_quad(quad(disc(r), px(r), transparent_black(), px(bw), ring_col, BorderStyle::Solid));
                        if n.t == "keystone" {
                            let r2 = r + bw + 2.0;
                            window.paint_quad(quad(disc(r2), px(r2), transparent_black(), px(1.0), ca(tone_hex_of(if cls == Cls::Other { Cls::Plan } else { cls }), if cls == Cls::Other { 0.35 } else { 0.7 }), BorderStyle::Solid));
                        }
                    } else {
                        let fillc = match cls {
                            Cls::Other => match (big, z < 0.08) {
                                (true, true) => c(0x333338),
                                (true, false) => c(0x3f3f45),
                                (false, true) => c(0x1e1e21),
                                (false, false) => c(0x28282c),
                            },
                            k => c(tone_hex_of(k)),
                        };
                        if r >= 8.0 {
                            // close up, a passive without a picture (a jewel socket) is an empty ring
                            window.paint_quad(quad(disc(r), px(r), c(BG), px((r * 0.13).clamp(1.0, 3.5)), ring_col, BorderStyle::Solid));
                        } else {
                            window.paint_quad(fill(disc(r), fillc).corner_radii(px(r)));
                        }
                        if big && r >= 3.0 && r < 8.0 && (cls != Cls::Other || z >= 0.08) {
                            window.paint_quad(quad(disc(r + 1.5), px(r + 1.5), transparent_black(), px(1.0), ring_col, BorderStyle::Solid));
                        }
                    }
                    if selected == Some(n.id) {
                        let rr = r + 5.0;
                        window.paint_quad(quad(disc(rr), px(rr), transparent_black(), px(2.0), c(0xffffff), BorderStyle::Solid));
                    }
                }
            },
        )
        .size_full();

        // hover / selection label
        let label_id = self.hover.map(|h| h.0).or(self.selected);
        let label = label_id.and_then(|id| {
            let n = tree.nodes.iter().find(|n| n.id == id)?;
            let cam = self.cam.borrow();
            let b = cam.bounds?;
            let p = self.hover.map(|h| h.1).unwrap_or_else(|| Self::to_screen(&cam, &b, n.x, n.y));
            // the label goes to the side of the passive that has room, and never over it
            let (x, y) = (p.x - b.origin.x, p.y - b.origin.y);
            let wide = px(320.).min(b.size.width - px(2. * S16));
            let left = (x + px(20.)).min(b.size.width - wide - px(S16)).max(px(S16));
            let above = y > b.size.height * 0.5;
            Some(
                col()
                    .gap(px(S4))
                    .absolute()
                    .left(left)
                    .when(above, |d| d.bottom(b.size.height - y + px(20.)))
                    .when(!above, |d| d.top(y + px(20.)))
                    .w(wide)
                    .px(px(S16))
                    .py(px(S12))
                    .rounded(px(R_CTRL))
                    .bg(c(RAISED))
                    .shadow_lg()
                    .child(body(n.name.clone()).font_weight(FontWeight::MEDIUM))
                    .children(n.sd.iter().take(6).map(|l| small(l.clone())))
                    .children(m.info.get(&id).map(|i| fact(i.clone()).pt(px(S4)))),
            )
        });

        div()
            .id("tree")
            .relative()
            .size_full()
            // (Windows has no grabbing hand: while dragging it's the arrow there)
            .map(|d| match (self.drag.as_ref().map_or(false, |x| x.3), self.hover.is_some()) {
                (true, _) => d.cursor_grabbing(),
                (_, true) => d.cursor_pointer(),
                _ => d,
            })
            .child(canvas_el)
            .children(label)
            .on_scroll(cx.listener(|this, ev: &ScrollEvent, _, cx| {
                let dy = f32::from(ev.delta.pixel_delta(px(20.)).y);
                let mut cam = this.cam.borrow_mut();
                let Some(b) = cam.bounds else { return };
                let f = (1.0015f32).powf(dy);
                let nz = (cam.zoom * f).clamp(0.01, 1.2);
                // keep the point under the cursor fixed
                let o = b.center();
                let wx = cam.cx + f32::from(ev.position.x - o.x) / cam.zoom;
                let wy = cam.cy + f32::from(ev.position.y - o.y) / cam.zoom;
                cam.zoom = nz;
                cam.chosen = true;
                cam.cx = wx - f32::from(ev.position.x - o.x) / nz;
                cam.cy = wy - f32::from(ev.position.y - o.y) / nz;
                drop(cam);
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, _, _| {
                    let cam = this.cam.borrow();
                    this.drag = Some((ev.position, cam.cx, cam.cy, false));
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseUpEvent, _, cx| {
                    if let Some((_, _, _, moved)) = this.drag.take() {
                        if !moved {
                            let t = this.store.read(cx).tree.clone();
                            if let Some(t) = t {
                                this.selected = this.node_at(&t, ev.position);
                            }
                        }
                    }
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| {
                if let Some((start, cx0, cy0, moved)) = this.drag.as_mut() {
                    if ev.pressed_button == Some(MouseButton::Left) {
                        let dx = f32::from(ev.position.x - start.x);
                        let dy = f32::from(ev.position.y - start.y);
                        if dx.abs() + dy.abs() > 3.0 {
                            *moved = true;
                        }
                        let mut cam = this.cam.borrow_mut();
                        cam.chosen = true;
                        cam.cx = *cx0 - dx / cam.zoom;
                        cam.cy = *cy0 - dy / cam.zoom;
                        drop(cam);
                        this.hover = None;
                        cx.notify();
                        return;
                    }
                    this.drag = None;
                }
                let t = this.store.read(cx).tree.clone();
                if let Some(t) = t {
                    let h = this.node_at(&t, ev.position).map(|id| (id, ev.position));
                    if h.map(|x| x.0) != this.hover.map(|x| x.0) {
                        this.hover = h;
                        cx.notify();
                    }
                }
            }))
            .into_any_element()
    }
}

impl MainView {
    pub fn passives(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let a = match self.need_analysis(cx) {
            Ok(a) => a,
            Err(e) => return div().p(px(MARGIN)).child(e).into_any_element(),
        };
        let me = cx.entity();
        let s = self.store.read(cx);
        let tree: AnyElement = if s.tree.is_some() { self.tree_view.clone().into_any_element() } else { div().size_full().flex().items_center().justify_center().child(working("Drawing the tree")).into_any_element() };
        let key = |hex: u32, t: &'static str| row().flex_none().gap(px(6.)).child(div().size(px(8.)).rounded_full().bg(c(hex))).child(label(t));
        let back = refund_plan(&a).0.iter().any(|b| b.give_back());
        let wide = f32::from(window.viewport_size().width) >= 1080.0;
        let legend = row()
            .flex_none()
            .flex_wrap()
            .gap_x(px(S16))
            .gap_y(px(S4))
            .px(px(if wide { S16 } else { MARGIN }))
            .py(px(S16))
            .child(key(INK, "Yours"))
            .child(key(GOOD, "Take next"))
            .when(a.divergence.is_some(), |r| r.child(key(tone_hex_of(Cls::Plan), "Later in the build")))
            .when(back, |r| r.child(key(WARN, "Give back")));
        let canvas_ = div().flex().flex_col().overflow_hidden().child(div().flex_1().min_h_0().w_full().overflow_hidden().child(tree)).child(legend);
        let side = self.tree_side(s, &a, &me);
        // beside the tree when there is room, under it when there isn't
        if wide {
            div()
                .size_full()
                .flex()
                .flex_row()
                .child(canvas_.flex_1().min_w_0().h_full())
                .child(div().id("tree-side").w(px(376.)).flex_none().h_full().overflow_y_scroll().child(side.pl(px(S24)).pr(px(MARGIN)).pt(px(MARGIN)).pb(px(S48)).map(super::view::shot_scroll)))
                .into_any_element()
        } else {
            div()
                .size_full()
                .flex()
                .flex_col()
                .child(canvas_.w_full().flex_1().min_h_0())
                .child(div().id("tree-side").w_full().h(relative(0.46)).flex_none().overflow_y_scroll().child(side.px(px(MARGIN)).pt(px(S24)).pb(px(S48)).map(super::view::shot_scroll)))
                .into_any_element()
        }
    }

    /// Next to the tree: the next step, then what else is worth going for, then what to give back.
    fn tree_side(&self, s: &Store, a: &Analysis, me: &Entity<Self>) -> Div {
        let tv = self.tree_view.clone();
        let art = |id: i64| s.tree_art.get(&id).map(|x| x.0.clone());
        let wins = next_wins(a);
        let points = |n: f64| plural(n as usize, "point");
        let go = |id: i64| {
            let tv = tv.clone();
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| tv.update(cx, |t, cx| t.focus(id, cx))
        };
        let mut out = col().gap(px(S32));

        // the next step
        let step = tree_step(s.brain.as_deref());
        if let Some(st) = step {
            let (tv, ids) = (tv.clone(), step_nodes(a, st));
            out = out.child(
                col()
                    .gap(px(S16))
                    .child(side_head(&st.title, &st.gain, &st.why))
                    .child(how_lines(&st.how, true))
                    .children(st.note.clone().map(small))
                    .when(!ids.is_empty(), |d| d.child(row().pt(px(S4)).child(primary("tree-show", "Show me").on_click(move |_, _, cx| tv.update(cx, |t, cx| t.show(ids.clone(), cx)))))),
            );
        } else if let Some((id, name, n, d, path)) = wins.first().cloned() {
            let tv = tv.clone();
            let ids = goal_last(path, id);
            out = out.child(
                col()
                    .gap(px(S16))
                    .child(side_head(&format!("Go for {name}"), &d, &format!("{} away. The most you can get for each point from where you are.", points(n))))
                    .child(row().pt(px(S4)).child(primary("tree-show", "Show me").on_click(move |_, _, cx| tv.update(cx, |t, cx| t.show(ids.clone(), cx))))),
            );
        } else {
            out = out.child(narrow_lead("Nothing left to take nearby"));
        }

        let win_row = |id: i64, name: &str, n: f64, d: &Delta| {
            press_row(("win", id as usize)).py(px(10.)).gap(px(S12)).child(art_tile(art(id), Ico::Star, 36.)).child(col().flex_1().gap(px(0.)).child(body(name.to_string())).child(row().flex_wrap().gap_x(px(S12)).gap_y(px(0.)).child(label(points(n))).child(gain_or(d, false, "").text_size(px(T_SMALL)).line_height(px(19.))))).on_click(go(id))
        };
        // the step's own goal isn't repeated here
        let goal = step.and_then(|st| step_nodes(a, st).last().copied()).or(wins.first().filter(|_| step.is_none()).map(|w| w.0));
        let rest: Vec<_> = wins.iter().filter(|w| Some(w.0) != goal).take(8).collect();
        if !rest.is_empty() {
            let heading = if a.divergence.is_some() { "Close by in the build" } else { "Close by" };
            out = out.child(col().gap(px(S4)).child(title(heading)).child(rows(rest.iter().map(|(id, name, n, d, _)| win_row(*id, name, *n, d)))));
        }

        // what to give back: with prices when they're known
        let (branches, connectors) = refund_plan(a);
        if !branches.is_empty() {
            let plan = s.misc.as_ref().and_then(|m| crate::extras::respec_plan(a, m));
            let price = |id: i64| plan.as_ref().and_then(|p| p.steps.iter().find(|x| x.id == id));
            let line = |b: &RefundBranch| {
                let cost = match price(b.id) {
                    // ascendancy points cost five times as much: say why the price jumps
                    Some(x) => {
                        let what = if x.ascendancy_points > 0 { format!(", {} of them ascendancy", if x.ascendancy_points == b.points { "all".into() } else { x.ascendancy_points.to_string() }) } else { String::new() };
                        if x.gold > 0.0 { format!("{what}, {} gold", gold(x.gold)) } else { what }
                    }
                    None => String::new(),
                };
                press_row(("ref", b.id as usize))
                    .py(px(10.))
                    .gap(px(S12))
                    .child(art_tile(art(b.id), Ico::Star, 36.))
                    .child(col().flex_1().gap(px(0.)).child(body(b.name.clone())).child(row().flex_wrap().gap_x(px(S12)).gap_y(px(0.)).child(label(format!("{}{cost}", plural(b.points, "point")))).child(gain_or(&minus(&b.loss), false, "you lose nothing").text_size(px(T_SMALL)).line_height(px(19.)))))
                    .on_click(go(b.id))
            };
            let (cheap, useful): (Vec<_>, Vec<_>) = branches.iter().partition(|b| b.give_back());
            if !cheap.is_empty() {
                let about = match &plan {
                    Some(p) if p.gold > 0.0 => {
                        let asc: usize = p.steps.iter().map(|x| x.ascendancy_points).sum();
                        let more = if asc > 0 { format!(" and {}", plural(asc, "ascendancy point")) } else { String::new() };
                        format!("Not in the build, and they do little for you. {}{more} back for {} gold{}.", points(p.points as f64), gold(p.gold), if p.points + asc > 1 { format!(", about {} a point", gold(p.gold_per_point)) } else { String::new() })
                    }
                    _ => "Not in the build, and they do little for you.".into(),
                };
                let mut d = col().gap(px(S4)).child(title("Give back")).child(small(about)).child(rows(cheap.iter().map(|b| line(b))));
                if let Some(p) = plan.as_ref().filter(|p| !p.spend.is_empty()) {
                    d = d.child(small(format!("Then spend them on {}.", list(&p.spend.iter().map(|w| w.name.clone()).collect::<Vec<_>>()))));
                }
                out = out.child(d);
            }
            if !useful.is_empty() || !connectors.is_empty() {
                let k = useful.len() + connectors.len();
                let inside = || {
                    col()
                        .gap(px(S8))
                        .child(rows(useful.iter().map(|b| line(b))))
                        .children(connectors.iter().map(|x| small(format!("{} is the way to {}.", x.name, list(&x.keeps)))))
                        .into_any_element()
                };
                let open = self.is_open("tree-keep");
                out = out.child(
                    col()
                        .gap(px(0.))
                        .child(press_row("tree-keep").child(col().gap(px(0.)).flex_1().child(body("Keep for now")).child(label(format!("{} not in the build, but useful", cap_count(k))))).child(chevron(open)).on_click(Self::toggler(me, "tree-keep")))
                        .when(open, |d| d.child(self.reveal("tree-keep", inside()))),
                );
            }
        }
        out
    }
}

/// The page's sentence, sized for the narrow column.
fn narrow_lead(t: &str) -> Div {
    lead(sentences(t)).text_size(px(28.)).line_height(px(36.))
}
fn side_head(what: &str, gives: &Delta, why: &str) -> Div {
    col().gap(px(S8)).child(narrow_lead(what)).child(gain(gives, false).text_size(px(T_TITLE)).line_height(px(28.))).when(!why.is_empty(), |d| d.child(small(sentences(why))))
}

/// What you lose, as a change: a loss of 3% is −3%.
fn minus(d: &Delta) -> Delta {
    Delta { value: -d.value, dps_pct: -d.dps_pct, ehp_pct: -d.ehp_pct, ms_pct: -d.ms_pct, life: -d.life, es: -d.es, res: d.res.map(|r| -r), attr_problems: vec![], spirit_problem: None }
}
fn cap_count(n: usize) -> String {
    crate::assess::cap(&count(n))
}
