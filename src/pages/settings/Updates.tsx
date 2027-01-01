import {useState} from "react";
import {ShowChangelog, UpdateDialog, useUpdates} from "../../components/Updates";
import {Button, Failed, Loading, Toggle} from "../../components/ui";
import {api, useAction} from "../../lib/api";
import {ago} from "../../lib/format";
import type {UpdateState} from "../../lib/types";

export default function Updates()
{
    const query = useUpdates(), [open, setOpen] = useState<"update" | "changelog" | null>(null);
    const check = useAction(() => api("/updates/check", {method: "POST"}), {refresh: ["updates"]});
    const save = useAction((updates: UpdateState["settings"]) => api("/settings", {method: "PUT", body: {updates}}), {refresh: ["updates", "settings"]});
    const state = query.data;
    if (!state) return query.error ? <Failed error={query.error}/> : <Loading/>;
    const {settings} = state;
    return (
        <div className="grid max-w-xl gap-8">
            <section className="grid gap-4">
                <div>
                    <h3 className="text-xl">{state.update ? `Trixtr ${state.update} is out` : `Trixtr ${state.current}`}</h3>
                    <p className="text-mute">{state.update ? `You have ${state.current}.` : state.error ? "" : state.checked_at ? "This is the newest version." : "Not checked yet."}{state.checked_at && ` Checked ${ago(state.checked_at)}.`}</p>
                    {state.error && <p className="text-bad">{state.error}.</p>}
                </div>
                <div className="flex flex-wrap gap-3">
                    {state.update && <Button look="primary" icon="download" onClick={() => setOpen("update")}>{state.can_install ? "Update" : "How to update"}</Button>}
                    <Button icon="refresh" busy={check.isPending} onClick={() => check.mutate()}>Check now</Button>
                    <Button onClick={() => setOpen("changelog")}>What's new</Button>
                </div>
            </section>
            <section className="grid gap-5">
                <Toggle label="Look for new versions" hint="Asks GitHub every six hours. Nothing about you or your comics is sent." on={settings.check} disabled={save.isPending} change={on => save.mutate({...settings, check: on})}/>
                {state.can_install && <Toggle label="Install them by themselves" hint="When nobody has used Trixtr for half an hour and nothing is downloading." on={settings.install} disabled={save.isPending || !settings.check} change={on => save.mutate({...settings, install: on})}/>}
            </section>
            {open === "update" && state.update && <UpdateDialog state={state} close={() => setOpen(null)} changelog={() => setOpen("changelog")}/>}
            {open === "changelog" && <ShowChangelog close={() => setOpen(null)} version={state.update ?? undefined}/>}
        </div>
    );
}
