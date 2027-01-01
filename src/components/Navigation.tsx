import {NavLink} from "react-router-dom";

export default function Navigation()
{
    return (
        <nav className="sticky top-0 z-40 flex h-16 items-center px-6">
            <NavLink to="/" className="text-xl font-bold">trixtr</NavLink>
        </nav>
    );
}
