import {toast} from "@heroui/react";
import {useEffect, useState} from "react";
import {Button, Failed, Field, Loading, Modal, Toggle} from "../../components/ui";
import {api, useAction, useApi} from "../../lib/api";
import {count} from "../../lib/format";
import type {Indexer, NewsServer, UsenetSettings} from "../../lib/types";
import {FolderPicker, Part} from "./General";

const number = (text: string) => text.trim() === "" ? null : Number(text);

/* ── Indexers ── */
const INDEXER: Indexer = {name: "", url: "", api_path: "/api", api_key: "", categories: [7030], priority: 25, enabled: true, api_limit: null, grab_limit: null};

export function IndexerSettings()
{
    const list = useApi<Indexer[]>("/indexers");
    const [form, setForm] = useState<{ at: number; value: Indexer } | null>(null);
    const save = useAction((all: Indexer[]) => api("/indexers", {method: "PUT", body: all}), {refresh: ["indexers"], done: () => { setForm(null); toast.success("Saved"); }});
    const test = useAction((i: Indexer) => api("/indexers/test", {body: i}), {done: () => { toast.success("It works"); }});
    if (!list.data) return list.error ? <Failed error={list.error}/> : <Loading/>;
    const all = list.data, v = form?.value, set = (change: Partial<Indexer>) => setForm(f => f && {...f, value: {...f.value, ...change}});
    const replace = (at: number, value: Indexer | null) => value === null ? all.filter((_, i) => i !== at) : at < all.length ? all.map((o, i) => i === at ? value : o) : [...all, value];
    return (
        <>
            <p className="mb-5 max-w-xl text-mute">Where Trixtr searches for comics. Any Newznab indexer works, such as NZBGeek.</p>
            {all.map((ix, i) => <div key={ix.id} className="item flat"><div className="min-w-0"><b className="font-semibold">{ix.name}</b><p className="text-sm break-all text-mute">{ix.url}{!ix.enabled && ", off"}{!ix.has_api_key && ", no API key"}</p></div><div className="side"><Button small onClick={() => setForm({at: i, value: {...ix, api_key: ""}})}>Edit</Button></div></div>)}
            <div className="mt-5 flex flex-wrap gap-3">
                {!all.some(i => i.url.includes("nzbgeek")) && <Button look={all.length ? undefined : "primary"} icon="plus" onClick={() => setForm({at: all.length, value: {...INDEXER, name: "NZBGeek", url: "https://api.nzbgeek.info"}})}>Add NZBGeek</Button>}
                <Button icon="plus" onClick={() => setForm({at: all.length, value: INDEXER})}>Add another indexer</Button>
            </div>
            <Modal open={!!form} close={() => setForm(null)} title={form && form.at < all.length ? "Edit indexer" : "Add an indexer"}>
                {form && v && <form className="grid gap-5" onSubmit={e => { e.preventDefault(); save.mutate(replace(form.at, v)); }}>
                    <Field label="Name" required value={v.name} onChange={e => set({name: e.target.value})}/>
                    <Field label="Address" type="url" required value={v.url} onChange={e => set({url: e.target.value})}/>
                    <Field label="API key" type="password" autoComplete="off" placeholder={v.has_api_key ? "Saved. Type to replace it" : ""} hint="On your account page at the indexer" value={v.api_key ?? ""} onChange={e => set({api_key: e.target.value})}/>
                    <details><summary className="cursor-pointer font-semibold">More</summary><div className="mt-4 grid grid-cols-2 gap-5">
                        <Field label="Searches a day" type="number" min={1} placeholder="No limit" value={v.api_limit ?? ""} onChange={e => set({api_limit: number(e.target.value)})}/>
                        <Field label="Downloads a day" type="number" min={1} placeholder="No limit" value={v.grab_limit ?? ""} onChange={e => set({grab_limit: number(e.target.value)})}/>
                        <Field label="Priority" type="number" min={1} max={50} hint="1 is asked first" value={v.priority} onChange={e => set({priority: Number(e.target.value)})}/>
                        <Field label="API path" value={v.api_path} onChange={e => set({api_path: e.target.value})}/>
                        <Field label="Categories" hint="7030 is comics" value={v.categories.join(", ")} onChange={e => set({categories: e.target.value.split(/[^\d]+/).filter(Boolean).map(Number)})}/>
                    </div></details>
                    <Toggle label="Use it" on={v.enabled} change={enabled => set({enabled})}/>
                    <div className="flex flex-wrap gap-3"><Button type="submit" look="primary" busy={save.isPending}>Save</Button><Button busy={test.isPending} onClick={() => test.mutate(v)}>Test</Button>{form.at < all.length && <Button look="danger" onClick={() => save.mutate(replace(form.at, null))}>Remove</Button>}</div>
                </form>}
            </Modal>
        </>
    );
}

/* ── Downloader ── */
const SERVER: NewsServer = {name: "", host: "", port: 563, tls: true, username: "", password: "", connections: 8, priority: 0, enabled: true};

export function DownloadSettings()
{
    const query = useApi<UsenetSettings>("/usenet/settings"), tools = useApi<{ par2: string | null; sevenzip: string | null }>("/usenet/tools").data;
    const [draft, setDraft] = useState<UsenetSettings | null>(null), [form, setForm] = useState<{ at: number; value: NewsServer } | null>(null), [picking, setPicking] = useState<"incomplete_dir" | "complete_dir" | "watch_dir" | null>(null);
    useEffect(() => { if (query.data) setDraft(query.data); }, [query.data]);
    const save = useAction((all: UsenetSettings) => api("/usenet/settings", {method: "PUT", body: all}), {refresh: ["usenet"], done: () => { setForm(null); toast.success("Saved"); }});
    const test = useAction((s: NewsServer) => api<{ success: boolean; message: string }>("/usenet/servers/test", {body: s}), {done: r => { if (r.success) toast.success("It works"); else toast.danger(r.message); }});
    if (!draft || !query.data) return query.error ? <Failed error={query.error}/> : <Loading/>;
    const saved = query.data, v = form?.value;
    const put = (change: Partial<UsenetSettings>) => setDraft({...draft, ...change}), set = (change: Partial<NewsServer>) => setForm(f => f && {...f, value: {...f.value, ...change}});
    // The first server turns the downloader on, which is why it was added
    const servers = (at: number, value: NewsServer | null) =>
    {
        const all = value === null ? saved.servers.filter((_, i) => i !== at) : at < saved.servers.length ? saved.servers.map((o, i) => i === at ? value : o) : [...saved.servers, value];
        save.mutate({...saved, servers: all, enabled: all.length > 0 && (saved.enabled || !saved.servers.length)});
    };
    const folder = (key: "incomplete_dir" | "complete_dir" | "watch_dir", label: string, hint: string) =>
        <div className="flex items-end gap-3"><div className="min-w-0 flex-1"><Field label={label} hint={hint} value={draft[key]} placeholder={key === "watch_dir" ? "None" : "In Trixtr's own folder"} onChange={e => put({[key]: e.target.value})}/></div><Button icon="folder" className="mb-6.5" onClick={() => setPicking(key)}>Pick</Button></div>;
    return (
        <>
            <Part title="Usenet servers" note="From your Usenet provider. A second one can fill in what the first is missing.">
                <div>{saved.servers.map((s, i) => <div key={s.id} className="item flat"><div className="min-w-0"><b className="font-semibold">{s.name || s.host}</b><p className="text-sm text-mute">{[s.host, count(s.connections, "connection"), s.priority > 0 && "fills gaps", !s.enabled && "off"].filter(Boolean).join(", ")}</p></div><div className="side"><Button small onClick={() => setForm({at: i, value: {...s, password: ""}})}>Edit</Button></div></div>)}</div>
                <div><Button look={saved.servers.length ? undefined : "primary"} icon="plus" onClick={() => setForm({at: saved.servers.length, value: {...SERVER, priority: saved.servers.length ? 1 : 0}})}>Add a server</Button></div>
            </Part>
            <form onSubmit={e => { e.preventDefault(); save.mutate(draft); }}><Part title="Downloading">
                <Toggle label="Use the downloader" on={draft.enabled} change={enabled => put({enabled})}/>
                <div className="grid max-w-xl gap-5">
                    {folder("incomplete_dir", "While downloading", "Comics move to the library once they're finished")}
                    {folder("complete_dir", "Finished, before filing", "Kept there if Trixtr can't tell which comic it is")}
                    {folder("watch_dir", "Pick up NZB files from", "NZB files put there are added to the queue, then deleted")}
                    <div className="grid grid-cols-2 gap-5">
                        <Field label="Speed limit" type="number" min={0} step="any" hint={draft.speed_limit.unit === "percent" ? "Percent of your line, 0 for none" : "MB/s, 0 for none"} value={draft.speed_limit.value} onChange={e => put({speed_limit: {...draft.speed_limit, value: Number(e.target.value)}})}/>
                        <Field label="Keep free on the disk" type="number" min={0} hint="GB" value={draft.min_free_gb} onChange={e => put({min_free_gb: Number(e.target.value)})}/>
                    </div>
                </div>
                {tools && <div className="grid max-w-xl gap-5">
                    <Field label="par2" value={draft.post.par2_path} placeholder={tools.par2 ?? "Not found"} onChange={e => put({post: {...draft.post, par2_path: e.target.value}})}
                           hint={tools.par2 ? "Repairs damaged downloads" : "Repairs damaged downloads. Without it, a download with missing parts fails. Install par2cmdline, or enter where par2 is."}/>
                    <Field label="7-Zip" value={draft.post.sevenzip_path} placeholder={tools.sevenzip ?? "Not found"} onChange={e => put({post: {...draft.post, sevenzip_path: e.target.value}})} hint="Opens the few archives Trixtr can't open itself"/>
                </div>}
                <div><Button type="submit" look="primary" busy={save.isPending}>Save</Button></div>
            </Part></form>
            <FolderPicker open={!!picking} close={() => setPicking(null)} pick={path => { put({[picking!]: path}); setPicking(null); }}/>
            <Modal open={!!form} close={() => setForm(null)} title={form && form.at < saved.servers.length ? "Edit server" : "Add a server"}>
                {form && v && <form className="grid gap-5" onSubmit={e => { e.preventDefault(); servers(form.at, v); }}>
                    <Field label="Host" required placeholder="news.example.com" value={v.host} onChange={e => set({host: e.target.value})}/>
                    <div className="grid grid-cols-2 gap-5"><Field label="Port" type="number" min={1} max={65535} required value={v.port} onChange={e => set({port: Number(e.target.value)})}/><Field label="Connections" type="number" min={1} max={100} required hint="Your plan says how many" value={v.connections} onChange={e => set({connections: Number(e.target.value)})}/></div>
                    <Field label="Username" autoComplete="off" value={v.username} onChange={e => set({username: e.target.value})}/>
                    <Field label="Password" type="password" autoComplete="new-password" placeholder={v.has_password ? "Saved. Type to replace it" : ""} value={v.password ?? ""} onChange={e => set({password: e.target.value})}/>
                    <Toggle label="Encrypted connection" on={v.tls} change={tls => set({tls, port: v.port === 563 && !tls ? 119 : v.port === 119 && tls ? 563 : v.port})}/>
                    <Toggle label="Only fill in what other servers are missing" on={v.priority > 0} change={on => set({priority: on ? 1 : 0})}/>
                    <Toggle label="Use it" on={v.enabled} change={enabled => set({enabled})}/>
                    <div className="flex flex-wrap gap-3"><Button type="submit" look="primary" busy={save.isPending}>Save</Button><Button busy={test.isPending} onClick={() => test.mutate(v)}>Test</Button>{form.at < saved.servers.length && <Button look="danger" onClick={() => servers(form.at, null)}>Remove</Button>}</div>
                </form>}
            </Modal>
        </>
    );
}
