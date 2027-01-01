import {useState} from "react";
import {useNavigate} from "react-router-dom";
import {api, databaseImage, ISSUES, useAction, useApi, useUser} from "../lib/api";
import {toast} from "@heroui/react";
import {count, date} from "../lib/format";
import type {DiscoverData, DiscoverItem, RunHit} from "../lib/types";
import {Cover, Strip} from "./Cards";
import {Button, Modal, Toggle} from "./ui";

/** Put a run of the comic databases in the library, and follow it when asked to. */
export function useAddRun(done: (series: number) => void)
{
    return useAction(async ({hit, follow, backlog}: { hit: RunHit; follow: boolean; backlog: boolean }) =>
    {
        const made = await api<{ run: number; series: number }>("/metadata/add", {body: {source_id: hit.run.source_id}});
        if (follow) await api(`/runs/${made.run}/follow`, {body: {backlog}});
        return made;
    }, {
        refresh: [...ISSUES, "discover", "metadata"], done: (r, {hit, follow, backlog}) =>
        {
            toast.success(`Added ${hit.run.name}`, {description: follow ? backlog ? "The issues already out are being searched for now." : "New issues are downloaded as they come out." : undefined});
            done(r.series);
        }
    });
}

/** What to download of a run that is being added. */
export function FollowChoice({follow, setFollow, backlog, setBacklog}: { follow: boolean; setFollow: (on: boolean) => void; backlog: boolean; setBacklog: (on: boolean) => void })
{
    return (
        <div className="grid gap-3">
            <Toggle label="Download new issues as they come out" on={follow} change={setFollow}/>
            {follow && <Toggle label="Download the issues already out" hint="Starts right away" on={backlog} change={setBacklog}/>}
        </div>
    );
}

const release = (hit: RunHit | DiscoverItem): DiscoverItem["issue"] | null => "issue" in hit ? hit.issue as DiscoverItem["issue"] : null;
const named = (hit: RunHit) => `${hit.run.name}${hit.run.year ? ` (${hit.run.year})` : ""}`;

/** What a run is about, with a button to add it. */
export function RunDialog({hit, close}: { hit: RunHit | DiscoverItem | null; close: () => void })
{
    const user = useUser(), navigate = useNavigate();
    const [follow, setFollow] = useState(true), [backlog, setBacklog] = useState(true);
    const go = (series: number) => { close(); navigate(`/series/${series}`); };
    const add = useAddRun(go);
    // Kept while the dialog fades out
    const [last, setLast] = useState(hit);
    if (hit && hit !== last) { setLast(hit); setFollow(true); setBacklog(true); }
    const shown = hit ?? last;
    if (!shown) return null;
    const {run} = shown, issue = release(shown), cover = issue?.cover_url ?? run.cover_url;
    return (
        <Modal open={!!hit} close={close} title={named(shown)} size="lg" footer={shown.here
            ? <Button look="primary" icon="books" onClick={() => go(shown.here!.series)}>Open in your library</Button>
            : user.library && <Button look="primary" icon="plus" busy={add.isPending} onClick={() => add.mutate({hit: shown, follow: follow && user.downloads, backlog})}>Add series</Button>}>
            <div className="grid grid-cols-[112px_minmax(0,1fr)] gap-5 md:grid-cols-[180px_minmax(0,1fr)]">
                <div><div className="art"><Cover src={cover && databaseImage(cover)} name={run.name}/></div></div>
                <div className="grid content-start gap-3">
                    <p className="text-mute">{[run.publisher, run.issue_count && count(run.issue_count, "issue")].filter(Boolean).join(", ")}</p>
                    {issue && <p>{`Issue ${issue.number}${issue.title ? `, ${issue.title}` : ""}: ${date(issue.store_date)}`}</p>}
                    <p className="max-h-56 overflow-y-auto whitespace-pre-line text-[#d5dcee]">{run.description ?? "There is no description of this series."}</p>
                </div>
            </div>
            {!shown.here && !user.library && <p className="text-mute">Ask an admin to add this series.</p>}
            {!shown.here && user.library && user.downloads && <FollowChoice {...{follow, setFollow, backlog, setBacklog}}/>}
        </Modal>
    );
}

export function RunCard({hit, open}: { hit: RunHit | DiscoverItem; open: () => void })
{
    const {run} = hit, issue = release(hit), cover = issue?.cover_url ?? run.cover_url;
    const note = issue ? `Issue ${issue.number}, ${date(issue.store_date)}` : [run.year, run.publisher, run.issue_count && count(run.issue_count, "issue")].filter(Boolean).join(", ");
    return (
        <button type="button" onClick={open} className="group block min-w-0 cursor-pointer text-left">
            <span className="art group-hover:-translate-y-1 group-hover:shadow-[0_0_0_3px_var(--accent)]">
                <Cover src={cover && databaseImage(cover)} name={run.name}/>
                {hit.here && <span className="badge read">In library</span>}
            </span>
            <b className="mt-2.5 block truncate font-semibold">{run.name}</b>
            <small className="block truncate text-[13px] text-mute">{note}</small>
        </button>
    );
}

/** What just came out and what is coming. The first time it takes the server a while to gather. */
export const useDiscover = () =>
{
    const [making, setMaking] = useState(false);
    const found = useApi<DiscoverData>("/discover", {every: making ? 4000 : false, stale: 600_000});
    const now = found.data?.state === "making" && !found.error;
    if (now !== making) setMaking(now);
    return found;
};

export function Discover({data, error, open}: { data?: DiscoverData; error: Error | null; open: (item: DiscoverItem) => void })
{
    const user = useUser();
    const note = error && !data?.rows.length ? `New comics couldn't be read: ${error.message}`
        : data?.state === "making" ? "Gathering what just came out. This takes about a minute the first time."
            : data?.state === "off" && user.admin ? "Add a Comic Vine key in Settings, Comic databases to see what just came out here."
                : null;
    return (
        <>
            {note && <p className="gutter mt-10 text-mute" role="status">{note}</p>}
            {data?.rows.map(row => <Strip key={row.key} title={row.title}>
                {row.items.map(item => <RunCard key={item.run.source_id} hit={item} open={() => open(item)}/>)}
            </Strip>)}
        </>
    );
}
