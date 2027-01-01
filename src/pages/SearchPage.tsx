import {useEffect, useState} from "react";
import {Link, useSearchParams} from "react-router-dom";
import {IssueCard, SeriesCard} from "../components/Cards";
import {RunCard, RunDialog} from "../components/Discover";
import {Button, Empty, Failed, Loading} from "../components/ui";
import {useApi, useUser} from "../lib/api";
import type {FoundRuns, Named, RunHit, SearchData} from "../lib/types";

const Names = ({title, list, by}: { title: string; list: Named[]; by: string }) => list.length > 0 && (
    <section className="mt-10"><h2 className="mb-4 text-[26px]">{title}</h2><div className="flex flex-wrap gap-2">{list.map(n => <Link key={n.id} to={`/library?${by}=${n.id}`} className="chip-button grid place-items-center">{n.name}</Link>)}</div></section>
);

/** Series to add, from the comic databases. They allow few questions, so it waits for typing to stop. */
function Elsewhere({q}: { q: string })
{
    const [asked, setAsked] = useState(""), [shown, setShown] = useState<RunHit | null>(null), [all, setAll] = useState(false);
    useEffect(() =>
    {
        const timer = setTimeout(() => { setAsked(q.length > 2 ? q : ""); setAll(false); }, 700);
        return () => clearTimeout(timer);
    }, [q]);
    const found = useApi<FoundRuns>(asked ? `/metadata/search?q=${encodeURIComponent(asked)}` : null, {stale: 600_000});
    const hits = found.data?.runs.filter(h => !h.here) ?? [];
    if (!asked) return null;
    return (
        <section className="mt-10">
            <h2 className="mb-4 text-[26px]">Series you can add</h2>
            {found.isPending && <Loading label="Searching the comic databases"/>}
            {found.error && <p className="text-mute">{found.error.message}</p>}
            {found.data && !hits.length && <p className="text-mute">The comic databases have nothing else by that name.</p>}
            <div className="covers">{hits.slice(0, all ? undefined : 12).map(h => <RunCard key={h.run.source_id} hit={h} open={() => setShown(h)}/>)}</div>
            {hits.length > 12 && !all && <div className="mt-6"><Button onClick={() => setAll(true)}>{`Show all ${hits.length}`}</Button></div>}
            <RunDialog hit={shown} close={() => setShown(null)}/>
        </section>
    );
}

export default function SearchPage()
{
    const user = useUser();
    const [params, setParams] = useSearchParams(), q = params.get("q") ?? "";
    const [text, setText] = useState(q);
    useEffect(() =>
    {
        const timer = setTimeout(() => setParams(text.trim() ? {q: text.trim()} : {}, {replace: true}), 250);
        return () => clearTimeout(timer);
    }, [text, setParams]);
    const found = useApi<SearchData>(q ? `/search?q=${encodeURIComponent(q)}` : null), d = found.data;
    const nothing = d && !d.series.length && !d.issues.length && !d.people.length && !d.tags.length;
    return (
        <main className="page max-w-none!">
            <input className="box h-14! rounded-full! px-6! text-lg" type="search" autoFocus aria-label="Search" placeholder="A series, an issue like Batman 50, a creator or a character" value={text} onChange={e => setText(e.target.value)}/>
            {q && found.isPending && <Loading/>}
            {found.error && <Failed error={found.error}/>}
            {nothing && (user.library ? <p className="mt-10 text-mute">{`Nothing in your library is called "${q}".`}</p> : <Empty title="Not in your library">{`Nothing here is called "${q}".`}</Empty>)}
            {d && d.series.length > 0 && <section className="mt-10"><h2 className="mb-4 text-[26px]">Series</h2><div className="covers">{d.series.map(s => <SeriesCard key={s.id} series={s}/>)}</div></section>}
            {d && d.issues.length > 0 && <section className="mt-10"><h2 className="mb-4 text-[26px]">Issues</h2><div className="covers">{d.issues.map(i => <IssueCard key={i.id} issue={i}/>)}</div></section>}
            {d && <><Names title="Creators" list={d.people} by="person"/><Names title="Characters, genres and arcs" list={d.tags} by="tag"/></>}
            {user.library && q && <Elsewhere q={q}/>}
        </main>
    );
}
