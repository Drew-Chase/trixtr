import {useEffect, useState} from "react";
import {IssueCard, SeriesCard, Strip} from "../components/Cards";
import {Discover, RunDialog, useDiscover} from "../components/Discover";
import {Bar, Button, Empty, Failed, LinkButton, Loading} from "../components/ui";
import {databaseImage, issueCover, useApi, useUser} from "../lib/api";
import {label, status} from "../lib/format";
import type {DiscoverItem, Hero as HeroData, HomeData} from "../lib/types";

/** A wide panel from the comic, or its cover out of focus until one is found. */
function Backdrop({hero}: { hero: HeroData })
{
    const [plain, setPlain] = useState(false);
    const cover = issueCover(hero.issue, 960);
    return plain
        ? cover && <img src={cover} alt="" className="absolute inset-0 size-full scale-110 object-cover opacity-50 blur-2xl"/>
        : <img src={`/api/issues/${hero.issue.id}/banner?w=1600`} alt="" onError={() => setPlain(true)} className="absolute inset-0 size-full object-cover object-[50%_30%]"/>;
}

function Hero({heroes}: { heroes: HeroData[] })
{
    const [at, setAt] = useState(0), [held, setHeld] = useState(false);
    useEffect(() =>
    {
        if (heroes.length < 2 || held || matchMedia("(prefers-reduced-motion: reduce)").matches) return;
        const timer = setInterval(() => setAt(n => (n + 1) % heroes.length), 9000);
        return () => clearInterval(timer);
    }, [heroes.length, held]);
    const hero = heroes[at] ?? heroes[0];
    if (!hero) return null;
    const {issue} = hero, reading = issue.started && !issue.finished;
    return (
        <section aria-label="Featured" className="gutter relative flex h-[78vh] items-end overflow-hidden pb-7 md:h-[min(74vh,660px)] md:min-h-[470px] md:pb-14" onPointerEnter={() => setHeld(true)} onPointerLeave={() => setHeld(false)} onFocus={() => setHeld(true)} onBlur={() => setHeld(false)}>
            <div key={issue.id} className="absolute inset-0 [mask:linear-gradient(0deg,transparent_2%,#000_52%)]">
                <Backdrop hero={hero}/>
                <div className="absolute inset-0 bg-[linear-gradient(0deg,#07090fe6,#07090f33_80%)] md:bg-[linear-gradient(90deg,#07090fe6_8%,#07090f00_62%)]"/>
            </div>
            <div className="relative grid w-full max-w-[520px] gap-4">
                <h1 className="line-clamp-3 text-[clamp(48px,7vw,92px)] leading-[.9] font-extrabold uppercase">{issue.series}</h1>
                {hero.description && <p className="line-clamp-3 text-[17px] text-[#d5dcee]">{hero.description}</p>}
                <div>
                    {reading && <div className="mb-2"><Bar value={100 * (issue.page + 1) / Math.max(1, issue.pages)}/></div>}
                    <p className="text-sm text-[#b5bfd6]">{issue.kind === "issue" ? `Issue ${issue.number}` : label(issue)}, {status(issue).toLowerCase()}</p>
                </div>
                <div className="flex flex-wrap gap-2.5">
                    <LinkButton to={`/read/${issue.id}`} look="primary" icon="read" className="max-md:flex-1">{reading ? "Continue reading" : "Read"}</LinkButton>
                    <LinkButton to={`/series/${issue.series_id}`}>Details</LinkButton>
                </div>
                {heroes.length > 1 && <div className="flex gap-1">
                    {heroes.map((h, i) => <button key={h.issue.id} type="button" aria-label={`Show ${h.issue.series}`} aria-current={i === at} onClick={() => setAt(i)} className="group grid h-6 w-8 cursor-pointer place-items-center"><span className={`h-1 w-full rounded-full ${i === at ? "bg-foreground" : "bg-white/25 group-hover:bg-white/50"}`}/></button>)}
                </div>}
            </div>
        </section>
    );
}

/** A new series at the top, while there is nothing of one's own to show there. */
function NewHero({item, open}: { item: DiscoverItem; open: () => void })
{
    const {run, issue} = item, url = issue.cover_url ?? run.cover_url, cover = url && databaseImage(url, 480);
    return (
        <section aria-label="Featured" className="gutter relative flex min-h-[64vh] items-end overflow-hidden pt-24 pb-7 md:min-h-[min(70vh,600px)] md:pb-14">
            {cover && <div className="absolute inset-0 [mask:linear-gradient(0deg,transparent_2%,#000_52%)]"><img src={cover} alt="" className="size-full scale-110 object-cover opacity-40 blur-2xl"/></div>}
            <div className="relative flex w-full items-end justify-between gap-10">
                <div className="grid max-w-[560px] gap-4">
                    <h1 className="line-clamp-3 text-[clamp(44px,6vw,80px)] leading-[.9] font-extrabold uppercase">{run.name}</h1>
                    {run.description && <p className="line-clamp-3 text-[17px] text-[#d5dcee]">{run.description}</p>}
                    <p className="text-sm text-[#b5bfd6]">{["New series", run.publisher].filter(Boolean).join(", ")}</p>
                    <div><Button look="primary" icon="plus" onClick={open}>See the series</Button></div>
                </div>
                {cover && <img src={cover} alt="" className="hidden aspect-[2/3] w-[clamp(200px,20vw,290px)] flex-none rounded-2xl object-cover md:block"/>}
            </div>
        </section>
    );
}

export default function Home()
{
    const user = useUser(), home = useApi<HomeData>("/home"), discover = useDiscover();
    const [shown, setShown] = useState<DiscoverItem | null>(null);
    if (home.isPending) return <Loading/>;
    if (home.error) return <div className="page"><Failed error={home.error} retry={() => void home.refetch()}/></div>;
    const {hero, rows, libraries} = home.data;
    const more = <><Discover data={discover.data} error={discover.error} open={setShown}/><RunDialog hit={shown} close={() => setShown(null)}/></>;
    const fresh = discover.data?.rows ?? [], first = (fresh.find(r => r.key === "first") ?? fresh[0])?.items;
    const featured = first?.find(i => i.run.description && i.issue.cover_url) ?? first?.[0];
    if (!rows.length) return (
        <main className="pb-28 md:pb-20">
            {featured ? <NewHero item={featured} open={() => setShown(featured)}/> : <div className="h-20"/>}
            {libraries > 0 && more}
            {libraries === 0
                ? <Empty title="Where are your comics?" action={user.admin && <LinkButton look="primary" icon="folder" to="/settings/library">Add a folder</LinkButton>}>{user.admin ? "Add the folder they're in. Trixtr reads CBZ, CBR and PDF files, and changes nothing in it." : "An admin has to add a folder of comics first."}</Empty>
                : <Empty title="No comics yet" action={user.admin && <LinkButton to="/settings/library">Library folders</LinkButton>}>Comics appear here as the scan finds them.</Empty>}
            {libraries === 0 && more}
        </main>
    );
    return (
        <main className="pb-28 md:pb-20">
            {hero.length > 0 ? <Hero heroes={hero}/> : <div className="h-20"/>}
            {rows.map(row => <Strip key={row.key} title={row.title} link={row.link}>
                {row.issues?.map(i => <IssueCard key={i.id} issue={i}/>)}
                {row.series?.map(s => <SeriesCard key={s.id} series={s}/>)}
            </Strip>)}
            {more}
        </main>
    );
}
