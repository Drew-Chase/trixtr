//! The database's tables. Each entry of `MIGRATIONS` runs once, in order;
//! never change one that has been released, add another.

use rusqlite::Connection;

pub const MIGRATIONS: &[&str] = &[
    // 1: people, the library and what was read
    r#"
    CREATE TABLE settings (
        key   TEXT PRIMARY KEY,
        value TEXT NOT NULL
    ) WITHOUT ROWID;

    CREATE TABLE users (
        id            INTEGER PRIMARY KEY,
        name          TEXT NOT NULL UNIQUE COLLATE NOCASE,
        password_hash TEXT NOT NULL,
        admin         INTEGER NOT NULL DEFAULT 0,
        -- Comma-separated: library, downloads
        permissions   TEXT NOT NULL DEFAULT '',
        -- Counts up when the password changes, which ends older sessions
        session_epoch INTEGER NOT NULL DEFAULT 0,
        -- JSON: how this person likes to read
        prefs         TEXT NOT NULL DEFAULT '{}',
        created_at    INTEGER NOT NULL,
        last_seen     INTEGER
    );

    CREATE TABLE libraries (
        id         INTEGER PRIMARY KEY,
        name       TEXT NOT NULL,
        path       TEXT NOT NULL UNIQUE,
        scanned_at INTEGER,
        created_at INTEGER NOT NULL
    );

    CREATE TABLE series (
        id            INTEGER PRIMARY KEY,
        name          TEXT NOT NULL,
        -- The name without case, punctuation or a leading "The"
        key           TEXT NOT NULL,
        publisher     TEXT,
        description   TEXT,
        right_to_left INTEGER NOT NULL DEFAULT 0,
        created_at    INTEGER NOT NULL
    );
    CREATE INDEX series_key ON series (key);

    -- Names other than its own that lead to a series, after a merge
    CREATE TABLE series_aliases (
        key       TEXT PRIMARY KEY,
        series_id INTEGER NOT NULL REFERENCES series(id) ON DELETE CASCADE
    ) WITHOUT ROWID;

    CREATE TABLE runs (
        id           INTEGER PRIMARY KEY,
        series_id    INTEGER NOT NULL REFERENCES series(id) ON DELETE CASCADE,
        name         TEXT NOT NULL,
        -- The year it started; none until known
        year         INTEGER,
        publisher    TEXT,
        description  TEXT,
        -- Holds the series' collected editions instead of a run's issues
        books        INTEGER NOT NULL DEFAULT 0,
        -- "cv:796" or "metron:55"
        source_id    TEXT UNIQUE,
        issue_count  INTEGER,
        ended        INTEGER NOT NULL DEFAULT 0,
        cover_url    TEXT,
        -- Someone picked the match by hand, so matching leaves it alone
        locked       INTEGER NOT NULL DEFAULT 0,
        -- When its issue list was last read from the source
        refreshed_at INTEGER,
        -- When matching last looked for it and found nothing
        tried_at     INTEGER,
        created_at   INTEGER NOT NULL
    );
    CREATE INDEX runs_series ON runs (series_id);

    CREATE TABLE issues (
        id          INTEGER PRIMARY KEY,
        run_id      INTEGER NOT NULL REFERENCES runs(id) ON DELETE CASCADE,
        -- issue, annual, special or collected
        kind        TEXT NOT NULL DEFAULT 'issue',
        number      TEXT NOT NULL,
        sort        REAL NOT NULL,
        title       TEXT,
        -- YYYY-MM-DD
        cover_date  TEXT,
        store_date  TEXT,
        description TEXT,
        source_id   TEXT UNIQUE,
        cover_url   TEXT,
        -- When credits and characters were read
        detailed_at INTEGER,
        created_at  INTEGER NOT NULL,
        UNIQUE (run_id, kind, number)
    );
    CREATE INDEX issues_date ON issues (store_date);

    CREATE TABLE files (
        id         INTEGER PRIMARY KEY,
        library_id INTEGER NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
        issue_id   INTEGER REFERENCES issues(id) ON DELETE SET NULL,
        path       TEXT NOT NULL UNIQUE,
        size       INTEGER NOT NULL,
        modified   INTEGER NOT NULL,
        -- SHA-256 of the size and the file's ends: recognises a moved file
        hash       TEXT,
        -- cbz, cbr, pdf or other
        format     TEXT NOT NULL,
        pages      INTEGER NOT NULL DEFAULT 0,
        -- ok, broken, unsupported or missing
        state      TEXT NOT NULL,
        error      TEXT,
        -- JSON of what the name and ComicInfo.xml say
        parsed     TEXT NOT NULL DEFAULT '{}',
        -- Filed by hand, so a scan leaves its issue alone
        locked     INTEGER NOT NULL DEFAULT 0,
        added_at   INTEGER NOT NULL
    );
    CREATE INDEX files_issue ON files (issue_id);
    CREATE INDEX files_hash ON files (hash);

    CREATE TABLE people (
        id   INTEGER PRIMARY KEY,
        name TEXT NOT NULL UNIQUE COLLATE NOCASE
    );
    CREATE TABLE credits (
        issue_id  INTEGER NOT NULL REFERENCES issues(id) ON DELETE CASCADE,
        person_id INTEGER NOT NULL REFERENCES people(id) ON DELETE CASCADE,
        role      TEXT NOT NULL,
        PRIMARY KEY (issue_id, person_id, role)
    ) WITHOUT ROWID;
    CREATE INDEX credits_person ON credits (person_id);

    -- Genres, characters and story arcs
    CREATE TABLE tags (
        id   INTEGER PRIMARY KEY,
        kind TEXT NOT NULL,
        name TEXT NOT NULL COLLATE NOCASE,
        UNIQUE (kind, name)
    );
    CREATE TABLE issue_tags (
        issue_id INTEGER NOT NULL REFERENCES issues(id) ON DELETE CASCADE,
        tag_id   INTEGER NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
        PRIMARY KEY (issue_id, tag_id)
    ) WITHOUT ROWID;
    CREATE INDEX issue_tags_tag ON issue_tags (tag_id);

    CREATE TABLE panels (
        file_id    INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE,
        page       INTEGER NOT NULL,
        -- model, gutters or manual
        source     TEXT NOT NULL,
        width      INTEGER NOT NULL,
        height     INTEGER NOT NULL,
        -- Whether the panels can be trusted, or the whole page is shown
        confident  INTEGER NOT NULL,
        -- JSON list of [x, y, width, height] as fractions, in reading order
        boxes      TEXT NOT NULL,
        PRIMARY KEY (file_id, page)
    ) WITHOUT ROWID;

    CREATE TABLE progress (
        user_id    INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        issue_id   INTEGER NOT NULL REFERENCES issues(id) ON DELETE CASCADE,
        page       INTEGER NOT NULL DEFAULT 0,
        -- -1 is the whole page
        panel      INTEGER NOT NULL DEFAULT -1,
        pages      INTEGER NOT NULL DEFAULT 0,
        finished   INTEGER NOT NULL DEFAULT 0,
        -- Taken off "Continue reading"
        hidden     INTEGER NOT NULL DEFAULT 0,
        updated_at INTEGER NOT NULL,
        PRIMARY KEY (user_id, issue_id)
    ) WITHOUT ROWID;
    CREATE INDEX progress_recent ON progress (user_id, updated_at);

    CREATE TABLE follows (
        run_id   INTEGER PRIMARY KEY REFERENCES runs(id) ON DELETE CASCADE,
        -- Also look for the issues already out that are missing
        backlog  INTEGER NOT NULL DEFAULT 1,
        user_id  INTEGER REFERENCES users(id) ON DELETE SET NULL,
        added_at INTEGER NOT NULL
    );

    -- Issues to look for, and how that went
    CREATE TABLE wanted (
        issue_id    INTEGER PRIMARY KEY REFERENCES issues(id) ON DELETE CASCADE,
        -- wanted, downloading or ignored
        state       TEXT NOT NULL DEFAULT 'wanted',
        searches    INTEGER NOT NULL DEFAULT 0,
        searched_at INTEGER,
        note        TEXT,
        added_at    INTEGER NOT NULL
    );

    -- Releases found that need someone's yes, or were turned down
    CREATE TABLE candidates (
        id         INTEGER PRIMARY KEY,
        issue_id   INTEGER NOT NULL REFERENCES issues(id) ON DELETE CASCADE,
        title      TEXT NOT NULL,
        indexer_id TEXT NOT NULL,
        indexer    TEXT NOT NULL,
        -- Carries the indexer's API key; never leaves the server
        link       TEXT NOT NULL,
        size       INTEGER NOT NULL,
        posted     INTEGER,
        score      INTEGER NOT NULL,
        reasons    TEXT NOT NULL,
        -- waiting, taken or rejected
        state      TEXT NOT NULL DEFAULT 'waiting',
        created_at INTEGER NOT NULL,
        UNIQUE (issue_id, title)
    );

    -- Downloads Trixtr files in the library once they are in
    CREATE TABLE imports (
        job_id     TEXT PRIMARY KEY,
        issue_id   INTEGER REFERENCES issues(id) ON DELETE SET NULL,
        title      TEXT NOT NULL,
        -- downloading, done, review or failed
        state      TEXT NOT NULL DEFAULT 'downloading',
        storage    TEXT,
        note       TEXT,
        created_at INTEGER NOT NULL,
        updated_at INTEGER NOT NULL
    );

    CREATE TABLE file_moves (
        id        INTEGER PRIMARY KEY,
        batch     TEXT NOT NULL,
        file_id   INTEGER,
        from_path TEXT NOT NULL,
        to_path   TEXT NOT NULL,
        -- organize or import
        reason    TEXT NOT NULL,
        at        INTEGER NOT NULL,
        undone_at INTEGER
    );
    CREATE INDEX file_moves_batch ON file_moves (batch);

    -- Answers of the comic databases, kept so nothing is asked twice
    CREATE TABLE metadata_cache (
        key        TEXT PRIMARY KEY,
        body       TEXT NOT NULL,
        fetched_at INTEGER NOT NULL
    ) WITHOUT ROWID;
    "#,
    // 2: the Usenet downloader and the indexers, as in Playarr
    r#"
    CREATE TABLE usenet_jobs (
        id               TEXT PRIMARY KEY,
        name             TEXT NOT NULL,
        category         TEXT NOT NULL DEFAULT '',
        -- low, normal, high or force
        priority         TEXT NOT NULL,
        -- queued, paused, checking, downloading, verifying, repairing,
        -- unpacking, moving, completed or failed
        status           TEXT NOT NULL,
        position         INTEGER NOT NULL,
        password         TEXT,
        nzb_hash         TEXT NOT NULL,
        -- The NZB itself; emptied once a job completes.
        nzb              BLOB NOT NULL,
        source           TEXT NOT NULL DEFAULT '',
        added_at         INTEGER NOT NULL,
        started_at       INTEGER,
        completed_at     INTEGER,
        download_secs    INTEGER NOT NULL DEFAULT 0,
        total_bytes      INTEGER NOT NULL,
        downloaded_bytes INTEGER NOT NULL DEFAULT 0,
        missing_articles INTEGER NOT NULL DEFAULT 0,
        fail_message     TEXT,
        work_dir         TEXT NOT NULL,
        storage          TEXT,
        -- JSON list of post-processing steps
        post_log         TEXT NOT NULL DEFAULT '[]',
        -- JSON: server id to bytes
        servers          TEXT NOT NULL DEFAULT '{}'
    );
    CREATE INDEX usenet_jobs_hash ON usenet_jobs (nzb_hash);
    CREATE INDEX usenet_jobs_done ON usenet_jobs (completed_at DESC);

    -- Bitmaps of each file's segments: downloaded, and missing everywhere.
    CREATE TABLE usenet_files (
        job_id     TEXT NOT NULL REFERENCES usenet_jobs(id) ON DELETE CASCADE,
        idx        INTEGER NOT NULL,
        name       TEXT NOT NULL,
        done       BLOB NOT NULL,
        missing    BLOB NOT NULL,
        -- par2 recovery volumes wait until a repair needs them
        deferred   INTEGER NOT NULL DEFAULT 0,
        crc_errors INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY (job_id, idx)
    );

    CREATE TABLE usenet_server_stats (
        server_id TEXT NOT NULL,
        -- YYYY-MM-DD, UTC
        day       TEXT NOT NULL,
        bytes     INTEGER NOT NULL DEFAULT 0,
        articles  INTEGER NOT NULL DEFAULT 0,
        -- Articles the server didn't have, and connections that failed
        missing   INTEGER NOT NULL DEFAULT 0,
        errors    INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY (server_id, day)
    );

    CREATE TABLE indexer_caps (
        indexer_id TEXT PRIMARY KEY,
        -- JSON of what t=caps returned
        caps       TEXT NOT NULL,
        fetched_at INTEGER NOT NULL
    );

    CREATE TABLE indexer_usage (
        indexer_id  TEXT NOT NULL,
        -- YYYY-MM-DD, UTC
        day         TEXT NOT NULL,
        queries     INTEGER NOT NULL DEFAULT 0,
        grabs       INTEGER NOT NULL DEFAULT 0,
        failures    INTEGER NOT NULL DEFAULT 0,
        -- Total milliseconds of the answered queries, and how many there were
        response_ms INTEGER NOT NULL DEFAULT 0,
        answered    INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY (indexer_id, day)
    );

    -- Consecutive failures and the back-off they caused.
    CREATE TABLE indexer_health (
        indexer_id      TEXT PRIMARY KEY,
        failures        INTEGER NOT NULL DEFAULT 0,
        disabled_until  INTEGER,
        last_error      TEXT,
        last_failure_at INTEGER,
        last_success_at INTEGER
    );

    CREATE TABLE indexer_searches (
        id         INTEGER PRIMARY KEY,
        at         INTEGER NOT NULL,
        -- interactive, automatic or rss
        purpose    TEXT NOT NULL,
        kind       TEXT NOT NULL,
        query      TEXT NOT NULL,
        categories TEXT NOT NULL,
        results    INTEGER NOT NULL,
        elapsed_ms INTEGER NOT NULL,
        -- JSON list of how each indexer did: id, name, status, message, count, elapsed_ms
        indexers   TEXT NOT NULL
    );
    CREATE INDEX indexer_searches_at ON indexer_searches (at);
    "#,
    // 3: captions over the edge of panels, and details someone wrote
    r#"
    -- JSON like boxes: the page's captions and balloons. NULL until looked for
    ALTER TABLE panels ADD COLUMN captions TEXT;
    UPDATE panels SET captions = '[]' WHERE source = 'manual';
    -- Names of the columns written by hand, each between commas: ",title,".
    -- What the comic databases say of them is left out
    ALTER TABLE series ADD COLUMN edited TEXT NOT NULL DEFAULT '';
    ALTER TABLE runs ADD COLUMN edited TEXT NOT NULL DEFAULT '';
    ALTER TABLE issues ADD COLUMN edited TEXT NOT NULL DEFAULT '';
    "#,
];

/// Apply every migration newer than the database's `user_version`, each in its
/// own transaction. Returns how many were applied.
pub fn run(conn: &mut Connection) -> rusqlite::Result<usize> {
    let current: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    let current = usize::try_from(current).unwrap_or(0);
    let mut applied = 0;
    for (index, sql) in MIGRATIONS.iter().enumerate().skip(current) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        // PRAGMA takes no bound parameters; the value is our own index.
        tx.execute_batch(&format!("PRAGMA user_version = {}", index + 1))?;
        tx.commit()?;
        applied += 1;
    }
    Ok(applied)
}
