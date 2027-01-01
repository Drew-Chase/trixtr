import {Dropdown} from "@heroui/react";
import {useEffect, useState} from "react";
import {Link, NavLink, useLocation, useNavigate} from "react-router-dom";
import {api, queryClient, useApi, useUser} from "../lib/api";
import type {Review} from "../lib/types";
import Icon, {type IconName} from "./Icon";
import {ShowChangelog} from "./Updates";

interface Place { to: string; name: string; icon: IconName; }

export default function Navigation()
{
    const user = useUser(), navigate = useNavigate(), {pathname} = useLocation();
    const [solid, setSolid] = useState(false), [changelog, setChangelog] = useState(false);
    const review = useApi<Review>(user.downloads ? "/review" : null, {every: 60_000});
    const waiting = (review.data?.candidates.length ?? 0) + (review.data?.imports.length ?? 0);
    useEffect(() =>
    {
        const look = () => setSolid(scrollY > 40);
        look();
        addEventListener("scroll", look, {passive: true});
        return () => removeEventListener("scroll", look);
    }, []);

    const places: Place[] = [{to: "/", name: "Home", icon: "home"}, {to: "/library", name: "Library", icon: "books"}];
    if (user.downloads) places.push({to: "/downloads", name: "Downloads", icon: "download"});
    if (user.library) places.push({to: "/organize", name: "Organize", icon: "folder"});
    const dot = (p: Place) => p.to === "/downloads" && waiting > 0 && <span className="size-2 rounded-full bg-signal" role="img" aria-label={`${waiting} waiting for you`}/>;

    async function signOut()
    {
        await api("/auth/logout", {method: "POST"});
        queryClient.clear();
        navigate("/");
    }

    return (
        <>
            <header className={`gutter fixed inset-x-0 top-0 z-20 flex h-15 items-center gap-8 transition-colors md:h-18 ${solid ? "bg-[#07090ff7]" : "bg-gradient-to-b from-[#07090ff2] to-transparent"}`}>
                <Link to="/" aria-label="Trixtr home"><img src="/wordmark.svg" alt="" className="h-9 md:h-11"/></Link>
                <nav aria-label="Main" className="mx-auto hidden gap-1 md:flex">
                    {places.map(p => <NavLink key={p.to} to={p.to} end={p.to === "/"} className={({isActive}) => `flex h-9.5 items-center gap-2 rounded-full px-4 font-semibold hover:text-foreground ${isActive ? "bg-white/10 text-foreground" : "text-mute"}`}>{p.name}{dot(p)}</NavLink>)}
                </nav>
                <div className="ml-auto flex items-center gap-1.5 md:ml-0">
                    <Link to="/search" className="btn round small plain" aria-label="Search" title="Search"><Icon name="search"/></Link>
                    <Dropdown>
                        <Dropdown.Trigger aria-label={`${user.name}: account and settings`} className="grid size-9 cursor-pointer place-items-center rounded-full bg-raised text-sm font-semibold uppercase">{user.name.slice(0, 2)}</Dropdown.Trigger>
                        <Dropdown.Popover placement="bottom end">
                            <Dropdown.Menu aria-label="Account" onAction={key => key === "out" ? void signOut() : key === "new" ? setChangelog(true) : navigate("/settings")}>
                                <Dropdown.Item id="settings">{user.admin ? "Settings" : "Your account"}</Dropdown.Item>
                                <Dropdown.Item id="new">What's new</Dropdown.Item>
                                <Dropdown.Item id="out">Sign out</Dropdown.Item>
                            </Dropdown.Menu>
                        </Dropdown.Popover>
                    </Dropdown>
                </div>
            </header>
            <nav aria-label="Main" className="fixed inset-x-0 bottom-0 z-20 flex border-t border-line bg-[#0b0e17f2] px-2 pt-1.5 pb-[calc(6px+env(safe-area-inset-bottom))] md:hidden">
                {places.map(p =>
                {
                    const here = p.to === "/" ? pathname === "/" : pathname.startsWith(p.to);
                    return <Link key={p.to} to={p.to} aria-current={here ? "page" : undefined} className={`relative grid flex-1 justify-items-center gap-0.5 rounded-2xl py-1.5 text-xs font-semibold ${here ? "text-foreground [&_svg]:text-accent-high" : "text-mute"}`}><Icon name={p.icon}/>{p.name}<span className="absolute top-1 right-[calc(50%-18px)]">{dot(p)}</span></Link>;
                })}
            </nav>
            {changelog && <ShowChangelog close={() => setChangelog(false)}/>}
        </>
    );
}
