import {useInfiniteQuery} from "@tanstack/react-query";
import {useEffect, useRef, useState} from "react";
import {useSearchParams} from "react-router-dom";
import AddSeries from "../components/AddSeries";
import {SeriesCard} from "../components/Cards";
import {Button, Empty, Failed, Head, Loading} from "../components/ui";
import {api, useUser} from "../lib/api";
import type {LibraryPage as PageData} from "../lib/types";

const SHOW = [["", "All"], ["unread", "Unread"], ["reading", "Reading"], ["followed", "Followed"], ["missing", "Missing issues"]];

export default function LibraryPage()
{
    const user = useUser();
    const [params, setParams] = useSearchParams(), [adding, setAdding] = useState(false);
    const text = params.toString();
    const library = useInfiniteQuery({
        queryKey: ["library", text],
        queryFn: ({pageParam, signal}) => api<PageData>(`/library?${text}&offset=${pageParam}`, {signal}),
        initialPageParam: 0,
        getNextPageParam: (last, all) => last.more ? all.reduce((n, p) => n + p.series.length, 0) : undefined
    });
    const end = useRef<HTMLDivElement>(null), {fetchNextPage, hasNextPage} = library;
    useEffect(() =>
    {
        if (!end.current || !hasNextPage) return;
        const watch = new IntersectionObserver(e => { if (e[0].isIntersecting) void fetchNextPage(); }, {rootMargin: "800px"});
        watch.observe(end.current);
        return () => watch.disconnect();
    }, [fetchNextPage, hasNextPage, library.data]);

    const set = (key: string, value: string) => setParams(p => { if (value) p.set(key, value); else p.delete(key); return p; }, {replace: true});
    const first = library.data?.pages[0], series = library.data?.pages.flatMap(p => p.series) ?? [];
    const filtered = [...params.keys()].some(k => k !== "sort");
    return (
        <main className="page max-w-none!">
            <Head title={first?.label ?? params.get("publisher") ?? "Library"}>
                {user.library && <Button icon="plus" onClick={() => setAdding(true)}>Add a series</Button>}
            </Head>
            <div className="mb-7 flex flex-wrap items-center gap-3">
                <div className="flex flex-wrap gap-2" role="group" aria-label="Show">
                    {SHOW.map(([key, name]) => <button key={key} type="button" className="chip-button" aria-pressed={(params.get("show") ?? "") === key} onClick={() => set("show", key)}>{name}</button>)}
                </div>
                <div className="flex flex-wrap gap-3 md:ml-auto">
                    <input className="box w-44!" type="search" aria-label="Filter by name" placeholder="Filter by name" defaultValue={params.get("q") ?? ""} onChange={e => set("q", e.target.value)}/>
                    {(first?.publishers.length ?? 0) > 1 && <select className="box w-44!" aria-label="Publisher" value={params.get("publisher") ?? ""} onChange={e => set("publisher", e.target.value)}><option value="">Every publisher</option>{first!.publishers.map(p => <option key={p}>{p}</option>)}</select>}
                    <select className="box w-44!" aria-label="Sort by" value={params.get("sort") ?? ""} onChange={e => set("sort", e.target.value)}><option value="">By name</option><option value="added">Recently added</option><option value="year">Newest run</option><option value="size">Most comics</option></select>
                </div>
            </div>
            {library.isPending ? <Loading/> : library.error ? <Failed error={library.error} retry={() => void library.refetch()}/>
                : series.length ? <div className="covers">{series.map(s => <SeriesCard key={s.id} series={s}/>)}</div>
                    : <Empty title={filtered ? "Nothing fits" : "No comics yet"} action={filtered && <Button onClick={() => setParams({})}>Show everything</Button>}>{filtered ? "No series matches these filters." : "Comics appear here as the scan finds them."}</Empty>}
            <div ref={end}/>
            {library.isFetchingNextPage && <Loading/>}
            <AddSeries open={adding} close={() => setAdding(false)}/>
        </main>
    );
}
