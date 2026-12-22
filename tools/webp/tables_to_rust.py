"""dil_webp_tables.inc (C arrays) -> rdil-image's webp_tables.rs: the same numbers, flat.

    python tools/webp/tables_to_rust.py from-dil/dil/runtime/dil_webp_tables.inc crates/rdil-image/src/webp_tables.rs
"""
import re
import sys

src = open(sys.argv[1], encoding="utf-8").read()
out = ["//! VP8's probability, quantiser and mode tables (RFC 6386) and VP8L's distance map, as",
       "//! libwebp (BSD; see dil/third_party/NOTICE) has them. Generated from DIL's",
       "//! dil_webp_tables.inc by tools/webp/tables_to_rust.py -- do not edit.",
       "//! Multi-dimensional C arrays are flat here; the sizes say how to index them.",
       ""]
for m in re.finditer(r"static const (uint8_t|uint16_t) (\w+)((?:\[\d+\])+) = \{(.*?)\};", src, re.S):
    ty, name, dims, body = m.groups()
    dims = [int(x) for x in re.findall(r"\[(\d+)\]", dims)]
    nums = [int(x, 0) for x in re.findall(r"0x[0-9a-fA-F]+|\d+", body)]
    total = 1
    for d in dims:
        total *= d
    assert len(nums) == total, (name, len(nums), total)
    rname = re.sub(r"(?<!^)(?=[A-Z])", "_", name[1:]).upper()
    rty = "u8" if ty == "uint8_t" else "u16"
    out.append(f"/// C's `{name}{''.join(f'[{d}]' for d in dims)}`")
    out.append(f"pub(crate) static {rname}: [{rty}; {total}] = [")
    for i in range(0, total, 16):
        out.append("    " + ", ".join(str(n) for n in nums[i:i + 16]) + ",")
    out.append("];")
    out.append("")
open(sys.argv[2], "w", encoding="utf-8", newline="\n").write("\n".join(out))
