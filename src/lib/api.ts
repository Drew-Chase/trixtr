import {MutationCache, QueryCache, QueryClient, useMutation, useQuery, useQueryClient} from "@tanstack/react-query";
import {toast} from "@heroui/react";
import type {AuthState, Issue, Series, User} from "./types";

export class ApiError extends Error
{
    constructor(message: string, readonly status: number) { super(message); }
}

interface Options { method?: "GET" | "POST" | "PUT" | "PATCH" | "DELETE"; body?: unknown; keepalive?: boolean; signal?: AbortSignal; }

/** Ask the server something. What goes wrong comes back as a sentence to show. */
export async function api<T = unknown>(path: string, {method, body, keepalive, signal}: Options = {}): Promise<T>
{
    const form = body instanceof FormData;
    let response: Response;
    try
    {
        response = await fetch(`/api${path}`, {
            method: method ?? (body === undefined ? "GET" : "POST"),
            headers: body === undefined || form ? undefined : {"Content-Type": "application/json"},
            body: body === undefined ? undefined : form ? body : JSON.stringify(body),
            keepalive, signal
        });
    } catch (e)
    {
        if (signal?.aborted) throw e;
        throw new ApiError("Trixtr can't be reached. Is the server running?", 0);
    }
    const text = await response.text();
    let data: unknown = null;
    try { data = text ? JSON.parse(text) : null; } catch { /* not JSON, so no message in it */ }
    if (!response.ok)
    {
        // "bad request: Enter the series" reads better without its first part
        const error = (data as { error?: string } | null)?.error ?? `The server answered ${response.status}`;
        const plain = error.replace(/^(bad request|not found|unauthorized|forbidden|service unavailable|upstream error|too many requests): /, "");
        throw new ApiError(plain.charAt(0).toUpperCase() + plain.slice(1), response.status);
    }
    return data as T;
}

const signedOut = (e: unknown) => e instanceof ApiError && e.status === 401;

export const queryClient: QueryClient = new QueryClient({
    queryCache: new QueryCache({onError: e => { if (signedOut(e)) void queryClient.invalidateQueries({queryKey: ["auth"]}); }}),
    mutationCache: new MutationCache({onError: (e, _v, _c, m) => { if (!m.meta?.quiet) toast.danger(e.message); }}),
    defaultOptions: {
        queries: {
            staleTime: 30_000,
            refetchOnWindowFocus: false,
            retry: (n, e) => n < 2 && !(e instanceof ApiError && e.status >= 400 && e.status < 500)
        }
    }
});

/** Read something, by its address. The address's parts are the key, so "/series" refreshes all of them. */
export function useApi<T>(path: string | null, options: { every?: number | false | ((data: T | undefined) => number | false); stale?: number } = {})
{
    const {every} = options;
    return useQuery<T>({
        queryKey: path ? [...path.split(/[/?]/).filter(Boolean)] : ["none"],
        queryFn: ({signal}) => api<T>(path!, {signal}),
        enabled: path !== null,
        refetchInterval: typeof every === "function" ? q => every(q.state.data) : every,
        staleTime: options.stale
    });
}

/** Change something, then read again what it touched. */
export function useAction<V = void, R = unknown>(run: (v: V) => Promise<R>, options: { refresh?: string[]; done?: (r: R, v: V) => void; quiet?: boolean } = {})
{
    const client = useQueryClient();
    return useMutation<R, Error, V>({
        mutationFn: run,
        meta: {quiet: options.quiet},
        onSuccess: async (r, v) =>
        {
            options.done?.(r, v);
            await Promise.all((options.refresh ?? []).map(key => client.invalidateQueries({queryKey: [key]})));
        }
    });
}

/** Everything that shows issues, for when one changed. */
export const ISSUES = ["home", "library", "series", "issues", "search", "calendar", "wanted", "runs"];

export const useAuth = () => useQuery<AuthState>({
    queryKey: ["auth"], staleTime: Infinity,
    queryFn: async () =>
    {
        const state = await api<AuthState>("/auth/state"), {user} = state;
        // An admin may do everything
        return user?.admin ? {...state, user: {...user, library: true, downloads: true}} : state;
    }
});

/** The signed-in person. Only under the routes that need one. */
export function useUser(): User
{
    const user = useAuth().data?.user;
    if (!user) throw new Error("No one is signed in");
    return user;
}

export const coverUrl = (issue: number, version: string | null, w = 480) => `/api/issues/${issue}/cover?w=${w}&v=${version ?? ""}`;
export const issueCover = (i: Issue, w?: number) => i.cover ? coverUrl(i.id, i.cover, w) : null;
export const seriesCover = (s: Series, w?: number) => s.cover_issue ? coverUrl(s.cover_issue, s.cover, w) : null;
export const pageUrl = (file: { id: number; version: number }, page: number, w?: number) => `/api/files/${file.id}/pages/${page}?v=${file.version}${w ? `&w=${w}` : ""}`;
export const databaseImage = (url: string, w?: number) => `/api/metadata/image?url=${encodeURIComponent(url)}${w ? `&w=${w}` : ""}`;
