import {useQueryClient} from "@tanstack/react-query";
import {useEffect, useRef} from "react";
import {ISSUES, useApi} from "../lib/api";
import {DOING, duration} from "../lib/format";
import type {Download} from "../lib/types";
import {Bar} from "./ui";

/** How far a download is, below the comic it is for. Found by its issue, or by its job in the queue. */
export default function DownloadBar({issue, job, name}: { issue?: number; job?: string; name: string })
{
    const client = useQueryClient(), all = useApi<Download[]>("/downloading", {every: 2000, stale: 0});
    const mine = all.data?.find(d => job ? d.job === job : d.issue === issue);
    // Once it's gone from the list the comic is in the library, or couldn't be had: show which
    const gone = all.data !== undefined && !all.isFetching && !mine, told = useRef(false);
    useEffect(() =>
    {
        if (gone && !told.current) for (const key of [...ISSUES, "usenet", "review"]) void client.invalidateQueries({queryKey: [key]});
        told.current = gone;
    }, [gone, client]);
    if (gone && job) return <p className="mt-2 text-[13px] text-mute">No longer downloading</p>;
    const words = mine ? DOING[mine.status] ?? mine.status : "Downloading", moving = mine?.status === "downloading";
    return (
        <div className="mt-2 w-full">
            <Bar value={mine?.progress ?? 0} label={`Download of ${name}`}/>
            <p className="mt-1.5 truncate text-[13px] text-mute tabular-nums">{[moving ? `${Math.floor(mine.progress)}%` : words, moving && mine.eta !== null && `${duration(mine.eta)} left`].filter(Boolean).join(", ")}</p>
        </div>
    );
}
