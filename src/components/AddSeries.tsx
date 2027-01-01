import {useEffect, useState} from "react";
import {useNavigate} from "react-router-dom";
import {api, databaseImage, ISSUES, useAction, useApi, useUser} from "../lib/api";
import {count} from "../lib/format";
import type {RunHit} from "../lib/types";
import {Cover} from "./Cards";
import {Button, Failed, Loading, Modal, Toggle} from "./ui";

/** Search the comic databases for a run and pick one. */
export function PickRun({start, pick, busy, verb}: { start: string; pick: (hit: RunHit) => void; busy?: string | null; verb: string })
{
    const [text, setText] = useState(start), [q, setQ] = useState(start);
    const found = useApi<RunHit[]>(q.trim() ? `/metadata/search?q=${encodeURIComponent(q.trim())}` : null, {stale: 600_000});
    return (
        <div className="grid gap-4">
            <form className="flex gap-3" onSubmit={e => { e.preventDefault(); setQ(text); }}>
                <input className="box" type="search" autoFocus aria-label="Name of the series" placeholder="Name of the series" value={text} onChange={e => setText(e.target.value)}/>
                <Button type="submit" icon="search">Search</Button>
            </form>
            {q.trim() && found.isPending && <Loading/>}
            {found.error && <Failed error={found.error}/>}
            {found.data?.length === 0 && <p className="text-mute">No run has that name. Try fewer words.</p>}
            <div>
                {found.data?.map(hit => <div key={hit.run.source_id} className="item">
                    <div className="art"><Cover src={hit.run.cover_url && databaseImage(hit.run.cover_url)} name=""/></div>
                    <div className="min-w-0"><b className="font-semibold">{hit.run.name}{hit.run.year && ` (${hit.run.year})`}</b><p className="text-sm text-mute">{[hit.run.publisher, hit.run.issue_count !== null && count(hit.run.issue_count, "issue")].filter(Boolean).join(", ")}</p></div>
                    <div className="side"><Button small look={hit.here ? undefined : "primary"} busy={busy === hit.run.source_id} disabled={!!busy} onClick={() => pick(hit)}>{hit.here && verb === "Add" ? "Open" : verb}</Button></div>
                </div>)}
            </div>
        </div>
    );
}

export default function AddSeries({open, close, start = ""}: { open: boolean; close: () => void; start?: string })
{
    const user = useUser(), navigate = useNavigate(), downloads = user.downloads;
    const [follow, setFollow] = useState(true), [backlog, setBacklog] = useState(false);
    useEffect(() => { if (open) { setFollow(true); setBacklog(false); } }, [open]);
    const go = (series: number) => { close(); navigate(`/series/${series}`); };
    const add = useAction(async (hit: RunHit) =>
    {
        const made = await api<{ run: number; series: number }>("/metadata/add", {body: {source_id: hit.run.source_id}});
        if (follow && downloads) await api(`/runs/${made.run}/follow`, {body: {backlog}});
        return made;
    }, {refresh: ISSUES, done: r => go(r.series)});
    return (
        <Modal open={open} close={close} title="Add a series" size="lg">
            {downloads && <div className="grid gap-3">
                <Toggle label="Follow it" hint="Download new issues as they come out" on={follow} change={setFollow}/>
                {follow && <Toggle label="Also get the issues already out" on={backlog} change={setBacklog}/>}
            </div>}
            <PickRun key={`${open}${start}`} start={start} verb="Add" busy={add.isPending ? add.variables.run.source_id : null} pick={hit => hit.here ? go(hit.here.series) : add.mutate(hit)}/>
        </Modal>
    );
}
