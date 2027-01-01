import {Dropdown, toast} from "@heroui/react";
import {useQueryClient} from "@tanstack/react-query";
import {useEffect, useRef, useState} from "react";
import {Link, useNavigate, useParams, useSearchParams} from "react-router-dom";
import {PickRun} from "../components/AddSeries";
import {Cover, IssueCard, Strip} from "../components/Cards";
import Icon from "../components/Icon";
import {Bar, Button, Empty, Failed, Field, LinkButton, Loading, Modal, TextField, Toggle} from "../components/ui";
import {api, ISSUES, seriesCover, useAction, useApi, useUser} from "../lib/api";
import {count, isOut, label, runName, years} from "../lib/format";
import type {Getting, GettingState, Issue, LibraryPage, Run, SeriesDetail} from "../lib/types";

/** The issue to open from the main button: the one being read, or the first unread. */
function nextUp(runs: Run[]): Issue | undefined
{
    const all = runs.flatMap(r => r.issues).filter(i => i.owned);
    return all.find(i => i.started && !i.finished) ?? all.find(i => !i.finished) ?? all[0];
}

export default function SeriesPage()
{
    const id = useParams().id!, user = useUser();
    const [params, setParams] = useSearchParams();
    const [dialog, setDialog] = useState<"match" | "edit" | "merge" | "follow" | null>(null), [full, setFull] = useState(false);
    const query = useApi<SeriesDetail>(`/series/${id}`);
    const manage = user.library, downloads = user.downloads;
    const act = useAction(({path, body, method}: { path: string; body?: unknown; method?: "POST" | "DELETE"; said?: string }) => api<{ series?: number }>(path, {method: method ?? "POST", body}), {
        refresh: ISSUES, done: (_r, v) => { if (v.said) toast.success(v.said); setDialog(null); }
    });
    const navigate = useNavigate();
    if (query.isPending) return <Loading/>;
    if (query.error) return <div className="page"><Failed error={query.error}/></div>;
    const {series, description, runs, tags, people} = query.data;
    const main = runs.filter(r => !r.books), books = runs.filter(r => r.books);
    const run = main.find(r => String(r.id) === params.get("run")) ?? main[0] ?? books[0];
    const up = nextUp([...main, ...books]), cover = seriesCover(series, 480);
    const genres = tags.filter(t => t.kind === "genre"), rest = tags.filter(t => t.kind !== "genre");
    const text = description ?? run?.description;

    function choose(key: string)
    {
        if (!run) return;
        if (key === "match" || key === "edit" || key === "merge") setDialog(key);
        else if (key === "refresh") act.mutate({path: `/runs/${run.id}/refresh`, said: "Details refreshed"});
        else if (key === "unmatch") act.mutate({path: `/runs/${run.id}/unmatch`, said: "Match removed"});
        else if (key === "split") api<{ series: number }>(`/runs/${run.id}/split`, {method: "POST"}).then(r => navigate(`/series/${r.series}`), (e: Error) => toast.danger(e.message));
        else act.mutate({path: "/progress/mark", body: {mark: key, issues: [], run: run.id}, said: key === "read" ? "Marked as read" : "Marked as unread"});
    }

    return (
        <main className="pb-28 md:pb-20">
            <section className="gutter relative grid gap-5 pt-21 md:grid-cols-[clamp(150px,20vw,240px)_minmax(0,1fr)] md:items-end md:gap-10 md:pt-34">
                <div className="absolute inset-x-0 top-0 -z-1 h-[420px] overflow-hidden opacity-35 [mask:linear-gradient(#000,transparent)]">{cover && <img src={cover} alt="" className="size-full scale-125 object-cover blur-3xl"/>}</div>
                <div className="art w-42 md:w-full"><Cover src={cover} name={series.name}/></div>
                <div className="grid justify-items-start gap-4">
                    <h1 className="text-[clamp(44px,6vw,76px)] leading-[.95] font-extrabold uppercase">{series.name}</h1>
                    <p className="flex flex-wrap gap-x-5 gap-y-1 text-mute">
                        {series.publisher && <Link className="hover:underline" to={`/library?publisher=${encodeURIComponent(series.publisher)}`}>{series.publisher}</Link>}
                        {years(series) && <span>{years(series)}</span>}
                        <span>{series.total > series.owned ? `${series.owned} of ${count(series.total, "issue")}` : count(series.owned, "comic")}</span>
                        {genres.slice(0, 3).map(g => <Link key={g.id} className="hover:underline" to={`/library?tag=${g.id}`}>{g.name}</Link>)}
                    </p>
                    {text && <div className="max-w-2xl"><p className={full ? "whitespace-pre-line" : "line-clamp-3"}>{text}</p>{text.length > 240 && <button type="button" className="cursor-pointer font-semibold text-accent-high hover:underline" onClick={() => setFull(!full)}>{full ? "Less" : "More"}</button>}</div>}
                    <div className="flex flex-wrap gap-2.5">
                        {up && <LinkButton to={`/read/${up.id}`} look="primary" icon="read">{up.started && !up.finished ? "Continue" : "Read"} {up.kind === "issue" ? `issue ${up.number}` : label(up)}</LinkButton>}
                        {downloads && run && !run.books && (run.followed
                            ? <Button icon="check" busy={act.isPending} title="Stop following" onClick={() => act.mutate({path: `/runs/${run.id}/follow`, method: "DELETE", said: "Not following any more"})}>Following</Button>
                            : <Button icon="plus" onClick={() => setDialog("follow")}>Follow</Button>)}
                        {run && <Dropdown>
                            <Dropdown.Trigger aria-label="More" className="btn round"><Icon name="dots"/></Dropdown.Trigger>
                            <Dropdown.Popover placement="bottom start">
                                <Dropdown.Menu aria-label="More" onAction={k => choose(String(k))}>
                                    {[["read", "Mark run as read"], ["unread", "Mark run as unread"], ...(manage ? [["edit", "Edit details"], ["match", run.source ? "Fix match" : "Match"], ...(run.source ? [["refresh", "Refresh details"], ["unmatch", "Remove match"]] : []), ["merge", "Move into another series"], ...(runs.length > 1 ? [["split", "Make this run its own series"]] : [])] : [])].map(([k, n]) => <Dropdown.Item key={k} id={k}>{n}</Dropdown.Item>)}
                                </Dropdown.Menu>
                            </Dropdown.Popover>
                        </Dropdown>}
                    </div>
                </div>
            </section>

            {run && !run.books && <section className="gutter mt-11">
                <div className="mb-5 flex flex-wrap items-center gap-x-6 gap-y-3">
                    <h2 className="text-[26px]">{main.length > 1 ? "Runs" : runName(run)}</h2>
                    {main.length > 1 && <div className="flex flex-wrap gap-2">{main.map(r => <button key={r.id} type="button" className="chip-button" aria-pressed={r.id === run.id} onClick={() => setParams({run: String(r.id)}, {replace: true})}>{runName(r)}</button>)}</div>}
                    {manage && !run.source && <button type="button" className="cursor-pointer font-semibold text-accent-high hover:underline" onClick={() => setDialog("match")}>Not matched yet. Match it</button>}
                </div>
                <Issues key={run.id} run={run} busy={act.isPending} getAll={n => act.mutate({path: `/runs/${run.id}/follow`, body: {backlog: true}, said: `Searching for ${count(n, "missing issue")}`})}/>
            </section>}
            {books.length > 0 && <Strip title="Collected editions">{books.flatMap(b => b.issues).map(i => <IssueCard key={i.id} issue={i} series={false}/>)}</Strip>}
            {!runs.length && <Empty title="Nothing here">This series has no comics any more.</Empty>}

            {people.length > 0 && <section className="gutter mt-11"><h2 className="mb-5 text-[26px]">Creators</h2>
                <div className="grid grid-cols-2 gap-x-6 gap-y-4 sm:grid-cols-3 lg:grid-cols-5">{people.map(p => <Link key={p.id} to={`/library?person=${p.id}`} className="group min-w-0"><b className="block truncate font-semibold group-hover:underline">{p.name}</b><span className="text-sm text-mute capitalize">{p.roles}</span></Link>)}</div></section>}
            {rest.length > 0 && <section className="gutter mt-11"><h2 className="mb-5 text-[26px]">Characters and arcs</h2><div className="flex flex-wrap gap-2">{rest.map(t => <Link key={t.id} to={`/library?tag=${t.id}`} className="chip-button grid place-items-center">{t.name}</Link>)}</div></section>}

            {run && <>
                <Modal open={dialog === "match"} close={() => setDialog(null)} title={`Which run is ${runName(run)}?`} size="lg">
                    <PickRun start={series.name} verb="This one" busy={act.isPending ? (act.variables.body as { source_id?: string })?.source_id : null} pick={hit => act.mutate({path: `/runs/${run.id}/match`, body: {source_id: hit.run.source_id}, said: "Matched"})}/>
                </Modal>
                <FollowDialog key={`f${run.id}`} open={dialog === "follow"} close={() => setDialog(null)} run={run} busy={act.isPending} follow={backlog => act.mutate({path: `/runs/${run.id}/follow`, body: {backlog}, said: `Following ${runName(run)}`})}/>
                <EditDialog key={JSON.stringify([series.name, series.publisher, text, run.id, run.year])} open={dialog === "edit"} close={() => setDialog(null)} detail={query.data} run={run} text={text ?? ""}/>
                <MergeDialog open={dialog === "merge"} close={() => setDialog(null)} id={series.id} name={series.name}/>
            </>}
        </main>
    );
}

/** A run's issues, and above them how downloading the missing ones goes. */
function Issues({run, busy, getAll}: { run: Run; busy: boolean; getAll: (missing: number) => void })
{
    const user = useUser(), client = useQueryClient();
    const query = useApi<Getting>(user.downloads ? `/runs/${run.id}/getting` : null, {
        stale: 0, every: d => d && Object.values(d.issues).some(s => s === "queued" || s === "searching" || s === "downloading") && !d.problem ? 2500 : 20_000
    });
    const states = query.data?.issues ?? {}, problem = query.data?.problem;
    // The issues themselves are read again when something happened to one
    const key = query.data && Object.entries(states).filter(([, s]) => s === "downloading").map(([id]) => id).join(), last = useRef<string>(undefined);
    useEffect(() =>
    {
        if (last.current !== undefined && key !== undefined && key !== last.current) void client.invalidateQueries({queryKey: ["series"]});
        if (key !== undefined) last.current = key;
    }, [key, client]);

    const out = run.issues.filter(i => i.owned || isOut(i, run)), owned = out.filter(i => i.owned).length;
    const of = (state: GettingState) => run.issues.filter(i => !i.owned && states[i.id] === state);
    const [searching, queued, downloading, asking, notfound] = [of("searching"), of("queued"), of("downloading"), of("asking"), of("notfound")];
    const untouched = out.filter(i => !i.owned && !i.problem && !states[i.id]).length;
    const active = searching.length + queued.length + downloading.length + asking.length + notfound.length > 0;
    const says = [
        downloading.length > 0 && `${downloading.length} downloading`,
        searching[0] && !problem && `searching for ${label(searching[0])}`,
        queued.length > 0 && `${queued.length} in line to be searched`,
        notfound.length > 0 && `${notfound.length} not found yet, searched for again later`
    ].filter(Boolean).join(", ");
    return (
        <>
            {query.data && (active || untouched > 0 && run.source) && <div className="mb-7 grid gap-3 rounded-[14px] border border-line bg-surface p-5">
                <div className="flex flex-wrap items-center justify-between gap-x-6 gap-y-3">
                    <div className="min-w-0" role="status">
                        <b className="font-semibold">{`${owned} of ${count(out.length, "issue")}${out.length < run.issues.length ? " out so far" : ""} in your library`}</b>
                        {says && <p className="text-mute">{says.charAt(0).toUpperCase() + says.slice(1)}</p>}
                        {asking.length > 0 && <p><Link to="/downloads" className="font-semibold text-accent-high hover:underline">{asking.length === 1 ? "1 needs your OK" : `${asking.length} need your OK`}</Link></p>}
                    </div>
                    {untouched > 0 && run.source && !(run.followed && run.backlog) && <Button look="primary" icon="download" busy={busy} onClick={() => getAll(untouched)}>{untouched === 1 ? "Get the missing issue" : `Get all ${untouched} missing`}</Button>}
                </div>
                <Bar value={100 * owned / Math.max(1, out.length)} label="Issues in your library"/>
                {problem && (active || run.followed) && <p className="text-bad">{`Nothing is searched for: ${problem}.`} {user.admin && <Link to={`/settings/${problem.includes("downloader") ? "downloads" : problem.includes("indexer") ? "indexers" : "following"}`} className="font-semibold text-accent-high hover:underline">Open settings</Link>}</p>}
            </div>}
            <div className="covers">{run.issues.map(i => <IssueCard key={i.id} issue={i} series={false} getting={problem && states[i.id] !== "asking" ? undefined : states[i.id]}/>)}</div>
        </>
    );
}

function FollowDialog({open, close, run, busy, follow}: { open: boolean; close: () => void; run: Run; busy: boolean; follow: (backlog: boolean) => void })
{
    const [backlog, setBacklog] = useState(true), missing = run.issues.filter(i => !i.owned && isOut(i, run)).length;
    return (
        <Modal open={open} close={close} title={`Follow ${runName(run)}`} footer={<><Button onClick={close}>Cancel</Button><Button look="primary" busy={busy} disabled={!run.source} onClick={() => follow(backlog)}>Follow</Button></>}>
            {run.source ? <p>Trixtr downloads new issues as they come out.{run.ended && " This run has ended, so there may be none."}</p>
                : <p>Match this run first, so Trixtr knows which issues it has. Choose Match in the menu next to Follow.</p>}
            {run.source && missing > 0 && <Toggle label={`Also download the ${count(missing, "missing issue")}`} hint="Starts right away" on={backlog} change={setBacklog}/>}
        </Modal>
    );
}

/** Only what changed is sent. It stays when the comic databases are read again. */
function EditDialog({open, close, detail, run, text}: { open: boolean; close: () => void; detail: SeriesDetail; run: Run; text: string })
{
    const before = {name: detail.series.name, publisher: detail.series.publisher ?? "", description: text, right_to_left: detail.right_to_left};
    const [now, setNow] = useState(before), [year, setYear] = useState(String(run.year ?? ""));
    const set = (change: Partial<typeof before>) => setNow({...now, ...change});
    const changed = Object.fromEntries(Object.entries(now).filter(([k, v]) => (typeof v === "string" ? v.trim() : v) !== before[k as keyof typeof before]));
    const newYear = year && Number(year) !== run.year;
    const save = useAction(async () =>
    {
        if (newYear) await api(`/runs/${run.id}/update`, {body: {year: Number(year)}});
        if (Object.keys(changed).length) await api(`/series/${detail.series.id}/update`, {body: changed});
    }, {refresh: ISSUES, done: () => { close(); toast.success("Saved"); }});
    return (
        <Modal open={open} close={close} title="Edit details">
            <form className="grid gap-5" onSubmit={e => { e.preventDefault(); save.mutate(); }}>
                <Field label="Name" required value={now.name} onChange={e => set({name: e.target.value})}/>
                <div className="grid grid-cols-2 gap-4">
                    <Field label="Publisher" value={now.publisher} onChange={e => set({publisher: e.target.value})}/>
                    {!run.books && <Field label={detail.runs.filter(r => !r.books).length > 1 ? "Year this run began" : "Year it began"} type="number" min={1800} max={2200} required={run.year !== null} value={year} onChange={e => setYear(e.target.value)}/>}
                </div>
                <TextField label="Description" value={now.description} onChange={e => set({description: e.target.value})}/>
                <Toggle label="Read right to left" hint="For manga. Panels and pages are ordered the other way." on={now.right_to_left} change={v => set({right_to_left: v})}/>
                <p className="text-sm text-mute">What you write stays when Trixtr refreshes its details. Files keep their names until you organize them.</p>
                <div className="flex justify-end gap-3"><Button onClick={close}>Cancel</Button><Button type="submit" look="primary" busy={save.isPending} disabled={!now.name.trim() || !newYear && !Object.keys(changed).length}>Save</Button></div>
            </form>
        </Modal>
    );
}

function MergeDialog({open, close, id, name}: { open: boolean; close: () => void; id: number; name: string })
{
    const [q, setQ] = useState(""), navigate = useNavigate();
    const found = useApi<LibraryPage>(open ? `/library?q=${encodeURIComponent(q)}` : null);
    const merge = useAction((into: number) => api<{ series: number }>(`/series/${id}/merge`, {body: {into}}), {refresh: ISSUES, done: r => { close(); navigate(`/series/${r.series}`, {replace: true}); }});
    return (
        <Modal open={open} close={close} title={`Move ${name} into another series`}>
            <p className="text-mute">Its runs are shown under the series you pick. No files move.</p>
            <input className="box" type="search" aria-label="Find a series" placeholder="Find a series" value={q} onChange={e => setQ(e.target.value)}/>
            <div className="max-h-72 overflow-y-auto">{found.data?.series.filter(s => s.id !== id).slice(0, 30).map(s => <div key={s.id} className="item flat py-2.5!"><span>{s.name} <span className="text-mute">{s.first_year}</span></span><Button small disabled={merge.isPending} onClick={() => merge.mutate(s.id)}>Move here</Button></div>)}</div>
        </Modal>
    );
}
