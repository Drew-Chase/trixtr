import {Toast} from "@heroui/react";
import {QueryClientProvider} from "@tanstack/react-query";
import {Component, lazy, StrictMode, Suspense, useEffect, type ReactNode} from "react";
import ReactDOM from "react-dom/client";
import {BrowserRouter, Navigate, Outlet, Route, Routes, useLocation} from "react-router-dom";

import "./css/index.css";
import Navigation from "./components/Navigation";
import {UpdateNotice} from "./components/Updates";
import {Failed, Loading} from "./components/ui";
import {queryClient, useAuth} from "./lib/api";
import Home from "./pages/Home";
import IssuePage from "./pages/IssuePage";
import LibraryPage from "./pages/LibraryPage";
import SearchPage from "./pages/SearchPage";
import SeriesPage from "./pages/SeriesPage";
import SignIn from "./pages/SignIn";

const Reader = lazy(() => import("./reader/Reader"));
const Downloads = lazy(() => import("./pages/Downloads"));
const Organize = lazy(() => import("./pages/Organize"));
const Settings = lazy(() => import("./pages/settings/Settings"));

function ScrollToTop()
{
    const {pathname} = useLocation();
    useEffect(() => { scrollTo(0, 0); }, [pathname]);
    return null;
}

/** Keeps one broken page from taking the rest with it. */
class Guard extends Component<{ children: ReactNode }, { error: Error | null }>
{
    state = {error: null as Error | null};
    static getDerivedStateFromError(error: Error) { return {error}; }
    render() { return this.state.error ? <div className="page"><Failed error={this.state.error} retry={() => location.reload()}/></div> : this.props.children; }
}

/** The bar at the top and the page below it. */
function Frame()
{
    const {pathname} = useLocation();
    return <><Navigation/><Guard key={pathname.split("/").slice(0, 3).join("/")}><Suspense fallback={<Loading/>}><Outlet/></Suspense></Guard><UpdateNotice/></>;
}

function App()
{
    const auth = useAuth();
    if (auth.isPending) return <Loading/>;
    if (auth.error) return <Failed error={auth.error} retry={() => void auth.refetch()}/>;
    const {user, needs_setup} = auth.data;
    if (!user) return <SignIn setup={needs_setup}/>;
    return (
        <Suspense fallback={<Loading/>}>
            <ScrollToTop/>
            <Routes>
                <Route path="/read/:id" element={<Guard><Reader/></Guard>}/>
                <Route element={<Frame/>}>
                    <Route path="/" element={<Home/>}/>
                    <Route path="/library" element={<LibraryPage/>}/>
                    <Route path="/series/:id" element={<SeriesPage/>}/>
                    <Route path="/issue/:id" element={<IssuePage/>}/>
                    <Route path="/search" element={<SearchPage/>}/>
                    {user.downloads && <Route path="/downloads/:tab?" element={<Downloads/>}/>}
                    {user.library && <Route path="/organize" element={<Organize/>}/>}
                    <Route path="/settings/:section?" element={<Settings/>}/>
                    <Route path="*" element={<Navigate to="/" replace/>}/>
                </Route>
            </Routes>
        </Suspense>
    );
}

ReactDOM.createRoot(document.getElementById("root")!).render(
    <StrictMode>
        <QueryClientProvider client={queryClient}>
            <BrowserRouter><App/></BrowserRouter>
            <Toast.Provider placement="bottom"/>
        </QueryClientProvider>
    </StrictMode>
);
