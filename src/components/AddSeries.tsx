import {useEffect, useState} from "react";
import {useNavigate} from "react-router-dom";
import {databaseImage, useApi, useUser} from "../lib/api";
import {count} from "../lib/format";
import type {FoundRuns, RunHit} from "../lib/types";
import {Cover} from "./Cards";
import {FollowChoice, useAddRun} from "./Discover";
import {Button, Failed, Loading, Modal} from "./ui";

/** Search the comic databases for a run and pick one. */
export function PickRun({start, pick, busy, verb}: { start: string; pick: (hit: RunHit) => void; busy?: string | null; verb: string })
{
    const [text, setText] = useState(start), [q, setQ] = useState(start), [metron, setMetron] = useState(false);
    const found = useApi<FoundRuns>(q.trim() ? `/metadata/search?q=${encodeURIComponent(q.trim())}${metron ? "&source=metron" : ""}` : null, {stale: 600_000});
    const runs = found.data?.runs;
    return (
        <div className="grid gap-4">
            <form className="flex gap-3" onSubmit={e => { e.preventDefault(); setQ(text); setMetron(false); }}>
                <input className="box" type="search" autoFocus aria-label="Name of the series" placeholder="Name of the series" value={text} onChange={e => setText(e.target.value)}/>
                <Button type="submit" icon="search">Search</Button>
            </form>
            {q.trim() && found.isPending && <Loading/>}
            {found.error && <Failed error={found.error}/>}
            {runs?.length === 0 && <p className="text-mute">No run has that name. Try fewer words.</p>}
            <div>
                {runs?.map(hit => <div key={hit.run.source_id} className="item">
                    <div className="art"><Cover src={hit.run.cover_url && databaseImage(hit.run.cover_url)} name=""/></div>
                    <div className="min-w-0"><b className="font-semibold">{hit.run.name}{hit.run.year && ` (${hit.run.year})`}</b><p className="text-sm text-mute">{[hit.run.publisher, hit.run.issue_count !== null && count(hit.run.issue_count, "issue")].filter(Boolean).join(", ")}</p></div>
                    <div className="side"><Button small look={hit.here ? undefined : "primary"} busy={busy === hit.run.source_id} disabled={!!busy} onClick={() => pick(hit)}>{hit.here && verb === "Add" ? "Open" : verb}</Button></div>
                </div>)}
            </div>
            {(metron || found.data?.metron) && <p className="text-mute">{metron ? "These are from Metron." : "Not the one you mean?"} <button type="button" className="cursor-pointer font-semibold text-accent-high hover:underline" onClick={() => setMetron(!metron)}>{metron ? "Search Comic Vine" : "Search Metron instead"}</button></p>}
        </div>
    );
}

export default function AddSeries({open, close, start = ""}: { open: boolean; close: () => void; start?: string })
{
    const user = useUser(), navigate = useNavigate(), downloads = user.downloads;
    const [follow, setFollow] = useState(true), [backlog, setBacklog] = useState(true);
    useEffect(() => { if (open) { setFollow(true); setBacklog(true); } }, [open]);
    const go = (series: number) => { close(); navigate(`/series/${series}`); };
    const add = useAddRun(go);
    return (
        <Modal open={open} close={close} title="Add a series" size="lg">
            {downloads && <FollowChoice {...{follow, setFollow, backlog, setBacklog}}/>}
            <PickRun key={`${open}${start}`} start={start} verb="Add" busy={add.isPending ? add.variables.hit.run.source_id : null} pick={hit => hit.here ? go(hit.here.series) : add.mutate({hit, follow: follow && downloads, backlog})}/>
        </Modal>
    );
}
