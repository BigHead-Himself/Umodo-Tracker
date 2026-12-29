//! The Lanes area: tracks beside each other in time, sideways or downwards.

use crate::Tracker;
use crate::model::{How, Seen, icon_of};
use egui::{ScrollArea, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use metalcore::widgets::graph;
use metalcore::widgets::lanes::duration;
use metalcore::widgets::time::add_days;
use metalcore::{Btn, Choice, Day, Drop, Field, Lane, LaneDid, LaneOver, Lanes, Metal, Span, Tips, icons, nest, pop, th};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use trakore::{DAY, HOUR, MINUTE, Rec, SECOND};
use umodo_explore::views::hue_of;
use umodo_formats::time::Now;
use umodo_formats::types::track::Shape;
use umodo_kit::past::Track;
use umodo_kit::{day_of, day_start};
use umodo_sdk::{Area, Cx};

/// The lane of projects isn't a track: it is made of what the others say.
pub const PROJECTS: &str = "projects";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Way {
    #[default]
    Auto,
    Sideways,
    Downwards,
}

pub const SCALES: [(&str, i64); 7] = [("Year", 366 * DAY), ("Month", 31 * DAY), ("Week", 7 * DAY), ("Day", DAY), ("Hour", HOUR), ("Minute", MINUTE), ("Second", SECOND)];

/// What is selected: a span of a track, a stretch that somebody has marked, or a record of a lane by hand.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Chosen {
    pub lane: String,
    pub from: i64,
    pub to: i64,
    pub seen: Option<Seen>,
    /// Its record, in a lane that is filled in by hand.
    pub rec: Option<Rec>,
    /// Only marked with the mouse.
    pub range: bool,
}

pub struct Sight {
    /// What is in sight, by the clock on the wall.
    pub view: (f64, f64),
    pub way: Way,
    pub link: bool,
    pub shown: Vec<String>,
    pub head: f64,
    pub chosen: Option<Chosen>,
    pub active: usize,
    pub over: LaneOver,
    pub find: String,
    /// The title of what was just made waits to be written.
    pub fresh: bool,
    built: Option<(String, Vec<Lane>, HashMap<u64, Chosen>)>,
    /// How wide a point is in time.
    px: f64,
}

pub use umodo_kit::{real, wall};

pub fn by_hand(track: &str) -> bool {
    track.split('/').nth(2).is_some_and(|k| k.starts_with("by-hand."))
}

/// A piece of a lane before it is drawn, with what it stands for.
struct Piece {
    from: i64,
    to: i64,
    key: String,
    of: Chosen,
    text: String,
    icon: String,
    hue: f32,
    about: String,
    faint: bool,
}

/// Follows each other what is too close to be told apart, or is the same.
fn melt(l: Vec<Piece>, px: f64, gap: i64) -> Vec<Piece> {
    let near = ((px * 2.0) as i64).max(gap);
    let small = (px * 3.0) as i64;
    let mut out: Vec<Piece> = vec![];
    for p in l {
        if let Some(o) = out.last_mut()
            && p.from - o.to <= near
        {
            if o.key == p.key {
                o.to = o.to.max(p.to);
                o.of.to = o.to;
                continue;
            }
            // Both are too short to be seen: the longer one stands for them.
            if o.to - o.from < small && p.to - p.from < small {
                let from = o.from;
                let to = p.to.max(o.to);
                if p.to - p.from > o.to - o.from {
                    *o = p;
                }
                (o.from, o.to) = (from, to);
                (o.of.from, o.of.to) = (from, to);
                continue;
            }
        }
        out.push(p);
    }
    out
}

impl Sight {
    pub fn new(state: &Value, now: &Now, shown: Vec<String>) -> Sight {
        let today = day_start(day_of(now.at, now), now);
        let w = wall(today, now);
        let view = state["view"].as_array().and_then(|a| Some((a.first()?.as_f64()?, a.get(1)?.as_f64()?))).filter(|v| v.1 > v.0).unwrap_or((w + 6.0 * HOUR as f64, (wall(now.at, now) + HOUR as f64).clamp(w + 18.0 * HOUR as f64, w + 24.0 * HOUR as f64)));
        let list = |v: &Value| v.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect::<Vec<_>>());
        Sight {
            view,
            way: match state["way"].as_str() { Some("sideways") => Way::Sideways, Some("downwards") => Way::Downwards, _ => Way::Auto },
            link: state["link"].as_bool().unwrap_or(false),
            shown: list(&state["lanes"]).unwrap_or(shown),
            head: state["head"].as_f64().unwrap_or(wall(now.at, now)),
            chosen: None,
            active: 0,
            over: LaneOver::Nothing,
            find: String::new(),
            fresh: false,
            built: None,
            px: 60e6,
        }
    }

    pub fn save(&self) -> Value {
        let way = ["auto", "sideways", "downwards"][self.way as usize];
        json!({"view": [self.view.0.round(), self.view.1.round()], "way": way, "link": self.link, "lanes": self.shown, "head": self.head.round()})
    }

    /// All spans that were made, with what they stand for.
    pub fn found(&self) -> impl Iterator<Item = &Chosen> {
        self.built.iter().flat_map(|b| b.2.values())
    }

    pub fn long(&self) -> i64 {
        (self.view.1 - self.view.0) as i64
    }

    /// As much time as before, or this much, around a moment.
    pub fn go(&mut self, middle: f64, long: i64) {
        self.view = (middle - long as f64 / 2.0, middle + long as f64 / 2.0);
    }

    /// The whole day, week, month or year that is in sight. Shorter scales stay around the playhead.
    pub fn scale(&mut self, long: i64, now: &Now) {
        let mid = if (self.view.0..self.view.1).contains(&self.head) { self.head } else { (self.view.0 + self.view.1) / 2.0 };
        let d = day_of(real(mid, now), now);
        let (a, b) = match long {
            x if x >= 366 * DAY => (jiff::civil::date(d.year(), 1, 1), jiff::civil::date(d.year() + 1, 1, 1)),
            x if x >= 28 * DAY => (d.first_of_month(), add_days(d.last_of_month(), 1)),
            x if x >= 7 * DAY => { let m = metalcore::widgets::time::monday(d); (m, add_days(m, 7)) }
            x if x >= DAY => (d, add_days(d, 1)),
            x => return self.go(mid, x),
        };
        self.view = (wall(day_start(a, now), now), wall(day_start(b, now), now));
    }

    /// What is in sight in words.
    pub fn say(&self, now: &Now) -> String {
        let (a, b) = (real(self.view.0, now), real(self.view.1, now) - 1);
        let (da, db) = (day_of(a, now), day_of(b, now));
        let today = day_of(now.at, now);
        let mon = |d: jiff::civil::Date| metalcore::widgets::time::MONTHS[d.month() as usize - 1];
        if da == db {
            let day = metalcore::widgets::time::say(da, today);
            return if self.long() >= 20 * HOUR { day } else { format!("{day}, {} to {}", graph::hour(self.view.0, self.long() < HOUR), graph::hour(self.view.1, self.long() < HOUR)) };
        }
        if da.year() == db.year() && da.month() == db.month() {
            if da.day() == 1 && db == da.last_of_month() { format!("{} {}", mon(da), da.year()) } else { format!("{} {} to {}, {}", mon(da), da.day(), db.day(), da.year()) }
        } else if da.day() == 1 && da.month() == 1 && db.month() == 12 && da.year() == db.year() {
            da.year().to_string()
        } else {
            format!("{} {} to {} {}, {}", mon(da), da.day(), mon(db), db.day(), db.year())
        }
    }
}

/// Which lanes there are at first.
pub fn usual(all: &[Track], device: &str) -> Vec<String> {
    let mut l = vec![PROJECTS.to_string()];
    let mut add = |f: &dyn Fn(&Track) -> bool| l.extend(all.iter().filter(|t| f(t)).map(|t| t.name.clone()));
    add(&|t| t.kind == "app.focus" && t.device() == device);
    add(&|t| t.kind == "app.focus" && t.device() != device);
    add(&|t| t.kind == "media.play");
    add(&|t| by_hand(&t.name));
    add(&|t| t.kind == "body.sleep");
    add(&|t| t.kind == "body.heart-rate");
    l
}

impl Tracker {
    fn title_of(&self, cx: &Cx, name: &str) -> (String, String) {
        if name == PROJECTS {
            return ("Projects".into(), "folder-kanban".into());
        }
        let own = self.m.past.device(cx);
        let all = self.m.past.all(cx);
        all.iter().find(|t| t.name == name).map_or((name.into(), "activity".into()), |t| {
            let title = if t.device() == own || t.kind.starts_with("body.") || by_hand(name) { t.title.clone() } else { format!("{}, {}", t.title, t.device()) };
            (title, if t.icon.is_empty() { "activity".into() } else { t.icon.clone() })
        })
    }

    /// One lane, for what is between two moments. `n`: its place, so that all spans have a number of their own.
    fn lane(&mut self, cx: &Cx, name: &str, n: usize, from: i64, to: i64, px: f64, found: &mut HashMap<u64, Chosen>) -> Lane {
        let now = cx.now();
        let (title, icon) = self.title_of(cx, name);
        let mut lane = Lane { title, icon, fixed: !by_hand(name), ..Default::default() };
        let own = self.m.past.device(cx);
        let kind = name.split('/').nth(2).unwrap_or("").to_string();
        let shape = self.m.past.all(cx).iter().find(|t| t.name == name).map_or(Shape::Span, |t| t.shape);
        let mut l: Vec<Piece> = vec![];
        if (name == PROJECTS || kind == "app.focus") && to - from > 63 * DAY {
            // Each day has the color of what it was mostly for.
            for s in crate::model::months(from, to, &now) {
                let Some(sums) = self.m.sums(cx, s) else { continue };
                let mut days: BTreeMap<i64, HashMap<String, i64>> = BTreeMap::new();
                for x in sums.iter() {
                    let k = if name == PROJECTS { x.project.clone().unwrap_or_default() } else { x.app.clone() };
                    if !k.is_empty() {
                        *days.entry(x.day).or_default().entry(k).or_default() += x.us;
                    }
                }
                for (day, m) in days {
                    let all: i64 = m.values().sum();
                    let Some((k, _)) = m.iter().max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0))) else { continue };
                    let hue = if name == PROJECTS { self.m.hue(k) } else { hue_of(k) };
                    let end = day_start(add_days(day_of(day, &now), 1), &now);
                    l.push(Piece { from: day, to: end, key: k.clone(), of: Chosen { lane: name.into(), from: day, to: end, range: true, ..Default::default() }, text: k.clone(), icon: String::new(), hue, about: format!("{} in all", duration(all as f64)), faint: false });
                }
            }
            l = melt(l, px, 0);
        } else if name == PROJECTS {
            for x in self.m.between(cx, from, to).iter().flat_map(|l| l.iter()) {
                let Some(p) = x.project.as_ref().filter(|p| !p.is_empty()) else { continue };
                let hand = matches!(x.how, How::Hand(_));
                let about = match x.how { How::Hand(_) => "Said by hand".to_string(), How::Rule(n) => format!("By rule {}", n + 1), How::Nobody => String::new() };
                l.push(Piece { from: x.from, to: x.to, key: format!("{p}/{}/{hand}", x.task), of: Chosen { lane: name.into(), from: x.from, to: x.to, seen: Some(x.clone()), ..Default::default() }, text: if x.task.is_empty() { p.clone() } else { format!("{p}, {}", x.task) }, icon: self.m.icon(p), hue: self.m.hue(p), about, faint: false });
            }
            // What came in between for a moment doesn't take a project apart.
            l = melt(l, px, 2 * MINUTE);
        } else if kind == "app.focus" {
            for x in self.m.between(cx, from, to).iter().flat_map(|l| l.iter()).filter(|x| x.track == name) {
                let what = x.project.as_deref().map_or("Nobody has said what it was for".into(), |p| if p.is_empty() { "Doesn't count".to_string() } else if x.task.is_empty() { p.to_string() } else { format!("{p}, {}", x.task) });
                l.push(Piece { from: x.from, to: x.to, key: if px > 20e6 { x.app.clone() } else { format!("{}/{}/{:?}", x.app, x.name(), x.project) }, of: Chosen { lane: name.into(), from: x.from, to: x.to, seen: Some(x.clone()), ..Default::default() }, text: if px > 20e6 { x.app.clone() } else { format!("{}  {}", x.name(), if x.name() == x.app { "" } else { &x.app }) }, icon: icon_of(&x.app).into(), hue: hue_of(&x.app), about: format!("{}\n{what}", x.app), faint: false });
            }
            l = melt(l, px, SECOND);
        } else {
            let hand = by_hand(name);
            let main = trakore::known(&kind).map_or("title", |k| k.main).to_string();
            let recs = self.m.past.read(cx, name, from, to);
            let recs = recs.get(name).cloned().unwrap_or_default();
            if shape == Shape::Sample && !hand {
                let v: Vec<(f64, f64)> = recs.iter().filter_map(|r| Some((wall(r.t + r.d / 2, &now), r.v.as_f64().or_else(|| r.v[&main].as_f64())?))).collect();
                let (lo, hi) = v.iter().fold((f64::MAX, f64::MIN), |(a, b), x| (a.min(x.1), b.max(x.1)));
                // Only as many points as can be told apart.
                let mut curve: Vec<(f64, f32)> = vec![];
                let (mut sum, mut many, mut at) = (0.0, 0.0, f64::MIN);
                for (t, x) in v {
                    if t - at > px * 1.5 && many > 0.0 {
                        curve.push((at, (sum / many) as f32));
                        (sum, many) = (0.0, 0.0);
                    }
                    if many == 0.0 {
                        at = t;
                    }
                    sum += (x - lo) / (hi - lo).max(1e-9);
                    many += 1.0;
                }
                if many > 0.0 {
                    curve.push((at, (sum / many) as f32));
                }
                if lo <= hi {
                    lane.title = format!("{}  {}–{}", lane.title, graph::short(lo, 1.0), graph::short(hi, 1.0));
                }
                lane.curve = curve;
                lane.color = Some(egui::Color32::from_rgb(220, 90, 90)).filter(|_| kind == "body.heart-rate");
                lane.high = 44.0;
                return lane;
            }
            let gap = 0;
            for r in recs.iter().filter(|r| !r.v.is_null() && r.v != json!(false)) {
                let mut text = Some(r.what(&main).to_string()).filter(|s| !s.is_empty()).or_else(|| r.v["title"].as_str().map(String::from)).unwrap_or_default();
                if let Some(a) = r.v["artist"].as_str() {
                    text = format!("{text}, {a}");
                }
                let stars = r.v["rating"].as_u64().unwrap_or(0);
                let mut about = r.v["comment"].as_str().unwrap_or("").to_string();
                if stars > 0 {
                    about = format!("{}{}{about}", "★".repeat(stars as usize), if about.is_empty() { "" } else { "  " });
                }
                let end = if shape == Shape::Event && r.d == 0 { r.t } else { r.end() };
                l.push(Piece { from: r.t, to: end, key: format!("{text}/{}", r.t), of: Chosen { lane: name.into(), from: r.t, to: end, rec: Some(r.clone()), ..Default::default() }, hue: hue_of(if text.is_empty() || hand { name } else { &text }), text, icon: lane.icon.clone(), about, faint: false });
            }
            if !hand && shape != Shape::Event {
                l = melt(l, px, gap);
            }
        }
        let t = &self.theme;
        lane.spans = l
            .into_iter()
            .map(|p| {
                let id = p.from as u64 * 64 + n as u64;
                found.insert(id, p.of);
                Span { id, from: wall(p.from, &now), to: wall(p.to, &now), text: p.text, icon: p.icon, color: t.hue(p.hue), about: p.about, faint: p.faint, ..Default::default() }
            })
            .collect();
        let _ = own;
        lane
    }

    /// All lanes of an area. They are only made anew when something in them, or enough of what is in sight, has changed.
    fn build(&mut self, cx: &Cx, area: Area) {
        let now = cx.now();
        let Some(s) = self.lanes.get(&area) else { return };
        // A little more than what is in sight, in steps, so that moving along doesn't need new ones each time.
        let long = s.view.1 - s.view.0;
        let step = 2f64.powf(long.max(1e6).log2().ceil());
        let (a, b) = ((s.view.0 / step - 0.5).floor() * step, (s.view.1 / step + 0.5).ceil() * step);
        let px = 2f64.powf(s.px.max(1.0).log2().round());
        let key = format!("{a} {b} {px} {} {} {}", self.m.mark(), s.shown.join(";"), now.at / MINUTE);
        if s.built.as_ref().is_some_and(|x| x.0 == key) {
            return;
        }
        let shown = s.shown.clone();
        let mut found = HashMap::new();
        self.m.more = false;
        let lanes = shown.iter().enumerate().map(|(n, name)| self.lane(cx, name, n, real(a, &now), real(b, &now), px, &mut found)).collect();
        let whole = !self.m.more;
        if let Some(s) = self.lanes.get_mut(&area) {
            s.built = Some((if whole { key } else { String::new() }, lanes, found));
        }
    }

    pub fn lanes_main(&mut self, ui: &mut Ui, cx: &mut Cx, area: Area) {
        self.build(cx, area);
        if self.m.more {
            ui.ctx().request_repaint();
        }
        let now = cx.now();
        let link = self.link;
        let Some(s) = self.lanes.get_mut(&area) else { return };
        if s.link && let Some(v) = link {
            s.view = v;
        }
        if s.shown.is_empty() {
            metalcore::show::nothing(ui, "chart-gantt", "No lanes", "Choose some under Tracks, at the left.");
            return;
        }
        let room = ui.available_size();
        let down = match s.way { Way::Auto => room.x < room.y * 0.85, Way::Sideways => false, Way::Downwards => true };
        let mut view = s.view;
        let mut lanes = std::mem::take(&mut s.built).unwrap_or_default();
        // Lanes get a little higher where there is room for it.
        let row = th(ui).row();
        let high = ((room.y - 40.0) / lanes.1.len().max(1) as f32).clamp(row * 1.3, row * 1.75);
        for (n, l) in lanes.1.iter_mut().enumerate() {
            l.lit = n == s.active;
            l.high = if l.curve.is_empty() { high } else { high * 1.4 };
        }
        let chosen = s.chosen.as_ref().and_then(|c| lanes.2.iter().find(|(_, x)| x.lane == c.lane && x.from == c.from && !c.range).map(|x| *x.0));
        let range = s.chosen.as_ref().filter(|_| chosen.is_none()).and_then(|c| Some((s.shown.iter().position(|l| *l == c.lane)?, wall(c.from, &now), wall(c.to, &now))));
        let all = (wall(now.at - 366 * DAY, &now), wall(now.at + 30 * DAY, &now));
        let w = Lanes::new("tracker", &lanes.1, &mut view, all).now(wall(now.at, &now)).head(s.head).chosen(chosen).range(range).edit(0.0).near().down(down).left(150.0);
        let done = if down {
            let high = ui.available_height() - 12.0;
            ScrollArea::horizontal().id_salt("lanes").auto_shrink(false).show(ui, |ui| w.long(high).least(90.0).show(ui)).inner
        } else {
            ScrollArea::vertical().id_salt("lanes").auto_shrink(false).show(ui, |ui| w.show(ui)).inner
        };
        let (a, b) = if down { (done.geo.area.min.y, done.geo.area.max.y) } else { (done.geo.area.min.x, done.geo.area.max.x) };
        s.px = (view.1 - view.0) / (b - a).max(1.0) as f64;
        s.over = done.over;
        s.built = Some(lanes);
        let moved = view != s.view;
        s.view = view;
        if moved {
            if s.link {
                self.link = Some(view);
            }
            cx.changed(area);
        }
        self.lane_did(ui, cx, area, done.did);
        // A menu on a span, a lane or an empty place.
        let at = self.lanes.get(&area).map(|s| s.over);
        let r = done.response;
        if r.secondary_clicked() {
            self.menu = at;
        }
        let what = self.menu;
        pop::context_menu(&r, |ui| self.lane_menu(ui, cx, area, what));
    }

    fn lane_did(&mut self, ui: &mut Ui, cx: &mut Cx, area: Area, did: Option<LaneDid>) {
        let now = cx.now();
        let Some(did) = did else { return };
        let Some(s) = self.lanes.get_mut(&area) else { return };
        let get = |s: &Sight, id: u64| s.built.as_ref().and_then(|b| b.2.get(&id).cloned());
        match did {
            LaneDid::Clicked { lane, id } | LaneDid::Menu { lane, id } => {
                s.active = lane;
                s.chosen = get(s, id);
                s.fresh = false;
            }
            LaneDid::Double { lane, id } => {
                s.active = lane;
                s.chosen = get(s, id);
                // Looks closer at it.
                if let Some(c) = &s.chosen {
                    let (a, b) = (wall(c.from, &now), wall(c.to, &now));
                    let room = (b - a).max(60e6) * 0.15;
                    s.view = (a - room, b + room);
                }
            }
            LaneDid::Range { lane, from, to } => {
                s.active = lane;
                s.chosen = Some(Chosen { lane: s.shown[lane].clone(), from: real(from, &now), to: real(to, &now), range: true, ..Default::default() });
                cx.say(umodo_sdk::Say::Section { area, name: "span".into(), show: Some(true) });
            }
            LaneDid::New { lane, from, to } => self.new_by_hand(cx, area, lane, real(from, &now), real(to, &now)),
            LaneDid::EmptyDouble { lane, at } => {
                if by_hand(&s.shown[lane]) {
                    let t = real(at, &now);
                    self.new_by_hand(cx, area, lane, t, t);
                }
            }
            LaneDid::Changed { lane, was, id, from, to } => {
                let Some(c) = get(s, id) else { return };
                let (a, b) = (real(from, &now), real(to, &now));
                if let Some(r) = c.rec {
                    let new = Rec { t: a, d: b - a, ..r.clone() };
                    let to = s.shown[lane].clone();
                    s.chosen = Some(Chosen { from: a, to: b, lane: to.clone(), rec: Some(new.clone()), ..Default::default() });
                    if lane == was {
                        self.m.past.put(cx, &to, r.t, &new);
                    } else {
                        self.m.past.drop(cx, &c.lane, r.t);
                        self.m.past.add(cx, to.rsplit('/').next().unwrap_or(""), &new);
                    }
                }
            }
            LaneDid::Ruler(at) => {
                s.head = at;
                cx.changed(area);
            }
            LaneDid::Head(n) => s.active = n,
            LaneDid::HeadMenu(n) => s.active = n,
            LaneDid::Order { from, to } => {
                let x = s.shown.remove(from);
                s.shown.insert(to.min(s.shown.len()), x);
                s.active = to;
                cx.changed(area);
            }
            LaneDid::Empty { lane, .. } => {
                s.active = lane;
                s.chosen = None;
            }
            LaneDid::EmptyMenu { lane, .. } => s.active = lane,
        }
        ui.ctx().request_repaint();
    }

    fn new_by_hand(&mut self, cx: &mut Cx, area: Area, lane: usize, from: i64, to: i64) {
        let Some(s) = self.lanes.get_mut(&area) else { return };
        let track = s.shown[lane].clone();
        let r = Rec::new(from, to - from, json!({"title": ""})).by("user");
        let kind = track.rsplit('/').next().unwrap_or("").to_string();
        let at = self.m.past.add(cx, &kind, &r);
        if let (Some(at), Some(s)) = (at, self.lanes.get_mut(&area)) {
            s.active = lane;
            s.chosen = Some(Chosen { lane: track, from: at, to: at + r.d, rec: Some(Rec { t: at, ..r }), ..Default::default() });
            s.fresh = true;
            cx.say(umodo_sdk::Say::Section { area, name: "span".into(), show: Some(true) });
        }
    }

    fn lane_menu(&mut self, ui: &mut Ui, cx: &mut Cx, area: Area, what: Option<LaneOver>) {
        let c = self.lanes.get(&area).and_then(|s| s.chosen.clone());
        match what {
            Some(LaneOver::Span(..) | LaneOver::End(..) | LaneOver::Moment(..)) if c.is_some() => {
                let c = c.unwrap();
                pop::menu_title(ui, c.seen.as_ref().map_or("Span", |s| s.name()));
                if pop::menu_item(ui, "folder-kanban", "Attribute to a project", "P").clicked() { self.command(cx, Some(area), "attribute") }
                if pop::menu_item(ui, "copy-check", "The same as the span before", "Shift+P").clicked() { self.command(cx, Some(area), "as-before") }
                if c.seen.is_some() && pop::menu_item(ui, "funnel", "Make a rule of it", "").clicked() { self.command(cx, Some(area), "make-rule") }
                if pop::menu_item(ui, "scissors", "Split at the playhead", "X").clicked() { self.command(cx, Some(area), "split") }
                pop::menu_line(ui);
                if pop::menu_danger(ui, "eraser", "Forget it…", "").clicked() { self.command(cx, Some(area), "forget") }
            }
            _ => {
                if pop::menu_item(ui, "locate-fixed", "Now", "N").clicked() { self.command(cx, Some(area), "now") }
                if pop::menu_item(ui, "plus", "New lane", "").clicked() { self.command(cx, Some(area), "new-lane") }
                let hide = self.lanes.get(&area).and_then(|s| s.shown.get(s.active).cloned());
                if let Some(h) = hide {
                    let (title, _) = self.title_of(cx, &h);
                    if pop::menu_item(ui, "eye-off", &format!("Hide \"{title}\""), "").clicked()
                        && let Some(s) = self.lanes.get_mut(&area)
                    {
                        s.shown.retain(|x| *x != h);
                        cx.changed(area);
                    }
                }
            }
        }
    }

    // ---- The strip above.

    pub fn lanes_strip(&mut self, ui: &mut Ui, cx: &mut Cx, area: Area) {
        let now = cx.now();
        let today = day_of(now.at, &now);
        let Some(s) = self.lanes.get_mut(&area) else { return };
        let before = s.view;
        let long = s.long();
        metalcore::row(ui, |ui| {
            let w = wall(now.at, &now);
            if ui.add(Btn::new(if long >= DAY / 2 { "Today" } else { "Now" }).tip("Go to now").hot("N").on(s.view.0 <= w && w < s.view.1)).clicked() {
                s.head = w;
                let l = long;
                if l >= 20 * HOUR { s.scale(l, &now) } else { s.go(w, l) }
            }
            let mut by = 0.0;
            if ui.add(Btn::new("").icon("chevron-left").tip("Previous").hot("Ctrl+Left")).clicked() { by = -1.0 }
            if ui.add(Btn::new("").icon("chevron-right").tip("Next").hot("Ctrl+Right")).clicked() { by = 1.0 }
            if by != 0.0 {
                step(s, by, &now);
            }
            let mut day = Some(day_of(real((s.view.0 + s.view.1) / 2.0, &now), &now));
            if Day::new(&mut day, today).text(s.say(&now)).tip("Go to another day").show(ui).changed()
                && let Some(d) = day
            {
                s.head = wall(day_start(d, &now) + 12 * HOUR, &now);
                s.scale(long.max(DAY), &now);
            }
            let mut way = Some(s.way as usize);
            Drop::new([Choice::new("wand-sparkles", "Auto").tip("Whichever way has more room"), Choice::new("move-horizontal", "Sideways"), Choice::new("move-vertical", "Downwards")]).tip("Which way time runs").show(ui, &mut way);
            let way = [Way::Auto, Way::Sideways, Way::Downwards][way.unwrap_or(0)];
            if way != s.way {
                s.way = way;
                cx.changed(area);
            }
            if ui.lit(&mut s.link, "link", "Same time", "All Lanes areas with this show the same time").clicked() {
                self.link = s.link.then_some(s.view);
                cx.changed(area);
            }
            let near = SCALES.iter().position(|x| long >= x.1 * 9 / 10).unwrap_or(6);
            let wide = 62.0 * SCALES.len() as f32;
            let room = ui.available_width();
            if room > wide {
                ui.add_space(room - wide);
                for (n, (name, l)) in SCALES.iter().enumerate() {
                    if ui.add(Btn::new(*name).on(n == near).tip(format!("Show a {}", name.to_lowercase())).hot(if (1..=4).contains(&(4 - n as i32)) { ["F4", "F3", "F2", "F1"][n] } else { "" })).clicked() {
                        s.scale(*l, &now);
                    }
                }
            } else {
                let mut n = Some(near);
                Drop::new(SCALES.map(|x| Choice::new("", x.0))).tip("How much is in sight").show(ui, &mut n);
                if let Some(n) = n.filter(|n| *n != near) {
                    s.scale(SCALES[n].1, &now);
                }
            }
        });
        if s.view != before {
            if s.link {
                self.link = Some(s.view);
            }
            cx.changed(area);
        }
    }

    // ---- Which lanes there are.

    pub fn tracks_panel(&mut self, ui: &mut Ui, cx: &mut Cx, area: Area) {
        let all = self.m.past.all(cx);
        let own = self.m.past.device(cx);
        let Some(s) = self.lanes.get_mut(&area) else { return };
        let mut new = false;
        metalcore::row(ui, |ui| {
            let w = ui.available_width() - 104.0;
            Field::new(&mut s.find).icon("search").faint("Search").clear().wide(w).show(ui);
            new = ui.btn("plus", "New lane", "A lane to fill in by hand").clicked();
        });
        let mut groups: Vec<(String, Vec<(String, String, String)>)> = vec![("Projects".into(), vec![(PROJECTS.into(), "Projects".into(), "folder-kanban".into())])];
        for t in all.iter().filter(|t| t.kind != "tracker.project") {
            let g = if by_hand(&t.name) { "By hand".to_string() } else { match trakore::known(&t.kind).map(|k| k.group) {
                Some("Devices") => t.device().to_string(),
                Some(g) => g.to_string(),
                None => metalcore::theme::pretty(t.source()),
            } };
            let e = (t.name.clone(), t.title.clone(), if t.icon.is_empty() { "activity".into() } else { t.icon.clone() });
            match groups.iter_mut().find(|x| x.0 == g) { Some(x) => x.1.push(e), None => groups.push((g, vec![e])) }
        }
        groups.sort_by_key(|g| match g.0.as_str() { "Projects" => 0, x if x == own => 1, "By hand" => 8, "Health" => 7, _ => 3 });
        let find = s.find.trim().to_lowercase();
        let mut turn = None;
        let mut lock = None;
        let high = ui.available_height() - 64.0;
        ScrollArea::vertical().id_salt("tracks").max_height(high.max(60.0)).auto_shrink([false, false]).show(ui, |ui| {
            for (g, l) in &groups {
                let l: Vec<_> = l.iter().filter(|e| find.is_empty() || e.1.to_lowercase().contains(&find)).collect();
                if l.is_empty() {
                    continue;
                }
                nest(match g.as_str() { "Projects" => "folder-kanban", "Health" => "heart-pulse", "By hand" => "hand", x if x == own => "monitor", "phone" => "smartphone", _ => "layers" }, g).id(("tracks", g)).show(ui, |ui| {
                    for (name, title, icon) in l {
                        let shown = s.shown.contains(name);
                        let (clicked, ()) = metalcore::flow::ends(ui, |ui| {
                            let t = th(ui);
                            let c = if shown { t.c.text } else { t.c.muted };
                            let r = metalcore::show::entry(ui, icon, title, t.font(), c);
                            r.interact(Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).tip(if shown { "Take its lane away" } else { "Show it as a lane" }).clicked()
                        }, |ui| {
                            let mut seen = shown;
                            if metalcore::button::eye(ui, &mut seen, "Whether it has a lane here").clicked() {
                                turn = Some(name.clone());
                            }
                            if by_hand(name) {
                                let mut locked = self.locked.contains(name);
                                if metalcore::button::padlock(ui, &mut locked, "Locked, nothing in it can be changed").clicked() {
                                    lock = Some(name.clone());
                                }
                            }
                        });
                        if clicked {
                            turn = Some(name.clone());
                        }
                    }
                });
            }
        });
        if let Some(name) = turn {
            match s.shown.iter().position(|x| *x == name) { Some(n) => { s.shown.remove(n); } None => s.shown.push(name) }
            cx.changed(area);
        }
        if let Some(name) = lock
            && !self.locked.remove(&name)
        {
            self.locked.insert(name);
        }
        if new {
            self.new_lane = Some((String::new(), 0));
        }
        let paused = self.paused.is_some();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(3.0, 3.0);
            let b = Btn::new(if paused { "Tracking is paused" } else { "Pause tracking" }).icon(if paused { "circle-play" } else { "pause" }).on(paused).tip(if paused { "Go on noting down what happens" } else { "Nothing is noted down until you turn it on again" }).hot("Ctrl+Alt+P");
            if ui.add(b).clicked() {
                self.pause(cx);
            }
            if ui.btn("eye-off", "What isn't tracked", "Opens the settings for it").clicked() {
                cx.open_in("settings", "main", umodo_sdk::How::Best, None, json!({"app": "trakore"}));
            }
        });
    }

    /// Asks for the title and the shape of a new lane.
    pub fn new_lane_pop(&mut self, ui: &mut Ui, cx: &mut Cx, area: Area) {
        let Some((title, shape)) = &mut self.new_lane else { return };
        let known = !title.trim().is_empty();
        let p = metalcore::Pop::long("new-lane", "plus", "New lane").wide(340.0).confirm(Some("Make it")).can(known).show(ui.ctx(), |ui| {
            ui.head("", "How is it called");
            let r = Field::new(title).faint("How did I sleep").wide(ui.available_width()).focus(true).show(ui);
            ui.head("", "What is it made of");
            metalcore::toggle::radios(ui, shape, &[(0, "Stretches of time: drag over the lane"), (1, "Moments: click it twice")]);
            r.entered && known
        });
        let (title, shape) = (title.trim().to_string(), *shape);
        if matches!(p.ended, Some(metalcore::pop::Ended::Done)) || p.inner {
            self.new_lane = None;
            let mut slug: String = title.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
            while slug.contains("--") {
                slug = slug.replace("--", "-");
            }
            let kind = format!("by-hand.{}", slug.trim_matches('-'));
            let now = cx.now();
            // A track is there once it has a record; this one says nothing.
            let shape = [Shape::Span, Shape::Event][shape];
            self.m.past.add_as(cx, &kind, &Rec::new(now.at, 0, Value::Null), &title, if shape == Shape::Event { "star" } else { "bookmark" }, shape);
            let name = format!("{}/tracker/{kind}", self.m.past.device(cx));
            if let Some(s) = self.lanes.get_mut(&area) {
                s.shown.push(name);
                s.active = s.shown.len() - 1;
                cx.changed(area);
            }
        } else if p.ended.is_some() {
            self.new_lane = None;
        }
    }

    // ---- The overview.

    pub fn overview(&mut self, ui: &mut Ui, cx: &mut Cx, area: Area) {
        let now = cx.now();
        let t = th(ui);
        let Some(s) = self.lanes.get_mut(&area) else { return };
        let long = s.view.1 - s.view.0;
        // Ten times as much, in whole steps, so that it stands still while the mark moves.
        let wide = (long * 10.0).max(DAY as f64);
        let step = wide / 4.0;
        let mid = (((s.view.0 + s.view.1) / 2.0) / step).round() * step;
        let (a, b) = (mid - wide / 2.0, mid + wide / 2.0);
        let hours = self.m.past.hours(cx, "app.focus", real(a, &now).div_euclid(HOUR) * HOUR, real(b, &now));
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), (ui.available_height() - 4.0).max(36.0)), Sense::click_and_drag());
        let p = ui.painter_at(r);
        p.rect_filled(r, t.round(), t.c.inset);
        let x = |w: f64| r.min.x + ((w - a) / (b - a)) as f32 * r.width();
        let n = ((b - a) / HOUR as f64).min((r.width() / 5.0) as f64).max(1.0) as usize;
        let mut bars = vec![0.0f64; n];
        for h in hours.iter() {
            let k = ((wall(h.t, &now) + HOUR as f64 / 2.0 - a) / (b - a) * n as f64) as isize;
            if (0..n as isize).contains(&k) {
                bars[k as usize] += h.v.values().sum::<f64>();
            }
        }
        let most = bars.iter().copied().fold(1.0, f64::max);
        let w = r.width() / n as f32;
        for (k, v) in bars.iter().enumerate().filter(|b| *b.1 > 0.0) {
            let h = (*v / most) as f32 * (r.height() - 18.0);
            p.rect_filled(egui::Rect::from_min_max(pos2(r.min.x + k as f32 * w + 0.5, r.max.y - 2.0 - h), pos2(r.min.x + (k + 1) as f32 * w - 0.5, r.max.y - 2.0)), 1.0, t.c.progress);
        }
        for m in graph::time_ticks(a, b, r.width(), 80.0) {
            p.vline(x(m.at), r.min.y..=r.min.y + 5.0, Stroke::new(1.0, t.c.border_strong));
            p.text(pos2(x(m.at) + 3.0, r.min.y + 1.0), egui::Align2::LEFT_TOP, &m.text, t.small(), if m.strong { t.c.text } else { t.c.muted });
        }
        let mark = egui::Rect::from_min_max(pos2(x(s.view.0), r.min.y + 1.0), pos2(x(s.view.1).max(x(s.view.0) + 4.0), r.max.y - 1.0));
        p.rect(mark, 3.0, t.c.accent.gamma_multiply(0.18), Stroke::new(1.5, t.c.accent), StrokeKind::Inside);
        if (resp.dragged() || resp.clicked()) && let Some(m) = resp.interact_pointer_pos() {
            let at = a + ((m.x - r.min.x) / r.width()) as f64 * (b - a);
            s.view = (at - long / 2.0, at + long / 2.0);
            cx.changed(area);
        }
        resp.on_hover_cursor(egui::CursorIcon::Grab).tip("How much happened. Drag the mark to go somewhere else");
        let _ = icons::names;
    }
}

/// One period on or back.
pub fn step(s: &mut Sight, by: f64, now: &Now) {
    let long = s.long();
    if long >= 28 * DAY {
        let d = day_of(real((s.view.0 + s.view.1) / 2.0, now), now);
        let d = metalcore::widgets::time::add_months(d, by as i64 * if long > 200 * DAY { 12 } else { 1 });
        s.head = wall(day_start(d, now), now);
        s.go(s.head, long);
        s.scale(if long > 200 * DAY { 366 * DAY } else { 31 * DAY }, now);
    } else {
        s.view = (s.view.0 + by * long as f64, s.view.1 + by * long as f64);
        s.head += by * long as f64;
    }
}
