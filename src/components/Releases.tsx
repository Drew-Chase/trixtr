import {toast} from "@heroui/react";
import {useState} from "react";
import {api, ISSUES, useAction} from "../lib/api";
import {ago, size} from "../lib/format";
import type {Judged, Release} from "../lib/types";
import DownloadBar from "./DownloadBar";
import {Button} from "./ui";

/** Releases from the indexers, each with a button to download it. */
export function Releases({list, issue, done}: { list: (Partial<Judged> & { release: Release })[]; issue?: number; done?: () => void })
{
    // What was taken from this list, by its job in the queue
    const [jobs, setJobs] = useState<Record<string, string>>({});
    const grab = useAction((r: Release) => api<{ job: string }>("/grab", {body: {id: r.id, issue}}), {refresh: [...ISSUES, "usenet", "downloading"], done: (x, r) => { setJobs(j => ({...j, [r.id]: x.job})); toast.success("Added to the queue", {description: r.title}); done?.(); }});
    return (
        <div>
            {list.map(({release: r, judged}) => <div key={r.id} className="item flat">
                <div className="min-w-0">
                    <b className={`font-semibold break-words ${judged?.rejected ? "text-mute" : ""}`}>{r.title}</b>
                    <p className="text-sm text-mute">{[r.indexer, size(r.size), r.published && ago(r.published), r.grabs !== null && `${r.grabs} downloads`].filter(Boolean).join(", ")}</p>
                    {judged && <p className="text-sm text-mute">{judged.rejected ?? [`Score ${judged.score}`, ...judged.reasons].join(", ")}</p>}
                    {jobs[r.id] && <DownloadBar job={jobs[r.id]} name={r.title}/>}
                </div>
                <div className="side"><Button small icon="download" look={judged?.rejected ? undefined : "primary"} busy={grab.isPending && grab.variables.id === r.id} disabled={grab.isPending} onClick={() => grab.mutate(r)}>{judged?.rejected ? "Get anyway" : "Get"}</Button></div>
            </div>)}
        </div>
    );
}
