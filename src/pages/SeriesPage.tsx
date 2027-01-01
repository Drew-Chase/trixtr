import {Dropdown, toast} from "@heroui/react";
import {useState} from "react";
import {Link, useNavigate, useParams, useSearchParams} from "react-router-dom";
import {PickRun} from "../components/AddSeries";
import {Cover, IssueCard, Strip} from "../components/Cards";
import Icon from "../components/Icon";
import {Button, Empty, Failed, Field, LinkButton, Loading, Modal, Toggle} from "../components/ui";
import {api, ISSUES, seriesCover, useAction, useApi, useUser} from "../lib/api";
import {count, label, runName, years} from "../lib/format";
import type {Issue, LibraryPage, Run, SeriesDetail} from "../lib/types";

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
                                    {[["read", "Mark run as read"], ["unread", "Mark run as unread"], ...(manage ? [["edit", "Name and direction"], ["match", run.source ? "Fix match" : "Match"], ...(run.source ? [["refresh", "Refresh details"], ["unmatch", "Remove match"]] : []), ["merge", "Move into another series"], ...(runs.length > 1 ? [["split", "Make this run its own series"]] : [])] : [])].map(([k, n]) => <Dropdown.Item key={k} id={k}>{n}</Dropdown.Item>)}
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
                <div className="covers">{run.issues.map(i => <IssueCard key={i.id} issue={i} series={false}/>)}</div>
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
                <EditDialog key={`e${series.name}`} open={dialog === "edit"} close={() => setDialog(null)} detail={query.data} busy={act.isPending} save={body => act.mutate({path: `/series/${id}/update`, body, said: "Saved"})}/>
                <MergeDialog open={dialog === "merge"} close={() => setDialog(null)} id={series.id} name={series.name}/>
            </>}
        </main>
    );
}

function FollowDialog({open, close, run, busy, follow}: { open: boolean; close: () => void; run: Run; busy: boolean; follow: (backlog: boolean) => void })
{
    const [backlog, setBacklog] = useState(run.backlog), missing = run.issues.filter(i => !i.owned).length;
    return (
        <Modal open={open} close={close} title={`Follow ${runName(run)}`} footer={<><Button onClick={close}>Cancel</Button><Button look="primary" busy={busy} disabled={!run.source} onClick={() => follow(backlog)}>Follow</Button></>}>
            {run.source ? <p>Trixtr downloads new issues as they come out.{run.ended && " This run has ended, so there may be none."}</p>
                : <p>Match this run first, so Trixtr knows which issues it has. Choose Match in the menu next to Follow.</p>}
            {run.source && missing > 0 && <Toggle label={`Also get the ${count(missing, "missing issue")}`} hint="They are searched for over time, within your indexers' limits" on={backlog} change={setBacklog}/>}
        </Modal>
    );
}

function EditDialog({open, close, detail, busy, save}: { open: boolean; close: () => void; detail: SeriesDetail; busy: boolean; save: (body: unknown) => void })
{
    const [name, setName] = useState(detail.series.name), [rtl, setRtl] = useState(detail.right_to_left);
    return (
        <Modal open={open} close={close} title="Name and direction" footer={<><Button onClick={close}>Cancel</Button><Button look="primary" busy={busy} disabled={!name.trim()} onClick={() => save({name: name.trim(), right_to_left: rtl})}>Save</Button></>}>
            <Field label="Name" value={name} onChange={e => setName(e.target.value)}/>
            <Toggle label="Read right to left" hint="For manga. Panels and pages are ordered the other way." on={rtl} change={setRtl}/>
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
