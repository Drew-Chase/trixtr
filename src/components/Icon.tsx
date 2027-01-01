// Drawn here rather than loaded, so nothing is asked of another server.
const PATHS = {
    read: "M12 6.5C10 5 7 4.300 3 4.300v13.400c4 0 7 .7 9 2.300 2-1.600 5-2.300 9-2.300V4.300c-4 0-7 .7-9 2.200Zm1 1.700c1.500-1 3.500-1.600 6-1.800v9.400c-2.300.2-4.400.7-6 1.500Z",
    plus: "M11 4h2v7h7v2h-7v7h-2v-7H4v-2h7z",
    check: "m9.500 18.500-6-6 1.500-1.500 4.500 4.500L19 6l1.500 1.500z",
    search: "M10.500 3a7.500 7.500 0 0 1 5.900 12.100l4.300 4.300-1.400 1.400-4.300-4.300A7.500 7.500 0 1 1 10.500 3Zm0 2a5.500 5.500 0 1 0 0 11 5.500 5.500 0 0 0 0-11Z",
    download: "M11 3h2v9.200l3.500-3.500 1.400 1.400L12 16l-5.900-5.900 1.400-1.400 3.500 3.500zM4 19h16v2H4z",
    left: "m15 4.500 1.500 1.500-6 6 6 6-1.500 1.500-7.500-7.500z",
    right: "m9 4.500-1.500 1.500 6 6-6 6L9 19.500l7.500-7.500z",
    up: "m4.500 15 1.500 1.500 6-6 6 6 1.500-1.500L12 7.500z",
    down: "m4.500 9 1.500-1.500 6 6 6-6L19.500 9 12 16.500z",
    home: "M12 3 3 10.500V21h7v-6h4v6h7V10.500z",
    books: "M3 4h5v16H3zM10 4h5v16h-5zM16.500 5l4-1 3 15-4 1z",
    folder: "M3 5h7l2 2.500h9V19H3z",
    pause: "M6 5h4v14H6zM14 5h4v14h-4z",
    play: "M7 4v16l13-8z",
    x: "m5 6.400 1.400-1.400L12 10.600 17.600 5 19 6.400 13.400 12l5.600 5.600-1.400 1.400-5.600-5.600L6.400 19 5 17.600l5.600-5.600z",
    settings: "M4 6h9v2H4zM17 6h3v2h-3zM14 4.500h2v5h-2zM4 11h3v2H4zM11 11h9v2h-9zM8 9.500h2v5H8zM4 16h9v2H4zM17 16h3v2h-3zM14 14.500h2v5h-2z",
    edit: "M4 16.500V20h3.500L18 9.500 14.500 6zM15.500 5 17 3.500 20.500 7 19 8.500z",
    trash: "M6 8h12l-1 13H7zM9 3h6l1 2h4v2H4V5h4z",
    dots: "M5 10a2 2 0 1 1 0 4 2 2 0 0 1 0-4ZM12 10a2 2 0 1 1 0 4 2 2 0 0 1 0-4ZM19 10a2 2 0 1 1 0 4 2 2 0 0 1 0-4Z",
    refresh: "M12 5a7 7 0 1 0 7 7h2a9 9 0 1 1-9-9V0l5 4-5 4z",
    expand: "M4 4h6v2H6v4H4zM14 4h6v6h-2V6h-4zM4 14h2v4h4v2H4zM18 14h2v6h-6v-2h4z",
    grid: "M4 4h7v7H4zM13 4h7v7h-7zM4 13h7v7H4zM13 13h7v7h-7z",
    warn: "M12 3 1.500 21h21zM11 10h2v5h-2zM11 17h2v2h-2z",
    copy: "M8 3h12v13h-3v-2h1V5h-8v1H8zM4 8h12v13H4zM6 10v9h8v-9z",
    undo: "M8 4v4h6a6 6 0 0 1 0 12H7v-2h7a4 4 0 0 0 0-8H8v4L2 9z"
};
export type IconName = keyof typeof PATHS;

export default function Icon({name, className = "size-5"}: { name: IconName; className?: string })
{
    return <svg viewBox="0 0 24 24" aria-hidden="true" className={`${className} flex-none fill-current`}><path fillRule="evenodd" d={PATHS[name]}/></svg>;
}
