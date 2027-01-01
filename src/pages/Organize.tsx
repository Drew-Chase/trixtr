import {toast} from "@heroui/react";
import {useMemo, useState} from "react";
import Icon from "../components/Icon";
import {Button, Empty, Failed, Head, Loading, Modal} from "../components/ui";
import {api, ISSUES, useAction, useApi} from "../lib/api";
import {ago, count} from "../lib/format";
import type {LibraryFolder, Move, MoveBatch} from "../lib/types";

const SHOWN = 200;
/** The path below the library folder, split before the file's name. */
function below(path: string, root: string): [string, string]
{
    const rest = (path.startsWith(root) ? path.slice(root.length) : path).replace(/^[\\/]/, ""), at = Math.max(rest.lastIndexOf("/"), rest.lastIndexOf("\\")) + 1;
    return [rest.slice(0, at), rest.slice(at)];
}

const leftAlone = (n: number) => `${count(n, "comic")} stay${n === 1 ? "s" : ""} where ${n === 1 ? "it is" : "they are"}, because it isn't known which run ${n === 1 ? "it belongs" : "they belong"} to. Match the run on its series page first.`;

export default function Organize()
{
    const folders = useApi<LibraryFolder[]>("/libraries"), [picked, setPicked] = useState<number | null>(null);
    const library = picked ?? folders.data?.[0]?.id;
    const plan = useApi<{ root: string; moves: Move[]; unsure: number }>(library ? `/organize?library=${library}` : null, {stale: 0});
    const history = useApi<MoveBatch[]>("/organize/history");
    const [left, setLeft] = useState<Set<number>>(new Set()), [shown, setShown] = useState(SHOWN), [asking, setAsking] = useState(false);
    const chosen = useMemo(() => plan.data?.moves.filter(m => !left.has(m.file)) ?? [], [plan.data, left]);
    const refresh = ["organize", ...ISSUES];
    const report = (n: number, done: string, problems: string[]) => problems.length
        ? toast.danger(`${count(n, "file")} ${done}, ${problems.length} could not be`, {description: problems.slice(0, 3).join("; ")})
        : toast.success(`${count(n, "file")} ${done}`);
    const move = useAction(() => api<{ moved: number; problems: string[] }>("/organize", {body: {library, moves: chosen}}), {refresh, done: r => { setAsking(false); setLeft(new Set()); report(r.moved, "moved", r.problems); }});
    const undo = useAction((batch: string) => api<{ undone: number; problems: string[] }>(`/organize/${batch}/undo`, {method: "POST"}), {refresh, done: r => report(r.undone, "put back", r.problems)});
    const flip = (file: number) => setLeft(old => { const s = new Set(old); if (!s.delete(file)) s.add(file); return s; });
    const moves = plan.data?.moves ?? [], root = plan.data?.root ?? "", unsure = plan.data?.unsure ?? 0;
    return (
        <main className="page">
            <Head title="Organize files" note="Nothing moves until you approve it. You can undo every move.">
                {(folders.data?.length ?? 0) > 1 && <select className="box w-56!" aria-label="Library folder" value={library} onChange={e => { setPicked(Number(e.target.value)); setLeft(new Set()); }}>{folders.data!.map(f => <option key={f.id} value={f.id}>{f.name}</option>)}</select>}
            </Head>
            {folders.data?.length === 0 ? <Empty title="No library folder yet">Add one in the settings first.</Empty>
                : plan.isPending ? <Loading label="Working out where files go"/> : plan.error ? <Failed error={plan.error} retry={() => void plan.refetch()}/>
                    : !moves.length ? <Empty title={unsure ? "Nothing to move yet" : "Everything is in its place"}>{unsure > 0 && leftAlone(unsure)}</Empty>
                        : <>
                            {unsure > 0 && <p className="mb-5 max-w-2xl text-mute">{leftAlone(unsure)}</p>}
                            <label className="flex cursor-pointer items-center gap-3.5 pb-3 text-mute"><input type="checkbox" className="size-5 accent-accent" checked={!left.size} ref={e => { if (e) e.indeterminate = left.size > 0 && chosen.length > 0; }} onChange={() => setLeft(left.size ? new Set() : new Set(moves.map(m => m.file)))}/>All files</label>
                            {moves.slice(0, shown).map(m =>
                            {
                                const [fromDir, from] = below(m.from, root), [toDir, to] = below(m.to, root);
                                return (
                                    <label key={m.file} className="grid cursor-pointer grid-cols-[28px_minmax(0,1fr)] items-center gap-x-3.5 border-t border-line py-3.5 md:grid-cols-[28px_minmax(0,1fr)_24px_minmax(0,1.2fr)]">
                                        <input type="checkbox" className="size-5 accent-accent" checked={!left.has(m.file)} aria-label={`Include ${from}`} onChange={() => flip(m.file)}/>
                                        <span className="break-words text-mute">{fromDir}{from}</span>
                                        <Icon name="right" className="hidden size-5 text-mute md:block"/>
                                        <span className="break-words max-md:col-start-2"><span className="text-mute">{toDir}</span><b className="font-semibold">{to}</b></span>
                                    </label>
                                );
                            })}
                            {moves.length > shown && <Button className="mx-auto mt-5 flex!" onClick={() => setShown(s => s + SHOWN)}>Show more ({moves.length - shown} left)</Button>}
                            <div className="sticky bottom-17 z-10 mt-6 flex flex-wrap items-center justify-end gap-3 rounded-3xl border border-line bg-surface p-3 pl-5 md:bottom-4">
                                <span className="mr-auto text-mute">{chosen.length} of {count(moves.length, "file")} selected</span>
                                <Button look="primary" disabled={!chosen.length} onClick={() => setAsking(true)}>Move {count(chosen.length, "file")}</Button>
                            </div>
                        </>}
            {(history.data?.length ?? 0) > 0 && <section className="mt-12"><h2 className="mb-4 text-[26px]">Earlier moves</h2>
                {history.data!.map(h => <div key={h.batch} className="item flat"><div><b className="font-semibold">{count(h.moves, "file")}</b><p className="text-sm text-mute">{ago(h.at)}{h.undone > 0 && h.undone < h.moves && `, ${h.undone} put back`}</p></div><div className="side">{h.undone >= h.moves ? <span>Put back</span> : <Button small icon="undo" busy={undo.isPending && undo.variables === h.batch} disabled={undo.isPending} onClick={() => undo.mutate(h.batch)}>Undo</Button>}</div></div>)}</section>}
            <Modal open={asking} close={() => setAsking(false)} title={`Move ${count(chosen.length, "file")}?`} footer={<><Button onClick={() => setAsking(false)}>Cancel</Button><Button look="primary" busy={move.isPending} onClick={() => move.mutate()}>Move</Button></>}>
                <p>They move within <b className="font-semibold break-all">{root}</b>. Nothing is overwritten or deleted, and you can undo it afterwards.</p>
            </Modal>
        </main>
    );
}
