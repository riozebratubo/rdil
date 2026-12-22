// The collation oracle. ICU (Node's Intl.Collator, full ICU) says how
// pairs of strings compare in each locale; rdil_text::collate is checked against them.
//
//   node tools/unicode/collate_oracle.js     # writes tools/unicode/cldr/collation/oracle_<loc>.txt
// (rdil's copy of DIL's tests/text-layout/collate_oracle.js; rdil-text's text_layout suite reads them)
//
// Each line: expected sign (-1, 0, 1), options ("" or "numeric" / "base" / "accent"), a, b,
// tab-separated. The words: each language's classics, case and accent variants, digits and
// punctuation, and random strings drawn from the scripts dil_collate_root.cpp carries (no
// combining marks: ICU normalizes them, DIL's root table holds the precomposed forms).
'use strict';
const fs = require('fs');
const path = require('path');

const OUT = path.join(__dirname, 'cldr', 'collation');
const allkeys = fs.readFileSync(path.join(OUT, 'allkeys_CLDR.txt'), 'utf8');

const RANGES = [
    [0x0020, 0x007E], [0x00A0, 0x024F], [0x0370, 0x03FF], [0x0400, 0x04FF],
    [0x05D0, 0x05EA], [0x0620, 0x064A], [0x0904, 0x0939], [0x1E00, 0x1EFF], [0x2010, 0x2027],
];
// Assigned, non-combining characters of those ranges (the ones allkeys lists alone).
const pool = [];
for (const line of allkeys.split('\n')) {
    const m = /^([0-9A-F]{4,5}) +;/.exec(line);
    if (!m) continue;
    const cp = parseInt(m[1], 16);
    if (!RANGES.some(([a, b]) => cp >= a && cp <= b)) continue;
    const ch = String.fromCodePoint(cp);
    if (/\p{M}/u.test(ch) || ch.normalize('NFD') !== ch && ch.normalize('NFD').length > 2) continue;
    if (/\p{Cc}|\p{Cf}/u.test(ch)) continue;
    pool.push(ch);
}

let seed = 12345;
function rnd(n) {
    seed = (seed * 1103515245 + 12345) & 0x7fffffff;
    return seed % n;
}
function randomWord() {
    const n = 1 + rnd(5);
    let s = '';
    // Mostly from one neighbourhood of the pool, as real words are.
    const base = rnd(pool.length);
    for (let i = 0; i < n; i++)
        s += rnd(4) === 0 ? pool[rnd(pool.length)] : pool[(base + rnd(60)) % pool.length];
    return s;
}

const CLASSICS = [
    'a', 'A', 'á', 'Á', 'à', 'â', 'ä', 'Ä', 'å', 'Å', 'æ', 'Æ', 'ae', 'b', 'B', 'c', 'C', 'ç', 'č', 'ć',
    'ch', 'Ch', 'CH', 'cs', 'd', 'dz', 'dzs', 'dž', 'đ', 'e', 'é', 'è', 'ê', 'ë', 'ę', 'f', 'g', 'ğ', 'gy',
    'h', 'i', 'I', 'ı', 'İ', 'í', 'j', 'k', 'l', 'ł', 'lj', 'll', 'ly', 'm', 'n', 'ñ', 'Ñ', 'ń', 'nj', 'ny',
    'o', 'ó', 'ô', 'ö', 'Ö', 'ő', 'ø', 'Ø', 'œ', 'oe', 'p', 'q', 'r', 'ř', 's', 'š', 'ś', 'ş', 'ß', 'ss',
    'sz', 't', 'þ', 'th', 'ty', 'u', 'ú', 'ü', 'Ü', 'ű', 'v', 'w', 'x', 'y', 'ý', 'z', 'ž', 'ź', 'ż', 'zs',
    'Äpfel', 'Apfel', 'Ärger', 'Arger', 'Österreich', 'Ofen', 'Übel', 'Ufer', 'Straße', 'Strasse', 'Zebra',
    'ål', 'ära', 'öl', 'zebra', 'yxa', 'åsna', 'ärter', 'aal', 'Aarhus', 'Aalborg', 'æble', 'øl', 'år',
    'ñandú', 'nube', 'oso', 'llama', 'luz', 'chata', 'hrad', 'ivan', 'cena', 'čaj', 'řeka', 'rak',
    'ıhlamur', 'ilk', 'İstanbul', 'Istanbul', 'çay', 'cam', 'şeker', 'sabun', 'dağ', 'dal',
    'łódź', 'lody', 'ąbc', 'ćma', 'źle', 'żaba', 'csak', 'cukor', 'dzsungel', 'gyár', 'győr', 'nyár',
    'szó', 'zsák', 'đak', 'džep', 'ljubav', 'njiva', 'αλφα', 'Άλφα', 'βήτα', 'γάμμα', 'ёлка', 'еда',
    'жук', 'Яблоко', 'яблоко', 'їжак', 'ґанок', 'كتاب', 'قلم', 'آب', 'شمس', 'שלום', 'אבא', 'कमल', 'खेल',
    'a-b', 'ab', 'a b', 'a_b', 'a.b', "a'b", '(a)', '#1', '$5', '€5', '1', '2', '10', '02', '1.5',
    'item 2', 'item 10', 'item 02', 'x1y', 'x10y', 'x9y', 'A1', 'a1', 'résumé', 'resume', 'Resume',
    'coop', 'co-op', 'côte', 'cote', 'coté', 'côté', 'Mc', 'Mac', 'vår', 'var', 'Vår', 'yü', 'yu',
];

const LOCALES = ['und', 'ar', 'cs', 'da', 'de', 'es', 'et', 'fa', 'fi', 'fr', 'hi', 'hr', 'hu', 'lt', 'lv',
                 'nb', 'pl', 'ro', 'sk', 'sl', 'sv', 'tr', 'uk', 'ur', 'vi'];

fs.mkdirSync(OUT, { recursive: true });
for (const loc of LOCALES) {
    const lines = [];
    const words = CLASSICS.slice();
    for (let i = 0; i < 300; i++) words.push(randomWord());
    const opts = [['', {}], ['numeric', { numeric: true }], ['base', { sensitivity: 'base' }],
                  ['accent', { sensitivity: 'accent' }]];
    for (const [name, o] of opts) {
        const c = new Intl.Collator(loc, o);
        const sorted = words.slice().sort(c.compare);
        for (let i = 0; i + 1 < sorted.length; i++) {
            const a = sorted[i], b = sorted[i + 1];
            lines.push([Math.sign(c.compare(a, b)), name, a, b].join('\t'));
        }
        if (name !== '') continue;
        for (let i = 0; i < 400; i++) {
            const a = words[rnd(words.length)], b = words[rnd(words.length)];
            lines.push([Math.sign(c.compare(a, b)), name, a, b].join('\t'));
        }
    }
    const file = path.join(OUT, 'oracle_' + loc + '.txt');
    fs.writeFileSync(file, '# ICU ' + process.versions.icu + ', Unicode ' + process.versions.unicode + '\n' + lines.join('\n') + '\n');
    console.log(loc, lines.length, 'pairs');
}
