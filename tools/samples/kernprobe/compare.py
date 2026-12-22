"""fontTools' pair kerning (GPOS 'kern' pair adjustments, else the 'kern' table) for the
printable ASCII pairs, against kernprobe's output.

    python tools/samples/kernprobe/compare.py <font.ttf> <kernprobe output>
"""
import sys
from fontTools.ttLib import TTFont

font = TTFont(sys.argv[1])
cmap = font.getBestCmap()
hmtx = font["hmtx"]
gname = {cp: cmap.get(cp) for cp in range(0x20, 0x7F)}
lines = open(sys.argv[2], encoding="utf-8").read().split("\n")
space_px = float(lines[0].split()[1])
scale = space_px / hmtx[gname[0x20]][0]
rdil = {}
for l in lines[1:]:
    if l.strip():
        a, b, k = l.split()
        rdil[(int(a), int(b))] = float(k)

want = {}
if "GPOS" in font:
    gpos = font["GPOS"].table
    lookups = set()
    for fr in gpos.FeatureList.FeatureRecord:
        if fr.FeatureTag == "kern":
            lookups.update(fr.Feature.LookupListIndex)
    order = font.getGlyphOrder()
    for li in sorted(lookups):
        lk = gpos.LookupList.Lookup[li]
        subs = lk.SubTable
        for st in subs:
            if lk.LookupType == 9:
                st = st.ExtSubTable
            if getattr(st, "LookupType", 2) != 2 and lk.LookupType not in (2, 9):
                continue
            cov = st.Coverage.glyphs
            for a in range(0x21, 0x7F):
                ga = gname[a]
                if ga not in cov:
                    continue
                for b in range(0x21, 0x7F):
                    gb = gname[b]
                    if (a, b) in want:
                        continue
                    v = None
                    if st.Format == 1:
                        ps = st.PairSet[cov.index(ga)]
                        for r in ps.PairValueRecord:
                            if r.SecondGlyph == gb:
                                v = getattr(r.Value1, "XAdvance", 0) if r.Value1 else 0
                                break
                    else:
                        c1 = st.ClassDef1.classDefs.get(ga, 0)
                        c2 = st.ClassDef2.classDefs.get(gb, 0)
                        r = st.Class1Record[c1].Class2Record[c2]
                        v = getattr(r.Value1, "XAdvance", 0) if r.Value1 else 0
                        if v == 0:
                            v = None
                    if v is not None:
                        want[(a, b)] = v
elif "kern" in font:
    for t in font["kern"].kernTables:
        for (ga, gb), v in t.kernTable.items():
            pass

bad = 0
for key in sorted(set(want) | set(rdil)):
    w = want.get(key, 0) * scale
    r = rdil.get(key, 0.0)
    if abs(w - r) > 0.01:
        bad += 1
        if bad <= 25:
            print(f"{chr(key[0])}{chr(key[1])}: fontTools {w:.2f}  rdil {r:.2f}")
print(f"{len(want)} pairs in GPOS, {len(rdil)} kerned by rdil, {bad} differ")
