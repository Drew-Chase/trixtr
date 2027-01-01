import {NavLink, Navigate, useParams} from "react-router-dom";
import {Head} from "../../components/ui";
import {useUser} from "../../lib/api";
import {Account, People} from "./People";
import {DownloadSettings, IndexerSettings} from "./Sources";
import Updates from "./Updates";
import {Databases, Following, LibrarySettings, Panels, Tasks} from "./General";

const SECTIONS = [
    {key: "library", name: "Library", page: LibrarySettings},
    {key: "databases", name: "Comic databases", page: Databases},
    {key: "panels", name: "Panels", page: Panels},
    {key: "following", name: "Following", page: Following},
    {key: "indexers", name: "Indexers", page: IndexerSettings},
    {key: "downloads", name: "Downloader", page: DownloadSettings},
    {key: "people", name: "People", page: People},
    {key: "updates", name: "Updates", page: Updates},
    {key: "tasks", name: "Background tasks", page: Tasks}
];

export default function Settings()
{
    const user = useUser(), {section} = useParams();
    if (!user.admin) return <main className="page max-w-2xl!"><Head title="Your account"/><Account/></main>;
    if (!section) return <Navigate to="/settings/library" replace/>;
    const all = [...SECTIONS, {key: "account", name: "Your account", page: Account}];
    const here = all.find(s => s.key === section);
    if (!here) return <Navigate to="/settings/library" replace/>;
    return (
        <main className="page">
            <Head title="Settings"/>
            <div className="grid gap-8 md:grid-cols-[200px_minmax(0,1fr)] md:gap-12">
                <nav aria-label="Settings" className="flex gap-1 self-start max-md:-mx-[var(--gutter)] max-md:overflow-x-auto max-md:px-[var(--gutter)] md:sticky md:top-24 md:grid">
                    {all.map(s => <NavLink key={s.key} to={`/settings/${s.key}`} replace className={({isActive}) => `rounded-full px-4 py-2 font-semibold whitespace-nowrap hover:text-foreground ${isActive ? "bg-white/10 text-foreground" : "text-mute"}`}>{s.name}</NavLink>)}
                </nav>
                <div className="min-w-0"><h2 className="mb-5 text-3xl">{here.name}</h2><here.page key={here.key}/></div>
            </div>
        </main>
    );
}
