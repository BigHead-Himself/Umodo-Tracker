//! For the end of the day: the time that no rule attributed, the longest stretch first.

use crate::Tracker;
use crate::editor::{For, Pick};
use crate::lanes::wall;
use crate::model::{Given, Left, icon_of, rule_of};
use egui::{ScrollArea, Ui};
use metalcore::widgets::graph::hour;
use metalcore::widgets::lanes::duration;
use metalcore::{Btn, Lane, LaneDid, Lanes, Metal, Span, nest, toggle};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use trakore::{DAY, HOUR};
use umodo_kit::{Period, Scale, day_of};
use umodo_sdk::{Area, Cx};

pub struct Review {
    pub period: Period,
    /// Those for which a rule is made of the answer, by where they begin.
    always: BTreeSet<i64>,
    /// The one that keys are for.
    pub active: usize,
    view: (f64, f64),
}

impl Review {
    pub fn new(state: &Value, cx: &Cx) -> Review {
        let now = cx.now();
        let period = Period::read(&state["period"]).unwrap_or(Period::new(Scale::Day, day_of(now.at, &now)));
        Review { period, always: BTreeSet::new(), active: 0, view: (0.0, 0.0) }
    }
    pub fn save(&self) -> Value {
        json!({"period": self.period.json()})
    }
}

impl Tracker {
    pub fn review_strip(&mut self, ui: &mut Ui, cx: &mut Cx, area: Area) {
        let now = cx.now();
        let Some(r) = self.review.get(&area) else { return };
        let mut p = r.period;
        let (a, b) = p.span(&now);
        let (left, all) = self.m.left(cx, a, b.min(now.at));
        let open: i64 = left.iter().map(|l| l.us).sum();
        let changed = umodo_kit::strip(ui, &mut p, &[Scale::Day, Scale::Week], &now, &|_| false, |ui| {
            ui.ent(if open == 0 { "check" } else { "hourglass" }, &if open == 0 { "Nothing left".to_string() } else { format!("{} left", duration(open as f64)) });
            metalcore::show::progress(ui, 1.0 - open as f32 / all.max(1) as f32, 130.0, "", None);
        });
        if changed && let Some(r) = self.review.get_mut(&area) {
            r.period = p;
            r.view = (0.0, 0.0);
            r.active = 0;
            cx.changed(area);
        }
    }

    fn what_is_left(&mut self, cx: &Cx, area: Area) -> Vec<Left> {
        let now = cx.now();
        let Some(r) = self.review.get(&area) else { return vec![] };
        let (a, b) = r.period.span(&now);
        self.m.left(cx, a, b.min(now.at)).0
    }

    /// The answer for one of them.
    pub fn take(&mut self, cx: &mut Cx, area: Area, (from, to): (i64, i64), project: &str, task: &str) {
        let l = self.what_is_left(cx, area);
        let one = l.iter().find(|l| l.seen.from == from).cloned();
        let always = self.review.get_mut(&area).is_some_and(|r| r.always.remove(&from));
        match (always, one) {
            (true, Some(l)) => {
                let mut rules = self.m.rules.clone();
                rules.push(rule_of(&l.seen, project, task));
                self.m.set_rules(cx, rules);
            }
            _ => self.m.attribute(cx, from, to, &Given { project: Some(project.into()), task: task.into(), ..Default::default() }),
        }
    }

    /// Takes a guess for the active one. `n`: which one, from 0.
    pub fn take_guess(&mut self, cx: &mut Cx, area: Area, n: usize, rule: bool) {
        let l = self.what_is_left(cx, area);
        let Some(at) = self.review.get(&area).map(|r| r.active.min(l.len().saturating_sub(1))) else { return };
        let Some(x) = l.get(at).cloned() else { return };
        let Some((p, t)) = self.m.guesses(cx, &x.seen, &x.around).get(n).cloned() else { return };
        if rule && let Some(r) = self.review.get_mut(&area) {
            r.always.insert(x.seen.from);
        }
        self.take(cx, area, (x.seen.from, x.seen.to), &p, &t);
    }

    pub fn no_count(&mut self, cx: &mut Cx, area: Area) {
        let l = self.what_is_left(cx, area);
        let Some(at) = self.review.get(&area).map(|r| r.active.min(l.len().saturating_sub(1))) else { return };
        if let Some(x) = l.get(at) {
            self.take(cx, area, (x.seen.from, x.seen.to), "", "");
        }
    }

    pub fn review_main(&mut self, ui: &mut Ui, cx: &mut Cx, area: Area) {
        let now = cx.now();
        let left = self.what_is_left(cx, area);
        let Some(r) = self.review.get(&area) else { return };
        let (a, b) = r.period.span(&now);
        let (wa, wb) = (wall(a, &now), wall(b, &now));
        let mut view = r.view;
        // The whole day, as far as anything happened in it.
        let parts = self.m.between(cx, a, b);
        let ends = parts.iter().flat_map(|l| l.iter()).fold((i64::MAX, i64::MIN), |(x, y), s| (x.min(s.from), y.max(s.to)));
        if view.1 <= view.0 {
            view = if ends.0 > ends.1 { (wa, wb) } else { (wall(ends.0, &now) - HOUR as f64 / 3.0, wall(ends.1, &now) + HOUR as f64 / 3.0) };
        }
        let hue = |t: &metalcore::Theme, h: f32| t.hue(h);
        let mut spans = vec![];
        for x in parts.iter().flat_map(|l| l.iter()) {
            if x.long() < ((view.1 - view.0) / 900.0) as i64 {
                continue;
            }
            let p = x.project.as_deref();
            spans.push(Span { id: x.from as u64, from: wall(x.from, &now), to: wall(x.to, &now), text: x.name().into(), icon: icon_of(&x.app).into(), color: match p { None => self.theme.c.accent, Some("") => self.theme.c.muted, Some(p) => hue(&self.theme, self.m.hue(p)) }, faint: p.is_some(), about: p.unwrap_or("Nobody has said what it was for").into(), ..Default::default() });
        }
        let lanes = [Lane { title: "The day".into(), icon: "calendar".into(), spans, fixed: true, high: 40.0, ..Default::default() }];
        let chosen = left.get(self.review.get(&area).map_or(0, |r| r.active)).map(|l| l.seen.from as u64);
        let done = Lanes::new("review", &lanes, &mut view, (wa, wb)).now(wall(now.at, &now)).chosen(chosen).left(0.0).no_names().show(ui);
        if let Some(LaneDid::Clicked { id, .. }) = done.did
            && let Some(n) = left.iter().position(|l| (l.seen.from as u64..=l.seen.to as u64).contains(&id))
            && let Some(r) = self.review.get_mut(&area)
        {
            r.active = n;
        }
        if let Some(r) = self.review.get_mut(&area) {
            r.view = view;
        }
        ui.add_space(6.0);
        if left.is_empty() {
            let some = ends.0 <= ends.1;
            metalcore::show::nothing(ui, if some { "check" } else { "moon" }, if some { "Nothing left" } else { "Nothing was tracked" }, if some { "All of this time has a project, or doesn't count." } else { "" });
            return;
        }
        ScrollArea::vertical().id_salt("left").auto_shrink(false).show(ui, |ui| {
            for (n, l) in left.iter().enumerate().take(60) {
                self.one_left(ui, cx, area, n, l);
            }
        });
    }

    fn one_left(&mut self, ui: &mut Ui, cx: &mut Cx, area: Area, n: usize, l: &Left) {
        let now = cx.now();
        let active = self.review.get(&area).is_some_and(|r| r.active == n);
        let s = &l.seen;
        let guesses = self.m.guesses(cx, s, &l.around);
        let what = if !s.site.is_empty() { "site" } else if !s.document.is_empty() { "document" } else { "app" };
        let title = if s.name() == s.app { s.app.clone() } else { format!("{}  {}", s.name(), s.app) };
        let mut take: Option<(String, String)> = None;
        let mut b = nest(icon_of(&s.app), &title).id(("left", s.from));
        if active {
            b = b.tint(210.0);
        }
        let done = b.show_with(ui, |ui| {
            ui.faint(&format!("{} to {}   {}", hour(wall(s.from, &now), false), hour(wall(s.to, &now), false), duration(l.us as f64)));
        }, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(3.0, 3.0);
                for (k, (p, t)) in guesses.iter().enumerate() {
                    let text = if t.is_empty() { p.clone() } else { format!("{p}, {t}") };
                    let mut b = Btn::new(text).icon(self.m.icon(p)).tip("From what the same document, program or time was for before");
                    if active {
                        b = b.hot(["1", "2", "3"][k]);
                    }
                    if k == 0 {
                        b = b.main();
                    }
                    if ui.add(b).clicked() {
                        take = Some((p.clone(), t.clone()));
                    }
                }
                if ui.btn("search", "Another", "Look for another project").clicked() {
                    self.pick = Some(Pick { what: For::Left(area, s.from, s.to), ..Default::default() });
                }
                if ui.add(Btn::new("Doesn't count").icon("x").tip("This time was for nothing in particular").hot(if active { "X" } else { "" })).clicked() {
                    take = Some((String::new(), String::new()));
                }
            });
            if let Some(r) = self.review.get_mut(&area) {
                let mut on = r.always.contains(&s.from);
                if toggle::check(ui, &mut on, &format!("Always, for this {what}")).clicked() {
                    if on { r.always.insert(s.from); } else { r.always.remove(&s.from); }
                }
            }
        });
        if done.head.clicked() && let Some(r) = self.review.get_mut(&area) {
            r.active = n;
        }
        if let Some((p, t)) = take {
            self.take(cx, area, (s.from, s.to), &p, &t);
        }
        let _ = DAY;
    }
}
