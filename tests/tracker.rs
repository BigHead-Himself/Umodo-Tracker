//! Time is attributed by hand and by rules, looked through, and forgotten.

use serde_json::{Value, json};
use umodo_try::{World, rest, run, until};

/// What the tracks of a kind hold, from all of their files.
fn records(w: &World, kind: &str) -> Vec<Value> {
    let mut l = vec![];
    let root = w.home.join("your-stuff/tracks");
    let mut todo = vec![root];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                todo.push(p);
            } else if p.to_string_lossy().replace('\\', "/").contains(&format!("/{kind}/")) && p.extension().is_some_and(|x| x == "jsonl") && p.file_stem().is_some_and(|s| s == "2026-11") {
                l.extend(std::fs::read_to_string(&p).unwrap().lines().skip(1).filter_map(|x| serde_json::from_str::<Value>(x).ok()));
            }
        }
    }
    l
}

#[test]
fn time_is_attributed() {
    let w = World::with("tracker", vec![umodo_tracker::app]);
    let mut q = w.window("tracker", "lanes", json!({"lanes": ["projects", "studio-pc/core/app.focus"], "view": [1795000500e6 as i64, 1795003200e6 as i64]}));
    q.size(1500.0, 900.0);
    until(&mut q, "the lanes are there", |q| q.says("Programs") && q.says("Nothing is selected"));

    // A span is chosen with keys, and gets another project by name.
    run(&mut q, "tracker", "scale-day", json!({}));
    run(&mut q, "tracker", "lane-down", json!({}));
    run(&mut q, "tracker", "span-next", json!({}));
    rest(&mut q);
    until(&mut q, "a span is chosen", |q| !q.says("Nothing is selected"));
    let before = records(&w, "tracker.project").len();
    run(&mut q, "tracker", "attribute", json!({}));
    rest(&mut q);
    q.write("kiln");
    rest(&mut q);
    q.hot("Enter");
    until(&mut q, "it is written down", |_| records(&w, "tracker.project").len() > before);
    assert!(records(&w, "tracker.project").iter().any(|r| r["v"]["project"].as_str().is_some_and(|p| p.starts_with("Kiln"))), "{:?}", records(&w, "tracker.project").last());

    // The day is reviewed: the first guess is taken for the longest stretch, and there is one less.
    let mut q = w.window("tracker", "review", json!({}));
    q.size(1300.0, 800.0);
    until(&mut q, "something is left", |q| q.stage.texts.iter().any(|t| t.0.ends_with(" left")));
    let left = |q: &umodo_try::Quiet| q.stage.texts.iter().find(|t| t.0.ends_with(" left")).map(|t| t.0.clone());
    // The core adds up the same, whether Tracker runs or not.
    let minutes = |q: &umodo_try::Quiet| {
        let t = left(q).unwrap();
        let w: Vec<&str> = t.split(' ').collect();
        w.chunks(2).map(|c| match c { [n, "h"] => 60 * n.parse::<i64>().unwrap(), [n, "min"] => n.parse().unwrap(), _ => 0 }).sum::<i64>()
    };
    until(&mut q, "the core says it too", |q| { w.core.look_after_apps(); w.held("tracker:left") == [format!("tracker:left/{}", minutes(q))] });
    let n = records(&w, "tracker.project").len();
    let many = left(&q);
    run(&mut q, "tracker", "no-count", json!({}));
    until(&mut q, "it doesn't count", |_| records(&w, "tracker.project").len() > n);
    until(&mut q, "it is gone from the list", |q| left(q) != many);
    until(&mut q, "and the core counts again", |q| { w.core.look_after_apps(); w.held("tracker:left") == [format!("tracker:left/{}", minutes(q))] });
    assert!(records(&w, "tracker.project").iter().any(|r| r["v"]["project"] == ""));

    // The week as bars, one color for each project.
    let mut q = w.window("tracker", "explore", json!({}));
    q.size(1300.0, 800.0);
    until(&mut q, "the seeks are there", |q| q.says("Projects") && q.says("Apps and Sites"));
    q.click("Projects");
    until(&mut q, "projects are in the legend", |q| q.says("Harbor Lights"));

    // Whoever searches for activities finds the same ones, and over a long time what each day adds up to.
    let mut q = w.window("explorer", "contents", json!({"seek": {}, "find": "@activity when:this-week app:blender"}));
    until(&mut q, "what was done in Blender", |q| q.says("lighthouse.blend") && !q.says("titles.aep"));
    q.hot("Ctrl+F").hot("Ctrl+A").write("@activity when:this-year project:harbor duration:>1h");
    until(&mut q, "the sums of its days", |q| q.says("Blender") && !q.says("lighthouse.blend"));
}
