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
use super::tabs::{counted, gold};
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
    /// worked out once and kept until what they're made from changes: a frame is drawn for every move of the mouse
    map: Option<Rc<Map>>,
    marks: Option<Marked>,
    lines: Rc<RefCell<Option<Lines>>>,
}

/// The tree's own geometry, for one loaded tree.
struct Map {
    tree: Arc<TreeLayout>,
    /// your ascendancy: its passives are drawn, the others' aren't
    asc: Option<String>,
    /// (one end, other end, how it runs, the box around it), without the connections that aren't drawn
    edges: Vec<(i64, i64, Run, [f32; 4])>,
    /// the box around the passives that are drawn
    all: [f32; 4],
}
/// The marks, with what they were made from.
struct Marked {
    analysis: Option<Arc<Analysis>>,
    brain: Option<Arc<BrainPlan>>,
    asked: Vec<i64>,
    marks: Rc<Marks>,
}
impl Marked {
    fn still(&self, analysis: &Option<Arc<Analysis>>, brain: &Option<Arc<BrainPlan>>, asked: &[i64]) -> bool {
        same(&self.analysis, analysis) && same(&self.brain, brain) && self.asked == asked
    }
}
/// The connections as drawn, for one view of the tree.
struct Lines {
    map: Rc<Map>,
    marks: Rc<Marks>,
    view: (f32, f32, f32, Bounds<Pixels>),
    paths: Vec<(Path, Hsla)>,
}
fn same<T>(a: &Option<Arc<T>>, b: &Option<Arc<T>>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        (None, None) => true,
        _ => false,
    }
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

/// The plan's steps that are done on the tree, in order.
fn tree_steps(p: Option<&BrainPlan>) -> impl Iterator<Item = &Step> {
    p.into_iter().flat_map(|p| &p.steps).filter(|s| matches!(s.kind, StepKind::Points | StepKind::Respec | StepKind::Ascend | StepKind::Jewel))
}
fn tree_step(p: Option<&BrainPlan>) -> Option<&Step> {
    tree_steps(p).next()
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
    // your ascendancy sits by itself: what to take next there is always worth showing
    for id in plan.iter().flat_map(|p| &p.steps).filter(|s| s.kind == StepKind::Ascend).flat_map(|s| &s.nodes) {
        cls.insert(*id, Cls::Win);
    }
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
        let lost = cls.get(id) == Some(&Cls::Yours) && tree_step(plan).map_or(false, |s| s.kind == StepKind::Respec);
        cls.insert(*id, if lost { Cls::Refund } else { Cls::Win });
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

/// How a connection runs, in the tree's own coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Run {
    Line((f32, f32), (f32, f32)),
    /// centre, radius, from this angle, by this much
    Arc((f32, f32), f32, f32, f32),
}
impl Run {
    /// The points to draw it through at `zoom`: as few as look round.
    fn points(&self, zoom: f32, mut to: impl FnMut(f32, f32)) {
        match *self {
            Run::Line(a, b) => {
                to(a.0, a.1);
                to(b.0, b.1);
            }
            Run::Arc((cx, cy), r, from, by) => {
                // a straight piece may cut a fifth of a pixel off the curve
                let step = 2.0 * (1.0 - 0.2 / (r * zoom).max(0.4)).acos();
                let n = (by.abs() / step).ceil().clamp(1.0, 48.0) as usize;
                for i in 0..=n {
                    let t = from + by * i as f32 / n as f32;
                    to(cx + r * t.cos(), cy + r * t.sin());
                }
            }
        }
    }
}
/// Following PoB: arcs along a cluster orbit, or across a circle of the connection's own orbit radius (PoE2
/// `connection.orbit`, sign = which side), else a straight line.
fn run_of(a: &crate::model::TreeNode, b: &crate::model::TreeNode, orb: f64, radii: &[f64]) -> Run {
    use std::f64::consts::PI;
    let arc = |cx: f64, cy: f64, r: f64| {
        let a1 = (a.y - cy).atan2(a.x - cx);
        let mut d = (b.y - cy).atan2(b.x - cx) - a1;
        while d > PI {
            d -= 2.0 * PI;
        }
        while d < -PI {
            d += 2.0 * PI;
        }
        Run::Arc((cx as f32, cy as f32), r as f32, a1 as f32, d as f32)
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
    Run::Line((a.x as f32, a.y as f32), (b.x as f32, b.y as f32))
}
fn around(points: impl Iterator<Item = (f32, f32)>) -> [f32; 4] {
    points.fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, p| [b[0].min(p.0), b[1].min(p.1), b[2].max(p.0), b[3].max(p.1)])
}
impl Map {
    fn new(tree: Arc<TreeLayout>, asc: Option<String>) -> Map {
        let idx: HashMap<i64, &crate::model::TreeNode> = tree.nodes.iter().map(|n| (n.id, n)).collect();
        let drawn = |id: &i64| idx.get(id).copied().filter(|n| (n.a.is_none() || n.a == asc) && !matches!(n.t.as_str(), "mastery" | "ascendstart"));
        let edges = tree
            .edges
            .iter()
            .enumerate()
            .filter_map(|(i, (a, b))| {
                let run = run_of(drawn(a)?, drawn(b)?, tree.eo.get(i).copied().unwrap_or(0.0), &tree.radii);
                let mut pts = vec![];
                run.points(1.0, |x, y| pts.push((x, y)));
                Some((*a, *b, run, around(pts.into_iter())))
            })
            .collect();
        let all = around(tree.nodes.iter().filter(|n| n.a.is_none() || n.a == asc).map(|n| (n.x as f32, n.y as f32)));
        Map { edges, all, tree, asc }
    }
}
/// The ascendancy you have, as the tree calls it.
fn ascendancy(tree: &TreeLayout, a: Option<&Analysis>) -> Option<String> {
    let you = a?.you.as_ref()?;
    let is = |n: &&crate::model::TreeNode| n.a.as_deref() == Some(you.state.ascendancy.as_str());
    let mut of_one = tree.nodes.iter().filter(|n| n.a.is_some());
    of_one.clone().find(is).or_else(|| of_one.find(|n| you.details.node_ids.contains(&n.id)))?.a.clone()
}
/// The connections that are in view, batched per look: the glow under them first, then each kind over the plainer ones.
fn lines(map: &Map, m: &Marks, cam: &Cam, b: &Bounds<Pixels>) -> Vec<(Path, Hsla)> {
    let z = cam.zoom;
    let w0 = (z * 7.0).clamp(0.7, 3.2);
    let rank = |k: Cls| match k {
        Cls::Other => 0usize,
        Cls::Plan => 1,
        Cls::Refund => 2,
        Cls::Win => 3,
        Cls::Yours => 4,
    };
    let width = [w0, w0 * 1.3, w0 * 1.8, w0 * 1.8, w0 * 1.8];
    let mut thin: [Option<PathBuilder>; 5] = Default::default();
    let mut glow: [Option<PathBuilder>; 5] = Default::default();
    // the part of the tree that's in view, with room for the lines' width
    let (hw, hh) = ((f32::from(b.size.width) / 2.0 + 40.0) / z, (f32::from(b.size.height) / 2.0 + 40.0) / z);
    let view = [cam.cx - hw, cam.cy - hh, cam.cx + hw, cam.cy + hh];
    for (a_, b_, run, bx) in &map.edges {
        if bx[2] < view[0] || bx[0] > view[2] || bx[3] < view[1] || bx[1] > view[3] {
            continue;
        }
        let ka = m.cls.get(a_).copied().unwrap_or(Cls::Other);
        let kb = m.cls.get(b_).copied().unwrap_or(Cls::Other);
        // an edge takes the weaker of its two ends (a path into the build is blue, not gold)
        let k = rank(ka).min(rank(kb));
        let add = |pb: &mut PathBuilder| {
            let mut first = true;
            run.points(z, |x, y| {
                let p = TreeView::to_screen(cam, b, x as f64, y as f64);
                if std::mem::take(&mut first) { pb.move_to(p) } else { pb.line_to(p) }
            });
        };
        add(thin[k].get_or_insert_with(|| PathBuilder::stroke(px(width[k]))));
        if k > 1 {
            add(glow[k].get_or_insert_with(|| PathBuilder::stroke(px(w0 * 4.5))));
        }
    }
    let ink = [(0x2a2a2e, if z < 0.08 { 0.6 } else { 0.9 }), (tone_hex_of(Cls::Plan), 0.6), (WARN, 0.95), (GOOD, 0.95), (INK, 0.9)];
    let glows = glow.into_iter().enumerate().map(|(k, pb)| (pb, ca(ink[k].0, 0.10)));
    glows.chain(thin.into_iter().enumerate().map(|(k, pb)| (pb, ca(ink[k].0, ink[k].1)))).filter_map(|(pb, ink)| Some((pb?.build().ok()?, ink))).collect()
}

impl TreeView {
    pub fn new(store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |_, _, cx| cx.notify()).detach();
        TreeView { store, cam: Default::default(), hover: None, selected: None, drag: None, pending_focus: None, asked: vec![], pending_fit: false, map: None, marks: None, lines: Default::default() }
    }
    fn map(&mut self, tree: &Arc<TreeLayout>, analysis: Option<&Analysis>) -> Rc<Map> {
        let asc = ascendancy(tree, analysis);
        if let Some(m) = self.map.as_ref().filter(|m| Arc::ptr_eq(&m.tree, tree) && m.asc == asc) {
            return m.clone();
        }
        self.map.insert(Rc::new(Map::new(tree.clone(), asc))).clone()
    }
    /// What lights up: the character, the plan and the step you asked to see.
    fn marks(&mut self, analysis: Option<Arc<Analysis>>, brain: Option<Arc<BrainPlan>>) -> Rc<Marks> {
        if let Some(m) = self.marks.as_ref().filter(|m| m.still(&analysis, &brain, &self.asked)) {
            return m.marks.clone();
        }
        let mut m = marks(analysis.as_deref(), brain.as_deref());
        for id in &self.asked {
            if m.cls.get(id) != Some(&Cls::Yours) {
                m.cls.insert(*id, Cls::Win);
            }
        }
        self.marks.insert(Marked { analysis, brain, asked: self.asked.clone(), marks: Rc::new(m) }).marks.clone()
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
    /// Move the view a little (to time a frame while panning).
    #[cfg(feature = "shots")]
    pub fn nudge(&mut self) {
        let mut cam = self.cam.borrow_mut();
        cam.chosen = true;
        cam.cx += 1.0;
    }
    fn to_screen(cam: &Cam, b: &Bounds<Pixels>, x: f64, y: f64) -> Point<Pixels> {
        let o = b.center();
        point(o.x + px((x as f32 - cam.cx) * cam.zoom), o.y + px((y as f32 - cam.cy) * cam.zoom))
    }
    fn node_at(&self, tree: &TreeLayout, pos: Point<Pixels>) -> Option<i64> {
        let cam = self.cam.borrow();
        let b = cam.bounds?;
        let asc = self.map.as_ref().and_then(|m| m.asc.clone());
        let mut best: Option<(i64, f32)> = None;
        for n in &tree.nodes {
            if n.a.is_some() && n.a != asc {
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
        let (analysis, brain, art) = (s.analysis.clone(), s.brain.clone(), s.tree_art.clone());
        let map = self.map(&tree, analysis.as_deref());
        let m = self.marks(analysis, brain);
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
        let (m2, kept) = (m.clone(), self.lines.clone());
        let selected = self.selected;
        let canvas_el = canvas(
            {
                let (cam, [x0, y0, x1, y1]) = (cam.clone(), map.all);
                move |b, _, _| {
                    let mut cam = cam.borrow_mut();
                    cam.bounds = Some(b);
                    if !cam.chosen && x1 > x0 {
                        cam.cx = (x0 + x1) / 2.0;
                        cam.cy = (y0 + y1) / 2.0;
                        cam.zoom = (f32::from(b.size.width) / (x1 - x0)).min(f32::from(b.size.height) / (y1 - y0)) * 0.95;
                    }
                }
            },
            move |b, _, window, _| {
                let cam = cam.borrow();
                window.paint_quad(fill(b, c(BG)));
                let z = cam.zoom;

                // ── connections: kept while the view stays where it is (hovering, a new label) ──
                let view = (z, cam.cx, cam.cy, b);
                let mut kept = kept.borrow_mut();
                let asc = map.asc.clone();
                if !kept.as_ref().map_or(false, |l| l.view == view && Rc::ptr_eq(&l.marks, &m2) && Rc::ptr_eq(&l.map, &map)) {
                    *kept = Some(Lines { paths: lines(&map, &m2, &cam, &b), map: map.clone(), marks: m2.clone(), view });
                }
                for (path, ink) in kept.iter().flat_map(|l| &l.paths) {
                    window.paint_path(path.clone(), *ink);
                }

                // ── nodes ──
                for n in &tree2.nodes {
                    if n.a.is_some() && n.a != asc || n.t == "mastery" || n.t == "classstart" || n.t == "ascendstart" {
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
                    .child(side_head(&st.title, &st.gain, &st.why).children(counted(s.brain.as_deref(), st)))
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

        // the other steps on the tree: ascendancy, jewels, points of a weapon set
        let more: Vec<_> = tree_steps(s.brain.as_deref())
            .skip(1)
            .enumerate()
            .map(|(i, st)| {
                let (tv, ids) = (tv.clone(), step_nodes(a, st));
                press_row(("tree-then", i))
                    .py(px(10.))
                    .child(col().flex_1().gap(px(0.)).child(body(sentences(&st.title))).child(gain_or(&st.gain, false, "").text_size(px(T_SMALL)).line_height(px(19.))))
                    .on_click(move |_, _, cx| tv.update(cx, |t, cx| t.show(ids.clone(), cx)))
            })
            .collect();
        if !more.is_empty() {
            out = out.child(col().gap(px(S4)).child(title("After that")).child(rows(more)));
        }

        let win_row = |id: i64, name: &str, n: f64, d: &Delta| {
            press_row(("win", id as usize)).py(px(10.)).gap(px(S12)).child(art_tile(art(id), Ico::Star, 36.)).child(col().flex_1().gap(px(0.)).child(body(name.to_string())).child(row().flex_wrap().gap_x(px(S12)).gap_y(px(0.)).child(label(points(n))).child(gain_or(d, false, "").text_size(px(T_SMALL)).line_height(px(19.))))).on_click(go(id))
        };
        // what the step takes, and what it names as its goal, isn't repeated here (alone, from where you are now, it has other
        // numbers)
        let (ids, title_) = match step {
            Some(st) => (step_nodes(a, st), st.title.as_str()),
            None => (wins.first().map(|w| w.0).into_iter().collect(), ""),
        };
        let rest: Vec<_> = wins.iter().filter(|w| !ids.contains(&w.0) && !title_.contains(&w.1)).take(8).collect();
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

#[cfg(test)]
mod tests {
    use super::{marks, Analysis, Arc, BrainPlan, Marked, Rc, Run}; // (all of it would bring in gpui's own `test`)
    #[test]
    fn marks_are_made_again_when_their_source_changes() {
        let (a, b, plan) = (Arc::new(Analysis::default()), Arc::new(Analysis::default()), Arc::new(BrainPlan::default()));
        let m = Marked { analysis: Some(a.clone()), brain: None, asked: vec![1], marks: Rc::new(marks(None, None)) };
        assert!(m.still(&Some(a.clone()), &None, &[1]));
        assert!(!m.still(&Some(b), &None, &[1])); // another analysis, even an equal one
        assert!(!m.still(&None, &None, &[1]));
        assert!(!m.still(&Some(a.clone()), &Some(plan), &[1]));
        assert!(!m.still(&Some(a), &None, &[1, 2]));
    }
    #[test]
    fn arcs_look_round_at_every_zoom() {
        let run = Run::Arc((100.0, 50.0), 335.0, 0.5, 1.8);
        for zoom in [0.01, 0.03, 0.1, 0.4, 1.2] {
            let mut p = vec![];
            run.points(zoom, |x, y| p.push((x, y)));
            let end = |t: f32| (100.0 + 335.0 * t.cos(), 50.0 + 335.0 * t.sin());
            for (got, want) in [(p[0], end(0.5)), (p[p.len() - 1], end(2.3))] {
                assert!((got.0 - want.0).abs() < 0.1 && (got.1 - want.1).abs() < 0.1);
            }
            // the middle of a piece is where it's furthest from the curve
            let off = p.windows(2).map(|w| 335.0 - ((w[0].0 + w[1].0) / 2.0 - 100.0).hypot((w[0].1 + w[1].1) / 2.0 - 50.0)).fold(0.0, f32::max);
            assert!(off * zoom < 0.25, "{off} at {zoom} with {} points", p.len());
        }
    }
}
