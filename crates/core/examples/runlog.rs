//! Replays game logs and prints the runs found, to check the run log against real play.
//! Usage: `cargo run -p rob-run-core --example runlog -- Player-prev.log Player.log`
use rob_run_core::runs::{stats, Outcome, RunHistory, Session, Tracker};

fn clock(ms: u64) -> String {
    let s = ms / 1000 % 86_400;
    format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

fn main() {
    let mut history = RunHistory::default();
    let mut last = Session::default();
    for path in std::env::args().skip(1) {
        let text = String::from_utf8_lossy(&std::fs::read(&path).expect("log file")).into_owned();
        let mut tracker = Tracker::default();
        for line in text.lines() {
            if let Some(run) = tracker.on_line(line) {
                history.upsert(run);
            }
        }
        let s = tracker.session.clone();
        last = s.clone();
        println!(
            "{path}: played {} min, {} runs, {} harvests, {} freezer uses, {} reactor uses, {} crates",
            s.played_secs() / 60,
            s.runs.len(),
            s.harvests,
            s.freezer_uses,
            s.reactor_uses,
            s.crates
        );
        for c in &s.cracks {
            println!("  crate {}  {}", clock(c.at_ms), c.kind.as_deref().map_or("unknown type".to_string(), rob_run_core::runs::crate_label));
        }
        history.merge_cracks(&s.cracks);
        if let Some(run) = tracker.end_session() {
            history.upsert(run);
        }
    }
    for r in &history.runs {
        let outcome = match r.outcome {
            Outcome::Escaped => "escaped",
            Outcome::Arrested => "arrested",
            Outcome::Killed => "killed",
            Outcome::Left => "left",
        };
        println!("{} to {}  {:>3} s  {outcome}", clock(r.entered_ms), clock(r.ended_ms), r.secs());
    }
    println!("{:?}", stats(&history.runs));
    // With RUNLOG_JSON set, also write what the Runs page receives, for UI work without the app.
    if let Some(out) = std::env::var_os("RUNLOG_JSON") {
        let view = serde_json::json!({
            "runs": history.runs.iter().rev().collect::<Vec<_>>(), "stats": stats(&history.runs),
            "session": last, "session_stats": stats(&last.runs), "last_session": last, "last_session_stats": stats(&last.runs),
            "cracks": history.cracks.iter().rev().collect::<Vec<_>>(), "in_city": false, "last_bag": null, "reader_available": true,
        });
        std::fs::write(out, serde_json::to_string_pretty(&view).unwrap()).expect("write json");
    }
}
