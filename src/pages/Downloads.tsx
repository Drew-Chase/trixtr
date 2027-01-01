import {toast} from "@heroui/react";
import {useRef, useState} from "react";
import {Link, useParams} from "react-router-dom";
import {Cover, IssueCard, useGet} from "../components/Cards";
import DownloadBar from "../components/DownloadBar";
import Refile from "../components/Refile";
import {Releases} from "../components/Releases";
import {Bar, Button, Empty, Failed, Field, Head, IconButton, LinkButton, Loading, Modal} from "../components/ui";
import {api, ISSUES, issueCover, useAction, useApi, useUser} from "../lib/api";
import {ago, count, date, DOING, duration, fullName, label, monday, size, speed, today} from "../lib/format";
import type {HistoryItem, Issue, QueueJob, Release, Review, WaitingImport, Wanted} from "../lib/types";

const TABS = [["", "Queue"], ["missing", "Missing issues"], ["calendar", "Calendar"], ["search", "Search"]];

export default function Downloads()
{
    const tab = useParams().tab ?? "";
    return (
        <main className="page">
            <Tab tab={tab} nav={<nav aria-label="Downloads" className="mb-7 flex flex-wrap gap-2">{TABS.map(([t, name]) => <Link key={t} to={`/downloads${t && `/${t}`}`} replace className="chip-button grid place-items-center" aria-current={t === tab ? "page" : undefined}>{name}</Link>)}</nav>}/>
        </main>
    );
}

function Tab({tab, nav}: { tab: string; nav: React.ReactNode })
{
    switch (tab)
    {
        case "missing": return <Missing nav={nav}/>;
        case "calendar": return <Calendar nav={nav}/>;
        case "search": return <Search nav={nav}/>;
        default: return <Queue nav={nav}/>;
    }
}

interface QueueData { enabled: boolean; paused: boolean; hold: string | null; speed: number; jobs: QueueJob[]; }

function Queue({nav}: { nav: React.ReactNode })
{
    const user = useUser();
    const queue = useApi<QueueData>("/usenet/queue", {every: 2000}), review = useApi<Review>("/review", {every: 15_000});
    const history = useApi<{ items: HistoryItem[]; total: number }>("/usenet/history?limit=20", {every: 10_000});
    const [adding, setAdding] = useState(false), [filing, setFiling] = useState<WaitingImport | null>(null), [removing, setRemoving] = useState<QueueJob | null>(null);
    const act = useAction(({path, method, body}: { path: string; method?: "POST" | "DELETE"; body?: unknown }) => api(path, {method: method ?? "POST", body}), {refresh: ["usenet", "review", ...ISSUES], done: () => { setFiling(null); setRemoving(null); }});
    if (queue.isPending) return <><Head title="Downloads"/>{nav}<Loading/></>;
    if (queue.error) return <><Head title="Downloads"/>{nav}<Failed error={queue.error}/></>;
    const {enabled, paused, hold, jobs} = queue.data, candidates = review.data?.candidates ?? [], imports = review.data?.imports ?? [];
    return (
        <>
            <Head title="Downloads" note={[jobs.length ? `${count(jobs.length, "comic")} in the queue` : "Nothing in the queue", queue.data.speed > 0 && speed(queue.data.speed)].filter(Boolean).join(", ")}>
                {enabled && jobs.length > 0 && <Button icon={paused ? "play" : "pause"} onClick={() => act.mutate({path: `/usenet/queue/${paused ? "resume" : "pause"}`})}>{paused ? "Resume" : "Pause all"}</Button>}
                {enabled && <Button look="primary" icon="plus" onClick={() => setAdding(true)}>Add NZB</Button>}
            </Head>
            {nav}
            {!enabled && <Empty title="The downloader is off" action={user.admin && <LinkButton look="primary" to="/settings/downloads">Set it up</LinkButton>}>{user.admin ? "Add your Usenet server and an indexer, and Trixtr can download missing issues." : "An admin has to set up a Usenet server first."}</Empty>}
            {hold && <p role="status" className="mb-4 rounded-2xl bg-raised p-4">Downloading is waiting: {hold}</p>}
            {jobs.map(j => <div key={j.id} className="item flat">
                <div className="min-w-0"><b className="block truncate font-semibold" title={j.name}>{j.name}</b><div className="my-2"><Bar value={j.progress} label={j.name}/></div>
                    <p className="text-sm text-mute">{[DOING[j.status] ?? j.status, j.waiting, j.status === "downloading" ? `${size(j.downloaded)} of ${size(j.size)}` : size(j.size), j.eta !== null && j.status === "downloading" && `${duration(j.eta)} left`, j.missing_articles > 0 && `${j.missing_articles} parts missing`].filter(Boolean).join(", ")}</p></div>
                <div className="side">
                    <IconButton small icon={j.status === "paused" ? "play" : "pause"} label={`${j.status === "paused" ? "Resume" : "Pause"} ${j.name}`} onClick={() => act.mutate({path: `/usenet/jobs/${j.id}/${j.status === "paused" ? "resume" : "pause"}`})}/>
                    <IconButton small icon="x" label={`Remove ${j.name}`} onClick={() => setRemoving(j)}/>
                </div>
            </div>)}

            {(candidates.length > 0 || imports.length > 0) && <section className="mt-11"><h2 className="mb-4 text-[28px]">Needs your OK</h2>
                {candidates.flatMap(c => c.releases.map(r => <div key={r.id} className="item">
                    <div className="art"><Cover src={issueCover(c.issue, 240)} name=""/></div>
                    <div className="min-w-0"><b className="font-semibold">Is this {fullName(c.issue)}?</b><p className="text-sm break-words text-mute">{r.title}, {size(r.size)} from {r.indexer}</p><p className="text-sm text-[#c4cde2]">{r.reasons}</p></div>
                    <div className="side"><Button small disabled={act.isPending} onClick={() => act.mutate({path: `/candidates/${r.id}/reject`})}>No</Button><Button small look="primary" disabled={act.isPending} onClick={() => act.mutate({path: `/candidates/${r.id}/take`})}>Yes, download</Button></div>
                </div>))}
                {imports.map(i => <div key={i.job} className="item flat">
                    <div className="min-w-0"><b className="font-semibold break-words">{i.title}</b><p className="text-sm text-[#c4cde2]">{i.note ?? "Downloaded, but it isn't clear which comic it is."}</p></div>
                    <div className="side"><Button small disabled={act.isPending} onClick={() => act.mutate({path: `/imports/${i.job}/dismiss`})}>Dismiss</Button><Button small disabled={act.isPending} onClick={() => act.mutate({path: `/imports/${i.job}/retry`})}>Try again</Button><Button small look="primary" onClick={() => setFiling(i)}>File it</Button></div>
                </div>)}
            </section>}

            {(history.data?.items.length ?? 0) > 0 && <section className="mt-11"><h2 className="mb-4 text-[28px]">Finished</h2>
                {history.data!.items.map(h => <div key={h.id} className="item flat">
                    <div className="min-w-0"><b className="block truncate font-semibold" title={h.name}>{h.name}</b><p className={`text-sm ${h.status === "failed" ? "text-bad" : "text-mute"}`}>{h.status === "failed" ? `Failed: ${h.fail_message ?? "no reason given"}` : [h.completed_at && ago(h.completed_at), size(h.size)].filter(Boolean).join(", ")}</p></div>
                    <div className="side">{h.can_retry && <Button small icon="refresh" disabled={act.isPending} onClick={() => act.mutate({path: `/usenet/history/${h.id}/retry`})}>Try again</Button>}<IconButton small icon="x" label={`Take ${h.name} off the list`} onClick={() => act.mutate({path: `/usenet/history/${h.id}`, method: "DELETE"})}/></div>
                </div>)}</section>}

            <AddNzb open={adding} close={() => setAdding(false)}/>
            <Modal open={!!removing} close={() => setRemoving(null)} title="Remove this download?" footer={<><Button onClick={() => setRemoving(null)}>Keep it</Button><Button look="danger" busy={act.isPending} onClick={() => act.mutate({path: `/usenet/jobs/${removing!.id}?delete_files=true`, method: "DELETE"})}>Remove</Button></>}><p className="break-words">{removing?.name}</p><p className="text-mute">What was downloaded of it so far is deleted.</p></Modal>
            {filing && <Refile open close={() => setFiling(null)} start={{...filing.guess, run_year: filing.guess.year}} busy={act.isPending} verb="File it" save={f => act.mutate({path: `/imports/${filing.job}/file`, body: {series: f.series, number: f.number, kind: f.kind, run_year: f.year, title: f.title}})}/>}
        </>
    );
}

function AddNzb({open, close}: { open: boolean; close: () => void })
{
    const file = useRef<HTMLInputElement>(null), [url, setUrl] = useState("");
    const add = useAction((files: FileList | null) =>
    {
        if (!files?.length) return api<{ errors?: string[] }>("/usenet/jobs/url", {body: {url}});
        const form = new FormData();
        for (const f of files) form.append("file", f);
        return api<{ errors?: string[] }>("/usenet/jobs/upload", {body: form});
    }, {refresh: ["usenet"], done: r => { if (r.errors?.length) toast.danger(r.errors.join("; ")); else toast.success("Added to the queue"); setUrl(""); close(); }});
    return (
        <Modal open={open} close={close} title="Add an NZB">
            <input ref={file} type="file" accept=".nzb,.gz,.zip" multiple hidden onChange={e => { if (e.target.files?.length) add.mutate(e.target.files); }}/>
            <Button icon="folder" busy={add.isPending} onClick={() => file.current?.click()}>Choose files</Button>
            <form className="grid gap-4 border-t border-line pt-4" onSubmit={e => { e.preventDefault(); add.mutate(null); }}>
                <Field label="Or its address" type="url" required placeholder="https://" value={url} onChange={e => setUrl(e.target.value)}/>
                <Button type="submit" look="primary" busy={add.isPending}>Add</Button>
            </form>
        </Modal>
    );
}

function Missing({nav}: { nav: React.ReactNode })
{
    const wanted = useApi<Wanted[]>("/wanted", {every: 15_000});
    const runs = [...Map.groupBy(wanted.data ?? [], w => w.issue.run_id).values()];
    return (
        <>
            <Head title="Missing issues" note={runs.length > 0 && `${count(wanted.data!.length, "issue")} of ${count(runs.length, "series", "series")}. New ones are searched for right away, the rest again over time.`}/>{nav}
            {wanted.isPending ? <Loading/> : wanted.error ? <Failed error={wanted.error}/> : !runs.length ? <Empty title="Nothing is missing">Follow a series to have its missing issues searched for.</Empty>
                : runs.map(list => <MissingRun key={list[0].issue.run_id} list={list}/>)}
        </>
    );
}

const SOME = 5;
function MissingRun({list}: { list: Wanted[] })
{
    const get = useGet(), [all, setAll] = useState(false), {issue} = list[0];
    const ignore = useAction((i: Issue) => api(`/issues/${i.id}/ignore`, {method: "POST"}), {refresh: ISSUES});
    const line = list.filter(w => w.issue.wanted === "wanted" && !w.searched_at && !w.waiting).length;
    const state = (w: Wanted) => w.issue.wanted === "ignored" ? "ignored" : w.searched_at ? `searched ${ago(w.searched_at)}` : w.issue.wanted === "wanted" && !w.waiting && "in line to be searched";
    return (
        <section className="mb-10">
            <header className="mb-3 flex flex-wrap items-baseline gap-x-4"><h2 className="text-2xl"><Link to={`/series/${issue.series_id}?run=${issue.run_id}`} className="hover:underline">{issue.series}{issue.run_year && ` (${issue.run_year})`}</Link></h2><span className="text-mute">{[`${list.length} missing`, line > 0 && `${line} in line to be searched`].filter(Boolean).join(", ")}</span></header>
            {list.slice(0, all ? undefined : SOME).map(w => <div key={w.issue.id} className="item">
                <Link to={`/issue/${w.issue.id}`} className="art" aria-label={fullName(w.issue)}><Cover src={issueCover(w.issue, 240)} name=""/></Link>
                <div className="min-w-0"><Link to={`/issue/${w.issue.id}`} className="font-semibold hover:underline">{label(w.issue)}{w.issue.title && `, ${w.issue.title}`}</Link><p className="text-sm text-mute">{[date(w.issue.store_date ?? w.issue.cover_date), state(w), w.waiting > 0 && `${count(w.waiting, "release")} waiting for your OK`, w.note].filter(Boolean).join(", ")}</p>{w.issue.wanted === "downloading" && <DownloadBar issue={w.issue.id} name={fullName(w.issue)}/>}</div>
                <div className={`side ${w.issue.wanted === "downloading" ? "hidden!" : ""}`}>{w.issue.wanted === "wanted" && <Button small disabled={ignore.isPending} onClick={() => ignore.mutate(w.issue)}>Ignore</Button>}<Button small look="primary" icon="search" busy={get.isPending && get.variables.id === w.issue.id} disabled={get.isPending} onClick={() => get.mutate(w.issue)}>Search now</Button></div>
            </div>)}
            {list.length > SOME && <Button small className="mt-2" aria-expanded={all} onClick={() => setAll(!all)}>{all ? "Show fewer" : `Show all ${list.length}`}</Button>}
        </section>
    );
}

function Calendar({nav}: { nav: React.ReactNode })
{
    const issues = useApi<Issue[]>(`/calendar?from=${today(-14)}&to=${today(90)}`);
    const weeks = Map.groupBy([...Map.groupBy(issues.data ?? [], i => (i.store_date ?? i.cover_date ?? "").slice(0, 10))], ([day]) => monday(day));
    const names = new Map([[monday(today(-7)), "Last week"], [monday(today()), "This week"], [monday(today(7)), "Next week"]]);
    const weekday = (day: string) => day === today() ? "Today" : new Date(`${day}T12:00:00`).toLocaleDateString(undefined, {weekday: "long", day: "numeric", month: "long"});
    return (
        <>
            <Head title="Calendar" note="Issues of the series you follow, from two weeks ago to three months ahead."/>{nav}
            {issues.isPending ? <Loading/> : issues.error ? <Failed error={issues.error}/> : !weeks.size ? <Empty title="Nothing coming up">Follow a series to see when its next issues come out.</Empty>
                : [...weeks].map(([week, days]) => <section key={week} className="mb-11">
                    <h2 className="text-[28px]">{names.get(week) ?? `Week of ${date(week)}`}</h2>
                    {days.map(([day, list]) => <div key={day}><h3 className="mt-4 mb-4 text-lg text-mute">{weekday(day)}</h3><div className="covers">{list.map(i => <IssueCard key={i.id} issue={i}/>)}</div></div>)}
                </section>)}
        </>
    );
}

interface Found { results: Release[]; indexers: { name: string; status: string; message: string | null }[]; }
function Search({nav}: { nav: React.ReactNode })
{
    const [text, setText] = useState(""), [q, setQ] = useState("");
    const found = useApi<Found>(q ? `/indexers/search?q=${encodeURIComponent(q)}` : null, {stale: 300_000});
    const errors = found.data?.indexers.filter(i => i.status === "error") ?? [];
    return (
        <>
            <Head title="Search indexers" note="Trixtr works out which comic a download is once it's finished."/>{nav}
            <form className="mb-5 flex gap-3" onSubmit={e => { e.preventDefault(); setQ(text.trim()); }}><input className="box" type="search" autoFocus aria-label="Search indexers" placeholder="Series and number" value={text} onChange={e => setText(e.target.value)}/><Button type="submit" look="primary" icon="search">Search</Button></form>
            {q && found.isPending && <Loading label="Asking your indexers"/>}
            {found.error && <Failed error={found.error}/>}
            {errors.map((e, i) => <p key={i} className="text-sm text-bad">{e.name}: {e.message}</p>)}
            {found.data && (found.data.results.length ? <Releases list={found.data.results.map(release => ({release}))}/> : !errors.length && <Empty title="Nothing found">Try fewer words, or leave out the year.</Empty>)}
        </>
    );
}
