import {toast} from "@heroui/react";
import {useState} from "react";
import {Button, Failed, Field, Loading, Modal, Toggle} from "../../components/ui";
import {api, useAction, useApi, useUser} from "../../lib/api";
import {ago} from "../../lib/format";
import type {User} from "../../lib/types";

export function Account()
{
    const user = useUser(), [now, setNow] = useState(""), [next, setNext] = useState("");
    const save = useAction(() => api("/auth/password", {body: {current: now, new: next}}), {done: () => { setNow(""); setNext(""); toast.success("Password changed"); }});
    return (
        <form className="grid max-w-md gap-5" onSubmit={e => { e.preventDefault(); save.mutate(); }}>
            <p>Signed in as <b className="font-semibold">{user.name}</b>.</p>
            <input type="text" autoComplete="username" value={user.name} readOnly hidden/>
            <Field label="Current password" type="password" autoComplete="current-password" required value={now} onChange={e => setNow(e.target.value)}/>
            <Field label="New password" type="password" autoComplete="new-password" required minLength={8} hint="At least 8 characters" value={next} onChange={e => setNext(e.target.value)}/>
            <div><Button type="submit" look="primary" busy={save.isPending}>Change password</Button></div>
        </form>
    );
}

interface Form { id?: number; name: string; password: string; admin: boolean; library: boolean; downloads: boolean; }
const NEW: Form = {name: "", password: "", admin: false, library: false, downloads: false};

export function People()
{
    const me = useUser(), users = useApi<User[]>("/users");
    const [form, setForm] = useState<Form | null>(null), [removing, setRemoving] = useState<User | null>(null);
    const save = useAction(({id, name, password, ...may}: Form) => id ? api(`/users/${id}`, {method: "PATCH", body: {...may, password: password || undefined}}) : api("/users", {body: {name, password, ...may}}), {refresh: ["users", "auth"], done: () => { setForm(null); toast.success("Saved"); }});
    const remove = useAction((id: number) => api(`/users/${id}`, {method: "DELETE"}), {refresh: ["users"], done: () => setRemoving(null)});
    if (!users.data) return users.error ? <Failed error={users.error}/> : <Loading/>;
    const set = (change: Partial<Form>) => setForm(f => f && {...f, ...change});
    return (
        <>
            <p className="mb-5 text-mute">Everyone has their own place in every comic.</p>
            {users.data.map(u => <div key={u.id} className="item flat">
                <div><b className="font-semibold">{u.name}</b><p className="text-sm text-mute">{[u.admin ? "Admin" : [u.library && "Can manage the library", u.downloads && "Can download"].filter(Boolean).join(", ") || "Can read", u.last_seen && `here ${ago(u.last_seen)}`].filter(Boolean).join(", ")}</p></div>
                <div className="side"><Button small onClick={() => setForm({id: u.id, name: u.name, password: "", admin: u.admin, library: u.library, downloads: u.downloads})}>Edit</Button>{u.id !== me.id && <Button small look="danger" onClick={() => setRemoving(u)}>Remove</Button>}</div>
            </div>)}
            <Button icon="plus" className="mt-5" onClick={() => setForm(NEW)}>Add a person</Button>
            <Modal open={!!form} close={() => setForm(null)} title={form?.id ? form.name : "Add a person"}>
                {form && <form className="grid gap-5" onSubmit={e => { e.preventDefault(); save.mutate(form); }}>
                    {!form.id && <Field label="Name" autoComplete="off" required maxLength={40} value={form.name} onChange={e => set({name: e.target.value})}/>}
                    <Field label={form.id ? "New password" : "Password"} type="password" autoComplete="new-password" required={!form.id} minLength={8} hint={form.id ? "Leave empty to keep it" : "At least 8 characters"} value={form.password} onChange={e => set({password: e.target.value})}/>
                    <Toggle label="Admin" hint="Can do everything, settings and people too" on={form.admin} disabled={form.id === me.id} change={admin => set({admin})}/>
                    {!form.admin && <><Toggle label="Manage the library" hint="Match, organize and correct comics" on={form.library} change={library => set({library})}/><Toggle label="Download" hint="Follow series, search and manage the queue" on={form.downloads} change={downloads => set({downloads})}/></>}
                    <Button type="submit" look="primary" busy={save.isPending}>Save</Button>
                </form>}
            </Modal>
            <Modal open={!!removing} close={() => setRemoving(null)} title={`Remove ${removing?.name}?`} footer={<><Button onClick={() => setRemoving(null)}>Keep</Button><Button look="danger" busy={remove.isPending} onClick={() => remove.mutate(removing!.id)}>Remove</Button></>}><p>Their reading progress is deleted with the account.</p></Modal>
        </>
    );
}
