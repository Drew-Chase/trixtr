// What the server sends. Each matches a struct or json! in src-actix.

export interface User { id: number; name: string; admin: boolean; library: boolean; downloads: boolean; last_seen: number | null; prefs: Partial<ReaderPrefs>; }
export interface AuthState { needs_setup: boolean; user: User | null; version: string; }

export type Fit = "page" | "width" | "spread";
export interface ReaderPrefs { guided: boolean; whole_before: boolean; whole_last: boolean; fit: Fit; }

export type Kind = "issue" | "annual" | "special" | "collected";

/** library/catalog.rs: IssueCard */
export interface Issue {
    id: number; series_id: number; series: string; run_id: number; run_year: number | null;
    kind: Kind; number: string; title: string | null; cover_date: string | null; store_date: string | null;
    owned: boolean; problem: string | null; pages: number; page: number; panel: number;
    finished: boolean; started: boolean; new: boolean; cover: string | null;
    wanted: "wanted" | "downloading" | "ignored" | null;
}
/** library/catalog.rs: SeriesCard */
export interface Series {
    id: number; name: string; publisher: string | null; first_year: number | null; last_year: number | null;
    runs: number; owned: number; total: number; unread: number; new: boolean; followed: boolean;
    cover_issue: number | null; cover: string | null;
}
export interface Row { key: string; title: string; link: string | null; issues?: Issue[]; series?: Series[]; }
export interface Hero { issue: Issue; description: string | null; publisher: string | null; row: string; }
export interface HomeData { hero: Hero[]; rows: Row[]; libraries: number; }
export interface LibraryPage { series: Series[]; more: boolean; label: string | null; publishers: string[]; }

export interface Tag { id: number; kind: "genre" | "character" | "arc"; name: string; }
export interface Person { id: number; name: string; roles: string; }
export interface Run {
    id: number; name: string; year: number | null; publisher: string | null; description: string | null;
    source: string | null; issue_count: number | null; ended: boolean; books: boolean;
    followed: boolean; backlog: boolean; issues: Issue[];
}
export interface SeriesDetail { series: Series; description: string | null; right_to_left: boolean; runs: Run[]; tags: Tag[]; people: Person[]; }
export interface ComicFile { id: number; path: string; size: number; format: string; pages: number; state: string; error: string | null; version: number; }
export interface IssueDetail {
    issue: Issue; description: string | null; right_to_left: boolean; publisher: string | null;
    /** Someone wrote details by hand */ edited: boolean; /** Its run is matched, so there are details to go back to */ matched: boolean;
    files: ComicFile[]; tags: Tag[]; people: Person[]; next: Issue | null; previous: Issue | null;
}
export interface Named { id: number; name: string; count: number; }
export interface SearchData { series: Series[]; issues: Issue[]; people: Named[]; tags: Named[]; }

/** x, y, width and height as fractions of the page */
export type Box = [number, number, number, number];
export interface PagePanels { source: "model" | "gutters" | "manual"; width: number; height: number; confident: boolean; boxes: Box[]; /** For each panel, the captions sticking out of it. */ outside: Box[][]; }

export interface FoundRun { source_id: string; name: string; year: number | null; publisher: string | null; issue_count: number | null; cover_url: string | null; description: string | null; }
export interface RunHit { run: FoundRun; here: { run: number; series: number } | null; }
/** metadata/endpoints.rs: what a search found, and whether Metron can be asked as well */
export interface FoundRuns { runs: RunHit[]; metron: boolean; }
/** metadata/discover.rs */
export interface DiscoverItem extends RunHit { issue: { number: string; title: string | null; store_date: string; cover_url: string | null }; }
export interface DiscoverData { state: "off" | "making" | "ready"; rows: { key: string; title: string; items: DiscoverItem[] }[]; }

export interface QueueJob {
    id: string; name: string; status: string; size: number; downloaded: number; progress: number; eta: number | null;
    speed: number; missing_articles: number; waiting: string | null;
}
/** acquire/mod.rs: how far a comic on its way is */
export interface Download { job: string; issue: number | null; status: string; progress: number; eta: number | null; }
/** acquire/mod.rs: how getting each missing issue of a run goes, and what is in the way of all of them */
export type GettingState = "queued" | "searching" | "asking" | "notfound" | "downloading" | "ignored";
export interface Getting { issues: Record<string, GettingState>; problem: string | null; }
export interface HistoryItem { id: string; name: string; status: "completed" | "failed"; size: number; completed_at: number | null; fail_message: string | null; can_retry: boolean; }
export interface Release { id: string; indexer: string; also_on: string[]; title: string; size: number; published: number | null; grabs: number | null; info_url: string | null; }
export interface Judged { release: Release; judged: { score: number; reasons: string[]; rejected: string | null }; }
export interface Candidate { issue: Issue; releases: { id: number; title: string; indexer: string; size: number; posted: number | null; score: number; reasons: string }[]; }
export interface WaitingImport { job: string; issue_id: number | null; title: string; note: string | null; storage: string | null; at: number; guess: { series: string; number: string | null; kind: Kind; year: number | null; title: string | null }; }
export interface Review { candidates: Candidate[]; imports: WaitingImport[]; }
export interface Wanted { issue: Issue; searches: number; searched_at: number | null; note: string | null; waiting: number; }

export interface LibraryFolder { id: number; name: string; path: string; reachable: boolean; scanned_at: number | null; files: number; ok: number; problems: number; missing: number; size: number; }
export interface ScanState { running: boolean; library: string | null; done: number; total: number; message: string | null; failed: boolean; }
export interface ProblemFile { id: number; path: string; state: string; error: string | null; issue_id: number | null; size: number; }
export interface Move { file: number; from: string; to: string; }
export interface MoveBatch { batch: string; at: number; moves: number; undone: number; }

export interface GeneralSettings {
    library: { scan_hours: number; download_library: number | null; cache_mb: number };
    metadata: { has_comicvine_key: boolean; metron_username: string; has_metron_password: boolean };
    reader: { prepare: boolean };
    follow: { feed_minutes: number; daily_searches: number; auto_score: number };
    updates: { check: boolean; install: boolean };
}
export type UpdateProgress = { step: "idle" | "installing" | "waiting" | "restarting" } | { step: "downloading"; received: number; total: number } | { step: "failed"; error: string };
export interface UpdateState { current: string; update: string | null; checked_at: number | null; error: string | null; progress: UpdateProgress; kind: "portable" | "setup" | "msi" | "container" | "source" | "platform" | "permission"; can_install: boolean; windows: boolean; settings: GeneralSettings["updates"]; }
export interface Release { version: string; notes: string; url: string; published_at: string | null; preview: boolean; }
export interface Changelog { current: string; releases: Release[]; }
export interface PanelStatus { installed: boolean; size: number; url: string; download: { running: boolean; done: number; error: string | null }; pages: number; found: number; confident: number; }
export interface NewsServer { id?: string; name: string; host: string; port: number; tls: boolean; username: string; password?: string; has_password?: boolean; connections: number; priority: number; enabled: boolean; [more: string]: unknown; }
export interface UsenetSettings { enabled: boolean; servers: NewsServer[]; incomplete_dir: string; complete_dir: string; watch_dir: string; min_free_gb: number; speed_limit: { value: number; unit: "mbs" | "percent" }; post: { par2_path: string; sevenzip_path: string; [more: string]: unknown }; [more: string]: unknown; }
export interface Indexer { id?: string; name: string; url: string; api_path: string; api_key?: string; has_api_key?: boolean; categories: number[]; priority: number; enabled: boolean; api_limit: number | null; grab_limit: number | null; [more: string]: unknown; }
export interface TaskView { key: string; name: string; description: string; runnable: boolean; running_since: number | null; last_finished: number | null; last_error: string | null; next_at: number | null; off: boolean; log: { at: number; level: string; message: string }[]; }
