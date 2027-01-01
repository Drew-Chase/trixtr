import {useState, type ReactNode} from "react";
import {Link} from "react-router-dom";
import {toast} from "@heroui/react";
import {api, ISSUES, issueCover, seriesCover, useAction, useAuth} from "../lib/api";
import {count, fullName, label, status} from "../lib/format";
import type {GettingState, Issue, Series} from "../lib/types";
import DownloadBar from "./DownloadBar";
import {Bar, Button, LinkButton} from "./ui";

/** A cover, or the name when there is no picture. */
export function Cover({src, name, note}: { src: string | null; name: string; note?: string })
{
    const [failed, setFailed] = useState<string | null>(null);
    if (src && failed !== src) return <img src={src} alt="" loading="lazy" decoding="async" draggable={false} onError={() => setFailed(src)}/>;
    return (
        <span className="grid h-full content-end gap-1 bg-gradient-to-b from-raised to-surface p-3 font-display text-lg leading-none font-bold text-[#c4cde2]">
            <span className="line-clamp-4">{name}</span>{note && <span className="text-mute">{note}</span>}
        </span>
    );
}

interface Found { result: "grabbed" | "asked" | "nothing"; title?: string; count?: number; }

/** Look for a missing issue, and say how it went. */
export function useGet()
{
    return useAction((issue: Issue) => api<Found>(`/issues/${issue.id}/get`, {method: "POST"}), {
        refresh: [...ISSUES, "usenet", "review", "downloading"],
        done: (r, i) =>
        {
            if (r.result === "grabbed") toast.success(`Downloading ${fullName(i)}`, {description: r.title});
            else if (r.result === "asked") toast(`${fullName(i)}: ${count(r.count ?? 1, "release")} may be it`, {description: "Pick one under Downloads, Needs your OK."});
            else toast(`Nothing found for ${fullName(i)}`, {description: "Trixtr keeps looking while it is on the list of missing issues."});
        }
    });
}

const GETTING: Partial<Record<GettingState, string>> = {queued: "In line", searching: "Searching now", asking: "Needs your OK", notfound: "Not found yet, still looking"};

export function IssueCard({issue, series = true, getting}: { issue: Issue; /** Name the series too, outside its own page. */ series?: boolean; /** How getting it goes, where that is known. */ getting?: GettingState })
{
    const get = useGet();
    const downloads = useAuth().data?.user?.downloads;
    const name = issue.kind === "collected" && issue.title ? issue.title : issue.kind === "issue" ? `Issue ${issue.number}` : label(issue);
    const cover = <Cover src={issueCover(issue)} name={issue.series} note={label(issue)}/>;
    const missing = !issue.owned && !issue.problem, says = (missing && getting && GETTING[getting]) || status(issue);
    return (
        <article className="min-w-0">
            {issue.owned
                ? <Link to={`/read/${issue.id}`} className="art" aria-label={`Read ${fullName(issue)}`}>
                    {cover}
                    {issue.started && !issue.finished ? <Bar value={100 * (issue.page + 1) / Math.max(1, issue.pages)}/>
                        : issue.finished ? <span className="badge read">Read</span>
                            : issue.new && <span className="badge">New</span>}
                </Link>
                : <div className={`art ${missing ? "missing" : ""}`}>
                    <Link to={`/issue/${issue.id}`} className="block h-full" aria-label={fullName(issue)}>{cover}</Link>
                    {issue.problem && <span className="badge bad">Broken</span>}
                    {missing && downloads && issue.wanted !== "downloading" && getting !== "queued" && getting !== "searching" && <span className="pointer-events-none absolute inset-0 grid place-items-center">
                        {getting === "asking"
                            ? <LinkButton small to="/downloads" className="pointer-events-auto bg-[#1a2030e6]">Pick one</LinkButton>
                            : <Button small icon={getting === "notfound" ? "search" : "download"} className="pointer-events-auto bg-[#1a2030e6]" busy={get.isPending} onClick={() => get.mutate(issue)}>{getting === "notfound" ? "Search again" : "Get"}</Button>}
                    </span>}
                </div>}
            <Link to={`/issue/${issue.id}`} className="mt-2.5 block truncate font-semibold hover:underline">{series ? issue.series : name}</Link>
            {issue.wanted === "downloading"
                ? <>{series && <small className="block truncate text-[13px] text-mute">{name}</small>}<DownloadBar issue={issue.id} name={fullName(issue)}/></>
                : <small className="block truncate text-[13px] text-mute">{series ? `${name}, ${says.charAt(0).toLowerCase()}${says.slice(1)}` : says}</small>}
        </article>
    );
}

export function SeriesCard({series}: { series: Series })
{
    return (
        <Link to={`/series/${series.id}`} className="group block min-w-0">
            <span className={`art group-hover:-translate-y-1 group-hover:shadow-[0_0_0_3px_var(--accent)] ${series.owned ? "" : "missing"}`}>
                <Cover src={seriesCover(series)} name={series.name}/>
                {series.new && <span className="badge">New</span>}
            </span>
            <b className="mt-2.5 block truncate font-semibold">{series.name}</b>
            <small className="block truncate text-[13px] text-mute">{count(series.owned, "comic")}{series.first_year ? `, ${series.first_year}` : ""}</small>
        </Link>
    );
}

export function Strip({title, link, children}: { title: string; link?: string | null; children: ReactNode })
{
    return (
        <section className="mt-9">
            <header className="gutter flex items-baseline gap-3.5">
                <h2 className="text-[26px]">{title}</h2>
                {link && <Link to={link} className="font-semibold text-accent-high hover:underline" aria-label={`See all: ${title}`}>See all</Link>}
            </header>
            <div className="strip">{children}</div>
        </section>
    );
}
