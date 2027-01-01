import {useEffect, useState} from "react";
import type {Issue, Kind} from "../lib/types";
import {Button, Choice, Field, Modal} from "./ui";

export interface Filing { series: string; number: string; kind: Kind; year: number | null; title: string | null; }

/** Say what a comic is, when its name didn't tell. */
export default function Refile({open, close, start, busy, save, verb = "Save"}: { open: boolean; close: () => void; start: Pick<Issue, "series" | "kind" | "title"> & { number: string | null; run_year?: number | null }; busy: boolean; save: (f: Filing) => void; verb?: string })
{
    const [f, setF] = useState({series: "", number: "", kind: "issue" as Kind, year: "", title: ""});
    useEffect(() => { if (open) setF({series: start.series, number: start.number ?? "", kind: start.kind, year: start.run_year ? String(start.run_year) : "", title: start.title ?? ""}); }, [open]); // eslint-disable-line react-hooks/exhaustive-deps
    const set = (k: keyof typeof f) => (e: React.ChangeEvent<HTMLInputElement | HTMLSelectElement>) => setF(o => ({...o, [k]: e.target.value}));
    return (
        <Modal open={open} close={close} title="What comic is this?" footer={<><Button onClick={close}>Cancel</Button><Button look="primary" busy={busy} disabled={!f.series.trim()} onClick={() => save({series: f.series.trim(), number: f.number.trim(), kind: f.kind, year: Number(f.year) || null, title: f.title.trim() || null})}>{verb}</Button></>}>
            <Field label="Series" value={f.series} onChange={set("series")}/>
            <div className="grid grid-cols-2 gap-4">
                <Choice label="It is" value={f.kind} onChange={set("kind")}><option value="issue">An issue</option><option value="annual">An annual</option><option value="special">A special</option><option value="collected">A collected edition</option></Choice>
                <Field label={f.kind === "collected" ? "Volume" : "Number"} value={f.number} onChange={set("number")}/>
                <Field label="Year the run started" inputMode="numeric" value={f.year} onChange={set("year")}/>
                <Field label="Title" value={f.title} onChange={set("title")}/>
            </div>
        </Modal>
    );
}
