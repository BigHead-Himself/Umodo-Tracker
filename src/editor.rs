//! What somebody adds to a stretch of time, and the rules that say it by themselves.

use crate::Tracker;
use crate::lanes::{Chosen, by_hand, real};
use crate::model::{At, Given, How, Rule, icon_of, rule_of};
use egui::Ui;
use metalcore::widgets::lanes::duration;
use metalcore::{Btn, Choice, Drop, Field, Metal, Setv, Tags, TimeBox, pop, th, toggle};
use serde_json::{Value, json};
use trakore::Rec;
use umodo_kit::{Head, at_day, day_of, ms_of_day, stack};
use umodo_sdk::{Area, Cx, Say};

/// Somebody is looking for a project by typing.
#[derive(Clone, Debug, Default)]
pub struct Pick {
    pub text: String,
    pub hot: usize,
    pub what: For,
}

/// What it is for.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum For {
    #[default]
    Nothing,
    /// The selection of a Lanes area.
    Span(Area),
    /// Something that is left to be reviewed.
    Left(Area, i64, i64),
    /// Results of a search.
    Items(Vec<(i64, i64)>),
}

impl Tracker {
    /// What is selected, with what was said about it.
    fn active(&self, cx: &Cx, area: Area) -> Option<(Chosen, Given)> {
        let c = self.lanes.get(&area)?.chosen.clone()?;
        let g = match &c.rec {
            Some(r) => Given::read(&r.v),
            None => self.m.given(cx, c.from, c.to).map(|g| g.1).or_else(|| {
                let s = c.seen.as_ref()?;
                s.project.as_ref().map(|p| Given { project: Some(p.clone()), task: s.task.clone(), ..Default::default() })
            }).unwrap_or_default(),
        };
        Some((c, g))
    }

    /// Says what the selection was for.
    pub fn give(&mut self, cx: &mut Cx, area: Area, c: &Chosen, g: &Given) {
        match &c.rec {
            // The record of a lane by hand keeps it itself.
            Some(r) => {
                let mut v = r.v.clone();
                if !v.is_object() {
                    v = json!({});
                }
                for k in ["project", "task", "tags", "rating", "comment"] {
                    v.as_object_mut().unwrap().shift_remove(k);
                }
                for (k, x) in g.write().as_object().into_iter().flatten() {
                    v[k] = x.clone();
                }
                self.put_rec(cx, area, c, Rec { v, ..r.clone() });
            }
            None => {
                self.m.attribute(cx, c.from, c.to, g);
                if let Some(s) = self.lanes.get_mut(&area).and_then(|s| s.chosen.as_mut())
                    && let Some(seen) = &mut s.seen
                {
                    (seen.project, seen.task, seen.how) = (g.project.clone(), g.task.clone(), How::Hand(c.from));
                }
            }
        }
    }

    fn put_rec(&mut self, cx: &mut Cx, area: Area, c: &Chosen, new: Rec) {
        let Some(old) = &c.rec else { return };
        if new == *old {
            return;
        }
        let at = self.m.past.put(cx, &c.lane, old.t, &new).unwrap_or(new.t);
        if let Some(s) = self.lanes.get_mut(&area) {
            s.chosen = Some(Chosen { from: at, to: at + new.d, rec: Some(Rec { t: at, ..new }), ..c.clone() });
        }
    }

    pub fn span_editor(&mut self, ui: &mut Ui, cx: &mut Cx, area: Area) {
        let Some((mut c, mut g)) = self.active(cx, area) else {
            metalcore::show::nothing(ui, "mouse-pointer-click", "Nothing is selected", "Click a span, or drag over a stretch of time to say what it was for.");
            return;
        };
        let now = cx.now();
        let t = th(ui);
        let hand = c.rec.is_some() && by_hand(&c.lane);
        let locked = self.locked.contains(&c.lane);
        // Every span has fields of its own, so that none shows what was typed for another.
        ui.push_id((c.lane.clone(), c.from), |ui| {
            if hand && !locked {
                let mut title = c.rec.as_ref().and_then(|r| r.v["title"].as_str()).unwrap_or("").to_string();
                let fresh = self.lanes.get_mut(&area).is_some_and(|s| std::mem::take(&mut s.fresh));
                let r = Field::new(&mut title).faint("What was it").wide(ui.available_width()).focus(fresh).show(ui);
                if r.changed()
                    && let Some(rec) = c.rec.clone()
                {
                    let mut v = if rec.v.is_object() { rec.v.clone() } else { json!({}) };
                    v["title"] = json!(title);
                    self.put_rec(cx, area, &c, Rec { v, ..rec });
                    c = self.active(cx, area).map_or(c.clone(), |x| x.0);
                }
            } else {
                let (icon, name, app) = match &c.seen {
                    Some(s) if !s.app.is_empty() => (icon_of(&s.app).to_string(), s.name().to_string(), s.app.clone()),
                    Some(s) => (self.m.icon(s.project.as_deref().unwrap_or("")), s.project.clone().unwrap_or_default(), String::new()),
                    None if c.range => ("text-select".into(), "A stretch of time".into(), String::new()),
                    None => ("activity".into(), c.rec.as_ref().and_then(|r| r.v["title"].as_str().or(r.v.as_str())).unwrap_or("").to_string(), String::new()),
                };
                metalcore::show::entry(ui, &icon, &name, t.strong(), t.c.text_strong);
                if !app.is_empty() && app != name {
                    ui.faint(&app);
                }
            }
            // From and to.
            let day = day_of(c.from, &now);
            let (mut a, mut b) = (ms_of_day(c.from, &now), ms_of_day(c.to, &now));
            let free = (hand && !locked) || c.range;
            let mut moved = false;
            metalcore::row(ui, |ui| {
                ui.faint("From");
                ui.only_if(free, |ui| moved |= TimeBox::new(&mut a).seconds().tip(if free { "When it began" } else { "It was tracked, so it can't be changed" }).show(ui).changed());
                if c.to > c.from {
                    ui.faint("To");
                    ui.only_if(free, |ui| moved |= TimeBox::new(&mut b).seconds().tip(if free { "When it ended" } else { "It was tracked, so it can't be changed" }).show(ui).changed());
                }
            });
            if moved {
                let (from, to) = (at_day(day, a, &now), if c.to > c.from { at_day(day_of(c.to, &now), b, &now) } else { at_day(day, a, &now) });
                if to >= from {
                    match c.rec.clone() {
                        Some(r) => self.put_rec(cx, area, &c, Rec { t: from, d: to - from, ..r }),
                        None => if let Some(s) = self.lanes.get_mut(&area) {
                            s.chosen = Some(Chosen { from, to, ..c.clone() });
                        },
                    }
                    c = self.active(cx, area).map_or(c.clone(), |x| x.0);
                }
            }
            if c.to > c.from {
                ui.ent("timer", &duration((c.to - c.from) as f64));
            }
            ui.add_space(4.0);
            let was = g.clone();
            ui.only_if(!locked, |ui| self.given_editor(ui, cx, &mut g));
            if g != was {
                self.give(cx, area, &c, &g);
            }
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(3.0, 3.0);
                if c.seen.as_ref().is_some_and(|s| !s.app.is_empty()) && ui.btn("funnel", "Make a rule of it", "All time like this goes to the same project from now on").clicked() {
                    self.command(cx, Some(area), "make-rule");
                }
                let head = self.lanes.get(&area).map_or(0.0, |s| s.head);
                let at = real(head, &now);
                if ui.add_enabled(at > c.from && at < c.to, Btn::new("Split").icon("scissors").hot("X").tip("At the playhead, so that each part can be for something else")).clicked() {
                    self.command(cx, Some(area), "split");
                }
                if let Some(s) = c.seen.as_ref().filter(|s| !s.document.is_empty() || !s.site.is_empty())
                    && ui.btn("square-arrow-out-up-right", "Open", "What was open then").clicked()
                {
                    self.open(cx, s);
                }
                let r = ui.add(Btn::new("Forget").icon("eraser").arrow().tip("trakore deletes it for good"));
                pop::menu(&r, |ui| {
                    if pop::menu_danger(ui, "eraser", "Only this span…", "").clicked() {
                        self.forget = Some((c.clone(), false, area));
                    }
                    if let Some(s) = c.seen.as_ref().filter(|s| !s.app.is_empty())
                        && pop::menu_danger(ui, "eraser", &format!("Everything from {} in what is in sight…", s.app), "").clicked()
                    {
                        self.forget = Some((c.clone(), true, area));
                    }
                });
            });
        });
    }

    fn open(&self, cx: &mut Cx, s: &crate::model::Seen) {
        let what = if s.document.is_empty() { format!("https://{}", s.site) } else { s.document.clone() };
        if let Err(e) = cx.call("open", json!({"path": what})) {
            cx.toast("circle-alert", e);
        }
    }

    /// Project, task, tags, rating and comment.
    pub fn given_editor(&mut self, ui: &mut Ui, cx: &mut Cx, g: &mut Given) {
        let projects = self.m.projects(cx);
        let w = ui.available_width();
        // The first two aren't projects.
        let mut n = match g.project.as_deref() { None => None, Some("") => Some(1), Some(p) => projects.iter().position(|x| x == p).map(|n| n + 2) };
        let shown = g.project.clone().unwrap_or_default();
        let icons: Vec<String> = projects.iter().map(|p| self.m.icon(p)).collect();
        let mut l = vec![Choice::new("circle-help", "Nobody has said it"), Choice::new("circle-slash", "It doesn't count")];
        l.extend(projects.iter().zip(&icons).map(|(p, i)| Choice::new(i.as_str(), p.as_str())));
        let was = n;
        Drop::new(l).faint(if shown.is_empty() { "Project" } else { &shown }).icon("folder-kanban").tip("What this time was for").wide(w).show(ui, &mut n);
        if n != was {
            g.task.clear();
            g.project = match n { None | Some(0) => None, Some(1) => Some(String::new()), Some(k) => Some(projects[k - 2].clone()) };
        }
        let project = g.project.clone().unwrap_or_default();
        if !project.is_empty() {
            let tasks = self.m.tasks(&project);
            let mut n = tasks.iter().position(|t| *t == g.task).map(|n| n + 1).or(g.task.is_empty().then_some(0));
            let was = n;
            let mut l = vec![Choice::new("", "No task")];
            l.extend(tasks.iter().map(|t| Choice::new("check", t.as_str())));
            let shown = g.task.clone();
            Drop::new(l).faint(if shown.is_empty() { "Task" } else { &shown }).icon("check").tip("Which part of the project").wide(w).show(ui, &mut n);
            if n != was {
                g.task = n.filter(|n| *n > 0).map_or(String::new(), |n| tasks[n - 1].clone());
            }
        }
        Tags { faint: "Tags", known: &[], hue: Some(200.0) }.show(ui, &mut g.tags);
        metalcore::row(ui, |ui| {
            ui.faint("Rating");
            toggle::rate(ui, &mut g.rating, 5);
        });
        // Typed in one go, not letter by letter.
        let id = ui.scope_id().with("comment");
        let mut text = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_else(|| g.comment.clone());
        let r = Field::new(&mut text).faint("Comment").lines(3).wide(w).show(ui);
        if r.has_focus() {
            ui.data_mut(|d| d.insert_temp(id, text));
        } else {
            ui.data_mut(|d| d.remove::<String>(id));
            if r.response.lost_focus() || text != g.comment {
                g.comment = text;
            }
        }
    }

    /// Splits the selection at the playhead.
    pub fn split(&mut self, cx: &mut Cx, area: Area) {
        let Some((c, g)) = self.active(cx, area) else { return };
        let Some(s) = self.lanes.get_mut(&area) else { return };
        let at = real(s.head, &cx.now());
        if at <= c.from || at >= c.to {
            cx.toast("scissors", "Put the playhead inside of the span first");
            return;
        }
        match c.rec.clone() {
            Some(r) => {
                self.m.past.put(cx, &c.lane, r.t, &Rec { d: at - r.t, ..r.clone() });
                let kind = c.lane.rsplit('/').next().unwrap_or("").to_string();
                self.m.past.add(cx, &kind, &Rec { t: at, d: r.end() - at, ..r });
            }
            None => {
                self.m.attribute(cx, c.from, at, &g);
                self.m.attribute(cx, at, c.to, &g);
            }
        }
        if let Some(s) = self.lanes.get_mut(&area) {
            s.chosen = Some(Chosen { from: at, range: c.rec.is_none(), rec: None, seen: c.seen.clone().map(|x| crate::model::Seen { from: at, ..x }), ..c });
        }
    }

    /// Asks before it deletes anything for good.
    pub fn forget_pop(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let Some((c, all, area)) = self.forget.clone() else { return };
        let app = c.seen.as_ref().map_or(String::new(), |s| s.app.clone());
        let now = cx.now();
        let (a, b) = self.lanes.get(&area).map_or((c.from, c.to), |s| (real(s.view.0, &now), real(s.view.1, &now)));
        let (title, text) = if all { (format!("Forget everything from {app}?"), format!("trakore deletes what it noted down about {app} between {} and {}. It can't be taken back.", metalcore::graph::moment(crate::lanes::wall(a, &now)), metalcore::graph::moment(crate::lanes::wall(b, &now)))) } else { ("Forget this span?".to_string(), "trakore deletes it. It can't be taken back.".to_string()) };
        match pop::confirm(ui.ctx(), "forget", &title, &text, "Forget") {
            Some(true) => {
                self.forget = None;
                let track = c.seen.as_ref().map_or(c.lane.clone(), |s| s.track.clone());
                let l: Vec<(i64, i64)> = if all { self.m.between(cx, a, b).iter().flat_map(|l| l.iter()).filter(|x| x.app == app && x.track == track && x.to > a && x.from < b).map(|x| (x.from.max(a), x.to.min(b))).collect() } else { vec![(c.from, c.to.max(c.from + 1))] };
                for (from, to) in l {
                    self.m.past.forget(cx, std::slice::from_ref(&track), from, to);
                }
                if let Some(s) = self.lanes.get_mut(&area) {
                    s.chosen = None;
                }
            }
            Some(false) => self.forget = None,
            None => {}
        }
    }

    // ---- Rules.

    pub fn make_rule(&mut self, cx: &mut Cx, area: Area) {
        let Some((c, g)) = self.active(cx, area) else { return };
        let Some(s) = c.seen.filter(|s| !s.app.is_empty()) else { return };
        let mut l = self.m.rules.clone();
        l.insert(0, rule_of(&s, g.project.as_deref().unwrap_or(""), &g.task));
        self.m.set_rules(cx, l);
        self.open_rule = Some(0);
        cx.say(Say::Section { area, name: "rules".into(), show: Some(true) });
    }

    pub fn rules_panel(&mut self, ui: &mut Ui, cx: &mut Cx, area: Area) {
        let now = cx.now();
        let (a, b) = self.lanes.get(&area).map_or((now.at - trakore::DAY, now.at), |s| (real(s.view.0, &now), real(s.view.1, &now)));
        // For a whole year, counting would hold everything up.
        let times = if b - a <= 63 * trakore::DAY { self.m.per_rule(cx, a, b) } else { vec![] };
        let projects = self.m.projects(cx);
        let mut l = self.m.rules.clone();
        if let Some(n) = self.open_rule.take() {
            metalcore::widgets::nest::set_open(ui, ("rules", n), true);
        }
        if l.is_empty() {
            ui.md("Rules say what time was for: all time in a folder belongs to a project, for example. They are tried from top to bottom, and the first one that fits counts. What you say by hand stays.");
        }
        let changed = {
            let m = &self.m;
            let head = |r: &Rule| {
                let n = l_place(&m.rules, r);
                let to = if r.project.is_empty() { "Doesn't count".to_string() } else if r.task.is_empty() { r.project.clone() } else { format!("{}, {}", r.project, r.task) };
                let long = n.and_then(|n| times.get(n)).copied().unwrap_or(0);
                Head { icon: m.icon(&r.project), title: if r.has.is_empty() { format!("{to} (new)") } else { to }, right: if long > 0 { duration(long as f64) } else { String::new() }, hue: Some(m.hue(&r.project)) }
            };
            stack(ui, "rules", &mut l, "rule", |r| &mut r.on.0, head, |ui, _, r| {
                let was = r.clone();
                Setv::new("", "Where").tip("What the rule looks at").choose(ui, &mut r.at, &At::ALL.map(|a| (a, a.title())), None);
                Setv::new("", "Contains").text(ui, &mut r.has, "Text");
                let mut n = if r.project.is_empty() { Some(0) } else { projects.iter().position(|p| *p == r.project).map(|n| n + 1) };
                let shown = r.project.clone();
                Setv::new("", "Goes to").show(ui, None, |ui, w| {
                    let before = n;
                    Drop::new(std::iter::once(Choice::new("circle-slash", "Doesn't count")).chain(projects.iter().map(|p| Choice::new("", p.as_str())))).faint(&shown).wide(w).show(ui, &mut n);
                    n != before
                });
                let project = n.map_or(shown, |n| if n == 0 { String::new() } else { projects[n - 1].clone() });
                if project != r.project {
                    (r.project, r.task) = (project, String::new());
                }
                if !r.project.is_empty() {
                    let tasks = m.tasks(&r.project);
                    let mut n = if r.task.is_empty() { Some(0) } else { tasks.iter().position(|t| *t == r.task).map(|n| n + 1) };
                    let shown = r.task.clone();
                    Setv::new("", "Task").show(ui, None, |ui, w| {
                        let before = n;
                        Drop::new(std::iter::once(Choice::new("", "None")).chain(tasks.iter().map(|t| Choice::new("", t.as_str())))).faint(&shown).wide(w).show(ui, &mut n);
                        n != before
                    });
                    r.task = n.map_or(shown, |n| if n == 0 { String::new() } else { tasks[n - 1].clone() });
                }
                *r != was
            }, Rule::default)
        };
        if changed || l != self.m.rules {
            self.m.set_rules(cx, l);
        }
    }

    // ---- A project by typing.

    /// A small field below which the projects and tasks are that fit. Enter takes the first one.
    pub fn pick_pop(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let Some(mut p) = self.pick.take() else { return };
        let mut all: Vec<(String, String)> = vec![];
        for x in self.m.projects(cx) {
            let tasks = self.m.tasks(&x);
            all.push((x.clone(), String::new()));
            all.extend(tasks.into_iter().map(|t| (x.clone(), t)));
        }
        let words: Vec<String> = p.text.to_lowercase().split_whitespace().map(String::from).collect();
        let l: Vec<(String, String)> = all.into_iter().filter(|(a, b)| { let s = format!("{a} {b}").to_lowercase(); words.iter().all(|w| s.contains(w)) }).take(9).collect();
        let mut done: Option<(String, String)> = None;
        let shown = metalcore::Pop::quick("pick-project").wide(300.0).show(ui.ctx(), |ui| {
            let (up, down) = ui.input_mut(|i| (i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp), i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown)));
            p.hot = (p.hot + usize::from(down)).saturating_sub(usize::from(up)).min(l.len().saturating_sub(1));
            let r = Field::new(&mut p.text).icon("search").faint("Project or task").wide(ui.available_width()).focus(true).show(ui);
            if r.changed() {
                p.hot = 0;
            }
            for (n, (a, b)) in l.iter().enumerate() {
                let text = if b.is_empty() { a.clone() } else { format!("{a}, {b}") };
                let icon = if b.is_empty() { self.m.icon(a) } else { "check".into() };
                if ui.add(Btn::new(text).icon(icon).left().flat().on(n == p.hot).wide(ui.available_width())).clicked() {
                    done = Some((a.clone(), b.clone()));
                }
            }
            if l.is_empty() && !p.text.trim().is_empty() && ui.add(Btn::new(format!("New project \"{}\"", p.text.trim())).icon("plus").left().flat().on(true).wide(ui.available_width())).clicked() {
                done = Some((p.text.trim().into(), String::new()));
            }
            if r.entered {
                done = l.get(p.hot).cloned().or_else(|| (!p.text.trim().is_empty()).then(|| (p.text.trim().to_string(), String::new())));
            }
        });
        if let Some((project, task)) = done {
            if self.m.items.named("project", &project).is_none() && l.is_empty() {
                self.m.items.make(cx, "project", [("title".to_string(), json!(project))].into_iter().collect(), "");
            }
            self.picked(cx, &p.what, &project, &task);
        } else if shown.ended.is_none() {
            self.pick = Some(p);
        }
    }

    pub fn picked(&mut self, cx: &mut Cx, what: &For, project: &str, task: &str) {
        match what {
            For::Span(area) => if let Some((c, g)) = self.active(cx, *area) {
                self.give(cx, *area, &c, &Given { project: Some(project.into()), task: task.into(), ..g });
            },
            For::Left(area, from, to) => self.take(cx, *area, (*from, *to), project, task),
            For::Items(l) => for (from, to) in l {
                let g = self.m.given(cx, *from, *to).map(|g| g.1).unwrap_or_default();
                self.m.attribute(cx, *from, *to, &Given { project: Some(project.into()), task: task.into(), ..g });
            },
            For::Nothing => {}
        }
    }

    pub fn pause(&mut self, cx: &mut Cx) {
        let until = if self.paused.is_some() { Value::Null } else { json!(true) };
        if let Err(e) = cx.call("track.pause", json!({"until": until})) {
            cx.toast("circle-alert", e);
        }
        self.paused = cx.call("track.paused", Value::Null).ok().and_then(|v| v.as_i64());
        cx.toast(if self.paused.is_some() { "pause" } else { "circle-play" }, if self.paused.is_some() { "Nothing is noted down until you turn it on again" } else { "Tracking goes on" });
    }
}

fn l_place(all: &[Rule], r: &Rule) -> Option<usize> {
    all.iter().position(|x| x == r)
}
