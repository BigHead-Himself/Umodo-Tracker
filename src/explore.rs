//! What was in front as results of a search: a table, bars, a heat map.

use crate::Tracker;
use crate::editor::{For, Pick};
use crate::model::{Given, How, Seen, icon_of, rule_of};
use serde_json::{Value, json};
use umodo_formats::time::utc_text;
use umodo_formats::types::info::ViewKind;
use umodo_formats::types::record::{DAY, SECOND};
use umodo_formats::words::{duration, moment};
use umodo_sdk::explore::{Action, Bring, Did, Explorer, InfoKind, Item, ItemType, Saved, Shown, Timed, hue_of};
use umodo_sdk::kit::Scale;
use umodo_sdk::parts::show;
use umodo_sdk::run::View;
use umodo_sdk::ui::Ui;
use umodo_sdk::{Area, Cx, How as Where};

/// Longer stretches are brought as what each day adds up to.
const LONG: i64 = 62 * DAY;
/// So far back things are looked for where a search is open at that end.
const FAR: i64 = 3660 * DAY;

/// The type of things that the Tracker has. Umodo's index knows them by it: `@activity when:yesterday` finds them everywhere.
pub fn activities() -> ItemType {
    let time = |n: &str, t: &str| InfoKind::new(n, t, "clock", Shown::Time);
    let infos = vec![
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
    ];
    ItemType::new("activity", "Activities", "activity", "Journal", infos)
        .about("What was in front, from when to when. Over more than two months: how much of each day")
        .at("from", "to")
        .timed("today")
        .actions(vec![Action::new("show", "chart-gantt", "Show it in Lanes", ""), Action::new("attribute", "folder-kanban", "Attribute to a project", "P"), Action::new("make-rule", "funnel", "Make a rule of it", "")])
        .lacks(&["rename", "duplicate", "cut", "copy", "paste", "delete"])
}

pub fn explores() -> Timed {
    Timed::new(&["explore"], vec![("Today", Scale::Day), ("Projects", Scale::Week), ("Year", Scale::Year)], seeks(), |_| Explorer::of(&["activity"]).nothing("Nothing was tracked then", "Choose another period above."))
}

pub fn seeks() -> Vec<Saved> {
    vec![
        Saved::new("Today", "sun", ViewKind::Lanes, "@activity when:today", "duration;project;task").axes("from", "duration").group("app").about("One lane for each app"),
        Saved::new("Projects", "folder-kanban", ViewKind::Bars, "@activity when:this-week", "duration;project;task").axes("from", "duration").color("project").about("How long each project had, day by day"),
        Saved::new("Year", "calendar-range", ViewKind::HeatMap, "@activity when:this-year", "duration;app;project").axes("from", "duration").about("How much of each day you were there"),
        Saved::new("Apps and Sites", "layout-dashboard", ViewKind::Treemap, "@activity", "duration").axes("", "duration").group("app;title").about("What took how much of the time"),
        Saved::new("Table", "table-2", ViewKind::Table, "@activity", "from;duration;app;project;task;how").sort("-from").about("Everything, the newest first"),
    ]
}

/// After this, the id of what a day adds up to says what it is the sum of.
const SUM: &str = "=";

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
        let mut i = Item::new("activity", id_of(x.from, x.to, &x.track), x.name(), icon_of(&x.app))
            .hue(hue.unwrap_or(hue_of(&x.app)))
            .info("app", if x.app.is_empty() { json!("By hand") } else { json!(x.app) })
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

    /// Brings what was in front in a stretch of time.
    pub fn bring_activities(&mut self, cx: &mut Cx, b: &mut Bring) {
        let mark = self.m.mark();
        if !b.is_new(mark) {
            return;
        }
        let now = cx.now().at;
        let (from, to) = b.span();
        let (from, to) = (from.max(now - FAR), to.min(now));
        let (l, whole) = self.results(cx, from, to);
        if whole {
            b.set(l);
        } else {
            b.set_some(l);
            cx.beat();
        }
    }

    /// What there was, and whether that is all: it can take longer.
    fn results(&mut self, cx: &Cx, a: i64, b: i64) -> (Vec<Item>, bool) {
        let now = cx.now();
        let mut l = vec![];
        if b - a > LONG {
            self.m.more = false;
            for s in crate::model::months(a, b, &now) {
                let Some(sums) = self.m.sums(cx, s) else { continue };
                l.extend(sums.iter().map(|x| {
                    let i = self.item(&Seen { from: x.day, to: x.day + x.us, track: String::new(), app: x.app.clone(), site: x.site.clone(), project: x.project.clone(), task: x.task.clone(), ..Default::default() }, None);
                    Item { id: format!("{}{SUM}{}/{}/{}/{}", i.id, x.app, x.site, x.project.as_deref().unwrap_or("?"), x.task), ..i }
                }));
            }
            // They come in one month after the other.
            return (l, !self.m.more);
        }
        let mut last: Option<Seen> = None;
        for x in self.m.between(cx, a, b).iter().flat_map(|l| l.iter()) {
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
        (l, true)
    }

    pub fn explore(&mut self, ui: &mut Ui, cx: &mut Cx, v: &View) {
        let a = v.area;
        let now = cx.now();
        match v.section() {
            "period" => self.ex.strip(ui, a, &Scale::ALL, &now, &|_| false, |_| {}),
            "span" => {
                let i = self.ex.ex.active(Some(a));
                match i.as_ref().and_then(|i| Some((read_id(&i.id)?, i))) {
                    None => show::nothing(ui, "mouse-pointer-click", "Nothing is selected", "Click a result to say what that time was for."),
                    Some(((from, to), i)) => {
                        ui.strong_ent(&i.icon, &i.title);
                        ui.faint(&format!("{}, {}", moment(crate::lanes::wall(from, &now)), duration((to - from) as f64)));
                        if i.id.contains(SUM) {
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
                self.ex.ex.view(ui, v);
            }
        }
        if v.is_main() {
            self.pick_pop(ui, cx);
        }
        self.explored(cx);
    }

    fn show_in_lanes(&self, cx: &mut Cx, area: Option<Area>, i: &Item) {
        let Some((from, to)) = read_id(&i.id) else { return };
        let now = cx.now();
        let (a, b) = (crate::lanes::wall(from, &now), crate::lanes::wall(to, &now));
        let room = (b - a).max(600e6);
        cx.open("lanes", Where::Best, area, json!({"view": [a - room, b + room], "head": a}));
    }

    pub fn explored(&mut self, cx: &mut Cx) {
        for (area, d) in self.ex.ex.did() {
            self.done(cx, Some(area), d);
        }
    }

    /// Somebody did something with activities, in an area of the Tracker or wherever else they were found.
    pub fn done(&mut self, cx: &mut Cx, area: Option<Area>, d: Did) {
        match d {
            Did::Open(i, _) => self.show_in_lanes(cx, area, &i),
            Did::Act(n, l) => match n.as_str() {
                "show" => if let Some(i) = l.first() { self.show_in_lanes(cx, area, i) },
                "attribute" => {
                    self.pick = Some(Pick { what: For::Items(l.iter().filter_map(|i| read_id(&i.id)).collect()), ..Default::default() });
                    // The question is asked where the Tracker is in sight.
                    if area.is_none() && let Some(i) = l.first() {
                        self.show_in_lanes(cx, None, i);
                    }
                }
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
