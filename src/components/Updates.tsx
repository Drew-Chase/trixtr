import {toast} from "@heroui/react";
import {lazy, Suspense, useEffect, useState, type ReactNode} from "react";
import {useLocation} from "react-router-dom";
import {api, useAction, useApi, useUser} from "../lib/api";
import {size} from "../lib/format";
import type {UpdateState} from "../lib/types";
import {Bar, Button, IconButton, Modal} from "./ui";

const Changelog = lazy(() => import("./Changelog"));
const PAGE = "https://github.com/Drew-Chase/trixtr/releases/latest";
const IMAGE = "ghcr.io/drew-chase/trixtr:latest";
/** How long a restart may take. Windows' installer needs the longest. */
const PATIENCE = 3 * 60_000;

const moving = (u?: UpdateState) => !!u && !["idle", "failed"].includes(u.progress.step);

/** What is known about new versions; only admins may ask. */
export const useUpdates = () =>
{
    const admin = useUser().admin, query = useApi<UpdateState>(admin ? "/updates" : null, {every: 15 * 60_000});
    const busy = moving(query.data), {refetch} = query;
    useEffect(() =>
    {
        if (!busy) return;
        const timer = setInterval(() => void refetch(), 700);
        return () => clearInterval(timer);
    }, [busy, refetch]);
    return query;
};

export const ShowChangelog = ({close, version}: { close: () => void; version?: string }) => <Suspense><Changelog close={close} version={version}/></Suspense>;

/* ── How to update, where Trixtr can't do it itself ── */
function Command({children}: { children: string })
{
    const copy = async () =>
    {
        // Only pages on HTTPS or on the computer itself may use the clipboard
        try { await navigator.clipboard.writeText(children); toast.success("Copied"); }
        catch { toast.danger("The browser doesn't allow copying here. Select the text instead."); }
    };
    return <div className="flex items-start gap-2 rounded-2xl bg-raised py-2 pr-2 pl-4"><pre className="min-w-0 flex-1 overflow-x-auto py-1.5 text-sm select-all">{children}</pre><IconButton small look="plain" icon="copy" label="Copy" onClick={() => void copy()}/></div>;
}

const Step = ({title, children}: { title: string; children: ReactNode }) => <div className="grid grid-cols-[minmax(0,1fr)] gap-2"><h3 className="text-lg">{title}</h3>{children}</div>;
const Releases = ({children}: { children: ReactNode }) => <a href={PAGE} target="_blank" rel="noreferrer" className="text-accent-high underline">{children}</a>;

function HowTo({state}: { state: UpdateState })
{
    switch (state.kind)
    {
        case "container": return <>
            <p>Trixtr runs in a container, so the update is a new image. Settings and reading progress are in the <code>/config</code> volume and stay.</p>
            <Step title="Docker Compose"><p className="text-mute">In the folder with your compose file:</p><Command>docker compose pull && docker compose up -d</Command></Step>
            <Step title="Docker"><p className="text-mute">Get the new image, then start the container again with the same options you used before:</p><Command>{`docker pull ${IMAGE}\ndocker rm -f trixtr\ndocker run -d --name trixtr -p 3699:3699 -v trixtr-config:/config -v /path/to/comics:/comics ${IMAGE}`}</Command></Step>
            <Step title="TrueNAS, Unraid, Portainer and others"><p className="text-mute">Use their own update button, or pull the image again and recreate the container.</p></Step>
        </>;
        case "permission": return state.windows
            ? <p>Trixtr may not write to the folder it is in. Download setup.exe from <Releases>the release's page</Releases> and run it. Your settings and reading progress stay.</p>
            : <><p>Trixtr may not write to the folder it is in. Run the installer again on its computer, as the one who installed it. Your settings and reading progress stay.</p><Command>curl -fsSL https://github.com/Drew-Chase/trixtr/releases/latest/download/installer.sh | sh</Command></>;
        case "source": return <><p>This copy was built from source. Get the new code, build it and start it again.</p><Command>{"git pull\njust build"}</Command><p className="text-mute">Or use a finished download from <Releases>the release's page</Releases>, which updates itself from then on.</p></>;
        default: return <p>There is no download for this kind of computer. Build the new version from <a href="https://github.com/Drew-Chase/trixtr" target="_blank" rel="noreferrer" className="text-accent-high underline">its source</a>.</p>;
    }
}

/* ── Installing ── */
/** Waits until the new version answers, then loads its page. */
function useRestart(waiting: boolean, from: string)
{
    const [late, setLate] = useState(false);
    useEffect(() =>
    {
        if (!waiting) return;
        const since = Date.now();
        const timer = setInterval(async () =>
        {
            try
            {
                const {version} = await api<{ version: string }>("/health", {signal: AbortSignal.timeout(2000)});
                if (version !== from)
                {
                    sessionStorage.setItem("trixtr-updated", version);
                    location.reload();
                }
            } catch { /* it is starting */ }
            if (Date.now() - since > PATIENCE) setLate(true);
        }, 1000);
        return () => clearInterval(timer);
    }, [waiting, from]);
    return late;
}

function Installing({state, restarting, late}: { state: UpdateState; restarting: boolean; late: boolean })
{
    const {progress: p} = state;
    if (late) return <p role="status" className="text-bad">Trixtr {state.current} is still the one that answers, or nothing does. Look at the computer it runs on.</p>;
    const part = p.step === "downloading" && p.total ? 100 * p.received / p.total : p.step === "downloading" ? 0 : 100;
    const text = restarting || p.step === "restarting" ? "Starting the new version. This page loads again by itself."
        : p.step === "downloading" ? `Downloading${p.total ? `: ${size(p.received)} of ${size(p.total)}` : ""}`
            : p.step === "waiting" ? "Waiting for comics that are being moved or filed" : "Installing";
    return <div role="status" className="grid gap-3"><p>{text}</p><Bar value={part} label="Update"/></div>;
}

export function UpdateDialog({state, close, changelog}: { state: UpdateState; close: () => void; changelog: () => void })
{
    const [restarting, setRestarting] = useState(false), late = useRestart(restarting, state.current);
    const install = useAction(() => api("/updates/install", {method: "POST"}), {refresh: ["updates"]});
    const busy = moving(state) || restarting, {progress: p, update} = state;
    useEffect(() => { if (p.step === "restarting") setRestarting(true); }, [p.step]);
    return (
        <Modal open close={close} title={`Trixtr ${update ?? ""} is out`} footer={<>
            {!restarting && <Button onClick={changelog}>What's new</Button>}
            {state.can_install ? !busy && <Button look="primary" icon="download" busy={install.isPending} onClick={() => install.mutate()}>{p.step === "failed" ? "Try again" : "Update now"}</Button> : <Button look="primary" onClick={close}>Got it</Button>}
        </>}>
            {state.can_install
                ? busy ? <Installing state={state} restarting={restarting} late={late}/> : <>
                    {p.step === "failed" && <p role="alert" className="text-bad">{p.error}</p>}
                    <p>You have {state.current}. Trixtr downloads the new version, checks it and starts again, which takes about a minute. Downloads continue afterwards, and your comics, settings and reading progress stay as they are.</p>
                    <p className="text-mute">It can also do this by itself while nobody is reading: see Updates in the settings.</p>
                </>
                : <><p className="text-mute">You have {state.current}.</p><HowTo state={state}/></>}
        </Modal>
    );
}

/* ── The notice ── */
const HIDDEN = "trixtr-update-hidden";

/** Tells an admin about a new version, in a corner of every page but the reader. */
export function UpdateNotice()
{
    const {data: state} = useUpdates(), {pathname} = useLocation(), [open, setOpen] = useState<"update" | "changelog" | null>(null);
    const [hidden, setHidden] = useState(() => localStorage.getItem(HIDDEN));
    useEffect(() =>
    {
        const updated = sessionStorage.getItem("trixtr-updated");
        if (!updated) return;
        sessionStorage.removeItem("trixtr-updated");
        toast.success(`Trixtr is now ${updated}`);
        setOpen("changelog");
    }, []);
    const update = state?.update;
    const hide = () => { localStorage.setItem(HIDDEN, update!); setHidden(update!); };
    return (
        <>
            {state && update && hidden !== update && open === null && pathname !== "/settings/updates" && (
                <aside aria-label="New version" className="fixed right-4 bottom-[calc(84px+env(safe-area-inset-bottom))] left-4 z-20 grid gap-3 rounded-2xl border border-line bg-surface p-4 shadow-2xl sm:left-auto sm:w-88 md:right-6 md:bottom-6">
                    <div className="flex items-start gap-3">
                        <div className="min-w-0 flex-1"><h2 className="text-xl"><span className="mr-2 rounded-full bg-signal px-2 py-0.5 align-middle font-sans text-xs text-[#07090f]">New</span>Trixtr {update} is out</h2><p className="mt-1 text-sm text-mute">{moving(state) ? "It is being installed." : `You have ${state.current}.`}</p></div>
                        <IconButton small look="plain" icon="x" label="Hide until the next version" onClick={hide}/>
                    </div>
                    <div className="flex flex-wrap gap-2"><Button small look="primary" onClick={() => setOpen("update")}>{moving(state) ? "Show" : state.can_install ? "Update" : "How to update"}</Button><Button small onClick={() => setOpen("changelog")}>What's new</Button></div>
                </aside>
            )}
            {open === "update" && state && <UpdateDialog state={state} close={() => setOpen(null)} changelog={() => setOpen("changelog")}/>}
            {open === "changelog" && <ShowChangelog close={() => setOpen(null)} version={update ?? undefined}/>}
        </>
    );
}
