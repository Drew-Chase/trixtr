import {useQueryClient} from "@tanstack/react-query";
import {useEffect, useRef, useState} from "react";
import {toast} from "@heroui/react";
import {Button, IconButton, Loading} from "../components/ui";
import {api, useAction} from "../lib/api";
import type {Box, ComicFile, PagePanels} from "../lib/types";

const SMALLEST = .02;
const clamp = (n: number, lo = 0, hi = 1) => Math.min(hi, Math.max(lo, n));
/** A box from two opposite corners, in any order. */
const between = (x1: number, y1: number, x2: number, y2: number): Box => [Math.min(x1, x2), Math.min(y1, y2), Math.abs(x2 - x1), Math.abs(y2 - y1)];

interface Drag { kind: "move" | "corner" | "draw"; index: number; x: number; y: number; from: Box; moved: boolean; }

/** Draw, move, resize, number and delete the panels of one page. */
export default function PanelEditor({file, page, src, panels, rtl, close}: { file: ComicFile; page: number; src: string; panels: PagePanels | undefined; rtl: boolean; close: () => void })
{
    const client = useQueryClient(), stage = useRef<HTMLDivElement>(null), drag = useRef<Drag | null>(null);
    const [boxes, setBoxes] = useState<Box[] | null>(panels?.boxes ?? null), [chosen, setChosen] = useState<number | null>(null);
    const [order, setOrder] = useState<number[] | null>(null);   // Boxes tapped so far, when numbering them again
    useEffect(() => { if (panels) setBoxes(b => b ?? panels.boxes); }, [panels]);

    const key = ["files", String(file.id), "panels", String(page)];
    const save = useAction(() => api(`/files/${file.id}/panels/${page}`, {method: "PUT", body: {boxes}}), {done: () => { void client.invalidateQueries({queryKey: key}); toast.success("Panels saved"); close(); }});
    const again = useAction(async () =>
    {
        await api(`/files/${file.id}/panels/${page}`, {method: "DELETE"});
        return client.fetchQuery({queryKey: key, queryFn: () => api<PagePanels>(`/files/${file.id}/panels/${page}`), staleTime: 0});
    }, {done: found => { setBoxes(found.boxes); setChosen(null); }});

    const point = (e: React.PointerEvent) =>
    {
        const r = stage.current!.getBoundingClientRect();
        return [clamp((e.clientX - r.left) / r.width), clamp((e.clientY - r.top) / r.height)] as const;
    };
    const set = (i: number, b: Box) => setBoxes(all => all!.map((o, n) => n === i ? b : o));

    function start(e: React.PointerEvent, kind: Drag["kind"], index: number, corner = 0)
    {
        if (!boxes || e.button !== 0) return;
        e.stopPropagation();
        const [x, y] = point(e);
        if (order)
        {
            if (kind !== "move" || order.includes(index)) return;
            const next = [...order, index];
            if (next.length < boxes.length) return setOrder(next);
            setBoxes(next.map(i => boxes[i]));
            setOrder(null);
            return setChosen(null);
        }
        stage.current!.setPointerCapture(e.pointerId);
        if (kind === "draw") { drag.current = {kind, index: boxes.length, x, y, from: [x, y, 0, 0], moved: false}; return setChosen(null); }
        setChosen(index);
        const b = boxes[index];
        // A corner is dragged against the one across from it
        drag.current = kind === "corner"
            ? {kind, index, x: corner % 2 ? b[0] : b[0] + b[2], y: corner > 1 ? b[1] : b[1] + b[3], from: b, moved: false}
            : {kind, index, x, y, from: b, moved: false};
    }

    function move(e: React.PointerEvent)
    {
        const d = drag.current;
        if (!d || !boxes) return;
        const [x, y] = point(e), [bx, by, bw, bh] = d.from;
        if (d.kind === "move") return set(d.index, [clamp(bx + x - d.x, 0, 1 - bw), clamp(by + y - d.y, 0, 1 - bh), bw, bh]);
        const b = between(d.x, d.y, x, y);
        if (d.kind === "corner") return set(d.index, [b[0], b[1], Math.max(b[2], SMALLEST), Math.max(b[3], SMALLEST)]);
        if (b[2] < SMALLEST || b[3] < SMALLEST) return;
        if (d.moved) set(d.index, b);
        else { d.moved = true; setBoxes([...boxes, b]); setChosen(d.index); }
    }

    const swap = (d: number) =>
    {
        if (!boxes || chosen === null || !boxes[chosen + d]) return;
        const all = [...boxes];
        [all[chosen], all[chosen + d]] = [all[chosen + d], all[chosen]];
        setBoxes(all);
        setChosen(chosen + d);
    };
    const remove = () => { if (chosen !== null) { setBoxes(boxes!.filter((_, i) => i !== chosen)); setChosen(null); } };

    useEffect(() =>
    {
        const on = (e: KeyboardEvent) =>
        {
            if (e.key === "Escape") { if (order) setOrder(null); else if (chosen !== null) setChosen(null); else close(); }
            else if (chosen === null || !boxes) return;
            else if (e.key === "Delete" || e.key === "Backspace") remove();
            else if (e.key.startsWith("Arrow"))
            {
                const s = e.ctrlKey ? .001 : .005, [x, y, w, h] = boxes[chosen];
                const dx = e.key === "ArrowLeft" ? -s : e.key === "ArrowRight" ? s : 0, dy = e.key === "ArrowUp" ? -s : e.key === "ArrowDown" ? s : 0;
                // Shift changes the size instead of the place
                set(chosen, e.shiftKey ? [x, y, clamp(w + dx, SMALLEST, 1 - x), clamp(h + dy, SMALLEST, 1 - y)] : [clamp(x + dx, 0, 1 - w), clamp(y + dy, 0, 1 - h), w, h]);
            } else return;
            e.preventDefault();
        };
        addEventListener("keydown", on);
        return () => removeEventListener("keydown", on);
    });

    return (
        <section aria-label="Correct panels" className="fixed inset-0 z-40 flex flex-col bg-black select-none">
            <div className="flex flex-wrap items-center gap-3 bg-surface px-4 py-3">
                <IconButton small icon="x" label="Close without saving" onClick={close}/>
                <div className="min-w-0 flex-1 basis-60"><b className="font-semibold">Panels of page {page + 1}</b><p className="text-sm text-mute">{order ? `Tap the panels in reading order. Next is ${order.length + 1}.` : `Drag on the page to draw a panel. Drag a panel to move it, or a corner to resize it.${rtl ? " This series reads right to left." : ""}`}</p></div>
                <div className="flex flex-wrap gap-2">
                    {order ? <Button small onClick={() => setOrder(null)}>Stop numbering</Button> : <>
                        <Button small disabled={(boxes?.length ?? 0) < 2} onClick={() => { setChosen(null); setOrder([]); }}>Number again</Button>
                        <Button small icon="refresh" busy={again.isPending} onClick={() => again.mutate()}>Find again</Button>
                        <Button small look="primary" busy={save.isPending} disabled={!boxes} onClick={() => save.mutate()}>Save</Button>
                    </>}
                </div>
            </div>
            <div className="m-4 grid min-h-0 flex-1 place-items-center [container-type:size]">
                {!boxes ? <Loading/> :
                    <div ref={stage} className="relative max-h-full touch-none cursor-crosshair" onPointerDown={e => start(e, "draw", 0)} onPointerMove={move} onPointerUp={() => { drag.current = null; }} onPointerCancel={() => { drag.current = null; }}>
                        <img src={src} alt={`Page ${page + 1}`} draggable={false} className="block max-h-[100cqh] max-w-[100cqw]"/>
                        {boxes.map(([x, y, w, h], i) =>
                        {
                            const on = chosen === i, number = order ? order.indexOf(i) + 1 || "" : i + 1;
                            return (
                                <div key={i} role="button" tabIndex={0} aria-label={`Panel ${i + 1}`} aria-pressed={on} onFocus={() => { if (!order) setChosen(i); }} onPointerDown={e => start(e, "move", i)}
                                     className={`absolute rounded border-3 ${order ? "cursor-pointer" : "cursor-move"} ${on ? "z-10 border-signal bg-signal/15" : "border-accent bg-accent/15"}`} style={{left: `${x * 100}%`, top: `${y * 100}%`, width: `${w * 100}%`, height: `${h * 100}%`}}>
                                    <span className={`absolute top-1 left-1 grid size-7 place-items-center rounded-full text-sm font-semibold ${on ? "bg-signal text-background" : "bg-accent text-white"}`}>{number}</span>
                                    {on && !order && [0, 1, 2, 3].map(c => <span key={c} onPointerDown={e => start(e, "corner", i, c)} className="absolute size-5 rounded-full border-2 border-background bg-signal" style={{left: c % 2 ? "100%" : 0, top: c > 1 ? "100%" : 0, translate: "-50% -50%", cursor: c === 0 || c === 3 ? "nwse-resize" : "nesw-resize"}}/>)}
                                </div>
                            );
                        })}
                    </div>}
            </div>
            <div className="flex min-h-15 items-center justify-center gap-2 bg-surface p-3">
                {chosen !== null && boxes ? <><Button small icon="left" disabled={chosen === 0} onClick={() => swap(-1)}>Earlier</Button><Button small icon="right" disabled={chosen === boxes.length - 1} onClick={() => swap(1)}>Later</Button><Button small look="danger" icon="trash" onClick={remove}>Delete panel</Button></>
                    : <span className="text-sm text-mute">{boxes?.length ? "Pick a panel to reorder or delete it" : "No panels: this page is shown whole"}</span>}
            </div>
        </section>
    );
}
