//! Passive tree: PoB's tree layout drawn on a canvas, with pan (drag) and zoom (wheel). Colours: your passives,
//! build passives you haven't taken, the paths to the next wins, and off-build passives to refund.
use gpui_kit::*;
#[allow(unused_imports)]
use gpui_kit::component::{Disableable, Selectable, Sizable};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use super::store::Store;
use super::*;
use crate::assess::{delta, impact_text, refund_plan};
use crate::model::{Analysis, TreeLayout};

#[derive(Default)]
struct Cam {
    zoom: f32,
    cx: f32,
    cy: f32,
    bounds: Option<Bounds<Pixels>>,
    fitted: bool,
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

fn marks(a: Option<&Analysis>) -> Marks {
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
    if let Some(dv) = &a.divergence {
        let mut nexts: Vec<_> = dv.missing_nodes.iter().filter(|n| n.path_stats.is_some() && n.path_len.unwrap_or(0.0) > 0.0 && n.node.ascendancy.is_none()).map(|n| (n, delta(n.path_stats.as_ref().unwrap(), &dv.base))).collect();
        nexts.sort_by(|x, y| (y.1.value / y.0.path_len.unwrap()).partial_cmp(&(x.1.value / x.0.path_len.unwrap())).unwrap());
        for (n, d) in nexts.iter().take(3) {
            for id in n.path_ids.iter().flatten() {
                if cls.get(id) != Some(&Cls::Yours) {
                    cls.insert(*id, Cls::Win);
                }
            }
            info.insert(n.node.id, format!("Next win — {} points: {}", n.path_len.unwrap(), impact_text(d)));
        }
        for n in &dv.missing_nodes {
            if let Some(st) = &n.stats1 {
                info.entry(n.node.id).or_insert_with(|| format!("In the build: {}", impact_text(&delta(st, &dv.base))));
            }
        }
        let (branches, connectors) = refund_plan(a);
        for b in &branches {
            for id in &b.ids {
                cls.insert(*id, Cls::Refund);
            }
            info.insert(b.id, format!("Off-build ({} pts) — losing it: {}", b.points, impact_text(&b.loss)));
        }
        for c_ in connectors {
            info.insert(c_.id, format!("Off-build, but on the path to {}", c_.keeps.join(", ")));
        }
    } else if let Some(nb) = &a.nearby {
        let mut v: Vec<_> = nb.notables.iter().map(|n| (n, delta(&n.path_stats, &nb.base))).collect();
        v.sort_by(|x, y| (y.1.value / y.0.path_len.max(1.0)).partial_cmp(&(x.1.value / x.0.path_len.max(1.0))).unwrap());
        for (n, d) in v.iter().take(3) {
            for id in &n.path_ids {
                if cls.get(id) != Some(&Cls::Yours) {
                    cls.insert(*id, Cls::Win);
                }
            }
            info.insert(n.id, format!("Nearby — {} points: {}", n.path_len, impact_text(d)));
        }
    }
    Marks { cls, info }
}

fn tone_hex_of(c_: Cls) -> u32 {
    match c_ {
        Cls::Other => 0x5a5148,
        Cls::Plan => 0x6aa0e0,
        Cls::Yours => GOLD,
        Cls::Win => 0x6fdf73,
        Cls::Refund => 0xe06c5a,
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

fn color_of(c_: Cls) -> Hsla {
    match c_ {
        Cls::Other => ca(0x5a5148, 0.55),
        Cls::Plan => ca(0x6aa0e0, 0.85),
        Cls::Yours => c(GOLD),
        Cls::Win => c(0x6fdf73),
        Cls::Refund => c(0xe06c5a),
    }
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
        let mut m = marks(s.analysis.as_deref());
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
                    cam.fitted = true;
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
                cam.fitted = true;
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
                    if !cam.fitted {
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
                            cam.fitted = true;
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
                        0 => (0x342e28, if z < 0.08 { 0.55 } else { 0.9 }),
                        1 => (0x5f8fcb, 0.55),
                        2 => (0xe06c5a, 0.95),
                        3 => (0x6fdf73, 0.95),
                        _ => (GOLD, 1.0),
                    };
                    ca(hex, if glow { 0.14 } else { a })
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
                    let r = (base * z).max(min);
                    let cls = m2.cls.get(&n.id).copied().unwrap_or(Cls::Other);
                    let big = n.t == "notable" || n.t == "keystone" || n.t == "jewel";
                    let ring_col = match cls {
                        Cls::Other => if big { c(0x6a5c47) } else { c(0x3d362e) },
                        Cls::Plan => ca(0x6aa0e0, 0.9),
                        k => color_of(k),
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
                            window.paint_quad(quad(disc(r2), px(r2), transparent_black(), px(1.0), ca(0xd6b068, if cls == Cls::Other { 0.35 } else { 0.8 }), BorderStyle::Solid));
                        }
                    } else {
                        let fillc = match cls {
                            Cls::Other => match (big, z < 0.08) {
                                (true, true) => c(0x3b3329),
                                (true, false) => c(0x4d4335),
                                (false, true) => c(0x262119),
                                (false, false) => c(0x302a24),
                            },
                            k => color_of(k),
                        };
                        window.paint_quad(fill(disc(r), fillc).corner_radii(px(r)));
                        if big && r >= 3.0 && (cls != Cls::Other || z >= 0.08) {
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
            let lx = (p.x - b.origin.x + px(14.)).min(b.size.width - px(330.)).max(px(4.));
            let ly = (p.y - b.origin.y + px(14.)).min(b.size.height - px(160.)).max(px(4.));
            Some(
                div()
                    .absolute()
                    .left(lx)
                    .top(ly)
                    .w(px(320.))
                    .p_2()
                    .rounded_md()
                    .bg(ca(PANEL2, 0.96))
                    .border_1()
                    .border_color(c(BORDER))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(title(n.name.clone()))
                    .children(n.sd.iter().take(6).map(|l| muted(l.clone())))
                    .children(m.info.get(&id).map(|i| div().text_sm().text_color(c(GOLD)).child(i.clone()))),
            )
        });

        div()
            .id("tree")
            .relative()
            .size_full()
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
