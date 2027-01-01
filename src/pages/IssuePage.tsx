import {toast} from "@heroui/react";
import {useState} from "react";
import {Link, useNavigate, useParams} from "react-router-dom";
import {Cover, useGet} from "../components/Cards";
import DownloadBar from "../components/DownloadBar";
import Icon from "../components/Icon";
import Refile from "../components/Refile";
import {Releases} from "../components/Releases";
import {Bar, Button, Failed, Field, LinkButton, Loading, Modal, TextField} from "../components/ui";
import {api, ISSUES, issueCover, useAction, useApi, useUser} from "../lib/api";
import {date, fullName, label, size, status} from "../lib/format";
import type {IssueDetail, Judged} from "../lib/types";

export default function IssuePage()
{
    const id = useParams().id!, user = useUser(), navigate = useNavigate(), get = useGet();
    const [dialog, setDialog] = useState<"refile" | "releases" | "edit" | null>(null);
    const query = useApi<IssueDetail>(`/issues/${id}`);
    const releases = useApi<Judged[]>(dialog === "releases" ? `/issues/${id}/releases` : null, {stale: 300_000});
    const act = useAction(({path, body}: { path: string; body?: unknown }) => api(path, {method: "POST", body}), {refresh: ISSUES});
    const refile = useAction((body: unknown) => api<{ issue: number }>(`/issues/${id}/refile`, {body}), {refresh: ISSUES, done: r => { setDialog(null); toast.success("Filed"); navigate(`/issue/${r.issue}`, {replace: true}); }});
    if (query.isPending) return <Loading/>;
    if (query.error) return <div className="page"><Failed error={query.error}/></div>;
    const {issue, description, publisher, files, people, tags, next, previous} = query.data;
    const downloads = user.downloads, cover = issueCover(issue, 960), reading = issue.started && !issue.finished;
    return (
        <main className="page">
            <div className="grid gap-7 md:grid-cols-[minmax(0,320px)_minmax(0,1fr)] md:gap-12">
                <div className={`art w-52 self-start md:w-full ${issue.owned || issue.problem ? "" : "missing"}`}><Cover src={cover} name={issue.series} note={label(issue)}/></div>
                <div className="grid content-start justify-items-start gap-4">
                    <div>
                        <Link to={`/series/${issue.series_id}?run=${issue.run_id}`} className="font-semibold text-accent-high hover:underline">{issue.series}{issue.run_year && ` (${issue.run_year})`}</Link>
                        <h1 className="text-[clamp(40px,5vw,64px)] font-extrabold">{issue.kind === "issue" ? `Issue ${issue.number}` : label(issue)}{issue.title && <span className="block text-[.6em] text-[#c4cde2]">{issue.title}</span>}</h1>
                    </div>
                    <p className="flex flex-wrap gap-x-5 text-mute">{[publisher, date(issue.store_date ?? issue.cover_date), status(issue)].filter(Boolean).map(t => <span key={t}>{t}</span>)}</p>
                    {reading && <div className="w-full max-w-sm"><Bar value={100 * (issue.page + 1) / Math.max(1, issue.pages)}/></div>}
                    {issue.wanted === "downloading" && <div className="w-full max-w-sm"><DownloadBar issue={issue.id} name={fullName(issue)}/></div>}
                    {issue.problem && <p className="text-bad">{issue.problem}</p>}
                    <div className="flex flex-wrap gap-2.5">
                        {issue.owned && <LinkButton look="primary" icon="read" to={`/read/${issue.id}`}>{reading ? "Continue reading" : issue.finished ? "Read again" : "Read"}</LinkButton>}
                        {!issue.owned && downloads && <Button look="primary" icon="download" busy={get.isPending} disabled={issue.wanted === "downloading"} onClick={() => get.mutate(issue)}>{issue.wanted === "downloading" ? "Downloading" : "Get"}</Button>}
                        {downloads && <Button icon="search" onClick={() => setDialog("releases")}>{issue.owned ? "Find another copy" : "See releases"}</Button>}
                        {issue.owned && <Button icon="check" disabled={act.isPending} onClick={() => act.mutate({path: "/progress/mark", body: {mark: issue.finished ? "unread" : "read", issues: [issue.id]}})}>{issue.finished ? "Mark unread" : "Mark read"}</Button>}
                        {reading && <Button disabled={act.isPending} onClick={() => act.mutate({path: "/progress/mark", body: {mark: "hide", issues: [issue.id]}})}>Take off Continue reading</Button>}
                        {issue.wanted === "wanted" && downloads && <Button disabled={act.isPending} onClick={() => act.mutate({path: `/issues/${issue.id}/ignore`})}>Stop searching</Button>}
                        {user.library && <Button icon="edit" onClick={() => setDialog("edit")}>Edit details</Button>}
                        {files.length > 0 && user.library && <Button icon="folder" onClick={() => setDialog("refile")}>Wrong comic?</Button>}
                    </div>
                    {description && <p className="max-w-2xl whitespace-pre-line">{description}</p>}
                    {people.length > 0 && <dl className="mt-2 grid w-full max-w-2xl grid-cols-2 gap-x-6 gap-y-3 sm:grid-cols-3">{people.map(p => <div key={p.id}><dt className="text-sm text-mute capitalize">{p.roles}</dt><dd><Link className="font-semibold hover:underline" to={`/library?person=${p.id}`}>{p.name}</Link></dd></div>)}</dl>}
                    {tags.length > 0 && <div className="flex flex-wrap gap-2">{tags.map(t => <Link key={t.id} to={`/library?tag=${t.id}`} className="chip-button grid place-items-center">{t.name}</Link>)}</div>}
                    {files.map(f => <p key={f.id} className="text-sm break-all text-mute">{f.path}<br/>{f.format.toUpperCase()}, {size(f.size)}{f.error && <span className="text-bad"> {f.error}</span>}</p>)}
                </div>
            </div>
            <nav aria-label="Issues around this one" className="mt-12 flex justify-between gap-4 border-t border-line pt-5 font-semibold">
                {previous ? <Link to={`/issue/${previous.id}`} className="flex items-center gap-2 hover:underline"><Icon name="left"/>{label(previous)}</Link> : <span/>}
                {next && <Link to={`/issue/${next.id}`} className="flex items-center gap-2 hover:underline">{label(next)}<Icon name="right"/></Link>}
            </nav>

            <Refile open={dialog === "refile"} close={() => setDialog(null)} start={issue} busy={refile.isPending} save={b => refile.mutate({series: b.series, number: b.number, kind: b.kind, year: b.year, title: b.title})}/>
            <EditIssue key={JSON.stringify([issue.id, issue.title, issue.store_date, issue.cover_date, description])} open={dialog === "edit"} close={() => setDialog(null)} detail={query.data}/>
            <Modal open={dialog === "releases"} close={() => setDialog(null)} title={`Releases of ${fullName(issue)}`} size="lg">
                {releases.isPending ? <Loading label="Asking your indexers"/> : releases.error ? <Failed error={releases.error}/>
                    : releases.data.length ? <Releases list={releases.data} issue={issue.id} done={() => setDialog(null)}/> : <p className="text-mute">Your indexers have nothing that looks like it.</p>}
            </Modal>
        </main>
    );
}

/** Write an issue's details by hand. Only what changed is sent, and stays when the comic databases are read again. */
function EditIssue({open, close, detail}: { open: boolean; close: () => void; detail: IssueDetail })
{
    const {issue} = detail;
    const before = {title: issue.title ?? "", store_date: issue.store_date ?? "", cover_date: issue.cover_date ?? "", description: detail.description ?? ""};
    const [now, setNow] = useState(before), set = (change: Partial<typeof before>) => setNow({...now, ...change});
    const changed = Object.fromEntries(Object.entries(now).filter(([k, v]) => v.trim() !== before[k as keyof typeof before]));
    const save = useAction(async (reset: boolean) =>
    {
        await api(`/issues/${issue.id}/details`, {body: reset ? {reset} : changed});
        if (reset && detail.matched) await api(`/runs/${issue.run_id}/refresh`, {method: "POST"});
    }, {refresh: ISSUES, done: () => { close(); toast.success("Saved"); }});
    const dates = {pattern: "\\d{4}(-\\d{2}(-\\d{2})?)?", placeholder: "2016-06-15", title: "Year, month and day, such as 2016-06-15"};
    return (
        <Modal open={open} close={close} title={`Details of ${fullName(issue)}`}>
            <form className="grid gap-5" onSubmit={e => { e.preventDefault(); save.mutate(false); }}>
                <Field label="Title" value={now.title} onChange={e => set({title: e.target.value})}/>
                <div className="grid grid-cols-2 gap-4">
                    <Field label="Came out" {...dates} value={now.store_date} onChange={e => set({store_date: e.target.value})}/>
                    <Field label="Date on the cover" {...dates} value={now.cover_date} onChange={e => set({cover_date: e.target.value})}/>
                </div>
                <TextField label="Description" value={now.description} onChange={e => set({description: e.target.value})}/>
                <p className="text-sm text-mute">What you write stays when Trixtr refreshes its details.</p>
                <div className="flex flex-wrap justify-end gap-3">
                    {detail.edited && detail.matched && <Button className="mr-auto" icon="refresh" disabled={save.isPending} onClick={() => save.mutate(true)}>Undo all edits</Button>}
                    <Button onClick={close}>Cancel</Button><Button type="submit" look="primary" busy={save.isPending} disabled={!Object.keys(changed).length}>Save</Button>
                </div>
            </form>
        </Modal>
    );
}
