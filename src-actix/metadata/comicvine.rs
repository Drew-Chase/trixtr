//! Comic Vine's API: runs are its "volumes". It allows 200 requests an hour
//! for each kind, and wants them about a second apart.

use serde_json::Value;

use super::{Details, FoundIssue, FoundRun};

pub const URL: &str = "https://comicvine.gamespot.com/api";
pub const PAGE: usize = 100;

pub fn id(v: &Value) -> Option<String> {
    v["id"].as_u64().map(|n| format!("cv:{n}"))
}

pub fn text(v: &Value) -> Option<String> {
    v.as_str()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(Into::into)
}

fn picture(v: &Value) -> Option<String> {
    let url = text(&v["image"]["original_url"])
        .or_else(|| text(&v["image"]["super_url"]))
        .or_else(|| text(&v["image"]["medium_url"]))?;
    // Its stand-in for having no cover
    (!url.contains("img_broken") && !url.contains("blank")).then_some(url)
}

/// What a description says, without its markup, tables and lists of covers.
pub fn plain(html: &str) -> Option<String> {
    let mut html = html;
    for end in [
        "<table",
        "<h4>List of covers",
        "<h2>Collected",
        "<h4>Collected",
    ] {
        if let Some(at) = html.find(end).filter(|at| *at > 0) {
            html = &html[..at];
        }
    }
    let mut out = String::new();
    let mut rest = html;
    while let Some(open) = rest.find('<') {
        out.push_str(&rest[..open]);
        let Some(close) = rest[open..].find('>') else {
            rest = "";
            break;
        };
        let tag = rest[open + 1..open + close]
            .trim_start_matches('/')
            .to_lowercase();
        if ["p", "br", "br/", "br /", "li", "h2", "h3", "h4"].contains(&tag.as_str()) {
            out.push('\n');
        }
        rest = &rest[open + close + 1..];
    }
    out.push_str(rest);
    let out = out
        .replace("&nbsp;", " ")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&rsquo;", "’")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&");
    let lines: Vec<String> = out
        .lines()
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|l| !l.is_empty())
        .collect();
    let mut all = lines.join("\n\n");
    if all.chars().count() > 3000 {
        all = all.chars().take(3000).collect::<String>() + "…";
    }
    (!all.is_empty()).then_some(all)
}

pub fn run(v: &Value) -> Option<FoundRun> {
    Some(FoundRun {
        source_id: id(v)?,
        name: text(&v["name"])?,
        // Typed by people: "2016", "2016?"
        year: v["start_year"]
            .as_str()
            .and_then(|y| y.trim().get(..4)?.parse().ok())
            .or_else(|| v["start_year"].as_i64().map(|y| y as i32)),
        publisher: text(&v["publisher"]["name"]),
        issue_count: v["count_of_issues"].as_i64(),
        cover_url: picture(v),
        description: text(&v["description"])
            .and_then(|d| plain(&d))
            .or_else(|| text(&v["deck"])),
        ended: None,
    })
}

pub fn issue(v: &Value) -> Option<FoundIssue> {
    Some(FoundIssue {
        source_id: id(v)?,
        number: text(&v["issue_number"])?,
        title: text(&v["name"]),
        cover_date: text(&v["cover_date"]),
        store_date: text(&v["store_date"]),
        cover_url: picture(v),
        description: text(&v["description"]).and_then(|d| plain(&d)),
    })
}

/// "penciler, cover" as the roles ComicInfo.xml has.
fn roles(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(',')
        .map(|r| r.trim().to_lowercase())
        .filter(|r| !r.is_empty())
        .map(|r| match r.as_str() {
            "penciler" | "penciller" => "Penciller".into(),
            "colorist" | "colourist" => "Colorist".into(),
            _ => {
                let mut c = r.chars();
                c.next()
                    .map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
            }
        })
}

pub fn details(v: &Value) -> Details {
    let mut out = Details {
        description: text(&v["description"]).and_then(|d| plain(&d)),
        run: id(&v["volume"]),
        ..Default::default()
    };
    for p in v["person_credits"].as_array().into_iter().flatten() {
        if let Some(name) = text(&p["name"]) {
            for role in roles(p["role"].as_str().unwrap_or("")) {
                out.credits.push((name.clone(), role));
            }
        }
    }
    for (list, kind) in [
        ("character_credits", "character"),
        ("story_arc_credits", "arc"),
    ] {
        for t in v[list].as_array().into_iter().flatten() {
            if let Some(name) = text(&t["name"]) {
                out.tags.push((kind, name));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn descriptions_lose_their_markup() {
        let html = "<p><em>A &amp; B</em> fight.</p><p>Then&nbsp;more.</p><h4>List of covers</h4><table><tr><td>x</td></tr></table>";
        assert_eq!(plain(html).unwrap(), "A & B fight.\n\nThen more.");
        assert_eq!(plain("<p></p>"), None);
    }

    #[test]
    fn credits_are_split_by_role() {
        let d = details(&json!({
            "volume": { "id": 796 },
            "person_credits": [{ "name": "Pat Example", "role": "writer, penciler, cover" }],
            "character_credits": [{ "name": "Batman" }],
            "story_arc_credits": [],
        }));
        let roles: Vec<&str> = d.credits.iter().map(|c| c.1.as_str()).collect();
        assert_eq!(roles, ["Writer", "Penciller", "Cover"]);
        assert_eq!(d.run.as_deref(), Some("cv:796"));
        assert_eq!(d.tags, [("character", "Batman".to_string())]);
    }
}
