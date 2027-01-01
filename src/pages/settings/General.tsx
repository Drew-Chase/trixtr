import {toast} from "@heroui/react";
import {useEffect, useState, type ReactNode} from "react";
import {useQueryClient} from "@tanstack/react-query";
import Refile from "../../components/Refile";
import {Bar, Button, Choice, Failed, Field, IconButton, Loading, Modal, Toggle} from "../../components/ui";
import {api, ISSUES, useAction, useApi} from "../../lib/api";
import {ago, count, fileName, size} from "../../lib/format";
import type {GeneralSettings, LibraryFolder, PanelStatus, ProblemFile, ScanState, TaskView} from "../../lib/types";

export const Part = ({title, note, children}: { title: string; note?: ReactNode; children: ReactNode }) =>
    <section className="mb-10 grid gap-5"><div><h3 className="text-xl">{title}</h3>{note && <p className="max-w-xl text-mute">{note}</p>}</div>{children}</section>;

/** One part of the settings, as a form of its own. */
function useSettings<K extends "library" | "reader" | "follow">(key: K)
{
    const query = useApi<GeneralSettings>("/settings"), [draft, setDraft] = useState<GeneralSettings[K] | null>(null);
    useEffect(() => { if (query.data) setDraft(d => d ?? query.data[key]); }, [query.data, key]);
    const save = useAction((value: GeneralSettings[K]) => api("/settings", {method: "PUT", body: {[key]: value}}), {refresh: ["settings"], done: () => { toast.success("Saved"); }});
    return {query, draft, set: (change: Partial<GeneralSettings[K]>) => setDraft(d => d && {...d, ...change}), save};
}

/* ── Library ── */
export function FolderPicker({open, close, pick, title = "Pick a folder"}: { open: boolean; close: () => void; pick: (path: string) => void; title?: string })
{
    const [path, setPath] = useState("");
    const folders = useApi<{ path: string | null; parent: string | null; folders: string[] }>(open ? `/folders?path=${encodeURIComponent(path)}` : null);
    const d = folders.data;
    return (
        <Modal open={open} close={close} title={title} footer={<><Button onClick={close}>Cancel</Button><Button look="primary" disabled={!d?.path} onClick={() => pick(d!.path!)}>Use this folder</Button></>}>
            <form onSubmit={e => { e.preventDefault(); setPath(String(new FormData(e.currentTarget).get("path"))); }}><input key={path} name="path" className="box" aria-label="Folder" placeholder="Type a path, or pick below" defaultValue={path}/></form>
            <div className="max-h-80 overflow-y-auto">
                {folders.isPending && <Loading label="Opening the folder"/>}
                {folders.error && <p className="text-bad">{folders.error.message}</p>}
                {(path || d?.path) && <Button look="plain" icon="up" onClick={() => setPath(d?.parent ?? "")}>Up</Button>}
                {d?.folders.map(f => <Button key={f} look="plain" icon="folder" className="flex! w-full justify-start!" onClick={() => setPath(f)}><span className="truncate">{fileName(f) || f}</span></Button>)}
                {d?.folders.length === 0 && <p className="p-3 text-mute">No folders in here.</p>}
            </div>
        </Modal>
    );
}

export function LibrarySettings()
{
    const client = useQueryClient();
    const folders = useApi<LibraryFolder[]>("/libraries"), scan = useApi<ScanState>("/scan", {every: 1500}), problems = useApi<ProblemFile[]>("/problems");
    const {draft, set, save} = useSettings("library");
    const [adding, setAdding] = useState(false), [removing, setRemoving] = useState<LibraryFolder | null>(null), [filing, setFiling] = useState<ProblemFile | null>(null);
    const s = scan.data, running = s?.running ?? false;
    useEffect(() => { if (!running) for (const key of ["libraries", "problems", ...ISSUES]) void client.invalidateQueries({queryKey: [key]}); }, [running, client]);
    const act = useAction(({path, method, body}: { path: string; method?: "DELETE"; body?: unknown }) => api(path, {method: method ?? "POST", body}), {refresh: ["libraries", "scan", "problems", ...ISSUES], done: () => { setAdding(false); setRemoving(null); setFiling(null); }});
    return (
        <>
            <Part title="Folders" note="Trixtr reads CBZ, CBR and PDF files in them. Scanning changes nothing in them.">
                <div>{folders.data?.map(f => <div key={f.id} className="item flat">
                    <div className="min-w-0"><b className="font-semibold">{f.name}</b><p className="text-sm break-all text-mute">{f.path}</p><p className="text-sm text-mute">{f.reachable ? [count(f.ok, "comic"), size(f.size), f.problems > 0 && count(f.problems, "problem"), f.scanned_at ? `scanned ${ago(f.scanned_at)}` : "not scanned yet"].filter(Boolean).join(", ") : <span className="text-bad">Can't be reached</span>}</p></div>
                    <div className="side"><Button small icon="refresh" disabled={running || act.isPending} onClick={() => act.mutate({path: `/scan?library=${f.id}`})}>Scan</Button><IconButton small icon="trash" label={`Remove ${f.name}`} onClick={() => setRemoving(f)}/></div>
                </div>)}</div>
                {running && s && <div role="status" className="grid gap-2 rounded-2xl bg-raised p-4"><span>Scanning {s.library}: {s.done} of {s.total}</span><Bar value={100 * s.done / Math.max(1, s.total)} label="Scan"/></div>}
                {!running && s?.message && <p role="status" className={s.failed ? "text-bad" : "text-mute"}>{s.message}</p>}
                <div><Button look={folders.data?.length ? undefined : "primary"} icon="plus" busy={act.isPending && adding} onClick={() => setAdding(true)}>Add a folder</Button></div>
            </Part>

            {(problems.data?.length ?? 0) > 0 && <Part title="Comics with a problem">
                <div>{problems.data!.slice(0, 200).map(p => <div key={p.id} className="item flat"><div className="min-w-0"><p className="text-sm break-all">{p.path}</p><p className="text-sm text-mute">{p.error ?? (p.state === "missing" ? "The file is gone" : "Trixtr can't tell which comic this is")}</p></div>
                    <div className="side">{p.issue_id !== null && p.state === "ok" && <Button small onClick={() => setFiling(p)}>Say what it is</Button>}</div></div>)}</div>
                {problems.data!.some(p => p.state === "missing") && <div><Button disabled={act.isPending} onClick={() => act.mutate({path: "/problems/forget-missing"})}>Forget the files that are gone</Button></div>}
            </Part>}

            {draft && <form onSubmit={e => { e.preventDefault(); save.mutate(draft); }}><Part title="Scanning and storage">
                <div className="grid gap-5 sm:grid-cols-2">
                    <Field label="Look for new comics every" type="number" min={0} max={720} value={draft.scan_hours} onChange={e => set({scan_hours: Number(e.target.value)})} hint="Hours. 0 scans only when you ask."/>
                    <Field label="Space for prepared pictures" type="number" min={256} step={256} value={draft.cache_mb} onChange={e => set({cache_mb: Number(e.target.value)})} hint="MB, for covers and pages in smaller sizes"/>
                    <Choice label="Downloaded comics go to" value={draft.download_library ?? ""} onChange={e => set({download_library: Number(e.target.value) || null})}><option value="">The first folder</option>{folders.data?.map(f => <option key={f.id} value={f.id}>{f.name}</option>)}</Choice>
                </div>
                <div><Button type="submit" look="primary" busy={save.isPending}>Save</Button></div>
            </Part></form>}

            <FolderPicker open={adding} close={() => setAdding(false)} title="Where are your comics?" pick={path => act.mutate({path: "/libraries", body: {path, name: fileName(path.replace(/[\\/]+$/, "")) || path}})}/>
            <Modal open={!!removing} close={() => setRemoving(null)} title={`Remove ${removing?.name}?`} footer={<><Button onClick={() => setRemoving(null)}>Keep it</Button><Button look="danger" busy={act.isPending} onClick={() => act.mutate({path: `/libraries/${removing!.id}`, method: "DELETE"})}>Remove</Button></>}><p>Its comics disappear from Trixtr. The files stay where they are.</p></Modal>
            {filing && <Refile open close={() => setFiling(null)} start={{series: "", number: null, kind: "issue", title: null}} busy={act.isPending} save={f => act.mutate({path: `/issues/${filing.issue_id}/refile`, body: f})}/>}
        </>
    );
}

/* ── Comic databases ── */
export function Databases()
{
    const settings = useApi<GeneralSettings>("/settings"), m = settings.data?.metadata;
    const [key, setKey] = useState(""), [name, setName] = useState<string | null>(null), [password, setPassword] = useState("");
    const save = useAction((metadata: unknown) => api("/settings", {method: "PUT", body: {metadata}}), {refresh: ["settings"], done: () => { setKey(""); setPassword(""); toast.success("Saved"); }});
    const test = useAction((source: string) => api<{ found: number }>(`/settings/metadata/test/${source}`, {method: "POST"}), {done: () => { toast.success("It works"); }});
    if (settings.error) return <Failed error={settings.error}/>;
    if (!m) return <Loading/>;
    const out = (url: string, text: string) => <a href={url} target="_blank" rel="noreferrer" className="text-accent-high hover:underline">{text}</a>;
    return (
        <>
            <p className="mb-7 max-w-xl text-mute">Names, covers, descriptions, creators and lists of issues come from these. Without them Trixtr uses what the files say.</p>
            <form onSubmit={e => { e.preventDefault(); save.mutate({comicvine_key: key}); }}><Part title="Comic Vine" note={<>Needs a free key. Sign in and copy it from {out("https://comicvine.gamespot.com/api/", "comicvine.gamespot.com/api")}.</>}>
                <div className="max-w-md"><Field label="API key" type="password" autoComplete="off" placeholder={m.has_comicvine_key ? "Saved. Type to replace it" : ""} value={key} onChange={e => setKey(e.target.value)}/></div>
                <div className="flex flex-wrap gap-3"><Button type="submit" look="primary" busy={save.isPending} disabled={!key.trim()}>Save</Button>{m.has_comicvine_key && <><Button busy={test.isPending && test.variables === "comicvine"} onClick={() => test.mutate("comicvine")}>Test</Button><Button look="danger" onClick={() => save.mutate({forget_comicvine: true})}>Forget key</Button></>}</div>
            </Part></form>
            <form onSubmit={e => { e.preventDefault(); save.mutate({metron_username: name ?? m.metron_username, metron_password: password}); }}><Part title="Metron" note={<>Optional second source, asked when Comic Vine has no answer. Make a free account at {out("https://metron.cloud", "metron.cloud")}.</>}>
                <div className="grid max-w-md gap-5"><Field label="Username" autoComplete="off" value={name ?? m.metron_username} onChange={e => setName(e.target.value)}/><Field label="Password" type="password" autoComplete="new-password" placeholder={m.has_metron_password ? "Saved. Type to replace it" : ""} value={password} onChange={e => setPassword(e.target.value)}/></div>
                <div className="flex flex-wrap gap-3"><Button type="submit" look="primary" busy={save.isPending}>Save</Button>{m.has_metron_password && <><Button busy={test.isPending && test.variables === "metron"} onClick={() => test.mutate("metron")}>Test</Button><Button look="danger" onClick={() => { setName(null); save.mutate({forget_metron: true}); }}>Forget account</Button></>}</div>
            </Part></form>
        </>
    );
}

/* ── Panels ── */
export function Panels()
{
    const status = useApi<PanelStatus>("/panels/status", {every: 2000}), {draft, save} = useSettings("reader"), d = status.data;
    const get = useAction(() => api("/panels/model", {method: "POST"}), {refresh: ["panels"]});
    if (!d) return status.error ? <Failed error={status.error}/> : <Loading/>;
    return (
        <>
            <Part title="Panel finder" note="Guided reading needs to know where the panels are. Trixtr can find them by the white space between them, or with PanelGlide, a model that recognizes them on most pages. It runs on this computer; your comics are never sent anywhere.">
                {d.installed ? <p>PanelGlide is installed.</p> : d.download.running ? <div role="status" className="grid max-w-md gap-2"><span>Downloading, {size(d.download.done)} of {size(d.size)}</span><Bar value={100 * d.download.done / d.size} label="Download"/></div>
                    : <div className="grid justify-items-start gap-3"><p>PanelGlide isn't installed, so panels are found by the white space only.</p><Button look="primary" icon="download" busy={get.isPending} onClick={() => get.mutate()}>Download it ({size(d.size)})</Button><p className="text-sm break-all text-mute">From {new URL(d.url).host}. Apache 2.0 license, trained with Manga109-s.</p></div>}
                {d.download.error && <p className="text-bad">{d.download.error}</p>}
            </Part>
            <Part title="Preparing pages">
                {draft && <Toggle label="Find panels ahead of time" hint="Uses the processor for a while after comics are added. When off, panels are found as you read." on={draft.prepare} disabled={save.isPending} change={prepare => save.mutate({prepare})}/>}
                {d.pages > 0 && <div className="grid max-w-md gap-2"><Bar value={100 * d.found / d.pages} label="Pages prepared"/><p className="text-sm text-mute">{d.found.toLocaleString()} of {count(d.pages, "page")} done{d.found > 0 && `. ${Math.round(100 * d.confident / d.found)}% are shown panel by panel, the rest whole`}.</p></div>}
            </Part>
        </>
    );
}

/* ── Following ── */
export function Following()
{
    const {query, draft, set, save} = useSettings("follow");
    if (!draft) return query.error ? <Failed error={query.error}/> : <Loading/>;
    return (
        <form className="grid max-w-md gap-5" onSubmit={e => { e.preventDefault(); save.mutate(draft); }}>
            <Field label="Look at new releases every" type="number" min={5} max={1440} value={draft.feed_minutes} onChange={e => set({feed_minutes: Number(e.target.value)})} hint="Minutes"/>
            <Field label="Repeat searches a day" type="number" min={0} max={1000} value={draft.daily_searches} onChange={e => set({daily_searches: Number(e.target.value)})} hint="Missing issues are searched for as soon as you add a series. This is how many that weren't found are searched for again each day. 0 stops all automatic searching."/>
            <Field label="Download without asking from a score of" type="number" min={50} max={100} value={draft.auto_score} onChange={e => set({auto_score: Number(e.target.value)})} hint="Out of 100. Less certain releases wait under Downloads for your OK."/>
            <div><Button type="submit" look="primary" busy={save.isPending}>Save</Button></div>
        </form>
    );
}

/* ── Background tasks ── */
export function Tasks()
{
    const tasks = useApi<TaskView[]>("/tasks", {every: 3000});
    const run = useAction((key: string) => api(`/tasks/${key}/run`, {method: "POST"}), {refresh: ["tasks"]});
    if (!tasks.data) return tasks.error ? <Failed error={tasks.error}/> : <Loading/>;
    return <>{tasks.data.map(t => <div key={t.key} className="item flat">
        <div className="min-w-0"><b className="font-semibold">{t.name}</b><p className="text-sm text-mute">{t.description}</p>
            <p className={`text-sm ${t.last_error ? "text-bad" : "text-mute"}`}>{t.running_since ? "Running now" : t.off ? "Off" : t.last_error ?? [t.last_finished ? `Ran ${ago(t.last_finished)}` : "Not run yet", t.next_at && `next ${ago(t.next_at)}`].filter(Boolean).join(", ")}</p>
            {t.log.length > 0 && <details className="text-sm text-mute"><summary className="cursor-pointer">Log</summary>{t.log.map((l, i) => <p key={i} className={l.level === "error" ? "text-bad" : ""}>{new Date(l.at * 1000).toLocaleString()}: {l.message}</p>)}</details>}</div>
        <div className="side">{t.runnable && <Button small disabled={t.off || !!t.running_since || run.isPending} onClick={() => run.mutate(t.key)}>Run now</Button>}</div>
    </div>)}</>;
}
