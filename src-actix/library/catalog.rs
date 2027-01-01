//! Browsing and reading: the home page, series, issues, search, page images
//! and everyone's own progress.

use actix_web::{HttpRequest, HttpResponse, get, post, put, web};
use rusqlite::{Connection, OptionalExtension, ToSql, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::Library;
use super::pages::Image;
use super::store::now;
use crate::comics::filename::key;
use crate::http_error::{Error, Result};
use crate::users;

/// How long a comic counts as new.
const NEW_SECS: i64 = 14 * 86_400;

#[derive(Debug, Clone, Serialize)]
pub struct IssueCard {
    pub id: i64,
    pub series_id: i64,
    pub series: String,
    pub run_id: i64,
    pub run_year: Option<i32>,
    pub kind: String,
    pub number: String,
    pub title: Option<String>,
    pub cover_date: Option<String>,
    pub store_date: Option<String>,
    /// There is a file to read.
    pub owned: bool,
    /// Why its file can't be read, when it can't.
    pub problem: Option<String>,
    pub pages: i64,
    pub page: i64,
    pub panel: i64,
    pub finished: bool,
    pub started: bool,
    pub new: bool,
    /// There is a picture to show; `cover` changes when it does.
    pub cover: Option<String>,
    /// wanted, downloading or ignored
    pub wanted: Option<String>,
}

/// Selects issue cards for the user bound as `?1`. Tables: `i` issue, `r`
/// run, `s` series, `f` its best file, `p` progress, `w` wanted.
const CARD: &str = "
    SELECT i.id, s.id, s.name, r.id, r.year, i.kind, i.number, i.title, i.cover_date, i.store_date,
        f.id IS NOT NULL AND f.state = 'ok', CASE WHEN f.state = 'broken' THEN f.error END, COALESCE(f.pages, 0),
        COALESCE(p.page, 0), COALESCE(p.panel, -1), COALESCE(p.finished, 0), p.issue_id IS NOT NULL,
        f.added_at, f.id, f.modified, COALESCE(i.cover_url, r.cover_url), w.state
    FROM issues i
    JOIN runs r ON r.id = i.run_id
    JOIN series s ON s.id = r.series_id
    LEFT JOIN files f ON f.id = (SELECT id FROM files WHERE issue_id = i.id AND state IN ('ok', 'broken')
                                 ORDER BY state = 'ok' DESC, pages DESC, id LIMIT 1)
    LEFT JOIN progress p ON p.issue_id = i.id AND p.user_id = ?1
    LEFT JOIN wanted w ON w.issue_id = i.id";

fn card(r: &rusqlite::Row<'_>) -> rusqlite::Result<IssueCard> {
    let (started, added): (bool, Option<i64>) = (r.get(16)?, r.get(17)?);
    let owned: bool = r.get(10)?;
    let file: Option<(i64, i64)> = r.get::<_, Option<i64>>(18)?.zip(r.get(19)?);
    let remote: Option<String> = r.get(20)?;
    Ok(IssueCard {
        id: r.get(0)?,
        series_id: r.get(1)?,
        series: r.get(2)?,
        run_id: r.get(3)?,
        run_year: r.get(4)?,
        kind: r.get(5)?,
        number: r.get(6)?,
        title: r.get(7)?,
        cover_date: r.get(8)?,
        store_date: r.get(9)?,
        owned,
        problem: r.get(11)?,
        pages: r.get(12)?,
        page: r.get(13)?,
        panel: r.get(14)?,
        finished: r.get(15)?,
        started,
        new: owned && !started && added.is_some_and(|a| a > now() - NEW_SECS),
        cover: match file {
            Some((id, modified)) if owned => Some(format!("{id:x}-{modified:x}")),
            _ => remote.map(|u| format!("r{}", u.len())),
        },
        wanted: r.get(21)?,
    })
}

/// Issue cards matching `tail`, which starts with its WHERE. Its parameters
/// follow the user's.
pub fn cards(
    c: &Connection,
    user: i64,
    tail: &str,
    args: &[&dyn ToSql],
) -> rusqlite::Result<Vec<IssueCard>> {
    let mut all: Vec<&dyn ToSql> = vec![&user];
    all.extend(args);
    c.prepare_cached(&format!("{CARD} {tail}"))?
        .query_map(all.as_slice(), card)?
        .collect()
}

#[derive(Debug, Clone, Serialize)]
pub struct SeriesCard {
    pub id: i64,
    pub name: String,
    pub publisher: Option<String>,
    pub first_year: Option<i32>,
    pub last_year: Option<i32>,
    pub runs: i64,
    pub owned: i64,
    pub total: i64,
    pub unread: i64,
    pub new: bool,
    pub followed: bool,
    /// The issue whose cover stands for the series.
    pub cover_issue: Option<i64>,
    pub cover: Option<String>,
}

const SERIES: &str = "
    SELECT s.id, s.name, s.publisher,
        (SELECT MIN(year) FROM runs WHERE series_id = s.id),
        (SELECT MAX(year) FROM runs WHERE series_id = s.id),
        (SELECT COUNT(*) FROM runs WHERE series_id = s.id AND books = 0),
        o.owned, o.total, o.unread, o.newest,
        EXISTS (SELECT 1 FROM follows fo JOIN runs r ON r.id = fo.run_id WHERE r.series_id = s.id),
        (SELECT i.id FROM issues i JOIN runs r ON r.id = i.run_id
            LEFT JOIN files f ON f.issue_id = i.id AND f.state = 'ok'
            WHERE r.series_id = s.id AND (f.id IS NOT NULL OR i.cover_url IS NOT NULL OR r.cover_url IS NOT NULL)
            ORDER BY f.id IS NULL, r.books, r.year DESC, i.kind <> 'issue', i.sort LIMIT 1),
        o.version
    FROM series s
    JOIN (SELECT r.series_id AS id,
            COUNT(DISTINCT CASE WHEN f.id IS NOT NULL THEN i.id END) AS owned,
            COUNT(DISTINCT i.id) AS total,
            COUNT(DISTINCT CASE WHEN f.id IS NOT NULL AND COALESCE(p.finished, 0) = 0 THEN i.id END) AS unread,
            MAX(CASE WHEN p.issue_id IS NULL THEN f.added_at END) AS newest,
            MAX(f.modified) AS version
          FROM issues i JOIN runs r ON r.id = i.run_id
          LEFT JOIN files f ON f.issue_id = i.id AND f.state = 'ok'
          LEFT JOIN progress p ON p.issue_id = i.id AND p.user_id = ?1
          GROUP BY r.series_id) o ON o.id = s.id";

pub fn series_cards(
    c: &Connection,
    user: i64,
    tail: &str,
    args: &[&dyn ToSql],
) -> rusqlite::Result<Vec<SeriesCard>> {
    let mut all: Vec<&dyn ToSql> = vec![&user];
    all.extend(args);
    c.prepare_cached(&format!("{SERIES} {tail}"))?
        .query_map(all.as_slice(), |r| {
            let cover_issue: Option<i64> = r.get(11)?;
            Ok(SeriesCard {
                id: r.get(0)?,
                name: r.get(1)?,
                publisher: r.get(2)?,
                first_year: r.get(3)?,
                last_year: r.get(4)?,
                runs: r.get(5)?,
                owned: r.get(6)?,
                total: r.get(7)?,
                unread: r.get(8)?,
                new: r
                    .get::<_, Option<i64>>(9)?
                    .is_some_and(|a| a > now() - NEW_SECS),
                followed: r.get(10)?,
                cover: cover_issue.map(|i| {
                    format!(
                        "{i:x}-{:x}",
                        r.get::<_, Option<i64>>(12).ok().flatten().unwrap_or(0)
                    )
                }),
                cover_issue,
            })
        })?
        .collect()
}

#[derive(Serialize)]
struct Row {
    key: String,
    title: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    issues: Vec<IssueCard>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    series: Vec<SeriesCard>,
    /// Where the row's title leads.
    link: Option<String>,
}

/// The next unread issue of every run someone is partway through.
const NEXT_UP: &str = "
    JOIN (SELECT i2.run_id AS run_id, MAX(i2.sort) AS sort, MAX(p2.updated_at) AS at
          FROM progress p2 JOIN issues i2 ON i2.id = p2.issue_id
          WHERE p2.user_id = ?1 AND p2.finished = 1 AND i2.kind = 'issue' GROUP BY i2.run_id) d ON d.run_id = i.run_id
    WHERE p.issue_id IS NULL AND f.state = 'ok' AND i.kind = 'issue' AND i.sort > d.sort
      AND i.sort = (SELECT MIN(i3.sort) FROM issues i3 JOIN files f3 ON f3.issue_id = i3.id AND f3.state = 'ok'
                    WHERE i3.run_id = i.run_id AND i3.kind = 'issue' AND i3.sort > d.sort)
    ORDER BY d.at DESC LIMIT 20";

fn names(c: &Connection, sql: &str) -> rusqlite::Result<Vec<(i64, String)>> {
    c.prepare_cached(sql)?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect()
}

fn home_rows(c: &Connection, user: i64) -> rusqlite::Result<Vec<Row>> {
    let mut rows = Vec::new();
    let mut issues =
        |key: &str, title: &str, link: Option<&str>, tail: &str| -> rusqlite::Result<()> {
            rows.push(Row {
                key: key.into(),
                title: title.into(),
                issues: cards(c, user, tail, &[])?,
                series: Vec::new(),
                link: link.map(Into::into),
            });
            Ok(())
        };
    issues(
        "continue",
        "Continue reading",
        None,
        "WHERE p.finished = 0 AND p.hidden = 0 AND f.state = 'ok' ORDER BY p.updated_at DESC LIMIT 20",
    )?;
    issues("next", "Next up", None, NEXT_UP)?;
    issues(
        "added",
        "Recently added",
        Some("/library?sort=added"),
        "WHERE f.state = 'ok' ORDER BY f.added_at DESC, s.name, i.sort LIMIT 30",
    )?;
    issues(
        "followed",
        "New in series you follow",
        Some("/calendar"),
        "JOIN follows fo ON fo.run_id = r.id WHERE f.state = 'ok' AND p.issue_id IS NULL
         ORDER BY COALESCE(i.store_date, i.cover_date) DESC, i.sort DESC LIMIT 20",
    )?;
    issues(
        "books",
        "Collected editions",
        None,
        "WHERE i.kind = 'collected' AND f.state = 'ok' ORDER BY f.added_at DESC LIMIT 30",
    )?;
    let publishers = c
        .prepare_cached(
            "SELECT s.publisher FROM series s JOIN runs r ON r.series_id = s.id JOIN issues i ON i.run_id = r.id
             JOIN files f ON f.issue_id = i.id AND f.state = 'ok' WHERE s.publisher IS NOT NULL
             GROUP BY s.publisher ORDER BY COUNT(*) DESC LIMIT 5",
        )?
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for publisher in publishers {
        rows.push(Row {
            key: format!("publisher-{publisher}"),
            title: publisher.clone(),
            issues: Vec::new(),
            series: series_cards(
                c,
                user,
                "WHERE s.publisher = ?2 AND o.owned > 0 ORDER BY o.newest DESC, s.key LIMIT 30",
                &[&publisher],
            )?,
            link: Some(format!("/library?publisher={}", encode(&publisher))),
        });
    }
    for (kind, many, least) in [("genre", 4, 2), ("character", 4, 3)] {
        let top = names(
            c,
            &format!(
                "SELECT t.id, t.name FROM tags t JOIN issue_tags it ON it.tag_id = t.id
                 JOIN issues i ON i.id = it.issue_id JOIN runs r ON r.id = i.run_id
                 JOIN files f ON f.issue_id = i.id AND f.state = 'ok'
                 WHERE t.kind = '{kind}' GROUP BY t.id HAVING COUNT(DISTINCT r.series_id) >= {least}
                 ORDER BY COUNT(DISTINCT r.series_id) DESC, COUNT(*) DESC LIMIT {many}"
            ),
        )?;
        for (id, name) in top {
            rows.push(Row {
                key: format!("{kind}-{id}"),
                title: name,
                issues: Vec::new(),
                series: series_cards(
                    c,
                    user,
                    "WHERE o.owned > 0 AND s.id IN (SELECT r.series_id FROM issue_tags it
                        JOIN issues i ON i.id = it.issue_id JOIN runs r ON r.id = i.run_id WHERE it.tag_id = ?2)
                     ORDER BY o.newest DESC, s.key LIMIT 30",
                    &[&id],
                )?,
                link: Some(format!("/library?tag={id}")),
            });
        }
    }
    rows.push(Row {
        key: "all".into(),
        title: "All series".into(),
        issues: Vec::new(),
        series: series_cards(c, user, "WHERE o.owned > 0 ORDER BY s.key LIMIT 30", &[])?,
        link: Some("/library".into()),
    });
    rows.retain(|r| !r.issues.is_empty() || !r.series.is_empty());
    Ok(rows)
}

fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[get("/home")]
async fn get_home(req: HttpRequest, lib: web::Data<Library>) -> Result<HttpResponse> {
    let user = users::current(&req)?.id;
    let (rows, hero, libraries) = lib
        .db
        .read(move |c| {
            let rows = home_rows(c, user)?;
            // What one is reading, then what comes next, then what is new
            let mut hero: Vec<Value> = Vec::new();
            let mut seen = std::collections::HashSet::new();
            for row in rows.iter().take(4) {
                for issue in &row.issues {
                    if hero.len() < 5 && seen.insert(issue.series_id) {
                        let (text, publisher): (Option<String>, Option<String>) = c.query_row(
                            "SELECT COALESCE(i.description, r.description, s.description), s.publisher FROM issues i
                             JOIN runs r ON r.id = i.run_id JOIN series s ON s.id = r.series_id WHERE i.id = ?1",
                            [issue.id],
                            |r| Ok((r.get(0)?, r.get(1)?)),
                        )?;
                        hero.push(json!({ "issue": issue, "description": text, "publisher": publisher, "row": row.key }));
                    }
                }
            }
            let n: i64 = c.query_row("SELECT COUNT(*) FROM libraries", [], |r| r.get(0))?;
            Ok((rows, hero, n))
        })
        .await?;
    Ok(HttpResponse::Ok().json(json!({ "hero": hero, "rows": rows, "libraries": libraries })))
}

#[derive(Deserialize)]
struct LibraryQuery {
    sort: Option<String>,
    publisher: Option<String>,
    tag: Option<i64>,
    person: Option<i64>,
    /// all, unread, reading, missing or followed
    show: Option<String>,
    q: Option<String>,
    #[serde(default)]
    offset: i64,
}

const PAGE: i64 = 60;

/// Series, filtered and sorted, sixty at a time.
#[get("/library")]
async fn get_library(
    req: HttpRequest,
    lib: web::Data<Library>,
    query: web::Query<LibraryQuery>,
) -> Result<HttpResponse> {
    let user = users::current(&req)?.id;
    let q = query.into_inner();
    let out = lib
        .db
        .read(move |c| {
            let mut tail = String::from("WHERE 1");
            let mut args: Vec<Box<dyn ToSql>> = Vec::new();
            let mut add = |tail: &mut String, sql: &str, value: Box<dyn ToSql>| {
                args.push(value);
                tail.push_str(&sql.replace('#', &format!("?{}", args.len() + 1)));
            };
            let within = |what: &str| {
                format!(" AND s.id IN (SELECT r.series_id FROM {what} x JOIN issues i ON i.id = x.issue_id JOIN runs r ON r.id = i.run_id WHERE ")
            };
            if let Some(p) = q.publisher.filter(|p| !p.is_empty()) {
                add(&mut tail, " AND s.publisher = #", Box::new(p));
            }
            if let Some(t) = q.tag {
                add(&mut tail, &format!("{}x.tag_id = #)", within("issue_tags")), Box::new(t));
            }
            if let Some(p) = q.person {
                add(&mut tail, &format!("{}x.person_id = #)", within("credits")), Box::new(p));
            }
            if let Some(text) = q.q.map(|t| key(&t)).filter(|t| !t.is_empty()) {
                add(&mut tail, " AND instr(s.key, #) > 0", Box::new(text));
            }
            tail.push_str(match q.show.as_deref() {
                Some("unread") => " AND o.unread > 0",
                Some("reading") => " AND o.owned > 0 AND EXISTS (SELECT 1 FROM progress p JOIN issues i ON i.id = p.issue_id JOIN runs r ON r.id = i.run_id WHERE p.user_id = ?1 AND r.series_id = s.id) AND o.unread > 0",
                Some("missing") => " AND o.total > o.owned",
                Some("followed") => " AND EXISTS (SELECT 1 FROM follows fo JOIN runs r ON r.id = fo.run_id WHERE r.series_id = s.id)",
                _ => "",
            });
            tail.push_str(match q.sort.as_deref() {
                Some("added") => " ORDER BY (SELECT MAX(f.added_at) FROM files f JOIN issues i ON i.id = f.issue_id JOIN runs r ON r.id = i.run_id WHERE r.series_id = s.id) DESC, s.key",
                Some("year") => " ORDER BY (SELECT MAX(year) FROM runs WHERE series_id = s.id) DESC, s.key",
                Some("size") => " ORDER BY o.owned DESC, s.key",
                _ => " ORDER BY s.key",
            });
            tail.push_str(&format!(" LIMIT {} OFFSET {}", PAGE + 1, q.offset.max(0)));
            let refs: Vec<&dyn ToSql> = args.iter().map(|a| a.as_ref()).collect();
            let mut series = series_cards(c, user, &tail, &refs)?;
            let more = series.len() as i64 > PAGE;
            series.truncate(PAGE as usize);
            let label: Option<String> = match (q.tag, q.person) {
                (Some(t), _) => c.query_row("SELECT name FROM tags WHERE id = ?1", [t], |r| r.get(0)).optional()?,
                (_, Some(p)) => c.query_row("SELECT name FROM people WHERE id = ?1", [p], |r| r.get(0)).optional()?,
                _ => None,
            };
            let publishers: Vec<String> = c
                .prepare("SELECT DISTINCT publisher FROM series WHERE publisher IS NOT NULL ORDER BY publisher")?
                .query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            Ok(json!({ "series": series, "more": more, "label": label, "publishers": publishers }))
        })
        .await?;
    Ok(HttpResponse::Ok().json(out))
}

#[get("/series/{id}")]
async fn get_series(
    req: HttpRequest,
    lib: web::Data<Library>,
    id: web::Path<i64>,
) -> Result<HttpResponse> {
    let user = users::current(&req)?.id;
    let id = id.into_inner();
    let found = lib
        .db
        .read(move |c| {
            let Some(card) = series_cards(c, user, "WHERE s.id = ?2", &[&id])?.pop() else {
                return Ok(None);
            };
            let (description, rtl): (Option<String>, bool) = c.query_row(
                "SELECT description, right_to_left FROM series WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            let issues = cards(c, user, "WHERE r.series_id = ?2 ORDER BY i.kind = 'annual', i.kind = 'special', i.sort, i.number", &[&id])?;
            let runs: Vec<Value> = c
                .prepare(
                    "SELECT r.id, r.name, r.year, r.publisher, r.description, r.source_id, r.issue_count, r.ended, r.books,
                            f.run_id IS NOT NULL, COALESCE(f.backlog, 0)
                     FROM runs r LEFT JOIN follows f ON f.run_id = r.id WHERE r.series_id = ?1
                     ORDER BY r.books, r.year IS NULL, r.year DESC, r.id",
                )?
                .query_map([id], |r| {
                    let run: i64 = r.get(0)?;
                    Ok(json!({
                        "id": run,
                        "name": r.get::<_, String>(1)?,
                        "year": r.get::<_, Option<i32>>(2)?,
                        "publisher": r.get::<_, Option<String>>(3)?,
                        "description": r.get::<_, Option<String>>(4)?,
                        "source": r.get::<_, Option<String>>(5)?,
                        "issue_count": r.get::<_, Option<i64>>(6)?,
                        "ended": r.get::<_, bool>(7)?,
                        "books": r.get::<_, bool>(8)?,
                        "followed": r.get::<_, bool>(9)?,
                        "backlog": r.get::<_, bool>(10)?,
                        "issues": issues.iter().filter(|i| i.run_id == run).collect::<Vec<_>>(),
                    }))
                })?
                .collect::<rusqlite::Result<_>>()?;
            let tags: Vec<Value> = c
                .prepare(
                    "SELECT t.id, t.kind, t.name FROM tags t JOIN issue_tags it ON it.tag_id = t.id
                     JOIN issues i ON i.id = it.issue_id JOIN runs r ON r.id = i.run_id WHERE r.series_id = ?1
                     GROUP BY t.id ORDER BY COUNT(*) DESC LIMIT 24",
                )?
                .query_map([id], |r| {
                    Ok(json!({ "id": r.get::<_, i64>(0)?, "kind": r.get::<_, String>(1)?, "name": r.get::<_, String>(2)? }))
                })?
                .collect::<rusqlite::Result<_>>()?;
            let people = people(c, "r.series_id = ?1", id, 12)?;
            Ok(Some(json!({
                "series": card, "description": description, "right_to_left": rtl,
                "runs": runs, "tags": tags, "people": people,
            })))
        })
        .await?
        .ok_or_else(|| Error::NotFound("No such series".into()))?;
    Ok(HttpResponse::Ok().json(found))
}

fn people(c: &Connection, which: &str, id: i64, limit: usize) -> rusqlite::Result<Vec<Value>> {
    c.prepare(&format!(
        "SELECT pe.id, pe.name, GROUP_CONCAT(DISTINCT cr.role) FROM credits cr JOIN people pe ON pe.id = cr.person_id
         JOIN issues i ON i.id = cr.issue_id JOIN runs r ON r.id = i.run_id WHERE {which}
         GROUP BY pe.id ORDER BY MAX(cr.role = 'Writer') DESC, COUNT(*) DESC LIMIT {limit}"
    ))?
    .query_map([id], |r| {
        Ok(json!({ "id": r.get::<_, i64>(0)?, "name": r.get::<_, String>(1)?, "roles": r.get::<_, String>(2)?.replace(',', ", ") }))
    })?
    .collect()
}

/// An issue with its file, credits and neighbours: what its page and the
/// reader need.
#[get("/issues/{id}")]
async fn get_issue(
    req: HttpRequest,
    lib: web::Data<Library>,
    id: web::Path<i64>,
) -> Result<HttpResponse> {
    let user = users::current(&req)?;
    let id = id.into_inner();
    let found = lib
        .db
        .read(move |c| {
            let Some(card) = cards(c, user.id, "WHERE i.id = ?2", &[&id])?.pop() else {
                return Ok(None);
            };
            let (description, rtl, publisher, edited, matched): (Option<String>, bool, Option<String>, bool, bool) = c.query_row(
                "SELECT i.description, s.right_to_left, COALESCE(r.publisher, s.publisher), i.edited <> '', r.source_id IS NOT NULL FROM issues i
                 JOIN runs r ON r.id = i.run_id JOIN series s ON s.id = r.series_id WHERE i.id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )?;
            let manage = user.may(users::Permission::LibraryManage);
            let files: Vec<Value> = c
                .prepare(
                    "SELECT id, path, size, format, pages, state, error, modified FROM files WHERE issue_id = ?1
                     ORDER BY state = 'ok' DESC, pages DESC, id",
                )?
                .query_map([id], |r| {
                    let path: String = r.get(1)?;
                    // Where files are is for those who look after them
                    let shown = if manage { path } else {
                        path.rsplit(['/', '\\']).next().unwrap_or_default().to_string()
                    };
                    Ok(json!({
                        "id": r.get::<_, i64>(0)?, "path": shown, "size": r.get::<_, i64>(2)?,
                        "format": r.get::<_, String>(3)?, "pages": r.get::<_, i64>(4)?,
                        "state": r.get::<_, String>(5)?, "error": r.get::<_, Option<String>>(6)?,
                        "version": r.get::<_, i64>(7)?,
                    }))
                })?
                .collect::<rusqlite::Result<_>>()?;
            let tags: Vec<Value> = c
                .prepare("SELECT t.id, t.kind, t.name FROM tags t JOIN issue_tags it ON it.tag_id = t.id WHERE it.issue_id = ?1 ORDER BY t.name")?
                .query_map([id], |r| {
                    Ok(json!({ "id": r.get::<_, i64>(0)?, "kind": r.get::<_, String>(1)?, "name": r.get::<_, String>(2)? }))
                })?
                .collect::<rusqlite::Result<_>>()?;
            let order = |cmp: &str, dir: &str| {
                format!("WHERE i.run_id = ?2 AND i.kind = ?3 AND f.state = 'ok' AND i.sort {cmp} ?4 ORDER BY i.sort {dir} LIMIT 1")
            };
            let sort: f64 = c.query_row("SELECT sort FROM issues WHERE id = ?1", [id], |r| r.get(0))?;
            let next = cards(c, user.id, &order(">", "ASC"), &[&card.run_id, &card.kind, &sort])?.pop();
            let previous = cards(c, user.id, &order("<", "DESC"), &[&card.run_id, &card.kind, &sort])?.pop();
            let people = people(c, "i.id = ?1", id, 40)?;
            Ok(Some(json!({
                "issue": card, "description": description, "right_to_left": rtl, "publisher": publisher,
                "edited": edited, "matched": matched, "files": files, "tags": tags, "people": people, "next": next, "previous": previous,
            })))
        })
        .await?
        .ok_or_else(|| Error::NotFound("No such issue".into()))?;
    Ok(HttpResponse::Ok().json(found))
}

#[derive(Deserialize)]
struct SearchQuery {
    q: String,
}

#[get("/search")]
async fn get_search(
    req: HttpRequest,
    lib: web::Data<Library>,
    query: web::Query<SearchQuery>,
) -> Result<HttpResponse> {
    let user = users::current(&req)?.id;
    let text = query
        .into_inner()
        .q
        .trim()
        .chars()
        .take(100)
        .collect::<String>();
    let wanted = key(&text);
    if wanted.is_empty() {
        return Ok(HttpResponse::Ok()
            .json(json!({ "series": [], "issues": [], "people": [], "tags": [] })));
    }
    let out = lib
        .db
        .read(move |c| {
            let like = format!("%{}%", text.replace(['%', '_'], ""));
            let series = series_cards(
                c,
                user,
                "WHERE instr(s.key, ?2) > 0 ORDER BY s.key <> ?2, instr(s.key, ?2), o.owned DESC LIMIT 24",
                &[&wanted],
            )?;
            // "Batman 50" finds the issue as well
            let mut issues = Vec::new();
            if let Some((name, number)) = text.rsplit_once([' ', '#'])
                && number.chars().any(|c| c.is_ascii_digit())
            {
                let (name, number) = (key(name), crate::comics::filename::tidy_number(number));
                issues = cards(
                    c,
                    user,
                    "WHERE i.number = ?3 AND instr(s.key, ?2) > 0 ORDER BY s.key <> ?2, r.year DESC LIMIT 12",
                    &[&name, &number],
                )?;
            }
            issues.extend(cards(
                c,
                user,
                "WHERE i.title LIKE ?2 AND f.state = 'ok' ORDER BY s.key, i.sort LIMIT 24",
                &[&like],
            )?);
            let list = |sql: &str| -> rusqlite::Result<Vec<Value>> {
                c.prepare(sql)?
                    .query_map([&like], |r| {
                        Ok(json!({ "id": r.get::<_, i64>(0)?, "name": r.get::<_, String>(1)?, "count": r.get::<_, i64>(2)? }))
                    })?
                    .collect()
            };
            let people = list("SELECT p.id, p.name, COUNT(DISTINCT c.issue_id) FROM people p JOIN credits c ON c.person_id = p.id WHERE p.name LIKE ?1 GROUP BY p.id ORDER BY 3 DESC LIMIT 12")?;
            let tags = list("SELECT t.id, t.name, COUNT(*) FROM tags t JOIN issue_tags i ON i.tag_id = t.id WHERE t.name LIKE ?1 GROUP BY t.id ORDER BY 3 DESC LIMIT 12")?;
            Ok(json!({ "series": series, "issues": issues, "people": people, "tags": tags }))
        })
        .await?;
    Ok(HttpResponse::Ok().json(out))
}

#[derive(Deserialize)]
struct CalendarQuery {
    /// YYYY-MM-DD
    from: String,
    to: String,
}

/// Issues of followed runs by the day they come out.
#[get("/calendar")]
async fn get_calendar(
    req: HttpRequest,
    lib: web::Data<Library>,
    query: web::Query<CalendarQuery>,
) -> Result<HttpResponse> {
    let user = users::current(&req)?.id;
    let q = query.into_inner();
    let issues = lib
        .db
        .read(move |c| {
            cards(
                c,
                user,
                "JOIN follows fo ON fo.run_id = r.id WHERE length(COALESCE(i.store_date, i.cover_date)) = 10
                   AND COALESCE(i.store_date, i.cover_date) BETWEEN ?2 AND ?3
                 ORDER BY COALESCE(i.store_date, i.cover_date), s.key, i.sort LIMIT 500",
                &[&q.from, &q.to],
            )
        })
        .await?;
    Ok(HttpResponse::Ok().json(issues))
}

/* Progress ───────────────────────────────────────────────────────────── */

#[derive(Deserialize)]
struct ProgressUpdate {
    page: i64,
    #[serde(default = "whole_page")]
    panel: i64,
    #[serde(default)]
    finished: bool,
}

fn whole_page() -> i64 {
    -1
}

fn issue_exists(c: &Connection, id: i64) -> rusqlite::Result<bool> {
    c.query_row(
        "SELECT EXISTS (SELECT 1 FROM issues WHERE id = ?1)",
        [id],
        |r| r.get(0),
    )
}

/// Save where someone is in an issue.
#[put("/issues/{id}/progress")]
async fn save_progress(
    req: HttpRequest,
    lib: web::Data<Library>,
    id: web::Path<i64>,
    body: web::Json<ProgressUpdate>,
) -> Result<HttpResponse> {
    let user = users::current(&req)?.id;
    let (id, b) = (id.into_inner(), body.into_inner());
    let saved = lib
        .db
        .write(move |c| {
            if !issue_exists(c, id)? {
                return Ok(false);
            }
            let pages: i64 = c.query_row(
                "SELECT COALESCE(MAX(pages), 0) FROM files WHERE issue_id = ?1 AND state = 'ok'",
                [id],
                |r| r.get(0),
            )?;
            c.execute(
                "INSERT INTO progress (user_id, issue_id, page, panel, pages, finished, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                 ON CONFLICT (user_id, issue_id) DO UPDATE SET page = excluded.page, panel = excluded.panel,
                    pages = excluded.pages, finished = excluded.finished, hidden = 0, updated_at = excluded.updated_at",
                params![user, id, b.page.clamp(0, (pages - 1).max(0)), b.panel.clamp(-1, 500), pages, b.finished, now()],
            )?;
            Ok(true)
        })
        .await?;
    if !saved {
        return Err(Error::NotFound("No such issue".into()));
    }
    Ok(HttpResponse::Ok().json(json!({ "success": true })))
}

#[derive(Deserialize)]
struct Mark {
    /// One of: read, unread, hide (from "Continue reading")
    mark: String,
    /// Issues to mark; or every owned one of a run.
    #[serde(default)]
    issues: Vec<i64>,
    run: Option<i64>,
}

/// Mark issues read or unread, or take one off "Continue reading".
#[post("/progress/mark")]
async fn mark(
    req: HttpRequest,
    lib: web::Data<Library>,
    body: web::Json<Mark>,
) -> Result<HttpResponse> {
    let user = users::current(&req)?.id;
    let b = body.into_inner();
    if !matches!(b.mark.as_str(), "read" | "unread" | "hide") {
        return Err(Error::BadRequest("Mark as read, unread or hide".into()));
    }
    let n = lib
        .db
        .write(move |c| {
            let tx = c.transaction()?;
            let mut ids = b.issues;
            if let Some(run) = b.run {
                ids.extend(
                    tx.prepare("SELECT DISTINCT i.id FROM issues i JOIN files f ON f.issue_id = i.id WHERE i.run_id = ?1")?
                        .query_map([run], |r| r.get::<_, i64>(0))?
                        .collect::<rusqlite::Result<Vec<_>>>()?,
                );
            }
            let mut n = 0;
            for id in ids {
                n += match b.mark.as_str() {
                    "read" => tx.execute(
                        "INSERT INTO progress (user_id, issue_id, pages, finished, updated_at)
                         SELECT ?1, id, 0, 1, ?3 FROM issues WHERE id = ?2
                         ON CONFLICT (user_id, issue_id) DO UPDATE SET finished = 1, page = 0, panel = -1, updated_at = excluded.updated_at",
                        params![user, id, now()],
                    )?,
                    "unread" => tx.execute("DELETE FROM progress WHERE user_id = ?1 AND issue_id = ?2", [user, id])?,
                    _ => tx.execute("UPDATE progress SET hidden = 1 WHERE user_id = ?1 AND issue_id = ?2", [user, id])?,
                };
            }
            tx.commit()?;
            Ok(n)
        })
        .await?;
    Ok(HttpResponse::Ok().json(json!({ "changed": n })))
}

/* Images ─────────────────────────────────────────────────────────────── */

#[derive(Deserialize)]
pub struct Size {
    pub w: Option<u32>,
}

/// Addresses carry a version, so a browser may keep what it got for good.
pub fn send(image: Image) -> HttpResponse {
    HttpResponse::Ok()
        .content_type(image.mime)
        .insert_header(("Cache-Control", "private, max-age=31536000, immutable"))
        .insert_header(("X-Content-Type-Options", "nosniff"))
        .body(image.data)
}

#[get("/issues/{id}/cover")]
async fn get_cover(
    req: HttpRequest,
    lib: web::Data<Library>,
    id: web::Path<i64>,
    size: web::Query<Size>,
) -> Result<HttpResponse> {
    users::current(&req)?;
    Ok(send(
        lib.pages
            .cover(id.into_inner(), size.w.unwrap_or(480))
            .await?,
    ))
}

#[get("/files/{id}/pages/{page}")]
async fn get_page(
    req: HttpRequest,
    lib: web::Data<Library>,
    path: web::Path<(i64, usize)>,
    size: web::Query<Size>,
) -> Result<HttpResponse> {
    users::current(&req)?;
    let (id, page) = path.into_inner();
    let file = lib.pages.file(id).await?;
    Ok(send(lib.pages.page(&file, page, size.w).await?))
}

pub fn configure(cfg: &mut web::ServiceConfig) {
    cfg.service(get_home)
        .service(get_library)
        .service(get_series)
        .service(get_cover)
        .service(save_progress)
        .service(get_issue)
        .service(get_search)
        .service(get_calendar)
        .service(mark)
        .service(get_page);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::comics::archive::tests::{Temp, write_cbz};
    use crate::library::tests::library;

    #[actix_web::test]
    async fn home_follows_what_each_person_reads() {
        let t = Temp::new();
        let (lib, id) = library(&t).await;
        for n in 1..=3 {
            write_cbz(&t.0.join(format!("comics/Saga 00{n} (2012).cbz")), 3, None);
        }
        write_cbz(&t.0.join("comics/Saga Vol. 1 (2012).cbz"), 5, None);
        lib.scan(id).await.unwrap();
        let out = lib
            .db
            .write(|c| {
                c.execute_batch(
                    "INSERT INTO users (id, name, password_hash, created_at) VALUES (1, 'a', '', 0), (2, 'b', '', 0);
                     INSERT INTO progress (user_id, issue_id, page, finished, updated_at)
                       SELECT 1, id, 0, 1, 10 FROM issues WHERE number = '1' AND kind = 'issue';
                     INSERT INTO progress (user_id, issue_id, page, finished, updated_at)
                       SELECT 2, id, 1, 0, 10 FROM issues WHERE number = '3';",
                )?;
                let rows = |user| {
                    home_rows(c, user).map(|rows| {
                        rows.into_iter()
                            .map(|r| (r.key, r.issues.iter().map(|i| format!("{} {}", i.kind, i.number)).collect::<Vec<_>>()))
                            .collect::<std::collections::HashMap<_, _>>()
                    })
                };
                Ok((rows(1)?, rows(2)?, series_cards(c, 1, "", &[])?))
            })
            .await
            .unwrap();
        assert_eq!(out.0["next"], ["issue 2"], "a finished 1, so 2 is next");
        assert!(!out.0.contains_key("continue"));
        assert_eq!(out.1["continue"], ["issue 3"]);
        assert!(!out.1.contains_key("next"));
        assert_eq!(out.0["books"], ["collected 1"]);
        let s = &out.2[0];
        assert_eq!((s.owned, s.total, s.unread, s.runs), (4, 4, 3, 1));
    }
}
