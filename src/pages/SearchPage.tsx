import {useEffect, useState} from "react";
import {Link, useSearchParams} from "react-router-dom";
import AddSeries from "../components/AddSeries";
import {IssueCard, SeriesCard} from "../components/Cards";
import {Button, Empty, Failed, Loading} from "../components/ui";
import {useApi, useUser} from "../lib/api";
import type {Named, SearchData} from "../lib/types";

const Names = ({title, list, by}: { title: string; list: Named[]; by: string }) => list.length > 0 && (
    <section className="mt-10"><h2 className="mb-4 text-[26px]">{title}</h2><div className="flex flex-wrap gap-2">{list.map(n => <Link key={n.id} to={`/library?${by}=${n.id}`} className="chip-button grid place-items-center">{n.name}</Link>)}</div></section>
);

export default function SearchPage()
{
    const user = useUser();
    const [params, setParams] = useSearchParams(), q = params.get("q") ?? "";
    const [text, setText] = useState(q), [adding, setAdding] = useState(false);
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
            {nothing && <Empty title="Not in your library" action={user.library && <Button icon="plus" onClick={() => setAdding(true)}>Look it up to add it</Button>}>{`Nothing here is called "${q}".`}</Empty>}
            {d && d.series.length > 0 && <section className="mt-10"><h2 className="mb-4 text-[26px]">Series</h2><div className="covers">{d.series.map(s => <SeriesCard key={s.id} series={s}/>)}</div></section>}
            {d && d.issues.length > 0 && <section className="mt-10"><h2 className="mb-4 text-[26px]">Issues</h2><div className="covers">{d.issues.map(i => <IssueCard key={i.id} issue={i}/>)}</div></section>}
            {d && <><Names title="Creators" list={d.people} by="person"/><Names title="Characters, genres and arcs" list={d.tags} by="tag"/></>}
            <AddSeries open={adding} close={() => setAdding(false)} start={q}/>
        </main>
    );
}
