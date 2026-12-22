# image-parity: rdil-image against DIL's decoders

`run.ps1` builds two dumpers and runs both over every picture git knows of:

- `dump.cpp` (built here with CMake): DIL's `dil_png`, `dil_jpeg`, `dil_gif`,
  `dil_webp` (`webp_info`) and `dil_heif` (`heif::info`);
- `crates/rdil-image/examples/image_dump.rs`: rdil-image's.

Each prints one line a file: its kind, then its size and an FNV-1a hash of the RGBA,
or the decoder's error. A JPEG is decoded whole and again shrunk to at most 64 x 64; a
GIF's frames and delays are hashed together; a WebP or HEIF gives the size and the
frame count its headers say. The lines have to be identical: the same bytes decode to
the same pixels and the same words on both.

The outputs land in `out/` (`dil.txt`, `rdil.txt`), which is not committed.

`-Fuzz` runs both over damaged copies instead (`mutate.py`: cut short, bytes flipped,
a fixed seed), which is where the error messages are compared.

`-Svg` does the same for rdilc's `svg.rs` against dilc's `dil_svg.cpp` (`svg_dump.cpp`,
`rdilc/examples/svg_dump.rs`): the error, or the icon's viewBox, size, shape count and a
hash of every shape's ops, point bits, colours and stroke settings. With `-Fuzz`, over
damaged copies of every `.svg`.

`-Rich` does the same for rdil-text's `rich` module against DIL's dil_rich_parse.cpp and
dil_rich_md.cpp (`rich_dump.cpp`, `crates/rdil-text/examples/rich_dump.rs`): every `.md`
git knows of, read as Markdown (markdown_to_markup, then parse) and as markup, hashed as
markup, plain text, runs and links. A damaged copy that is not UTF-8 is left out on both
sides (rdil's text is a Rust String).

`-Glsl` does the same for rdilc's GLSL-subset front end (`rdilc/src/glsl/`: parser*.rs,
gles.rs) against dilc's dil_glsl_subset.cpp (`glsl_dump.cpp`,
`rdilc/examples/glsl_dump.rs`). `shaders.py` takes every `fragment { }` / `vertex { }`
block out of the repo's .dil files, plus every `.frag` / `.vert`; each text goes through
glsl_to_gles as a fragment and as a vertex stage, through effect_interface (and
effect_interface_vertex) first, and through parse() plain and in builtin mode, whose facts,
wraps, vector compares and do-loops are hashed. Both dumpers run on dilc's 256 MB compiler
stack, since some test shaders nest hundreds deep. With `-Fuzz`, ten damaged copies of each
shader: tokens dropped, doubled or swapped for other GLSL tokens. `glsl_dump --full <file>`
prints the GLES text of one shader, to look at a difference.

Last run (2026-12-06): 1912 pictures and 1848 damaged copies agree; 259 SVGs and 3108
damaged copies agree; 379 .md files and 4548 damaged copies (2203 of them UTF-8) agree;
354 shaders and 3540 damaged copies agree (143 different error messages among them).
