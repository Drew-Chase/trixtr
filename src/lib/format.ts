import type {Issue, Run, Series} from "./types";

/** "#4", "Annual #2", "Vol. 1" */
export function label(i: Pick<Issue, "kind" | "number">): string
{
    const number = /^[\d½.-]/.test(i.number) ? `#${i.number}` : i.number;
    switch (i.kind)
    {
        case "annual": return `Annual ${number}`;
        case "special": return `Special ${number}`;
        case "collected": return /^\d{1,3}$/.test(i.number) ? `Vol. ${i.number}` : i.number;
        default: return number;
    }
}

export const fullName = (i: Issue) => `${i.series}${i.run_year && i.kind !== "collected" ? ` (${i.run_year})` : ""} ${label(i)}`;
/** "Night Ferry (2021)", or with the year of its first comic when it isn't known when the run began. */
export function runName(r: Run): string
{
    if (r.year) return `${r.name} (${r.year})`;
    const first = r.issues.map(i => i.cover_date ?? i.store_date).filter(d => d !== null).sort()[0];
    return first ? `${r.name}, ${first.slice(0, 4)}` : r.name;
}

export function years(s: Series): string | null
{
    if (!s.first_year) return null;
    return s.last_year && s.last_year !== s.first_year ? `${s.first_year} to ${s.last_year}` : String(s.first_year);
}

export const count = (n: number, one: string, many = `${one}s`) => `${n.toLocaleString()} ${n === 1 ? one : many}`;

export function size(bytes: number): string
{
    if (bytes < 1e6) return `${Math.ceil(bytes / 1e3)} KB`;
    if (bytes < 1e9) return `${Math.round(bytes / 1e6)} MB`;
    return `${(bytes / 1e9).toFixed(1)} GB`;
}

export const speed = (bytes: number) => bytes >= 1e6 ? `${(bytes / 1e6).toFixed(1)} MB/s` : `${Math.round(bytes / 1e3)} KB/s`;

export function duration(seconds: number): string
{
    if (seconds < 60) return "less than a minute";
    if (seconds < 3600) return `${Math.round(seconds / 60)} min`;
    return `${Math.floor(seconds / 3600)} h ${Math.round(seconds % 3600 / 60)} min`;
}

/** What a download is doing, as the queue and the bars below comics say it. */
export const DOING: Record<string, string> = {queued: "Waiting", paused: "Paused", checking: "Checking", downloading: "Downloading", verifying: "Checking files", repairing: "Repairing", unpacking: "Unpacking", moving: "Finishing", filing: "Filing", review: "Needs your OK"};

const relative = new Intl.RelativeTimeFormat(undefined, {numeric: "auto"});
/** "5 minutes ago", from Unix seconds */
export function ago(at: number): string
{
    const s = at - Date.now() / 1000;
    for (const [unit, secs] of [["day", 86400], ["hour", 3600], ["minute", 60]] as const)
        if (Math.abs(s) >= secs) return relative.format(Math.round(s / secs), unit);
    return s > 0 ? "in a moment" : "just now";
}

/** "20 June 2018", "June 2018" or "2018", from as much of a date as is known */
export function date(text: string | null): string | null
{
    if (!text) return null;
    if (text.length === 4) return text;
    const d = new Date(`${text.slice(0, 10)}T12:00:00`);
    return isNaN(d.getTime()) ? text : d.toLocaleDateString(undefined, {day: "numeric", month: "long", year: "numeric"});
}

/** Whether an issue has come out, as far as is known. */
export function isOut(i: Issue, run: Pick<Run, "ended">): boolean
{
    const out = i.store_date ?? i.cover_date;
    return out ? out <= today().slice(0, out.length) : run.ended;
}

/** The Monday of a day's week, both as "2026-01-05" */
export function monday(day: string): string
{
    const d = new Date(`${day}T12:00:00`);
    d.setDate(d.getDate() - (d.getDay() + 6) % 7);
    return iso(d);
}

/** What a card says under the name. */
export function status(i: Issue): string
{
    if (i.wanted === "downloading") return "Downloading";
    if (i.problem) return "Can't be read";
    if (!i.owned)
    {
        const out = i.store_date ?? i.cover_date;
        if (out && out.length === 10 && out > today()) return `Out ${date(out)}`;
        return i.wanted === "wanted" ? "Searching" : "Missing";
    }
    if (i.started && !i.finished) return `Page ${i.page + 1} of ${i.pages}`;
    return count(i.pages, "page");
}

export function today(offset = 0): string
{
    const d = new Date();
    d.setDate(d.getDate() + offset);
    return iso(d);
}

function iso(d: Date): string
{
    return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}

export const fileName = (path: string) => path.split(/[\\/]/).pop() ?? path;
