import {Modal as HeroModal, Spinner, Switch} from "@heroui/react";
import {useId, type ReactNode} from "react";
import {Link, type LinkProps} from "react-router-dom";
import Icon, {type IconName} from "./Icon";

interface Look { icon?: IconName; look?: "primary" | "plain" | "danger"; small?: boolean; children?: ReactNode; className?: string; }
const classes = ({look, small, className}: Look, round = false) => ["btn", look, small && "small", round && "round", className].filter(Boolean).join(" ");

export function Button({icon, look, small, children, className, busy, disabled, ...rest}: Look & { busy?: boolean } & Omit<React.ComponentProps<"button">, "children">)
{
    return (
        <button type="button" {...rest} disabled={disabled || busy} aria-busy={busy} className={classes({look, small, className})}>
            {busy ? <Spinner size="sm" color="current"/> : icon && <Icon name={icon}/>}{children}
        </button>
    );
}

export function IconButton({icon, label, look, small, className, ...rest}: { icon: IconName; label: string } & Omit<Look, "icon" | "children"> & Omit<React.ComponentProps<"button">, "children">)
{
    return <button type="button" title={label} aria-label={label} {...rest} className={classes({look, small, className}, true)}><Icon name={icon}/></button>;
}

export function LinkButton({icon, look, small, children, className, ...rest}: Look & Omit<LinkProps, "children">)
{
    return <Link {...rest} className={classes({look, small, className})}>{icon && <Icon name={icon}/>}{children}</Link>;
}

export const Bar = ({value, label}: { value: number; label?: string }) =>
    <div className="bar" role="progressbar" aria-label={label ?? "Progress"} aria-valuenow={Math.round(value)} aria-valuemin={0} aria-valuemax={100}><i style={{width: `${Math.min(100, Math.max(0, value))}%`}}/></div>;

export function Loading({label = "Loading"}: { label?: string })
{
    return <div className="grid min-h-60 place-items-center" role="status" aria-label={label}><Spinner size="lg"/></div>;
}

/** An empty page that says what to do next, or what went wrong. */
export function Empty({title, children, action}: { title: string; children?: ReactNode; action?: ReactNode })
{
    return <div className="mx-auto grid max-w-md justify-items-center gap-4 px-6 py-20 text-center"><h2 className="text-3xl">{title}</h2>{children && <div className="text-mute">{children}</div>}{action}</div>;
}

export function Failed({error, retry}: { error: Error; retry?: () => void })
{
    return <Empty title="That didn't work" action={retry && <Button icon="refresh" onClick={retry}>Try again</Button>}>{error.message}</Empty>;
}

export function Modal({open, close, title, children, footer, size = "md"}: { open: boolean; close: () => void; title: string; children: ReactNode; footer?: ReactNode; size?: "sm" | "md" | "lg" })
{
    return (
        <HeroModal.Backdrop isOpen={open} onOpenChange={o => { if (!o) close(); }} isDismissable>
            <HeroModal.Container size={size} scroll="inside" placement="auto">
                <HeroModal.Dialog className="border border-line bg-surface">
                    <HeroModal.CloseTrigger aria-label="Close"/>
                    <HeroModal.Header><HeroModal.Heading className="font-display text-2xl">{title}</HeroModal.Heading></HeroModal.Header>
                    <HeroModal.Body className="grid grid-cols-[minmax(0,1fr)] gap-5 p-1 pt-4 text-foreground">{children}</HeroModal.Body>
                    {footer && <HeroModal.Footer className="flex flex-wrap justify-end gap-3">{footer}</HeroModal.Footer>}
                </HeroModal.Dialog>
            </HeroModal.Container>
        </HeroModal.Backdrop>
    );
}

export function Field({label, hint, ...input}: { label: string; hint?: ReactNode } & React.ComponentProps<"input">)
{
    const id = useId();
    return <label className="field"><span>{label}</span><input {...input} aria-describedby={hint ? id : undefined} className="box"/>{hint && <small id={id}>{hint}</small>}</label>;
}

export function TextField({label, hint, ...input}: { label: string; hint?: ReactNode } & React.ComponentProps<"textarea">)
{
    return <label className="field"><span>{label}</span><textarea rows={5} {...input} className="box h-auto! resize-y py-2.5!"/>{hint && <small>{hint}</small>}</label>;
}

export function Choice({label, hint, children, ...select}: { label: string; hint?: ReactNode } & React.ComponentProps<"select">)
{
    return <label className="field"><span>{label}</span><select {...select} className="box">{children}</select>{hint && <small>{hint}</small>}</label>;
}

export function Toggle({label, hint, on, change, disabled}: { label: string; hint?: ReactNode; on: boolean; change: (on: boolean) => void; disabled?: boolean })
{
    return (
        <Switch isSelected={on} onChange={change} isDisabled={disabled}>
            <Switch.Content>
                <Switch.Control><Switch.Thumb/></Switch.Control>
                <span><span className="font-semibold">{label}</span>{hint && <span className="block text-sm text-mute">{hint}</span>}</span>
            </Switch.Content>
        </Switch>
    );
}

export function Head({title, children, note}: { title: string; note?: ReactNode; children?: ReactNode })
{
    return (
        <header className="mb-7 flex flex-wrap items-end justify-between gap-4">
            <div><h1 className="text-[44px] font-extrabold">{title}</h1>{note && <p className="mt-1.5 text-mute">{note}</p>}</div>
            {children && <div className="flex flex-wrap gap-3">{children}</div>}
        </header>
    );
}
