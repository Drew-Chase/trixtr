import {Modal as HeroModal} from "@heroui/react";
import {useEffect, useRef, useState} from "react";
import Markdown, {type Components} from "react-markdown";
import {useApi} from "../lib/api";
import type {Changelog as Versions, Release} from "../lib/types";
import {Failed, Loading} from "./ui";

const day = (time: string) => new Date(time).toLocaleDateString(undefined, {dateStyle: "long"});
/** Blue for what is new, and a color that says so for the rest. */
const KINDS: Record<string, string> = {added: "bg-accent", changed: "bg-white/15", improved: "bg-white/15", fixed: "bg-white/15", security: "bg-white/15", removed: "bg-white/15"};

const parts: Components = {
    h1: ({children}) => <h3 className="text-2xl">{children}</h3>,
    h2: ({children}) => <h3 className="text-2xl">{children}</h3>,
    h3: ({children}) =>
    {
        const kind = typeof children === "string" ? KINDS[children.trim().toLowerCase()] : undefined;
        return kind ? <h3 className={`mt-1 justify-self-start rounded-full px-3 py-1 font-sans! text-sm font-semibold ${kind}`}>{children}</h3> : <h3 className="text-xl">{children}</h3>;
    },
    ul: ({children}) => <ul className="grid list-disc gap-2 pl-5 marker:text-mute">{children}</ul>,
    ol: ({children}) => <ol className="grid list-decimal gap-2 pl-5 marker:text-mute">{children}</ol>,
    a: ({href, children}) => <a href={href} target="_blank" rel="noreferrer" className="text-accent-high underline">{children}</a>,
    code: ({children}) => <code className="rounded-md bg-raised px-1.5 py-0.5 text-[.92em] break-words">{children}</code>,
    pre: ({children}) => <pre className="overflow-x-auto rounded-xl bg-raised p-3">{children}</pre>,
    // Nothing is asked of another server
    img: () => null
};

const mark = (r: Release, current: string, newest: string | undefined) =>
    r.version === current ? "Installed" : r.preview ? "Preview" : r.version === newest ? "New" : null;

/** Every version on the left, and what changed in the chosen one. */
export default function Changelog({close, version}: { close: () => void; version?: string })
{
    const query = useApi<Versions>("/updates/changelog"), {current, releases = []} = query.data ?? {current: ""};
    const [picked, setPicked] = useState(version), notes = useRef<HTMLDivElement>(null);
    const shown = releases.find(r => r.version === picked) ?? releases.find(r => r.version === current) ?? releases[0];
    const place = releases.findIndex(r => r.version === current), newest = releases.find((r, i) => !r.preview && (place < 0 || i < place))?.version;
    useEffect(() => { notes.current?.scrollTo(0, 0); }, [shown?.version]);
    return (
        <HeroModal.Backdrop isOpen onOpenChange={o => { if (!o) close(); }} isDismissable>
            <HeroModal.Container size="lg" scroll="inside" placement="auto">
                <HeroModal.Dialog className="h-[min(640px,85dvh)] w-full max-w-4xl! border border-line bg-surface">
                    <HeroModal.CloseTrigger aria-label="Close"/>
                    <HeroModal.Header><HeroModal.Heading className="font-display text-2xl">What's new in Trixtr</HeroModal.Heading></HeroModal.Header>
                    <HeroModal.Body className="flex min-h-0 flex-1 flex-col gap-4 overflow-hidden! p-1 pt-4 text-foreground md:flex-row md:gap-6">
                        {query.isPending ? <div className="flex-1"><Loading label="Loading the changelog"/></div>
                            : !shown ? <div className="flex-1">{query.error ? <Failed error={query.error} retry={() => void query.refetch()}/> : <p className="py-16 text-center text-mute">No version has been released yet.</p>}</div>
                                : <>
                                    <nav aria-label="Versions" className="flex flex-none gap-1 overflow-auto md:w-48 md:flex-col md:border-r md:border-line md:pr-4">
                                        {releases.map(r =>
                                        {
                                            const m = mark(r, current, newest);
                                            return <button key={r.version} type="button" aria-current={r === shown ? "true" : undefined} onClick={() => setPicked(r.version)} className={`flex flex-none cursor-pointer items-center justify-between gap-3 rounded-xl px-3.5 text-left whitespace-nowrap py-2 font-semibold hover:text-foreground ${r === shown ? "bg-white/10 text-foreground" : "text-mute"}`}><span className="truncate">{r.version}</span>{m && <span className={`text-xs ${m === "New" ? "text-signal" : "text-mute"}`}>{m}</span>}</button>;
                                        })}
                                    </nav>
                                    <div ref={notes} tabIndex={0} role="region" aria-label={`Trixtr ${shown.version}`} className="min-h-0 min-w-0 flex-1 overflow-y-auto pr-2 pb-2 -outline-offset-4">
                                        <h2 className="text-4xl">{shown.version}</h2>
                                        {shown.published_at && <p className="mt-1 text-mute">{day(shown.published_at)}</p>}
                                        <div className="mt-5 grid gap-4">{shown.notes ? <Markdown components={parts}>{shown.notes}</Markdown> : <p className="text-mute">What changed in this version hasn't been written down yet. Look again in a while.</p>}</div>
                                    </div>
                                </>}
                    </HeroModal.Body>
                </HeroModal.Dialog>
            </HeroModal.Container>
        </HeroModal.Backdrop>
    );
}
