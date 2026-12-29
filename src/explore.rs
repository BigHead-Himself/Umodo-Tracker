//! What was in front as results of a search: a table, bars, a heat map.

use crate::Tracker;
use crate::editor::{For, Pick};
use crate::model::{Given, How, Seen, icon_of, rule_of};
use egui::Ui;
use metalcore::Metal;
use metalcore::widgets::lanes::duration;
use serde_json::{Value, json};
use trakore::{DAY, SECOND};
use umodo_explore::views::hue_of;
use umodo_explore::{Action, Did, Explorer, InfoKind, Item, Kind, Listed, Saved, Shown};
use umodo_formats::time::utc_text;
use umodo_formats::types::info::ViewKind;
use umodo_kit::{Period, Scale, Timed};
use umodo_sdk::{Area, Cx, How as Where, View};

fn list() -> Listed {
    let time = |n: &str, t: &str| InfoKind::new(n, t, "clock", Shown::Time);
    Listed::new(
        vec![Kind::new("span", "Time", "clock", "Stretches of time in which one thing was in front. For a whole year: how much of each day")],
        vec![
            InfoKind::text("app", "App", "app-window").filter(),
            InfoKind::text("project", "Project", "folder-kanban").filter(),
            InfoKind::text("task", "Task", "check").filter(),
            time("from", "From"),
            InfoKind::new("duration", "Duration", "timer", Shown::Duration),
            InfoKind::new("how", "Said by", "hand", Shown::Choice(vec![("hand".into(), "You".into(), "hand".into(), Some(140.0)), ("rule".into(), "A rule".into(), "funnel".into(), Some(210.0)), ("nobody".into(), "Nobody".into(), "circle-help".into(), Some(30.0))])).filter(),
            InfoKind::text("document", "Document", "file").unseen(),
            InfoKind::text("site", "Site", "globe").filter().unseen(),
            InfoKind::text("title-bar", "Title", "app-window").unseen(),
            InfoKind::text("device", "Device", "monitor").filter().unseen(),
            time("to", "To").unseen(),
        ],
        &[],
    )
}

pub fn explores() -> Timed {
    Timed::new(&["explore"], vec![("Today", Scale::Day), ("Projects", Scale::Week), ("Year", Scale::Year)], list, |_, l, shelf, pics| {
        let mut e = Explorer::new(Box::new(l), shelf, pics);
        e.nothing = ("Nothing was tracked then".into(), "Choose another period above.".into());
        e.actions = vec![Action::new("show", "chart-gantt", "Show it in Lanes", ""), Action::new("attribute", "folder-kanban", "Attribute to a project", "P"), Action::new("make-rule", "funnel", "Make a rule of it", "")];
        e
    })
}

pub fn seeks() -> Vec<Saved> {
    vec![
        Saved::new("Today", "sun", ViewKind::Lanes, "@span", "duration;project;task").axes("from", "duration").group("app").about("One lane for each app"),
        Saved::new("Projects", "folder-kanban", ViewKind::Bars, "@span", "duration;project;task").axes("from", "duration").color("project").about("How long each project had, day by day"),
        Saved::new("Year", "calendar-range", ViewKind::HeatMap, "@span", "duration;app;project").axes("from", "duration").about("How much of each day you were there"),
        Saved::new("Apps and Sites", "layout-dashboard", ViewKind::Treemap, "@span", "duration").axes("", "duration").group("app;name").about("What took how much of the time"),
        Saved::new("Table", "table-2", ViewKind::Table, "@span", "from;duration;app;project;task;how").sort("-from").about("Everything, the newest first"),
    ]
}

/// "1793610410886032-1793611391477775"
fn id_of(from: i64, to: i64, track: &str) -> String {
    format!("{from}-{to}-{track}")
}
fn read_id(id: &str) -> Option<(i64, i64)> {
    let mut p = id.splitn(3, '-');
    Some((p.next()?.parse().ok()?, p.next()?.parse().ok()?))
}

impl Tracker {
    fn item(&self, x: &Seen, hue: Option<f32>) -> Item {
        let how = match x.how { How::Hand(_) => "hand", How::Rule(_) => "rule", How::Nobody => "nobody" };
        let mut i = Item::new("span", id_of(x.from, x.to, &x.track), x.name(), icon_of(&x.app))
            .hue(hue.unwrap_or(hue_of(&x.app)))
            .info("app", if x.app.is_empty() { json!("By hand") } else { json!(x.app) })
            .info("name", json!(x.name()))
            .info("from", json!(utc_text(x.from)))
            .info("to", json!(utc_text(x.to)))
            .info("duration", json!((x.long() as f64 / SECOND as f64).round()))
            .info("how", json!(how))
            .info("device", json!(x.track.split('/').next().unwrap_or("")));
        for (k, v) in [("document", &x.document), ("site", &x.site), ("title-bar", &x.title), ("task", &x.task)] {
            if !v.is_empty() {
                i = i.info(k, json!(v));
            }
        }
        match x.project.as_deref() {
            Some("") => i.info("project", json!("Doesn't count")),
            Some(p) => i.info("project", json!(p)),
            None => i,
        }
    }

    fn results(&mut self, cx: &Cx, p: Period) -> Option<Vec<Item>> {
        let now = cx.now();
        let (a, b) = p.span(&now);
        let mut l = vec![];
        if p.scale == Scale::Year {
            self.m.more = false;
            for s in crate::model::months(a, b.min(now.at), &now) {
                let Some(sums) = self.m.sums(cx, s) else { continue };
                l.extend(sums.iter().map(|x| self.item(&Seen { from: x.day, to: x.day + x.us, track: String::new(), app: x.app.clone(), site: x.site.clone(), project: x.project.clone(), task: x.task.clone(), ..Default::default() }, None)));
            }
            // They come in one month after the other; what is there already is shown.
            if self.m.more {
                return Some(l).filter(|_| false);
            }
            return Some(l);
        }
        let mut last: Option<Seen> = None;
        for x in self.m.between(cx, a, b.min(now.at)).iter().flat_map(|l| l.iter()) {
            match &mut last {
                Some(o) if o.same(x) && x.from - o.to < SECOND => o.to = x.to,
                _ => {
                    if let Some(o) = last.replace(x.clone()) {
                        l.push(self.item(&o, None));
                    }
                }
            }
        }
        l.extend(last.map(|o| self.item(&o, None)));
        Some(l)
    }

    pub fn explore(&mut self, ui: &mut Ui, cx: &mut Cx, v: &View) {
        let a = v.area;
        let now = cx.now();
        let mark = self.m.mark();
        // The list needs the model, and the model is part of this.
        let mut ex = std::mem::replace(&mut self.ex, Timed::new(&[], vec![], list, |_, l, s, p| Explorer::new(Box::new(l), s, p)));
        ex.fill(a, mark, |p| self.results(cx, p));
        if self.m.more {
            ui.ctx().request_repaint();
        }
        match v.section() {
            "period" => ex.strip(ui, cx, a, &Scale::ALL, &now, &|_| false, |_| {}),
            "span" => {
                let i = ex.ex.active(Some(a)).cloned();
                match i.as_ref().and_then(|i| Some((read_id(&i.id)?, i))) {
                    None => metalcore::show::nothing(ui, "mouse-pointer-click", "Nothing is selected", "Click a result to say what that time was for."),
                    Some(((from, to), i)) => {
                        let t = metalcore::th(ui);
                        metalcore::show::entry(ui, &i.icon, &i.title, t.strong(), t.c.text_strong);
                        ui.faint(&format!("{}, {}", metalcore::graph::moment(crate::lanes::wall(from, &now)), duration((to - from) as f64)));
                        if to - from >= DAY || ex.period(a).is_some_and(|p| p.scale == Scale::Year) {
                            ui.md("This is the sum of a day. Choose a shorter period to say what a part of it was for.");
                        } else {
                            let mut g = self.m.given(cx, from, to).map(|g| g.1).unwrap_or_else(|| Given { project: i.infos.get("project").and_then(Value::as_str).map(|p| if p == "Doesn't count" { String::new() } else { p.to_string() }), task: i.text("task").into(), ..Default::default() });
                            let was = g.clone();
                            ui.push_id(from, |ui| self.given_editor(ui, cx, &mut g));
                            if g != was {
                                self.m.attribute(cx, from, to, &g);
                            }
                        }
                    }
                }
            }
            _ => {
                ex.ex.view(ui, cx, v);
            }
        }
        self.ex = ex;
        if v.is_main() {
            self.pick_pop(ui, cx);
        }
        self.explored(cx);
    }

    fn show_in_lanes(&self, cx: &mut Cx, area: Area, i: &Item) {
        let Some((from, to)) = read_id(&i.id) else { return };
        let now = cx.now();
        let (a, b) = (crate::lanes::wall(from, &now), crate::lanes::wall(to, &now));
        let room = (b - a).max(600e6);
        cx.open("lanes", Where::Best, Some(area), json!({"view": [a - room, b + room], "head": a}));
    }

    pub fn explored(&mut self, cx: &mut Cx) {
        for (area, d) in self.ex.ex.did(cx) {
            match d {
                Did::Open(i, _) => self.show_in_lanes(cx, area, &i),
                Did::Act(n, l) => match n.as_str() {
                    "show" => if let Some(i) = l.first() { self.show_in_lanes(cx, area, i) },
                    "attribute" => self.pick = Some(Pick { what: For::Items(l.iter().filter_map(|i| read_id(&i.id)).collect()), ..Default::default() }),
                    "make-rule" => if let Some(i) = l.first() {
                        let s = Seen { app: i.text("app").into(), site: i.text("site").into(), document: i.text("document").into(), ..Default::default() };
                        let mut r = self.m.rules.clone();
                        r.insert(0, rule_of(&s, i.text("project"), i.text("task")));
                        self.m.set_rules(cx, r);
                        cx.toast("funnel", format!("All time in {} goes to one project from now on. The rule is under Rules, beside the lanes", i.title));
                    },
                    _ => {}
                },
                _ => {}
            }
        }
    }
}
