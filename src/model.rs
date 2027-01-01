//! What was in front and what it was for. The first comes from trakore; the second from what somebody said by hand, and
//! from rules for the rest.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::rc::Rc;
use umodo_formats::time::Now;
use umodo_formats::types::record::{DAY, MINUTE, Rec};
use umodo_sdk::Cx;
use umodo_sdk::kit::{Items, Past, day_of, day_start};

/// What a rule looks at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum At {
    #[default]
    App,
    Title,
    Site,
    Document,
    Folder,
}

impl At {
    pub const ALL: [At; 5] = [At::App, At::Title, At::Site, At::Document, At::Folder];
    pub fn title(self) -> &'static str {
        ["App", "Title", "Site", "Document", "Folder"][self as usize]
    }
}

/// Time where something has a certain text belongs to a project.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Rule {
    #[serde(rename = "where")]
    pub at: At,
    pub has: String,
    pub project: String,
    pub task: String,
    pub on: On,
}

/// Rules are on unless somebody has switched them off.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct On(pub bool);

impl Default for On {
    fn default() -> On {
        On(true)
    }
}

impl Rule {
    pub fn fits(&self, s: &Seen) -> bool {
        let has = self.has.trim().to_lowercase().replace('\\', "/");
        if !self.on.0 || has.is_empty() {
            return false;
        }
        let low = |s: &str| s.to_lowercase();
        match self.at {
            At::App => low(&s.app) == has,
            At::Title => low(&s.title).contains(&has),
            At::Site => { let x = low(&s.site); x == has || x.strip_suffix(&has).is_some_and(|r| r.ends_with('.')) }
            At::Document => low(&s.document).contains(&has),
            At::Folder => { let (d, f) = (low(&s.document), format!("{}/", has.trim_end_matches('/'))); d.starts_with(&f) || d.contains(&format!("/{f}")) }
        }
    }
}

/// Who said what a stretch of time was for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum How {
    #[default]
    Nobody,
    Rule(usize),
    /// The record in trakore, by its moment.
    Hand(i64),
}

/// A stretch of time in which one thing was in front.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Seen {
    pub from: i64,
    pub to: i64,
    /// "studio-pc/core/app.focus". Empty: nothing was tracked then, but somebody said what it was for.
    pub track: String,
    pub app: String,
    pub title: String,
    pub document: String,
    pub site: String,
    /// None: nobody knows. Empty: it doesn't count.
    pub project: Option<String>,
    pub task: String,
    pub how: How,
}

impl Seen {
    fn of(track: &str, r: &Rec) -> Option<Seen> {
        let t = |k: &str| r.v[k].as_str().unwrap_or("").to_string();
        let app = t("app");
        (!app.is_empty()).then(|| Seen { from: r.t, to: r.end(), track: track.into(), app, title: t("title"), document: t("document"), site: t("site"), ..Default::default() })
    }
    pub fn long(&self) -> i64 {
        self.to - self.from
    }
    fn part(&self, from: i64, to: i64) -> Seen {
        Seen { from, to, ..self.clone() }
    }
    /// The document or the window, whichever says more.
    pub fn name(&self) -> &str {
        let d = self.document.rsplit('/').next().unwrap_or("");
        if !d.is_empty() { d } else if !self.title.is_empty() { &self.title } else if !self.site.is_empty() { &self.site } else { &self.app }
    }
    /// Two of them that follow each other are the same thing.
    pub fn same(&self, o: &Seen) -> bool {
        self.app == o.app && self.title == o.title && self.document == o.document && self.project == o.project && self.task == o.task && self.track == o.track
    }
}

/// What was attributed by hand.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Given {
    pub project: Option<String>,
    pub task: String,
    pub tags: Vec<String>,
    pub rating: u32,
    pub comment: String,
}

impl Given {
    pub fn read(v: &Value) -> Given {
        let t = |k: &str| v[k].as_str().unwrap_or("").to_string();
        Given { project: v["project"].as_str().map(String::from), task: t("task"), tags: v["tags"].as_array().into_iter().flatten().filter_map(|t| t.as_str().map(String::from)).collect(), rating: v["rating"].as_u64().unwrap_or(0) as u32, comment: t("comment") }
    }
    pub fn write(&self) -> Value {
        let mut v = json!({});
        if let Some(p) = &self.project {
            v["project"] = json!(p);
        }
        for (k, x) in [("task", json!(self.task)), ("tags", json!(self.tags)), ("rating", json!(self.rating)), ("comment", json!(self.comment))] {
            if x != json!("") && x != json!([]) && x != json!(0) {
                v[k] = x;
            }
        }
        v
    }
}

/// How much of a day something had.
#[derive(Clone, Debug, PartialEq)]
pub struct Sum {
    /// Its midnight.
    pub day: i64,
    pub app: String,
    pub site: String,
    pub project: Option<String>,
    pub task: String,
    pub us: i64,
}

type Stretch = (i64, i64);
/// How often a program, a document or an hour went with a project and a task.
type Habit = HashMap<String, HashMap<(String, String), f64>>;

pub struct Model {
    pub past: Past,
    pub items: Items,
    pub rules: Vec<Rule>,
    /// Counts up when the rules change.
    ruled: u64,
    seen: HashMap<Stretch, (u64, Rc<Vec<Seen>>)>,
    sums: HashMap<Stretch, (u64, Rc<Vec<Sum>>)>,
    habits: Option<(Stretch, u64, Rc<Habit>)>,
    /// How many long stretches may still be read in this frame.
    pub budget: u32,
    /// Something wasn't read because of that.
    pub more: bool,
}

/// Which day or month begins when, as `Past` reads them.
pub fn days(from: i64, to: i64, now: &Now) -> Vec<Stretch> {
    let mut l = vec![];
    let mut d = day_of(from, now);
    loop {
        let a = day_start(d, now);
        let next = d.tomorrow().unwrap_or(d);
        let b = day_start(next, now);
        if a >= to || b <= a {
            return l;
        }
        l.push((a, b));
        d = next;
    }
}

pub fn months(from: i64, to: i64, now: &Now) -> Vec<Stretch> {
    let mut l = vec![];
    let mut d = day_of(from, now).first_of_month();
    loop {
        let next = d.last_of_month().tomorrow().unwrap_or(d);
        let (a, b) = (day_start(d, now), day_start(next, now));
        if a >= to || b <= a {
            return l;
        }
        l.push((a, b));
        d = next;
    }
}

impl Default for Model {
    fn default() -> Model {
        Model { past: Past::default(), items: Items::new(&["project", "task"]), rules: vec![], ruled: 1, seen: HashMap::new(), sums: HashMap::new(), habits: None, budget: 1, more: false }
    }
}

impl Model {
    pub fn read_rules(&mut self, v: &Value) {
        let l: Vec<Rule> = serde_json::from_value(v.clone()).unwrap_or_default();
        if l != self.rules {
            self.rules = l;
            self.ruled += 1;
        }
    }

    /// Rules that somebody has changed here.
    pub fn set_rules(&mut self, cx: &mut Cx, l: Vec<Rule>) {
        if l != self.rules {
            self.rules = l;
            self.ruled += 1;
            if let Err(e) = cx.call("set", json!({"name": "rules", "value": self.rules})) {
                cx.toast("circle-alert", e);
            }
        }
    }

    /// Changes with everything that it shows.
    pub fn mark(&self) -> u64 {
        self.past.mark.wrapping_mul(1 << 20) ^ self.ruled.wrapping_mul(1 << 40) ^ self.items.mark
    }

    /// What was in front from midnight to midnight, or in a month, with what it was for.
    pub fn stretch(&mut self, cx: &Cx, s: Stretch) -> Rc<Vec<Seen>> {
        let mark = self.mark();
        if let Some((m, l)) = self.seen.get(&s)
            && *m == mark
        {
            return l.clone();
        }
        let now = cx.now().at;
        let (raw, hand) = if s.0 > now { (Default::default(), Default::default()) } else { (self.past.read(cx, "app.focus", s.0, s.1), self.past.read(cx, "tracker.project", s.0, s.1)) };
        let mut hand: Vec<&Rec> = hand.values().flatten().collect();
        hand.sort_by_key(|r| r.t);
        let mut l = vec![];
        for (track, recs) in raw.iter() {
            for r in recs {
                if let Some(mut x) = Seen::of(track, r) {
                    (x.from, x.to) = (x.from.max(s.0), x.to.min(s.1));
                    if x.to > x.from {
                        self.give(x, &hand, &mut l);
                    }
                }
            }
        }
        // What somebody said about a time when nothing was tracked.
        l.sort_by_key(|x: &Seen| x.from);
        let mut bare = vec![];
        for h in &hand {
            let mut at = h.t.max(s.0);
            let end = h.end().min(s.1);
            let mut free = vec![];
            for x in l.iter() {
                if x.to > at && x.from < end {
                    free.push((at, x.from));
                    at = at.max(x.to);
                }
            }
            free.push((at, end));
            let g = Given::read(&h.v);
            bare.extend(free.into_iter().filter(|f| f.1 - f.0 > MINUTE).map(|(from, to)| Seen { from, to, title: g.comment.clone(), project: Some(g.project.clone().unwrap_or_default()), task: g.task.clone(), how: How::Hand(h.t), ..Default::default() }));
        }
        l.extend(bare);
        l.sort_by_key(|x| x.from);
        let l = Rc::new(l);
        if self.seen.len() > 80 {
            self.seen.clear();
        }
        self.seen.insert(s, (mark, l.clone()));
        l
    }

    fn give(&self, x: Seen, hand: &[&Rec], out: &mut Vec<Seen>) {
        let rule = |mut x: Seen| {
            if let Some(n) = self.rules.iter().position(|r| r.fits(&x)) {
                let r = &self.rules[n];
                (x.project, x.task, x.how) = (Some(r.project.clone()), r.task.clone(), How::Rule(n));
            }
            x
        };
        let mut at = x.from;
        let first = hand.partition_point(|h| h.t < x.from).saturating_sub(4);
        for h in hand[first..].iter().take_while(|h| h.t < x.to).filter(|h| h.end() > x.from) {
            if h.v["project"].as_str().is_none() {
                // Only a comment or a rating.
                continue;
            }
            if h.t > at {
                out.push(rule(x.part(at, h.t)));
            }
            let (a, b) = (at.max(h.t), x.to.min(h.end()));
            if b > a {
                let mut p = x.part(a, b);
                (p.project, p.task, p.how) = (h.v["project"].as_str().map(String::from), h.v["task"].as_str().unwrap_or("").into(), How::Hand(h.t));
                out.push(p);
                at = b;
            }
        }
        if at < x.to {
            out.push(rule(x.part(at, x.to)));
        }
    }

    /// All that touches a stretch of time, day by day or month by month.
    pub fn between(&mut self, cx: &Cx, from: i64, to: i64) -> Vec<Rc<Vec<Seen>>> {
        let now = cx.now();
        let l = if to - from <= 12 * DAY { days(from, to, &now) } else { months(from, to, &now) };
        l.into_iter().map(|s| self.stretch(cx, s)).collect()
    }

    /// The sums of a month. They are made one month at a time, so that a year doesn't hold anything up.
    pub fn sums(&mut self, cx: &Cx, s: Stretch) -> Option<Rc<Vec<Sum>>> {
        let mark = self.mark();
        if let Some((m, l)) = self.sums.get(&s)
            && (*m == mark || s.1 < cx.now().at - 40 * DAY && *m >> 40 == mark >> 40 && self.budget == 0)
        {
            return Some(l.clone());
        }
        if s.0 > cx.now().at {
            return Some(Default::default());
        }
        if self.budget == 0 {
            self.more = true;
            return self.sums.get(&s).map(|x| x.1.clone());
        }
        self.budget -= 1;
        let l = self.stretch(cx, s);
        let now = cx.now();
        let mut m: HashMap<(i64, &str, &str, Option<&str>, &str), i64> = HashMap::new();
        let days = days(s.0, s.1, &now);
        for x in l.iter() {
            let n = days.partition_point(|d| d.0 <= x.from).saturating_sub(1);
            *m.entry((days[n].0, &x.app, &x.site, x.project.as_deref(), &x.task)).or_default() += x.long();
        }
        let mut l: Vec<Sum> = m.into_iter().map(|((day, app, site, project, task), us)| Sum { day, app: app.into(), site: site.into(), project: project.map(String::from), task: task.into(), us }).collect();
        l.sort_by(|a, b| a.day.cmp(&b.day).then(b.us.cmp(&a.us)).then(a.app.cmp(&b.app)));
        let l = Rc::new(l);
        self.sums.insert(s, (mark, l.clone()));
        // Long stretches aren't kept twice.
        self.seen.retain(|k, _| k.1 - k.0 < 2 * DAY || *k == s);
        Some(l)
    }

    /// How much of a time stands for each rule, project and task.
    pub fn per_rule(&mut self, cx: &Cx, from: i64, to: i64) -> Vec<i64> {
        let mut l = vec![0; self.rules.len()];
        for x in self.between(cx, from, to).iter().flat_map(|l| l.iter()) {
            if let How::Rule(n) = x.how
                && let Some(s) = l.get_mut(n)
            {
                *s += (x.to.min(to) - x.from.max(from)).max(0);
            }
        }
        l
    }

    /// Projects, the ones used last first.
    pub fn projects(&mut self, cx: &Cx) -> Vec<String> {
        let now = cx.now();
        let mut last: HashMap<String, i64> = HashMap::new();
        for s in days(now.at - 9 * DAY, now.at + 1, &now) {
            for x in self.stretch(cx, s).iter() {
                if let Some(p) = x.project.as_ref().filter(|p| !p.is_empty()) {
                    let t = last.entry(p.clone()).or_default();
                    // What was said by hand counts more than what a rule found.
                    *t = (*t).max(x.to + if matches!(x.how, How::Hand(_)) { DAY } else { 0 });
                }
            }
        }
        let mut l: Vec<String> = self.items.of("project").map(|p| p.title().to_string()).chain(self.rules.iter().map(|r| r.project.clone())).chain(last.keys().cloned()).filter(|p| !p.is_empty()).collect();
        l.sort();
        l.dedup();
        l.sort_by_key(|p| -last.get(p).copied().unwrap_or(0));
        l
    }

    pub fn tasks(&self, project: &str) -> Vec<String> {
        let mut l: Vec<String> = self.items.of("task").filter(|t| t.text("project") == project).map(|t| t.title().to_string()).chain(self.rules.iter().filter(|r| r.project == project).map(|r| r.task.clone())).filter(|t| !t.is_empty()).collect();
        l.sort();
        l.dedup();
        l
    }

    pub fn icon(&self, project: &str) -> String {
        self.items.named("project", project).map(|p| p.text("icon").to_string()).filter(|i| !i.is_empty()).unwrap_or(if project.is_empty() { "circle-slash".into() } else { "folder-kanban".into() })
    }
    pub fn hue(&self, project: &str) -> f32 {
        self.items.named("project", project).and_then(|p| p.number("hue")).map_or_else(|| umodo_sdk::explore::hue_of(project), |h| h as f32)
    }

    /// Says what a time was for. What was said about parts of it before is cut or replaced.
    pub fn attribute(&mut self, cx: &mut Cx, from: i64, to: i64, g: &Given) {
        self.clear(cx, from, to);
        if *g != Given::default() {
            self.past.add(cx, "tracker.project", &Rec::new(from, to - from, g.write()).by("user"));
        }
    }

    /// Nobody has said anything about that time any more.
    pub fn clear(&mut self, cx: &mut Cx, from: i64, to: i64) {
        let old = self.past.read(cx, "tracker.project", from, to);
        for (track, l) in old.iter() {
            for r in l.iter().filter(|r| r.t < to && r.end() > from) {
                let after = (r.end() > to).then(|| Rec { t: to, d: r.end() - to, ..r.clone() });
                if r.t < from {
                    self.past.put(cx, track, r.t, &Rec { d: from - r.t, ..r.clone() });
                } else {
                    self.past.drop(cx, track, r.t);
                }
                if let Some(a) = after {
                    self.past.add(cx, "tracker.project", &a);
                }
            }
        }
    }

    /// What was said by hand about exactly this time, or around it.
    pub fn given(&self, cx: &Cx, from: i64, to: i64) -> Option<(i64, Given)> {
        let l = self.past.read(cx, "tracker.project", from, to);
        l.values().flatten().filter(|r| r.t <= from && r.end() >= to).map(|r| (r.t, Given::read(&r.v))).next()
    }

    // ---- What nobody knows, and guesses.

    fn habits(&mut self, cx: &Cx) -> Rc<Habit> {
        let now = cx.now();
        let s = (day_start(day_of(now.at - 45 * DAY, &now), &now), day_start(day_of(now.at, &now), &now));
        let mark = self.mark();
        if let Some((k, m, h)) = &self.habits
            && (*k, *m) == (s, mark)
        {
            return h.clone();
        }
        let mut h: Habit = HashMap::new();
        for x in self.between(cx, s.0, s.1).iter().flat_map(|l| l.iter()) {
            let Some(p) = &x.project else { continue };
            let weight = x.long().min(30 * MINUTE) as f64 * if matches!(x.how, How::Hand(_)) { 4.0 } else { 1.0 };
            for (k, _) in keys(x, &now) {
                *h.entry(k).or_default().entry((p.clone(), x.task.clone())).or_default() += weight;
            }
        }
        let h = Rc::new(h);
        self.habits = Some((s, mark, h.clone()));
        h
    }

    /// Up to three, the best one first: what the same document, program or time of the day was for before, and what comes
    /// right before and after.
    pub fn guesses(&mut self, cx: &Cx, x: &Seen, around: &[(String, String)]) -> Vec<(String, String)> {
        let h = self.habits(cx);
        let mut score: HashMap<(String, String), f64> = HashMap::new();
        for (k, much) in keys(x, &cx.now()) {
            let Some(l) = h.get(&k) else { continue };
            let all: f64 = l.values().sum();
            for (p, w) in l {
                *score.entry(p.clone()).or_default() += much * w / all.max(1.0);
            }
        }
        for p in around {
            *score.entry(p.clone()).or_default() += 2.5;
        }
        let mut l: Vec<_> = score.into_iter().filter(|x| !x.0.0.is_empty()).collect();
        l.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        l.into_iter().map(|x| x.0).take(3).collect()
    }

    /// The time of a day that nobody knows the project of, in pieces: what is open for a while counts as one, the longest
    /// first. Besides, all time of that day.
    pub fn left(&mut self, cx: &Cx, from: i64, to: i64) -> (Vec<Left>, i64) {
        let mut all = 0;
        let mut l: Vec<Left> = vec![];
        let mut before: Option<(String, String)> = None;
        for x in self.between(cx, from, to).iter().flat_map(|l| l.iter()).filter(|x| x.to > from && x.from < to) {
            let (a, b) = (x.from.max(from), x.to.min(to));
            if x.project.as_deref() != Some("") {
                all += b - a;
            }
            let is = x.project.as_ref().map(|p| (p.clone(), x.task.clone()));
            if let Some(p) = &is {
                if let Some(last) = l.last_mut().filter(|l| l.around.len() < 2 && a - l.seen.to < 20 * MINUTE && !l.after) {
                    last.around.push(p.clone());
                    last.after = true;
                }
                before = Some(p.clone());
                continue;
            }
            match l.last_mut() {
                Some(m) if !m.after && a - m.seen.to < MINUTE && m.seen.app == x.app => {
                    m.seen.to = b;
                    m.us += b - a;
                }
                _ => l.push(Left { seen: x.part(a, b), us: b - a, around: before.iter().cloned().collect(), after: false }),
            }
        }
        l.retain(|x| x.us >= 20_000_000);
        l.sort_by_key(|x| (-x.us, x.seen.from));
        (l, all)
    }
}

/// A stretch that is still to be attributed.
#[derive(Clone, Debug)]
pub struct Left {
    pub seen: Seen,
    pub us: i64,
    /// The projects right before and after.
    pub around: Vec<(String, String)>,
    after: bool,
}

/// What a stretch is known by, and how much that says.
fn keys(x: &Seen, now: &Now) -> Vec<(String, f64)> {
    let mut l = vec![(format!("app:{}", x.app), 2.0), (format!("hour:{}", umodo_sdk::kit::ms_of_day(x.from, now) / 3_600_000), 1.0)];
    if !x.document.is_empty() {
        l.push((format!("document:{}", x.document), 8.0));
        l.push((format!("folder:{}", x.document.rsplit_once('/').map_or("", |p| p.0)), 3.0));
    }
    if !x.title.is_empty() {
        l.push((format!("title:{}:{}", x.app, x.title), 5.0));
    }
    if !x.site.is_empty() {
        l.push((format!("site:{}", x.site), 4.0));
    }
    l
}

/// The rule that says this of all time like it.
pub fn rule_of(x: &Seen, project: &str, task: &str) -> Rule {
    let (at, has) = if !x.site.is_empty() { (At::Site, &x.site) } else if !x.document.is_empty() { (At::Document, &x.document) } else { (At::App, &x.app) };
    Rule { at, has: has.clone(), project: project.into(), task: task.into(), ..Default::default() }
}

pub fn icon_of(app: &str) -> &'static str {
    match app {
        "Blender" => "box",
        "Excel" => "table-2",
        "Photoshop" => "image",
        "Premiere Pro" => "clapperboard",
        "After Effects" => "sparkles",
        "Audition" => "audio-lines",
        "Chrome" | "Edge" | "Firefox" | "Brave" | "Vivaldi" | "Opera" => "globe",
        "Windows Explorer" | "Explorer" | "Files" | "Dolphin" => "folder",
        "Terminal" | "PowerShell" | "Konsole" => "square-terminal",
        "VS Code" | "Visual Studio" => "code",
        "VLC" | "mpv" => "circle-play",
        "Mail" | "Outlook" | "Thunderbird" => "mail",
        "Messages" => "message-circle",
        "Maps" => "map",
        "Podcasts" => "podcast",
        "Reader" | "Obsidian" => "book-open",
        "Word" => "file-text",
        "Umodo" => "layout-grid",
        "" => "hand",
        _ => "app-window",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules() {
        let s = Seen { app: "Blender".into(), title: "lighthouse.blend".into(), document: "C:/studio/Harbor Lights/3D/lighthouse.blend".into(), ..Default::default() };
        let r = |at: At, has: &str| Rule { at, has: has.into(), project: "Film".into(), ..Default::default() }.fits(&s);
        assert!(r(At::App, "blender") && !r(At::App, "blend"));
        assert!(r(At::Folder, "studio\\Harbor Lights") && !r(At::Folder, "studio/Harbor"));
        assert!(r(At::Document, "lighthouse") && !r(At::Title, ""));
        let s = Seen { app: "Chrome".into(), site: "www.example.org".into(), ..Default::default() };
        assert!(Rule { at: At::Site, has: "example.org".into(), ..Default::default() }.fits(&s));
        assert!(!Rule { at: At::Site, has: "ample.org".into(), ..Default::default() }.fits(&s));
        let v = json!([{"where": "folder", "has": "a", "project": "B"}]);
        assert!(serde_json::from_value::<Vec<Rule>>(v).unwrap()[0].on.0);
    }

    #[test]
    fn given() {
        let g = Given { project: Some(String::new()), rating: 4, ..Default::default() };
        assert_eq!(g.write(), json!({"project": "", "rating": 4}));
        assert_eq!(Given::read(&g.write()), g);
    }
}
