//! `ComicInfo.xml`, the metadata file many taggers put inside a comic.

use std::collections::HashMap;
use std::sync::LazyLock;

use quick_xml::events::Event;
use regex::Regex;
use serde::{Deserialize, Serialize};

use super::filename::{Kind, Parsed, tidy_number};

/// The credit fields, and the role they are stored as.
const ROLES: &[(&str, &str)] = &[
    ("Writer", "Writer"),
    ("Penciller", "Penciller"),
    ("Inker", "Inker"),
    ("Colorist", "Colorist"),
    ("Letterer", "Letterer"),
    ("CoverArtist", "Cover"),
    ("Editor", "Editor"),
];

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ComicInfo {
    pub title: Option<String>,
    pub series: Option<String>,
    pub number: Option<String>,
    /// Often the year the run started.
    pub volume: Option<i32>,
    pub summary: Option<String>,
    pub date: Option<String>,
    pub publisher: Option<String>,
    pub format: Option<String>,
    pub right_to_left: bool,
    /// (name, role)
    pub credits: Vec<(String, String)>,
    pub genres: Vec<String>,
    pub characters: Vec<String>,
    pub arcs: Vec<String>,
    /// Comic Vine's number for the issue, when the tagger noted it.
    pub comicvine_issue: Option<u64>,
}

static CV_ISSUE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)4000-(\d+)|\bCVDB\s*(\d+)|Issue ID\s*(\d+)").unwrap());

fn list(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for part in text.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        if !out.iter().any(|o| o.eq_ignore_ascii_case(part)) {
            out.push(part.to_string());
        }
    }
    out
}

impl ComicInfo {
    pub fn parse(xml: &str) -> Option<Self> {
        let mut reader = quick_xml::Reader::from_str(xml.trim_start_matches('\u{feff}'));
        let mut fields: HashMap<String, String> = HashMap::new();
        let (mut depth, mut field) = (0, None::<String>);
        loop {
            match reader.read_event().ok()? {
                Event::Start(e) => {
                    depth += 1;
                    if depth == 2 {
                        field = Some(String::from_utf8_lossy(e.local_name().as_ref()).into_owned());
                    } else if depth == 1 && e.local_name().as_ref() != b"ComicInfo" {
                        return None;
                    }
                }
                Event::End(_) => {
                    depth -= 1;
                    if depth < 2 {
                        field = None;
                    }
                }
                Event::Text(t) => {
                    if let Some(f) = &field {
                        let text = t.xml_content().map(|c| c.into_owned()).unwrap_or_default();
                        fields.entry(f.clone()).or_default().push_str(&text);
                    }
                }
                Event::CData(t) => {
                    if let Some(f) = &field {
                        let text = String::from_utf8_lossy(&t).into_owned();
                        fields.entry(f.clone()).or_default().push_str(&text);
                    }
                }
                // quick-xml hands out "&amp;" and the like on their own
                Event::GeneralRef(r) => {
                    if let Some(f) = &field {
                        let text = quick_xml::escape::unescape(&format!(
                            "&{};",
                            String::from_utf8_lossy(&r)
                        ))
                        .map(|t| t.into_owned())
                        .unwrap_or_default();
                        fields.entry(f.clone()).or_default().push_str(&text);
                    }
                }
                Event::Eof => break,
                _ => {}
            }
        }
        let get = |name: &str| {
            fields
                .get(name)
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty() && v != "-1")
        };
        let number = |name| get(name).and_then(|v| v.parse::<i32>().ok());
        let date = number("Year")
            .filter(|y| (1900..2200).contains(y))
            .map(|y| {
                format!(
                    "{y:04}-{:02}-{:02}",
                    number("Month").unwrap_or(1).clamp(1, 12),
                    number("Day").unwrap_or(1).clamp(1, 31)
                )
            });
        let mut credits = Vec::new();
        for (field, role) in ROLES {
            for name in get(field).as_deref().map(list).unwrap_or_default() {
                credits.push((name, role.to_string()));
            }
        }
        let lists = |name: &str| get(name).as_deref().map(list).unwrap_or_default();
        let comicvine_issue = ["Web", "Notes"].iter().find_map(|f| {
            let text = get(f)?;
            let c = CV_ISSUE.captures(&text)?;
            c.iter().skip(1).flatten().next()?.as_str().parse().ok()
        });
        Some(Self {
            title: get("Title"),
            series: get("Series"),
            number: get("Number").map(|n| tidy_number(&n)),
            volume: number("Volume").filter(|v| *v > 0),
            summary: get("Summary"),
            date,
            publisher: get("Publisher"),
            format: get("Format"),
            right_to_left: get("Manga")
                .is_some_and(|m| m.eq_ignore_ascii_case("YesAndRightToLeft")),
            credits,
            genres: lists("Genre"),
            characters: lists("Characters"),
            arcs: lists("StoryArc"),
            comicvine_issue,
        })
    }

    /// Prefer what the file says inside over what its name says.
    pub fn improve(&self, parsed: &mut Parsed) {
        if let Some(series) = &self.series {
            parsed.series = series.clone();
        }
        if let Some(number) = &self.number {
            parsed.number = Some(number.clone());
            if parsed.kind == Kind::Special {
                parsed.kind = Kind::Issue;
            }
        }
        if let Some(format) = &self.format {
            let f = format.to_lowercase();
            if [
                "tpb",
                "trade",
                "omnibus",
                "hardcover",
                "hard-cover",
                "collect",
                "graphic novel",
            ]
            .iter()
            .any(|w| f.contains(w))
            {
                parsed.kind = Kind::Collected;
            } else if f.contains("annual") {
                parsed.kind = Kind::Annual;
            }
        }
        match self.volume {
            Some(v) if (1900..2200).contains(&v) => parsed.run_year = Some(v),
            Some(v) => parsed.volume = Some(v as u32),
            None => {}
        }
        if let Some(year) = self.date.as_deref().and_then(|d| d.get(..4)?.parse().ok()) {
            parsed.year = Some(year);
        }
        parsed.title = self.title.clone().or(parsed.title.take());
        parsed.publisher = self.publisher.clone().or(parsed.publisher.take());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_taggers_write() {
        let info = ComicInfo::parse(
            r#"<?xml version="1.0"?><ComicInfo xmlns:xsd="http://www.w3.org/2001/XMLSchema">
            <Title>Cold Days &amp; Nights</Title><Series>Batman</Series><Number>051</Number><Volume>2016</Volume>
            <Year>2018</Year><Month>10</Month><Day>-1</Day><Writer>Tom King, tom king</Writer><Penciller>Lee Weeks</Penciller>
            <Publisher>DC Comics</Publisher><Genre>Superhero, Crime</Genre><Notes>Tagged with [CVDB681234]</Notes>
            <Pages><Page Image="0" Type="FrontCover"/></Pages></ComicInfo>"#,
        )
        .unwrap();
        assert_eq!(info.title.as_deref(), Some("Cold Days & Nights"));
        assert_eq!(info.date.as_deref(), Some("2018-10-01"));
        assert_eq!(info.credits.len(), 2);
        assert_eq!(info.genres, ["Superhero", "Crime"]);
        assert_eq!(info.comicvine_issue, Some(681234));
        let mut p = Parsed {
            series: "batmn".into(),
            ..Default::default()
        };
        info.improve(&mut p);
        assert_eq!(
            (p.series.as_str(), p.number.as_deref(), p.run_year, p.year),
            ("Batman", Some("51"), Some(2016), Some(2018))
        );
        assert!(ComicInfo::parse("<html><body/></html>").is_none());
        assert!(ComicInfo::parse("not xml <").is_none());
    }
}
