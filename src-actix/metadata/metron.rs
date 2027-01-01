//! Metron's API (metron.cloud), signed in to with a name and password. It
//! allows 20 requests a minute and 5,000 a day.

use serde_json::Value;

use super::comicvine::text;
use super::{Details, FoundIssue, FoundRun};

pub const URL: &str = "https://metron.cloud/api";

fn id(v: &Value) -> Option<String> {
    v["id"].as_u64().map(|n| format!("metron:{n}"))
}

/// Lists name a series "Batman (2016)"; its own page just "Batman".
fn name(v: &Value) -> Option<String> {
    let full = text(&v["name"]).or_else(|| text(&v["series"]))?;
    Some(match full.rfind(" (") {
        Some(at) if full.ends_with(')') => full[..at].to_string(),
        _ => full,
    })
}

pub fn run(v: &Value) -> Option<FoundRun> {
    Some(FoundRun {
        source_id: id(v)?,
        name: name(v)?,
        year: v["year_began"].as_i64().map(|y| y as i32),
        publisher: text(&v["publisher"]["name"]),
        issue_count: v["issue_count"].as_i64(),
        cover_url: None,
        description: text(&v["desc"]),
        ended: v["status"]
            .as_str()
            .map(|s| matches!(s, "Completed" | "Cancelled"))
            .or_else(|| v["year_end"].as_i64().map(|_| true)),
    })
}

pub fn issue(v: &Value) -> Option<FoundIssue> {
    Some(FoundIssue {
        source_id: id(v)?,
        number: text(&v["number"])?,
        title: text(&v["title"]).or_else(|| text(&v["name"][0])),
        cover_date: text(&v["cover_date"]),
        store_date: text(&v["store_date"]),
        cover_url: text(&v["image"]),
        description: text(&v["desc"]),
    })
}

pub fn details(v: &Value) -> Details {
    let mut out = Details {
        description: text(&v["desc"]),
        run: id(&v["series"]),
        ..Default::default()
    };
    for c in v["credits"].as_array().into_iter().flatten() {
        let Some(name) = text(&c["creator"]) else {
            continue;
        };
        for role in c["role"].as_array().into_iter().flatten() {
            if let Some(role) = text(&role["name"]) {
                out.credits.push((name.clone(), role));
            }
        }
    }
    for g in v["series"]["genres"].as_array().into_iter().flatten() {
        out.tags.extend(text(&g["name"]).map(|n| ("genre", n)));
    }
    for (list, kind) in [("characters", "character"), ("arcs", "arc")] {
        for t in v[list].as_array().into_iter().flatten() {
            out.tags.extend(text(&t["name"]).map(|n| (kind, n)));
        }
    }
    out
}
