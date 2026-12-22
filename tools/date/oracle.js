// What node's ICU says, for rdil-text's date_modern test to compare its dates with:
//
//   Z <zone> <utc seconds> <offset seconds>  -- every change of a zone's offset
//                                              from 1900 to 2060 (the first line
//                                              of a zone: its offset in 1900)
//   R <lang> <value> <unit> <text>           -- Intl.RelativeTimeFormat, numeric "auto"
//
//   node tools/date/oracle.js > crates/rdil-text/tests/data/date/oracle.txt
//
// (A copy of DIL's tests/runtime-date/oracle.js, for rdil-text's date_modern test.)
//
// Node's tz and CLDR versions are written first; the test reads them only to say
// what it compared with.
'use strict';

const ZONES = [
    'America/Caracas', 'America/New_York', 'America/Santiago', 'America/Sao_Paulo', 'America/St_Johns',
    'Antarctica/Troll', 'Asia/Kolkata', 'Asia/Tehran', 'Asia/Tokyo', 'Australia/Lord_Howe', 'Europe/Dublin',
    'Europe/London', 'Europe/Paris', 'Pacific/Apia', 'Pacific/Chatham', 'Pacific/Kiritimati',
];

const out = [];
out.push(`# node ${process.version} tz ${process.versions.tz} cldr ${process.versions.cldr}`);

const fmts = new Map();
function offsetSec(zone, ms) {
    let f = fmts.get(zone);
    if (!f) {
        f = new Intl.DateTimeFormat('en-US', { timeZone: zone, timeZoneName: 'longOffset', year: 'numeric' });
        fmts.set(zone, f);
    }
    const name = f.formatToParts(new Date(ms)).find(p => p.type === 'timeZoneName').value;   // GMT-03:00
    if (name === 'GMT') return 0;
    const m = /^GMT([+-])(\d\d):(\d\d)(?::(\d\d))?$/.exec(name);
    return (m[1] === '-' ? -1 : 1) * (Number(m[2]) * 3600 + Number(m[3]) * 60 + Number(m[4] || 0));
}

const START = Date.UTC(1900, 0, 1) / 1000, END = Date.UTC(2060, 0, 1) / 1000, STEP = 6 * 3600;
for (const z of ZONES) {
    let prev = offsetSec(z, START * 1000);
    out.push(`Z ${z} ${START} ${prev}`);
    for (let t = START + STEP; t <= END; t += STEP) {
        const now = offsetSec(z, t * 1000);
        if (now === prev) continue;
        // The second it changed.
        let lo = t - STEP, hi = t;
        while (hi - lo > 1) {
            const mid = Math.floor((lo + hi) / 2);
            if (offsetSec(z, mid * 1000) === prev) lo = mid; else hi = mid;
        }
        out.push(`Z ${z} ${hi} ${now}`);
        prev = now;
    }
}

const LANGS = ['en', 'pt', 'es', 'fr', 'de', 'it', 'ru', 'ar', 'pl', 'ja'];
const UNITS = ['second', 'minute', 'hour', 'day', 'week', 'month', 'year'];
const VALUES = [-1000, -21, -5, -3, -2, -1, 0, 1, 2, 3, 5, 11, 21, 101, 1000];
for (const l of LANGS) {
    const f = new Intl.RelativeTimeFormat(l, { numeric: 'auto' });
    for (const u of UNITS)
        for (const v of VALUES)
            out.push(`R ${l} ${v} ${u} ${f.format(v, u)}`);
}

process.stdout.write(out.join('\n') + '\n');
