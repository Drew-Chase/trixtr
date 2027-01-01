import {useQuery, useQueryClient} from "@tanstack/react-query";
import {useCallback, useEffect, useMemo, useRef, useState} from "react";
import {useLocation, useNavigate, useParams} from "react-router-dom";
import {Cover, useGet} from "../components/Cards";
import Icon from "../components/Icon";
import {Button, Failed, IconButton, LinkButton, Loading, Modal, Toggle} from "../components/ui";
import {api, ISSUES, issueCover, pageUrl, useUser} from "../lib/api";
import {fullName, label} from "../lib/format";
import type {AuthState, Box, ComicFile, Fit, Issue, IssueDetail, PagePanels, ReaderPrefs} from "../lib/types";
import PanelEditor from "./PanelEditor";

const WHOLE = -1;
/** Where on a page: a panel, the whole page, or whichever comes first or last there. */
type Spot = number | "first" | "last";
const DEFAULTS: ReaderPrefs = {guided: true, whole_before: false, whole_last: false, fit: "page"};

/** What guided view shows of a page, in order. The panel after the last is the whole page again. */
export function viewsOf(panels: PagePanels | undefined, prefs: Pick<ReaderPrefs, "whole_before" | "whole_last">, trust = false): number[]
{
    if (!panels || !(panels.confident || trust) || !panels.boxes.length) return [WHOLE];
    const views = panels.boxes.map((_, i) => i);
    if (prefs.whole_before) views.unshift(WHOLE);
    if (prefs.whole_last) views.push(panels.boxes.length);
    return views;
}

function useWindow()
{
    const [size, setSize] = useState({w: innerWidth, h: innerHeight});
    useEffect(() =>
    {
        const on = () => setSize({w: innerWidth, h: innerHeight});
        addEventListener("resize", on);
        return () => removeEventListener("resize", on);
    }, []);
    return size;
}

export default function Reader()
{
    const id = Number(useParams().id);
    // Progress may have moved since the last look, so always ask
    const detail = useQuery<IssueDetail>({queryKey: ["issues", String(id)], queryFn: ({signal}) => api(`/issues/${id}`, {signal}), staleTime: 0, refetchOnMount: "always"});
    const opened = useRef<{ id: number; detail: IssueDetail } | null>(null);
    if (detail.data && !detail.isFetching && opened.current?.id !== id) opened.current = {id, detail: detail.data};
    const now = opened.current?.id === id ? opened.current.detail : null;
    if (detail.error) return <Failed error={detail.error} retry={() => void detail.refetch()}/>;
    if (!now) return <div className="fixed inset-0 bg-black"><Loading label="Opening the comic"/></div>;
    const file = now.files.find(f => f.state === "ok");
    if (!file) return <div className="page"><Failed error={new Error(now.files[0]?.error ?? "You don't have this issue yet.")}/><LinkButton to={`/issue/${id}`} className="mx-auto flex! w-fit">Back to the issue</LinkButton></div>;
    return <Pages key={id} detail={now} file={file}/>;
}

function Pages({detail, file}: { detail: IssueDetail; file: ComicFile })
{
    const {issue, right_to_left: rtl} = detail, pages = file.pages;
    const user = useUser(), client = useQueryClient(), navigate = useNavigate(), location = useLocation(), view = useWindow();
    const [prefs, setPrefs] = useState<ReaderPrefs>({...DEFAULTS, ...user.prefs});
    const again = issue.finished;
    const [page, setPage] = useState(again ? 0 : Math.min(issue.page, pages - 1));
    const [spot, setSpot] = useState<Spot>(again ? "first" : issue.panel < 0 ? "first" : issue.panel);
    const [ended, setEnded] = useState(false), [bare, setBare] = useState(false);
    const [dialog, setDialog] = useState<"options" | "pages" | null>(null), [editing, setEditing] = useState(false);
    const [trusted, setTrusted] = useState<number | null>(null);
    const [ratios, setRatios] = useState<Record<number, number>>({});   // height over width, once seen
    const [broken, setBroken] = useState<Record<number, boolean>>({});
    const [settled, setSettled] = useState<number | null>(null);
    const moved = useRef(false);

    const width = view.w * devicePixelRatio < 1300 ? 1440 : 2000;
    const src = useCallback((p: number) => pageUrl(file, p, width), [file, width]);
    const panelsOf = useCallback((p: number) => ({
        queryKey: ["files", String(file.id), "panels", String(p)],
        queryFn: () => api<PagePanels>(`/files/${file.id}/panels/${p}`),
        staleTime: Infinity, retry: 1
    }), [file.id]);
    const panels = useQuery({...panelsOf(page), enabled: prefs.guided || editing});

    const views = useMemo(() => viewsOf(panels.data, prefs, trusted === page), [panels.data, prefs, trusted, page]);
    const at = spot === "last" ? views.length - 1 : spot === "first" ? 0 : Math.max(0, views.indexOf(spot));
    const shown = views[at];
    const box: Box = prefs.guided ? panels.data?.boxes[shown] ?? [0, 0, 1, 1] : [0, 0, 1, 1];
    const whole = !prefs.guided || box[2] * box[3] === 1;
    const outside = (prefs.guided && panels.data?.outside) || [];

    const pair = (p: number) => prefs.fit === "spread" && !prefs.guided && p > 0 && p + 1 < pages && !(ratios[p] < 1) && !(ratios[p + 1] < 1);
    const visible = pair(page) ? [page, page + 1] : [page];
    const lastPage = visible[visible.length - 1] === pages - 1;
    const atEnd = lastPage && (!prefs.guided || at === views.length - 1);

    const see = (p: number, img: HTMLImageElement) =>
    {
        const r = img.naturalHeight / Math.max(1, img.naturalWidth);
        setRatios(old => old[p] === r ? old : {...old, [p]: r});
    };

    // The pages around this one, so turning is instant
    useEffect(() =>
    {
        const kept: HTMLImageElement[] = [];
        for (const p of [page + 1, page + 2, page - 1])
        {
            if (p < 0 || p >= pages) continue;
            const img = new Image();
            img.onload = () => see(p, img);
            img.src = src(p);
            kept.push(img);
            if (prefs.guided) void client.prefetchQuery(panelsOf(p));
        }
        return () => kept.forEach(i => { i.onload = null; });
    }, [page, pages, src, prefs.guided, client, panelsOf]);

    // A page appears in place; only moves within it are animated
    const known = ratios[page] !== undefined && (!prefs.guided || !panels.isPending);
    useEffect(() =>
    {
        if (!known) return;
        let second = 0;
        const first = requestAnimationFrame(() => { second = requestAnimationFrame(() => setSettled(page)); });
        return () => { cancelAnimationFrame(first); cancelAnimationFrame(second); };
    }, [page, known]);

    /* ── Remembering the place ── */
    const place = {page: visible[visible.length - 1] === pages - 1 ? pages - 1 : page, panel: prefs.guided && !whole ? shown : WHOLE, finished: atEnd || ended};
    const latest = useRef(place), saved = useRef("");
    latest.current = place;
    const save = useCallback((closing = false) =>
    {
        const text = JSON.stringify(latest.current);
        if (!moved.current || saved.current === text) return Promise.resolve();
        saved.current = text;
        return api(`/issues/${issue.id}/progress`, {method: "PUT", body: latest.current, keepalive: closing}).then(() => undefined, () => { saved.current = ""; });
    }, [issue.id]);
    useEffect(() =>
    {
        const timer = setTimeout(() => void save(), 700);
        return () => clearTimeout(timer);
    }, [place.page, place.panel, place.finished, save]);
    useEffect(() =>
    {
        const leave = () => { void save(true); };
        const hide = () => { if (document.visibilityState === "hidden") leave(); };
        addEventListener("pagehide", leave);
        document.addEventListener("visibilitychange", hide);
        return () =>
        {
            removeEventListener("pagehide", leave);
            document.removeEventListener("visibilitychange", hide);
            void save(true).then(() => ISSUES.forEach(k => void client.invalidateQueries({queryKey: [k]})));
        };
    }, [save, client]);

    /* ── Moving ── */
    const go = useCallback((p: number, s: Spot = "first") => { moved.current = true; setEnded(false); setPage(p); setSpot(s); }, []);
    const step = (d: 1 | -1) =>
    {
        moved.current = true;
        if (ended) { if (d < 0) setEnded(false); return; }
        if (prefs.guided && views[at + d] !== undefined) return setSpot(views[at + d]);
        if (d > 0) return lastPage ? setEnded(true) : go(page + visible.length);
        if (page === 0) return;
        go(page > 2 && pair(page - 2) ? page - 2 : page - 1, "last");
    };
    const close = useCallback(() => { if (location.key !== "default") navigate(-1); else navigate(`/issue/${issue.id}`, {replace: true}); }, [location.key, navigate, issue.id]);

    const prefer = (change: Partial<ReaderPrefs>) =>
    {
        const next = {...prefs, ...change};
        setPrefs(next);
        client.setQueryData<AuthState>(["auth"], a => a?.user ? {...a, user: {...a.user, prefs: next}} : a);
        api("/users/me/prefs", {body: next}).catch(() => undefined);   // Kept for this visit at least
    };

    /* ── Controls that get out of the way ── */
    const root = useRef<HTMLDivElement>(null), timer = useRef(0);
    const wake = useCallback(() =>
    {
        setBare(false);
        clearTimeout(timer.current);
        timer.current = window.setTimeout(() => { if (!root.current?.querySelector(":focus-visible")) setBare(true); }, 3500);
    }, []);
    useEffect(() => { wake(); return () => clearTimeout(timer.current); }, [wake]);
    useEffect(() =>
    {
        document.body.style.overflow = "hidden";
        const title = document.title;
        document.title = `${fullName(issue)}, Trixtr`;
        return () => { document.body.style.overflow = ""; document.title = title; };
    }, [issue]);

    const scroller = useRef<HTMLDivElement>(null), scrolling = !prefs.guided && prefs.fit === "width";
    useEffect(() => { scroller.current?.scrollTo(0, 0); }, [page]);

    const keys = useRef<(e: KeyboardEvent) => void>(() => undefined);
    keys.current = e =>
    {
        if (editing || dialog || e.ctrlKey || e.metaKey || e.altKey) return;
        const typing = e.target instanceof HTMLElement && e.target.matches("input");
        if (typing && e.key !== "Escape") return;
        const ahead = rtl ? "ArrowLeft" : "ArrowRight", behind = rtl ? "ArrowRight" : "ArrowLeft";
        if (scrolling && ["ArrowDown", "ArrowUp"].includes(e.key)) scroller.current?.scrollBy({top: e.key === "ArrowDown" ? 200 : -200});
        else if ([ahead, "ArrowDown", "PageDown"].includes(e.key) || (e.key === " " && !(e.target as HTMLElement).closest?.("button"))) step(1);
        else if ([behind, "ArrowUp", "PageUp"].includes(e.key)) step(-1);
        else if (e.key === "Home") go(0);
        else if (e.key === "End") go(pages - 1, "last");
        else if (e.key === "g") prefer({guided: !prefs.guided});
        else if (e.key === "Escape") close();
        else return;
        e.preventDefault();
    };
    useEffect(() =>
    {
        const on = (e: KeyboardEvent) => keys.current(e);
        addEventListener("keydown", on);
        return () => removeEventListener("keydown", on);
    }, []);

    const down = useRef<{ x: number; y: number } | null>(null), swipedAt = useRef(0);
    const press = (e: React.PointerEvent) =>
    {
        wake();
        // Not in a dialog, nor on the page slider
        const on = e.target as HTMLElement;
        down.current = root.current?.contains(on) && !on.matches("input") ? {x: e.clientX, y: e.clientY} : null;
    };
    const release = (e: React.PointerEvent) =>
    {
        const from = down.current;
        down.current = null;
        if (!from) return;
        const dx = e.clientX - from.x, dy = e.clientY - from.y;
        if (Math.abs(dx) < 50 || Math.abs(dx) < Math.abs(dy)) return;
        swipedAt.current = e.timeStamp;
        step((dx < 0) !== rtl ? 1 : -1);
    };
    // A mouse also clicks where its swipe ends; a finger doesn't
    const unclick = (e: React.MouseEvent) => { if (e.timeStamp - swipedAt.current < 100) { swipedAt.current = 0; e.stopPropagation(); } };

    /* ── The page, moved and scaled so the panel fills the window while its mask opens or closes to the panel's shape ── */
    const W = 1000, H = W * (ratios[page] ?? 1.5);
    const cut = ([x, y, w, h]: Box, round: number) => `inset(${y * H}px ${(1 - x - w) * W}px ${(1 - y - h) * H}px ${x * W}px round ${round}px)`;
    const sheet = () =>
    {
        // Captions over the panel's edge have to fit as well
        const all = [box, ...outside[shown] ?? []], left = Math.min(...all.map(b => b[0])), top = Math.min(...all.map(b => b[1]));
        const [x, y, w, h] = [left * W, top * H, (Math.max(...all.map(b => b[0] + b[2])) - left) * W, (Math.max(...all.map(b => b[1] + b[3])) - top) * H];
        const phone = view.w < 760, padX = whole ? phone ? 0 : 16 : phone ? 10 : 40, padY = whole ? phone ? 0 : 12 : phone ? 76 : 70;
        const s = Math.min((view.w - padX * 2) / w, (view.h - padY * 2) / h);
        const round = 7 / s, move = settled === page ? "duration-[550ms] ease-[cubic-bezier(.3,.85,.25,1)]" : "";
        const transform = `translate(${view.w / 2 - (x + w / 2) * s}px, ${view.h / 2 - (y + h / 2) * s}px) scale(${s})`;
        return (
            <div key={page} style={{width: W, height: H, transform}} className={`absolute top-0 left-0 origin-top-left ${known ? "opacity-100" : "opacity-0"} ${move && `transition-transform ${move}`}`}>
                <div style={{clipPath: cut(box, whole ? 0 : round)}} className={`size-full ${move && `transition-[clip-path] ${move}`}`}>{picture(page, "block size-full")}</div>
                {!broken[page] && outside.flatMap((list, i) => list.map((b, n) => <img key={`${i}-${n}`} src={src(page)} alt="" draggable={false} style={{clipPath: cut(b, round / 2)}} className={`absolute inset-0 size-full transition-opacity duration-300 ${i === shown ? "opacity-100" : "opacity-0"}`}/>))}
            </div>
        );
    };
    const failed = (p: number) => <div className="grid size-full place-content-center gap-2 bg-raised p-6 text-center"><Icon name="warn" className="mx-auto size-10"/>Page {p + 1} can't be read</div>;
    const picture = (p: number, className: string) => broken[p] ? failed(p) :
        <img key={p} src={src(p)} alt={`Page ${p + 1}`} draggable={false} className={className} onLoad={e => see(p, e.currentTarget)} onError={() => { setBroken(b => ({...b, [p]: true})); setRatios(r => ({...r, [p]: 1.5})); }}/>;

    if (editing) return <PanelEditor file={file} page={page} src={src(page)} panels={panels.data} rtl={rtl} close={() => setEditing(false)}/>;
    const where = `Page ${page + 1}${visible.length > 1 ? ` and ${page + 2}` : ""} of ${pages}${prefs.guided && !whole ? `, panel ${shown + 1} of ${panels.data!.boxes.length}` : ""}`;
    const hud = `absolute inset-x-0 z-10 flex items-center gap-3.5 px-[clamp(12px,2.5vw,28px)] transition-opacity duration-200 ${bare && !dialog ? "pointer-events-none opacity-0" : ""}`;
    const zone = "absolute top-20 bottom-28 w-[34%] cursor-pointer focus-visible:-outline-offset-6";
    return (
        <section ref={root} aria-label="Reader" className={`fixed inset-0 z-40 overflow-hidden bg-black select-none ${bare ? "cursor-none" : ""}`} style={{touchAction: scrolling ? "pan-y" : "none"}}
                 onPointerMove={wake} onPointerDown={press} onPointerUp={release} onPointerCancel={() => { down.current = null; }} onClickCapture={unclick}>
            {scrolling
                ? <div ref={scroller} className="absolute inset-0 overflow-y-auto"><div key={page} className="mx-auto min-h-full max-w-[1100px]">{picture(page, "w-full")}</div></div>
                : visible.length > 1
                    ? <div className={`absolute inset-0 flex items-center justify-center ${rtl ? "flex-row-reverse" : ""}`}>{visible.map(p => picture(p, "max-h-full max-w-[50%] object-contain"))}</div>
                    : sheet()}
            {!known && !scrolling && visible.length === 1 && <div className="absolute inset-0 grid place-items-center"><Loading label="Opening the page"/></div>}

            <button type="button" tabIndex={-1} aria-hidden="true" className={`${zone} left-0`} onClick={() => step(rtl ? 1 : -1)}/>
            <button type="button" tabIndex={-1} aria-hidden="true" className={`${zone} right-0`} onClick={() => step(rtl ? -1 : 1)}/>

            <div className={`${hud} top-0 bg-gradient-to-b from-black/85 to-transparent py-4`}>
                <IconButton icon="x" label="Close" onClick={close}/>
                <div className="min-w-0 flex-1">
                    <b className="block truncate font-semibold">{fullName(issue)}</b>
                    <button type="button" className="cursor-pointer text-[13px] text-[#b5bfd6] hover:underline" onClick={() => setDialog("pages")} title="Show all pages"><span aria-live="polite">{where}</span></button>
                </div>
                <div className="flex rounded-full bg-[#1a2030e6] p-1" role="group" aria-label="View">
                    {[true, false].map(g => <button key={String(g)} type="button" aria-pressed={prefs.guided === g} onClick={() => prefer({guided: g})} className="h-8.5 cursor-pointer rounded-full px-3.5 text-sm font-semibold text-[#b5bfd6] aria-pressed:bg-accent aria-pressed:text-white">{g ? "Guided" : "Page"}</button>)}
                </div>
                <IconButton icon="settings" label="Reading options" onClick={() => setDialog("options")}/>
            </div>

            {ended && <End issue={issue} next={detail.next} close={close}/>}

            <div className={`${hud} bottom-0 bg-gradient-to-t from-black/85 to-transparent pt-9 pb-[calc(16px+env(safe-area-inset-bottom))] ${rtl ? "flex-row-reverse" : ""}`}>
                <IconButton icon={rtl ? "right" : "left"} label="Previous" disabled={page === 0 && at === 0} onClick={() => step(-1)}/>
                {prefs.guided && views.length > 1
                    ? <div className={`flex flex-1 gap-1.5 ${rtl ? "flex-row-reverse" : ""}`}>{views.map((v, i) => <button key={v} type="button" aria-label={v < 0 || v >= panels.data!.boxes.length ? "Whole page" : `Panel ${v + 1}`} aria-current={i === at} onClick={() => { moved.current = true; setEnded(false); setSpot(v); }} className="flex h-7 flex-1 cursor-pointer items-center"><span className={`h-[5px] w-full rounded-full ${i <= at ? "bg-signal" : "bg-white/25"}`}/></button>)}</div>
                    : <input type="range" aria-label="Page" aria-valuetext={where} min={0} max={pages - 1} value={page} onChange={e => go(Number(e.target.value))} className="h-7 flex-1 cursor-pointer accent-signal" style={{direction: rtl ? "rtl" : undefined}}/>}
                <IconButton icon={rtl ? "left" : "right"} look="primary" label="Next" onClick={() => step(1)}/>
            </div>

            <Modal open={dialog === "pages"} close={() => setDialog(null)} title="Pages" size="lg">
                <div className="grid grid-cols-3 gap-3 sm:grid-cols-5">
                    {Array.from({length: pages}, (_, p) => <button key={p} type="button" aria-current={p === page} onClick={() => { go(p); setDialog(null); }} className="cursor-pointer text-sm text-mute aria-[current=true]:text-foreground"><span className={`art rounded-lg! ${p === page ? "shadow-[0_0_0_3px_var(--accent)]" : ""}`}><img src={pageUrl(file, p, 240)} alt="" loading="lazy"/></span>{p + 1}</button>)}
                </div>
            </Modal>
            <Modal open={dialog === "options"} close={() => setDialog(null)} title="Reading options">
                <h3 className="text-xl">Guided view</h3>
                <Toggle label="Show the whole page before its panels" on={prefs.whole_before} change={on => prefer({whole_before: on})}/>
                <Toggle label="Show the whole page again after its panels" on={prefs.whole_last} change={on => prefer({whole_last: on})}/>
                {prefs.guided && panels.data && !panels.data.confident && trusted !== page && <div className="grid justify-items-start gap-3 rounded-2xl bg-raised p-4">
                    <p>Trixtr isn't sure it found every panel on this page, so it shows the page whole.</p>
                    {panels.data.boxes.length > 1 && <Button small onClick={() => { setTrusted(page); setSpot("first"); setDialog(null); }}>Use the {panels.data.boxes.length} panels it found</Button>}
                </div>}
                {user.library && <Button icon="edit" className="justify-self-start" onClick={() => { setDialog(null); setEditing(true); }}>Correct this page's panels</Button>}
                <h3 className="mt-2 text-xl">Page view</h3>
                <div className="flex flex-wrap gap-2" role="group" aria-label="Fit">
                    {([["page", "Whole page"], ["width", "Full width"], ["spread", "Two pages"]] as [Fit, string][]).map(([f, name]) => <button key={f} type="button" className="chip-button bg-raised!  aria-pressed:bg-foreground!" aria-pressed={prefs.fit === f} onClick={() => prefer({fit: f, guided: false})}>{name}</button>)}
                </div>
                {document.fullscreenEnabled && <Button icon="expand" className="justify-self-start" onClick={() => { void (document.fullscreenElement ? document.exitFullscreen() : document.documentElement.requestFullscreen()); setDialog(null); }}>{document.fullscreenElement ? "Leave full screen" : "Full screen"}</Button>}
            </Modal>
        </section>
    );
}

/** After the last page: what was finished, and what comes next. */
function End({issue, next, close}: { issue: Issue; next: Issue | null; close: () => void })
{
    const user = useUser(), get = useGet();
    return (
        <div className="absolute inset-0 grid place-content-center justify-items-center gap-4 bg-black/93 p-5 text-center">
            <p className="text-mute">You finished {fullName(issue)}</p>
            {next ? <>
                <div className={`art w-42 ${next.owned ? "" : "missing"}`}><Cover src={issueCover(next)} name={next.series} note={label(next)}/></div>
                <h2 className="text-3xl">{fullName(next)}</h2>
                {!next.owned && <p className="text-mute">You don't have this one yet.</p>}
            </> : <h2 className="text-3xl">That's the last one you have</h2>}
            <div className="relative z-10 flex flex-wrap justify-center gap-3">
                {next?.owned && <LinkButton replace look="primary" icon="read" to={`/read/${next.id}`} autoFocus>Read next</LinkButton>}
                {next && !next.owned && user.downloads && <Button look="primary" icon="download" busy={get.isPending} onClick={() => get.mutate(next)}>Get it</Button>}
                <Button onClick={close}>Close</Button>
            </div>
        </div>
    );
}
