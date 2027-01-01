// Placeholder art for the mockups: invented comics, drawn in code. No real covers.

const dots = (id, color, size = 7, r = 1.7) =>
    `<pattern id="${id}" width="${size}" height="${size}" patternUnits="userSpaceOnUse" patternTransform="rotate(35)"><circle cx="${size / 2}" cy="${size / 2}" r="${r}" fill="${color}"/></pattern>`;

/** A repeatable pseudo-random sequence, so the art is the same on every load. */
function seeded(seed)
{
    let s = seed * 7919 + 17;
    return () => (s = (s * 16807) % 2147483647) / 2147483647;
}

function skyline(seed, x0, x1, base, min, max, color, lit)
{
    const rnd = seeded(seed);
    let out = "", x = x0;
    while (x < x1)
    {
        const w = 18 + rnd() * 34, h = min + rnd() * (max - min);
        out += `<rect x="${x.toFixed(0)}" y="${(base - h).toFixed(0)}" width="${Math.ceil(w) + 1}" height="${Math.ceil(h)}" fill="${color}"/>`;
        if (rnd() > .6) out += `<path d="M${(x + w / 2 - 2).toFixed(0)} ${(base - h - 22).toFixed(0)}h4v24h-4z" fill="${color}"/>`;
        if (lit) for (let wy = base - h + 10; wy < base - 8; wy += 13) for (let wx = x + 6; wx < x + w - 8; wx += 10)
            if (rnd() > .62) out += `<rect x="${wx.toFixed(0)}" y="${wy.toFixed(0)}" width="4" height="6" fill="${lit}"/>`;
        x += w;
    }
    return out;
}

/** A caped figure, 100 wide and 200 tall, standing at the bottom middle of its box. */
const figure = (x, y, s, body, cape, flip = 1) =>
    `<g transform="translate(${x} ${y}) scale(${s * flip} ${s})"><path fill="${cape}" d="M-10-158C-46-140-60-70-78-6-58-18-48-10-40 2-26-12-12-8 0 0 10-10 26-14 40-4 34-60 30-130 12-158Z"/><path fill="${body}" d="M0-192c12 0 19 9 18 21-1 10-6 16-9 20 16 4 26 10 28 26l6 44-12 3-9-36-3 34 10 80h-18L0-70-11 0h-18l8-80-3-34-12 34-11-4 10-44c3-15 12-20 28-24-4-4-9-10-9-20 0-12 6-20 18-20Z"/></g>`;

const moon = (x, y, r, color, tone) => `<circle cx="${x}" cy="${y}" r="${r}" fill="${color}"/><circle cx="${x}" cy="${y}" r="${r}" fill="url(#${tone})" opacity=".55"/>`;

const SCENES = {
    city: (p, n, t) => `${moon(210, 190, 92, p[1], t)}${skyline(n, 0, 300, 450, 90, 210, p[2], "")}${skyline(n + 5, 0, 300, 450, 40, 130, p[3], p[1])}${figure(96, 340, .72, p[3], p[4])}`,
    bolt: (p, n, t) => `<rect y="150" width="300" height="300" fill="url(#${t})" opacity=".5"/><path d="M190 96 92 282h62l-34 168 124-212h-66l52-142Z" fill="${p[1]}"/><path d="M190 96 92 282h62l-34 168 50-180h-58Z" fill="${p[4]}"/>${figure(228, 450, .78, p[3], p[2], -1)}`,
    eye: (p, n, t) => `<path d="M-10 300Q150 130 310 300 150 430-10 300Z" fill="${p[1]}"/><circle cx="150" cy="288" r="62" fill="${p[4]}"/><circle cx="150" cy="288" r="62" fill="url(#${t})"/><circle cx="150" cy="288" r="28" fill="${p[3]}"/><circle cx="168" cy="268" r="9" fill="${p[1]}"/><path d="M-10 288Q150 96 310 288L310 232Q150 70-10 232Z" fill="${p[3]}"/>${skyline(n, 0, 300, 450, 14, 56, p[3], p[1])}`,
    sea: (p, n, t) => `${moon(88, 200, 58, p[1], t)}<path d="M0 330q38-18 75 0t75 0 75 0 75 0V450H0Z" fill="${p[2]}"/><path d="M90 300h150l-22 52H112Z" fill="${p[3]}"/><path d="M120 262h86v38h-86zM150 226h16v36h-16z" fill="${p[3]}"/><path d="M130 272h12v14h-12zM152 272h12v14h-12zM174 272h12v14h-12z" fill="${p[1]}"/><path d="M0 366q38-18 75 0t75 0 75 0 75 0V450H0Z" fill="${p[4]}"/><path d="M0 404q38-18 75 0t75 0 75 0 75 0V450H0Z" fill="${p[3]}"/>`,
    orbit: (p, n, t) => `<circle cx="150" cy="330" r="130" fill="${p[2]}"/><circle cx="150" cy="330" r="130" fill="url(#${t})" opacity=".6"/><ellipse cx="150" cy="316" rx="200" ry="34" fill="none" stroke="${p[1]}" stroke-width="9" transform="rotate(-18 150 316)"/><path d="M196 150l16 58-16 14-16-14Z" fill="${p[1]}"/><path d="M180 208l-18 26 18-6zM212 208l18 26-18-6z" fill="${p[4]}"/>`,
    crown: (p, n, t) => `<rect width="300" height="450" fill="url(#${t})" opacity=".35"/><path d="M60 330 42 196l58 62 50-96 50 96 58-62-18 134Z" fill="${p[1]}"/><path d="M60 344h180v26H60z" fill="${p[4]}"/><path d="M150 162l50 96 58-62-18 134h-90Z" fill="${p[4]}" opacity=".55"/><path d="M0 410 300 378V450H0Z" fill="${p[3]}"/>`,
};

// sky, light, mid, dark, accent
const INK = {
    night: ["#152a5c", "#ffe27a", "#1f4aa8", "#0a1126", "#e5484d"],
    rust: ["#c8452c", "#ffe9c7", "#8e2a22", "#1c0d12", "#f4a62a"],
    teal: ["#0f6a6e", "#e8f6d8", "#0a4650", "#06171d", "#ff7d4d"],
    violet: ["#4a2a7d", "#ffd0e6", "#6d3fb0", "#150a2a", "#35d0c0"],
    bone: ["#e9dfc8", "#fffaf0", "#b7a98a", "#1d1b22", "#c8322f"],
    acid: ["#b9c92e", "#fdffe1", "#6b8f1c", "#131a0b", "#e0418a"],
};

export const COMICS = {
    ferry: {title: "Night Ferry", pub: "Lantern", scene: "sea", ink: "night"},
    harbor: {title: "Glass Harbor", pub: "Lantern", scene: "city", ink: "teal"},
    king: {title: "The Paper King", pub: "Quarto", scene: "crown", ink: "bone"},
    voltage: {title: "Voltage", pub: "Ampersand", scene: "bolt", ink: "rust"},
    orbit: {title: "Low Orbit", pub: "Ampersand", scene: "orbit", ink: "violet"},
    saint: {title: "Saint Static", pub: "Ampersand", scene: "bolt", ink: "acid"},
    witness: {title: "Witness", pub: "Quarto", scene: "eye", ink: "rust"},
    hollow: {title: "Hollow Crown", pub: "Quarto", scene: "crown", ink: "violet"},
    meridian: {title: "Red Meridian", pub: "Lantern", scene: "orbit", ink: "rust"},
    vigil: {title: "Vigil", pub: "Lantern", scene: "city", ink: "night"},
    tide: {title: "Dead Tide", pub: "Quarto", scene: "sea", ink: "teal"},
    sleepless: {title: "Sleepless", pub: "Ampersand", scene: "eye", ink: "violet"},
};

let uid = 0;

/** A cover as an SVG string. `label` is the issue number or volume. */
export function cover(key, label = "", seed = 1, vary = false)
{
    const c = vary ? {...COMICS[key], scene: Object.keys(SCENES)[seed % 4], ink: Object.keys(INK)[(seed * 5 + 1) % 6]} : COMICS[key], p = INK[c.ink], t = `d${uid++}`;
    const words = c.title.toUpperCase().split(" ");
    const lines = words.length === 1 ? words : [words.slice(0, -1).join(" "), words.at(-1)];
    const size = l => Math.min(86, 470 / l.length);
    let y = 34;
    const title = lines.map(l =>
    {
        const s = size(l);
        y += s * .8;
        const line = `<text x="150" y="${y.toFixed(0)}" font-size="${s.toFixed(0)}" text-anchor="middle" textLength="${l.length > 3 ? 264 : 130}" lengthAdjust="spacingAndGlyphs">${l}</text>`;
        y += 8;
        return line;
    }).join("");
    return `<svg viewBox="0 0 300 450" preserveAspectRatio="xMidYMid slice" role="img" aria-label="${c.title} ${label}"><defs>${dots(t, p[3], 7 + seed % 3, 1.6)}</defs><rect width="300" height="450" fill="${p[0]}"/>${SCENES[c.scene](p, seed + c.title.length, t)}<g font-family="'Barlow Condensed',Impact,sans-serif" font-weight="800" fill="${p[1]}" stroke="${p[3]}" stroke-width="9" stroke-linejoin="round" paint-order="stroke">${title}</g><g font-family="'Barlow Condensed',Impact,sans-serif" font-weight="700"><rect x="0" y="0" width="300" height="24" fill="${p[3]}"/><text x="12" y="17" font-size="14" fill="${p[1]}" letter-spacing="2">${c.pub.toUpperCase()}</text><text x="288" y="17" font-size="14" text-anchor="end" fill="${p[1]}">${label}</text></g></svg>`;
}

/** A wide panel for the hero banner. */
export function heroArt()
{
    const p = INK.night;
    return `<svg viewBox="0 0 1600 700" preserveAspectRatio="xMaxYMid slice" aria-hidden="true"><defs>${dots("hd", "#0a1126", 9, 2.2)}<linearGradient id="hs" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#0d1c47"/><stop offset="1" stop-color="#2a57c4"/></linearGradient></defs><rect width="1600" height="700" fill="url(#hs)"/>${moon(1120, 250, 200, p[1], "hd")}${skyline(3, 500, 1600, 700, 120, 330, "#16357f", "")}${skyline(9, 300, 1600, 700, 60, 210, "#0a1126", p[1])}${figure(1120, 510, 1.55, "#060a18", "#e5484d")}<path d="M980 508h290v200H980z" fill="#060a18"/></svg>`;
}

/* ── Pages for the guided reader ─────────────────────────────────────────── */

const caption = (x, y, w, lines) => `<g><rect x="${x}" y="${y}" width="${w}" height="${lines.length * 22 + 14}" fill="#ffe98a" stroke="#111" stroke-width="2.5"/>${lines.map((l, i) => `<text x="${x + 10}" y="${y + 24 + i * 22}">${l}</text>`).join("")}</g>`;
const bubble = (x, y, rx, lines, tx, ty) => `<g><path d="M${x - 14} ${y + 10}L${tx} ${ty}L${x + 16} ${y + 10}Z" fill="#fff" stroke="#111" stroke-width="2.5"/><ellipse cx="${x}" cy="${y}" rx="${rx}" ry="${lines.length * 13 + 18}" fill="#fff" stroke="#111" stroke-width="2.5"/>${lines.map((l, i) => `<text x="${x}" y="${y + 7 + (i - (lines.length - 1) / 2) * 22}" text-anchor="middle">${l}</text>`).join("")}</g>`;

function drawPage(id, panels)
{
    const clips = panels.map(([x, y, w, h], i) => `<clipPath id="${id}c${i}"><rect width="${w}" height="${h}"/></clipPath>`).join("");
    const body = panels.map(([x, y, w, h, art], i) => `<g transform="translate(${x} ${y})"><g clip-path="url(#${id}c${i})">${art}</g><rect width="${w}" height="${h}" fill="none" stroke="#111" stroke-width="5"/></g>`).join("");
    return `<svg viewBox="0 0 800 1200" width="800" height="1200"><defs>${clips}${dots("tone", "#0a1126", 8, 1.9)}${dots("toneR", "#5c1420", 8, 2)}</defs><rect width="800" height="1200" fill="#f7f3e8"/><g font-family="'Barlow Condensed',sans-serif" font-weight="700" font-size="21" fill="#111">${body}</g></svg>`;
}

const grin = (x, y, s) => `<g transform="translate(${x} ${y}) scale(${s})"><path fill="#ffd21f" d="M-19-15-4-6-16-3ZM19-15 4-6 16-3Z"/><path fill="#ffd21f" d="M-28-1Q0 18 28-1 25 28 0 28-25 28-28-1Z"/><path fill="#060a18" d="M-24 4-17 14-11 8-5 17 0 10 5 17 11 8 17 14 24 4 20 13 12 20 6 16 0 23-6 16-12 20-20 13Z"/></g>`;

export const PAGES = [
    {
        panels: [[36, 36, 728, 250], [36, 306, 290, 500], [346, 306, 418, 240], [346, 566, 418, 240], [36, 826, 470, 338], [526, 826, 238, 338]],
        art: [
            `<rect width="728" height="250" fill="#1d3f92"/>${moon(590, 96, 62, "#ffe27a", "tone")}${skyline(4, 0, 728, 250, 60, 150, "#16306f", "")}${skyline(8, 0, 728, 250, 24, 92, "#0a1126", "#ffe27a")}${caption(18, 18, 236, ["The last ferry leaves", "at midnight. Always."])}`,
            `<rect width="290" height="500" fill="#2f66d8"/><rect width="290" height="500" fill="url(#tone)" opacity=".3"/>${skyline(11, 0, 290, 500, 60, 170, "#16306f", "#ffe27a")}<path d="M60 396h230v110H60z" fill="#060a18"/>${figure(180, 398, 1.25, "#060a18", "#e5484d")}${caption(14, 14, 196, ["Tonight it has", "one passenger."])}`,
            `<rect width="418" height="240" fill="#e5484d"/><rect width="418" height="240" fill="url(#toneR)" opacity=".7"/><path d="M0 60 190 132 180 160Q90 170 0 120ZM418 60 228 132 238 160Q328 170 418 120Z" fill="#fff"/><circle cx="128" cy="134" r="20" fill="#111"/><circle cx="290" cy="134" r="20" fill="#111"/><path d="M0 0H418V60L228 134H190L0 60Z" fill="#060a18"/><path d="M0 190h418v50H0z" fill="#060a18"/>`,
            `<rect width="418" height="240" fill="#f2b632"/><path d="M209 110 418-40V300ZM209 110 0-60V290ZM209 110 90-60H330Z" fill="#ffd95e"/><path d="M0 200 120 150 176 118 236 104 262 120 214 140 282 138 290 156 232 168 190 206 90 240H0Z" fill="#060a18"/><rect x="226" y="62" width="76" height="52" rx="3" transform="rotate(12 264 88)" fill="#fff" stroke="#111" stroke-width="3"/><text x="240" y="92" transform="rotate(12 264 88)" font-size="18">ADMIT 1</text>`,
            `<rect width="470" height="338" fill="#143178"/>${moon(96, 84, 44, "#ffe27a", "tone")}<path d="M150 150h250l-30 76H184Z" fill="#060a18"/><path d="M196 98h150v52H196zM250 44h24v54h-24z" fill="#060a18"/><path d="M210 112h18v20h-18zM242 112h18v20h-18zM274 112h18v20h-18zM306 112h18v20h-18z" fill="#ffe27a"/><path d="M0 214q40-20 79 0t79 0 79 0 79 0 79 0 79 0V338H0Z" fill="#2f66d8"/><path d="M0 258q40-20 79 0t79 0 79 0 79 0 79 0 79 0V338H0Z" fill="#1d3f92"/><path d="M0 300q40-20 79 0t79 0 79 0 79 0 79 0 79 0V338H0Z" fill="#0a1126"/>${caption(184, 284, 272, ["Nobody saw who was steering."])}`,
            `<rect width="238" height="338" fill="#060a18"/>${grin(119, 196, 3.1)}${bubble(119, 62, 92, ["Ticket,", "please."], 128, 150)}`,
        ],
    },
    {
        panels: [[36, 36, 728, 640], [36, 696, 354, 468], [410, 696, 354, 224], [410, 940, 354, 224]],
        art: [
            `<rect width="728" height="640" fill="#e5484d"/><rect width="728" height="640" fill="url(#toneR)" opacity=".5"/><path d="M364 300 728-60V90ZM364 300-10-40V110ZM364 300 728 420V640H640ZM364 300-10 430V650H90ZM364 300 290-10H430Z" fill="#ff7d5c"/>${figure(250, 640, 2.3, "#060a18", "#1f4aa8")}${grin(530, 250, 4.2)}${bubble(560, 92, 130, ["You're early. Everyone", "is early, the first time."], 540, 170)}`,
            `<rect width="354" height="468" fill="#0f2a6b"/><rect width="354" height="468" fill="url(#tone)" opacity=".4"/><path d="M0 380h354v88H0z" fill="#060a18"/>${figure(177, 400, 1.5, "#060a18", "#e5484d", -1)}${bubble(150, 60, 112, ["Where does", "it go?"], 176, 130)}`,
            `<rect width="354" height="224" fill="#060a18"/>${grin(177, 96, 3.2)}${caption(14, 166, 196, ["“Wherever you left off.”"])}`,
            `<rect width="354" height="224" fill="#1d3f92"/>${moon(270, 70, 40, "#ffe27a", "tone")}<path d="M60 128h110l-14 34H74Z" fill="#060a18"/><path d="M82 104h62v24H82z" fill="#060a18"/><path d="M0 156q30-14 59 0t59 0 59 0 59 0 59 0 59 0V224H0Z" fill="#0a1126"/>${caption(14, 14, 124, ["To be continued"])}`,
        ],
    },
].map(({panels, art}, i) => ({panels, svg: drawPage(`p${i}`, panels.map((p, j) => [...p, art[j]]))}));
