//! Tracker: what trakore has noted down, in lanes, and what it was for.

pub mod editor;
pub mod explore;
pub mod lanes;
pub mod model;
pub mod review;

use crate::editor::{For, Pick};
use crate::lanes::{Chosen, SCALES, Sight, by_hand, step, usual, wall};
use crate::model::{Given, Model};
use crate::review::Review;
use egui::Ui;
use metalcore::{LaneOver, Metal, Theme, th};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};
use trakore::{HOUR, MINUTE};
use umodo_kit::{Scale, Timed, day_of};
use umodo_sdk::{App, Area, AreaKind, Command, Context, Cx, Division, Edge, Manifest, Panel, Run, Section, View};

pub struct Tracker {
    pub m: Model,
    ex: Timed,
    lanes: BTreeMap<Area, Sight>,
    review: BTreeMap<Area, Review>,
    /// The area that was used last, of any kind.
    at: Option<Area>,
    /// The Lanes area that was used last.
    last: Option<Area>,
    /// What all Lanes areas with "Same time" show.
    link: Option<(f64, f64)>,
    locked: HashSet<String>,
    paused: Option<i64>,
    pick: Option<Pick>,
    forget: Option<(Chosen, bool, Area)>,
    new_lane: Option<(String, usize)>,
    open_rule: Option<usize>,
    menu: Option<LaneOver>,
    theme: Theme,
    /// Minutes that no rule attributed today, and when that was counted.
    left: (i64, u64, i64),
}

pub fn app() -> Box<dyn App> {
    Box::new(Tracker {
        m: Model::default(),
        ex: explore::explores(),
        lanes: BTreeMap::new(),
        review: BTreeMap::new(),
        at: None,
        last: None,
        link: None,
        locked: HashSet::new(),
        paused: None,
        pick: None,
        forget: None,
        new_lane: None,
        open_rule: None,
        menu: None,
        theme: Theme::default(),
        left: (0, 0, 0),
    })
}

impl Tracker {
    fn area_of(&self, a: Option<Area>) -> Option<Area> {
        a.filter(|a| self.lanes.contains_key(a)).or(self.last.filter(|a| self.lanes.contains_key(a))).or(self.lanes.keys().next().copied())
    }

    /// The spans of the active lane, one after the other.
    fn walk(&mut self, cx: &Cx, area: Area, by: i64) {
        let now = cx.now();
        let Some(s) = self.lanes.get_mut(&area) else { return };
        let Some(name) = s.shown.get(s.active).cloned() else { return };
        let l = s.spans(&name);
        if l.is_empty() {
            return;
        }
        let at = match &s.chosen {
            Some(c) if c.lane == name => l.iter().position(|x| x.from >= c.from).map_or(l.len() as i64, |n| if by > 0 && l[n].from > c.from { n as i64 - 1 } else { n as i64 }) + by,
            // The first one from the playhead on.
            _ => l.partition_point(|x| wall(x.to, &now) < s.head) as i64,
        };
        let c = l[at.clamp(0, l.len() as i64 - 1) as usize].clone();
        // It comes into sight.
        let (a, b) = (wall(c.from, &now), wall(c.to, &now));
        if a < s.view.0 || b > s.view.1 {
            let long = s.long();
            s.go((a + b) / 2.0, long);
        }
        s.chosen = Some(c);
        s.fresh = false;
    }

    pub fn command(&mut self, cx: &mut Cx, area: Option<Area>, name: &str) {
        let now = cx.now();
        let area = area.or(self.at);
        if let Some(a) = area.filter(|a| self.review.contains_key(a)) {
            let n = name.trim_start_matches(|c: char| !c.is_ascii_digit()).parse::<usize>().unwrap_or(1).saturating_sub(1);
            match name {
                x if x.starts_with("guess-") => return self.take_guess(cx, a, n, false),
                x if x.starts_with("rule-guess-") => return self.take_guess(cx, a, n, true),
                "no-count" => return self.no_count(cx, a),
                "span-next" | "span-previous" | "lane-down" | "lane-up" => {
                    if let Some(r) = self.review.get_mut(&a) {
                        r.active = if matches!(name, "span-next" | "lane-down") { r.active + 1 } else { r.active.saturating_sub(1) };
                    }
                    return;
                }
                "period-previous" | "period-next" | "now" => {
                    if let Some(r) = self.review.get_mut(&a) {
                        match name { "now" => r.period.day = day_of(now.at, &now), "period-next" => r.period.step(1), _ => r.period.step(-1) }
                        cx.changed(a);
                    }
                    return;
                }
                _ => {}
            }
        }
        if name == "pause" {
            return self.pause(cx);
        }
        let Some(a) = self.area_of(area) else { return };
        match name {
            "span-next" => return self.walk(cx, a, 1),
            "span-previous" => return self.walk(cx, a, -1),
            "attribute" => {
                if self.lanes.get(&a).is_some_and(|s| s.chosen.is_some()) {
                    self.pick = Some(Pick { what: For::Span(a), ..Default::default() });
                } else {
                    cx.toast("mouse-pointer-click", "Select a span first");
                }
                return;
            }
            "as-before" => return self.as_before(cx, a),
            "split" => return self.split(cx, a),
            "make-rule" => return self.make_rule(cx, a),
            "forget" => {
                if let Some(c) = self.lanes.get(&a).and_then(|s| s.chosen.clone()) {
                    self.forget = Some((c, false, a));
                }
                return;
            }
            "new-lane" => {
                self.new_lane = Some(Default::default());
                return;
            }
            _ => {}
        }
        let Some(s) = self.lanes.get_mut(&a) else { return };
        let before = s.view;
        match name {
            "lane-up" => s.active = s.active.saturating_sub(1),
            "lane-down" => s.active = (s.active + 1).min(s.shown.len().saturating_sub(1)),
            "now" => {
                s.head = wall(now.at, &now);
                let l = s.long();
                if l >= 20 * HOUR { s.scale(l, &now) } else { s.go(s.head, l) }
            }
            "scale-day" => s.scale(SCALES[3].1, &now),
            "scale-week" => s.scale(SCALES[2].1, &now),
            "scale-month" => s.scale(SCALES[1].1, &now),
            "scale-year" => s.scale(SCALES[0].1, &now),
            "period-next" => step(s, 1.0, &now),
            "period-previous" => step(s, -1.0, &now),
            "fit" => {
                let l = s.shown.get(s.active).cloned().map(|n| s.spans(&n)).unwrap_or_default();
                if let (Some(x), Some(y)) = (l.first(), l.last()) {
                    s.view = (wall(x.from, &now), wall(y.to, &now));
                }
            }
            _ => {}
        }
        if s.view != before {
            if s.link {
                self.link = Some(s.view);
            }
            cx.changed(a);
        }
    }

    /// The same project as the span before it in its lane.
    fn as_before(&mut self, cx: &mut Cx, area: Area) {
        let Some(c) = self.lanes.get(&area).and_then(|s| s.chosen.clone()) else { return };
        let mut last = None;
        for l in self.m.between(cx, c.from - 12 * HOUR, c.from + 1) {
            for x in l.iter().filter(|x| x.from < c.from) {
                if let Some(p) = &x.project {
                    last = Some((p.clone(), x.task.clone()));
                }
            }
        }
        match last {
            Some((p, t)) => self.give(cx, area, &c, &Given { project: Some(p), task: t, ..Default::default() }),
            None => cx.toast("circle-help", "Nothing before it has a project"),
        }
    }
}

impl Sight {
    fn spans(&self, lane: &str) -> Vec<Chosen> {
        let mut l: Vec<Chosen> = self.found().filter(|c| c.lane == lane).cloned().collect();
        l.sort_by_key(|c| c.from);
        l
    }
}

impl App for Tracker {
    fn manifest(&self) -> Manifest {
        let mut sections = umodo_explore::sections();
        sections.extend([
            Section::new("period", "Period", "calendar-days", "Which stretch of time is in sight").bare(),
            Section::new("lanes-period", "Period", "calendar-days", "Which stretch of time is in sight, and which way it runs").bare(),
            Section::new("review-period", "Period", "calendar-days", "Which day is reviewed, and how much of it is left").bare(),
            Section::new("tracks", "Tracks", "layers", "Which lanes there are").fills(),
            Section::new("span", "Span Editor", "pencil", "What the selected time was for").fills(),
            Section::new("rules", "Rules", "funnel", "Which time belongs to which project by itself").fills(),
            Section::new("overview", "Overview", "chart-column", "How much happened around what is in sight").bare(),
        ]);
        let mut explore = umodo_explore::area("explore", "Explore", "search", "What was in front, searched and shown in many ways", &[], &["span"]).up();
        if let Some(p) = explore.panels.iter_mut().find(|p| p.edge == Edge::Top) {
            p.divisions.push(Division::bar("period"));
        }
        let mut cmds = umodo_explore::commands(&["explore"]);
        let c = |name: &str, title: &str, icon: &str, keys: &[&str], area: &str| Command::new(name, title, icon, keys).area(area).group("Time");
        for area in ["lanes", "review"] {
            cmds.extend([
                c("span-previous", "Previous span", "arrow-left", &["A", "Left"], area).quiet(),
                c("span-next", "Next span", "arrow-right", &["D", "Right"], area).quiet(),
                c("lane-up", "Lane above", "arrow-up", &["W", "Up"], area).quiet(),
                c("lane-down", "Lane below", "arrow-down", &["S", "Down"], area).quiet(),
                c("now", "Now", "locate-fixed", &["N"], area),
                c("period-previous", "Previous period", "chevron-left", &["Ctrl+Left"], area),
                c("period-next", "Next period", "chevron-right", &["Ctrl+Right"], area),
            ]);
        }
        for (name, title, key) in [("scale-day", "Day", "F1"), ("scale-week", "Week", "F2"), ("scale-month", "Month", "F3"), ("scale-year", "Year", "F4")] {
            cmds.push(c(name, title, "calendar-days", &[key], "lanes"));
        }
        cmds.extend([
            c("attribute", "Attribute to a project", "folder-kanban", &["P"], "lanes"),
            c("as-before", "The same project as the span before", "copy-check", &["Shift+P"], "lanes"),
            c("split", "Split at the playhead", "scissors", &["X"], "lanes"),
            c("fit", "Show all of the lane", "maximize-2", &["Shift+Z"], "lanes"),
            c("make-rule", "Make a rule of it", "funnel", &[], "lanes"),
            c("forget", "Forget the span", "eraser", &["Delete"], "lanes"),
            c("new-lane", "New lane", "plus", &[], "lanes"),
        ]);
        for n in 1..=3 {
            let k = n.to_string();
            cmds.push(c(&format!("guess-{n}"), &format!("Take guess {n}"), "check", &[&k], "review"));
            cmds.push(c(&format!("rule-guess-{n}"), &format!("Take guess {n} and make a rule of it"), "funnel", &[&format!("Shift+{n}")], "review"));
        }
        cmds.push(c("no-count", "It doesn't count", "x", &["X"], "review"));
        cmds.push(Command::new("pause", "Pause tracking", "pause", &["Ctrl+Alt+P"]).group("Time").about("Nothing is noted down until you turn it on again"));
        cmds.push(Command::new("undo", "Take the last change back", "undo-2", &["Ctrl+Z"]).group("Edit"));
        let mut contexts = umodo_explore::contexts();
        contexts.extend([
            Context::new("tracker:over/span", "Over a span", "The pointer is over a span of a lane. Also: end, moment, lane, ruler, nothing"),
            Context::new("tracker:by-hand", "A lane by hand", "The active lane is filled in by hand, so spans can be made and dragged"),
            Context::new("tracker:left", "Time is left", "No rule attributed all of today. Its value is how many minutes"),
            Context::new("tracker:paused", "Tracking is paused", "Nothing is noted down"),
        ]);
        Manifest {
            areas: vec![
                explore,
                AreaKind::new("lanes", "Lanes", "chart-gantt", "Tracks beside each other in time. Several can be open, each with its own")
                    .panel(Panel::at(Edge::Top).with(Division::bar("lanes-period")))
                    .panel(Panel::at(Edge::Left).with(Division::new(230.0, &["tracks"])))
                    .panel(Panel::at(Edge::Right).with(Division::new(290.0, &["span"]).inactive(&["rules"])))
                    .panel(Panel::at(Edge::Bottom).with(Division::new(72.0, &["overview"])).closed()),
                AreaKind::new("review", "Review", "list-checks", "The time that no rule attributed").panel(Panel::at(Edge::Top).with(Division::bar("review-period"))),
            ],
            start: "lanes".into(),
            sections,
            commands: cmds,
            contexts,
            tips: vec!["Hold Alt and turn the wheel to look closer at the moment under the mouse.".into(), "Drag over any lane to say what that time was for.".into(), "Rules are tried from top to bottom. What you say by hand always stays.".into()],
            awake: true,
            ..Manifest::new("tracker", "Tracker", "chart-gantt", 205.0, "What you did, when, and what it was for")
        }
    }

    fn start(&mut self, cx: &mut Cx) {
        let folder = cx.call("folder", json!({"of": "stuff"})).ok().and_then(|v| v.as_str().map(|s| std::path::Path::new(s).join("assets/seeks/tracker")));
        self.ex.ex.shelve(folder.as_deref(), explore::seeks());
        self.event(cx, "settings", &Value::Null);
        self.paused = cx.call("track.paused", Value::Null).ok().and_then(|v| v.as_i64());
    }

    fn event(&mut self, cx: &mut Cx, name: &str, with: &Value) {
        self.m.past.event(name, with);
        self.m.items.event(name);
        if name == "settings"
            && let Ok(v) = cx.call("settings", Value::Null)
        {
            self.m.read_rules(&v["rules"]);
        }
        if name == "tracks" {
            self.paused = cx.call("track.paused", Value::Null).ok().and_then(|v| v.as_i64());
        }
    }

    fn open(&mut self, cx: &mut Cx, a: Area, kind: &str, state: &Value) {
        let now = cx.now();
        self.m.items.keep(cx);
        match kind {
            "lanes" => {
                let device = self.m.past.device(cx);
                let shown = usual(&self.m.past.all(cx), &device);
                self.lanes.insert(a, Sight::new(state, &now, shown));
                self.last = Some(a);
            }
            "review" => { self.review.insert(a, Review::new(state, cx)); }
            _ => self.ex.open(a, kind, state, day_of(now.at, &now)),
        }
    }

    fn close(&mut self, _: &mut Cx, a: Area) {
        self.lanes.remove(&a);
        self.review.remove(&a);
        self.ex.close(a);
    }

    fn save(&self, a: Area) -> Value {
        self.lanes.get(&a).map(Sight::save).or(self.review.get(&a).map(Review::save)).unwrap_or_else(|| self.ex.save(a))
    }

    /// How much of today has no project yet, and whether anything is noted down.
    fn beat(&mut self, cx: &mut Cx) -> Option<f64> {
        self.m.items.keep(cx);
        self.m.budget = 1;
        let now = cx.now();
        // Counted again when something has changed, but not all the time.
        if self.left.2 != now.at / MINUTE || self.left.1 >> 40 != self.m.mark() >> 40 {
            let d = umodo_kit::Period::new(Scale::Day, day_of(now.at, &now)).span(&now);
            let l = self.m.left(cx, d.0, now.at).0;
            self.left = (l.iter().map(|l| l.us).sum::<i64>() / MINUTE, self.m.mark(), now.at / MINUTE);
        }
        if self.left.0 > 0 {
            cx.context(&format!("tracker:left/{}", self.left.0));
        }
        if self.paused.is_some() {
            cx.context("tracker:paused");
        }
        Some(300.0)
    }

    fn tick(&mut self, cx: &mut Cx) {
        self.m.items.keep(cx);
        self.m.budget = 1;
        if let Some(s) = self.last.and_then(|a| self.lanes.get(&a)) {
            cx.context(&format!("tracker:over/{}", s.over.name()));
            if s.shown.get(s.active).is_some_and(|l| by_hand(l)) {
                cx.context("tracker:by-hand");
            }
        }
    }

    fn view(&mut self, ui: &mut Ui, cx: &mut Cx, v: &View) {
        self.theme = (*th(ui)).clone();
        let a = v.area;
        if v.focus || self.at.is_none() {
            self.at = Some(a);
        }
        if self.lanes.contains_key(&a) {
            if v.focus {
                self.last = Some(a);
            }
            match v.section() {
                "" => {
                    self.lanes_main(ui, cx, a);
                    self.pick_pop(ui, cx);
                    self.new_lane_pop(ui, cx, a);
                    self.forget_pop(ui, cx);
                }
                "lanes-period" => v.first_row(ui, |ui| self.lanes_strip(ui, cx, a)),
                "tracks" => self.tracks_panel(ui, cx, a),
                "span" => self.span_editor(ui, cx, a),
                "rules" => self.rules_panel(ui, cx, a),
                "overview" => self.overview(ui, cx, a),
                _ => {}
            }
        } else if self.review.contains_key(&a) {
            match v.section() {
                "" => {
                    self.review_main(ui, cx, a);
                    self.pick_pop(ui, cx);
                }
                "review-period" => v.first_row(ui, |ui| self.review_strip(ui, cx, a)),
                _ => {}
            }
        } else if self.m.items.waits.is_some() && v.is_main() && self.m.past.all(cx).is_empty() {
            ui.faint("Reading…");
        } else {
            self.explore(ui, cx, v);
        }
    }

    fn run(&mut self, cx: &mut Cx, r: &Run) -> bool {
        match r.command.as_str() {
            "undo" => {
                if !self.m.items.undo(cx) {
                    cx.toast("undo-2", "There is nothing to take back");
                }
            }
            x if x.starts_with("item-") || x.starts_with("rate-") || x.starts_with("more-") || r.area.is_some_and(|a| self.ex.has(a)) && x != "pause" => {
                let yes = self.ex.ex.run(cx, r);
                self.explored(cx);
                return yes;
            }
            x => self.command(cx, r.area, x),
        }
        true
    }
}
