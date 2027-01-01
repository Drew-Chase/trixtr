import {useState} from "react";
import {Button, Field} from "../components/ui";
import {api, queryClient, useAction} from "../lib/api";

/** Signing in, or making the first account on a new install. */
export default function SignIn({setup}: { setup: boolean })
{
    const [name, setName] = useState(""), [password, setPassword] = useState(""), [again, setAgain] = useState("");
    const send = useAction(() => api(setup ? "/auth/setup" : "/auth/login", {body: {name, password}}), {
        quiet: true,
        done: () => { void queryClient.resetQueries(); }
    });
    const differs = setup && again !== "" && again !== password;
    return (
        <main className="grid min-h-dvh place-items-center p-6">
            <form className="grid w-full max-w-sm gap-5" onSubmit={e => { e.preventDefault(); if (!differs) send.mutate(); }}>
                <img src="/wordmark.svg" alt="Trixtr" className="mx-auto mb-2 h-20"/>
                {setup && <div className="text-center"><h1 className="text-3xl">Make your account</h1><p className="mt-2 text-mute">You'll be the admin. You can add other people later, each with their own place in every comic.</p></div>}
                <Field label="Name" autoComplete="username" autoFocus required maxLength={40} value={name} onChange={e => setName(e.target.value)}/>
                <Field label="Password" type="password" autoComplete={setup ? "new-password" : "current-password"} required minLength={setup ? 8 : undefined} hint={setup && "At least 8 characters"} value={password} onChange={e => setPassword(e.target.value)}/>
                {setup && <Field label="Password again" type="password" autoComplete="new-password" required value={again} onChange={e => setAgain(e.target.value)}/>}
                {(differs || send.error) && <p role="alert" className="text-bad">{differs ? "The passwords aren't the same." : send.error?.message}</p>}
                <Button type="submit" look="primary" busy={send.isPending}>{setup ? "Create account" : "Sign in"}</Button>
            </form>
        </main>
    );
}
