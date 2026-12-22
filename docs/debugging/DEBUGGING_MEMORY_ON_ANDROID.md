# Debugging memory on Android, step by step

How to find out how much memory an app really uses, where it goes, who
allocated it, and whether it grows. A worked example runs through every step:
An app on the Xiaomi phone (`<serial>`, Android 14), 2026-10-18. Every
command was run and every output is real, trimmed only for length. That run was of
An app's **DIL** build: the Android side (every tool, every number's meaning) is
the same for a rdil app, and where rdil holds its memory differently the guide says
so.

The question was: *VmRSS says ~130 MB; why so much for an app that holds very
little data?* The answer, in short:

- most of that 130 MB is Android's own code, shared with every other app;
- what an app itself owns is about 27 MB of native heap and 30 MB of
  window buffers, and neither grows while you use it;
- a third of the heap is one object, the app's root `ui::Main` (9.3 MB). It
  holds every screen's full tree from startup, about 19,000 nodes. (DIL holds a
  component's children inside it, by value; rdil keeps every item in one arena and
  every component in a store of its own, so the same tree is many smaller
  allocations there: [§6](#6-why-is-a-type-so-big-sizes-from-dwarf).)

Contents:

1. [The mental model: what the numbers mean](#1-the-mental-model-what-the-numbers-mean)
2. [First numbers: VmRSS and dumpsys meminfo](#2-first-numbers-vmrss-and-dumpsys-meminfo)
3. [Is it growing? Watching over time](#3-is-it-growing-watching-over-time)
4. [Which mappings hold it: smaps](#4-which-mappings-hold-it-smaps)
5. [Who allocated it: heapprofd](#5-who-allocated-it-heapprofd)
6. [Why is a type so big: sizes from DWARF](#6-why-is-a-type-so-big-sizes-from-dwarf)
7. [The other kinds: graphics, Java, code](#7-the-other-kinds-graphics-java-code)
8. [What we found in an app](#an app)
9. [Pitfalls](#9-pitfalls)
10. [Cheat sheet](#10-cheat-sheet)

All commands run from the repository's root, in **Git Bash** unless it says
PowerShell. Shorthands used throughout:

```bash
A="adb -s <serial>"            # the phone
P=org.example.app  # the package
pid=$($A shell pidof $P)       # its process id (changes on each start)
S=../dil/tools/android-heap  # the scripts and configs (DIL's)
```

The scripts this guide uses are DIL's, in its `tools/android-heap/` (a DIL checkout beside
this one); `S` names it. Put your app's package name in the `.cfg` files' `process_cmdline`
first.

---

## 1. The mental model: what the numbers mean

A process doesn't "have" a number of megabytes. It has an **address space**: a
list of mappings (ranges of virtual addresses), each backed by a file or by
nothing ("anonymous"). Pages only use RAM once they are touched. Each tool
counts those pages differently:

| term | what it counts | good for |
|---|---|---|
| **VSZ** (virtual size) | every mapped address, touched or not | nothing, on 64-bit (an app's heap alone reserves 66 MB of addresses) |
| **RSS** (resident set) | pages in RAM that this process maps, **shared ones counted in full** | spotting growth; useless as "my app's size" |
| **PSS** (proportional) | resident pages, each shared page divided by the number of processes sharing it | the fair "what this app costs the system"; what Android itself uses |
| **USS / Private** | pages only this process maps | what you'd get back by killing it |
| **Private Dirty** | private pages that were written to | the part that can't be dropped, only swapped |
| **Clean** | pages identical to their file on disk | the kernel can drop them at any time and re-read later |
| **SwapPss** | your pages that were compressed into zram | memory you own but that isn't in RAM right now |

Two Android facts explain most surprises:

**The zygote.** Every app is forked from the `zygote` process, which already
loaded the Java framework (`framework.jar`, `.oat`, `.art` boot image), ICU,
libc, libhwui and so on. A new app inherits all of those pages. RSS counts them
in full in every app; PSS divides them by 100+ processes. That's why even a
hello-world app shows 60-90 MB of RSS.

**File-backed vs anonymous.** Code (`.so`, `.jar`, `.oat`) is mapped from files.
It's clean, shared, and droppable. Heap (`malloc`, `new`, Java objects) is
anonymous dirty memory that belongs to you alone. **Anonymous dirty memory is
the number to care about.** When it runs out, the low-memory killer (`lmkd`)
kills apps, starting with background ones.

---

## 2. First numbers: VmRSS and dumpsys meminfo

### VmRSS: a quick look, no permissions needed

```bash
$A shell "grep -E 'VmRSS|RssAnon|RssFile|RssShmem' /proc/$pid/status"
```
```
VmRSS:     93604 kB
RssAnon:   19744 kB     <- private-ish: heap, stacks
RssFile:   73436 kB     <- code mapped from files, mostly shared
RssShmem:    424 kB
```

`RssFile` was 78% of the total. That's the first sign that RSS overstates what
the app owns. This sample came from the release build in the **background**,
where part of the heap had been swapped out, so RssAnon reads low; see
[Pitfalls](#9-pitfalls).

### dumpsys meminfo: the real breakdown

```bash
$A shell dumpsys meminfo $P
```

Foreground, debug build (columns trimmed):

```
                   Pss    Private  Private  SwapPss    Rss     Heap     Heap     Heap
                 Total    Dirty    Clean    Dirty     Total    Size    Alloc     Free
  Native Heap    26799    26764       20       97    27780    42288    40600     1687
  Dalvik Heap     1162     1148        4      130     1752    10534     2634     7900
 Dalvik Other     7288     1308        0       30    13276
        Stack      760      760        0        0      764
     .so mmap    13237      844    10268        4    50668
    .jar mmap     3194        0     1648        0    46856
    .art mmap     8315     7272      488       62    16000
   EGL mtrack    29592    29592        0        0    29592
    GL mtrack     1608     1608        0        0     1608
        TOTAL    93631    70292    12632      326   195652    52822    43234     9587
```

Read it row by row:

- **Native Heap** is `malloc` (Rust's `Box`, `Vec` and `String` included). For a rdil
  app this is nearly all of "our" memory: the item arena and the component store,
  fonts, the glyph atlas, paint-cache recordings, SQLite. Three columns matter:
  - *Pss / Private Dirty* (26.8 MB): what's resident and ours.
  - *Heap Alloc* (40.6 MB): what the allocator reports as handed out. This also
    counts allocations the zygote made before the fork, which are shared, so it
    reads higher than Private Dirty.
  - *Heap Free*: held by the allocator but unused right now.
- **Dalvik Heap** is Java objects. A NativeActivity app has almost none
  (2.6 MB allocated, mostly framework objects).
- **.so / .jar / .oat / .art mmap** are code. Compare *Rss* (50 MB for `.so`)
  with *Pss* (13 MB): the gap is sharing. In a debug build our own
  `libmain.so` is much bigger than in release, so `.so` reads higher.
- **EGL mtrack** is the window's buffers, allocated by the GPU driver.
  1080 × 2400 px × 4 bytes × 3 buffers = 31 MB, which is what it shows.
  It follows from the screen size and isn't a bug.
- **GL mtrack** is textures and GPU buffers we created: the glyph atlas,
  images, vertex buffers.
- **TOTAL PSS** (93.6 MB) is the honest total. **TOTAL RSS** (195 MB) is the
  inflated one.

The *App Summary* block below the table regroups the same rows (Java Heap,
Native Heap, Code, Graphics, ...). It's handy for a one-line answer.

**Always measure in the foreground** (check `dumpsys activity activities |
grep topResumedActivity`). In the background, Android swaps and trims, and the
numbers stop meaning what you think.

---

## 3. Is it growing? Watching over time

A large number isn't a bug. A number that **keeps going up** is.

### Growth at startup

This is the loop that caught the 3.4 GB paint-cache bug
(`DEBUGGING_A_LAYOUT_BUG.md` §12):

```bash
$A shell am force-stop $P
$A shell monkey -p $P -c android.intent.category.LAUNCHER 1
for i in $(seq 1 12); do sleep 0.5; pid=$($A shell pidof $P); [ -z "$pid" ] && break
  $A shell "grep VmRSS /proc/$pid/status"; done
$A logcat -d | grep "lowmemorykiller: Kill '$P'"      # killed? at what size?
```

### Growth while using the app

Do the same thing over and over (open and close a screen, a dialog, a menu)
and read **Native Heap Alloc** after each round. Memory that's allocated and
then freed returns to the same level. A leak climbs by roughly the same amount
every round.

```bash
for r in 1 2 3 4 5 6; do
  for i in 1 2 3; do                                  # open + close a popup, 3 times
    $A shell input swipe 194 194 194 194 80; sleep 0.7
    $A shell input swipe 194 194 194 194 80; sleep 0.7
  done
  echo "round $r: alloc $($A shell dumpsys meminfo $P | grep -E 'Native Heap  ' | awk '{print $8}') KB"
done
```
```
round 1: alloc 42100 KB
round 2: alloc 41820 KB
round 3: alloc 41308 KB
round 4: alloc 41336 KB
round 5: alloc 41236 KB
round 6: alloc 41164 KB        <- flat: no leak
```

Notes:

- On this phone `input tap` lands press and release in one frame, and rdil
  never sees a click. A zero-length `input swipe x y x y 80` holds the touch
  long enough to register.
- Screenshot first (`$A exec-out screencap -p > s.png`) to find coordinates.
  Before any tap, check the app is still on top, so taps never land in
  another app.
- Wobble of ±1 MB is normal: caches warm up, the allocator keeps freed pages
  around for a while. Look for a **trend** across 5+ rounds.

To find out *what* is leaking, use heapprofd with continuous dumps
([§5](#5-who-allocated-it-heapprofd)) and compare the first dump with the last.

### rdil's own count

A rdil app says what it holds when asked, in the log under `dilmem` (any build):

```bash
$A shell setprop debug.dil.mem 1; $A shell input swipe 10 10 10 10 80   # any input: an idle app draws nothing
$A logcat -d -s dilmem
```

One line, of this shape (the numbers stand for yours):

```
items 4123 | draw list 912384 B (...) | atlas 1 pages 1024x1024 = 1048576 B, 812 glyphs, 3 faces | recordings 3014656 B | malloc in use 27150336 B
```

`items` is the arena's live items, `recordings` the paint cache, `malloc in use`
what the allocator has handed out. Set it again with another value for another line;
the numbers per round are the cheapest leak check there is. The other `debug.dil.*`
switches (paint cache off, whole frames, ...) are listed in
`crates/rdil-host-android/src/diag.rs`.

---

## 4. Which mappings hold it: smaps

`/proc/<pid>/smaps` lists every mapping with its own Rss / Pss / Private_Dirty.
It answers "is the memory in malloc, in the Java heap, in a font file, in the
GPU driver?". It can only be read for a **debuggable** app, through `run-as`:

```bash
$A shell "run-as $P cat /proc/$pid/smaps" > $S/pr_smaps.txt
awk '/^[0-9a-f]+-[0-9a-f]+ /{name=($6==""?"[anon-noname]":$6); for(i=7;i<=NF;i++) name=name" "$i}
     /^Rss:/{rss[name]+=$2} /^Private_Dirty:/{pd[name]+=$2}
     END{for(n in rss) if(rss[n]>500 && n !~ /\.(so|jar|oat|art|apk|vdex|odex|dex)/)
         printf "%8d rss %8d privdirty  %s\n", rss[n], pd[n], n}' $S/pr_smaps.txt | sort -rn
```
```
   28032 rss    26896 privdirty  [anon:libc_malloc]
   12208 rss       48 privdirty  /memfd:jit-cache (deleted)
    6304 rss      300 privdirty  [anon:dalvik-zygote space]
    1260 rss     1136 privdirty  [anon:dalvik-LinearAlloc]
```

So the 27 MB is plain `malloc`. Android names anonymous mappings
(`[anon:libc_malloc]`, `[anon:scudo:primary]` on phones that use the scudo
allocator, `[anon:dalvik-*]` for ART), which makes this grouping work without
symbols.

For a release build, `run-as` is refused and smaps reads "Permission denied".
Build a debug APK (next section).

---

## 5. Who allocated it: heapprofd

**heapprofd** is Android's native heap profiler (Android 10+). It hooks
`malloc`/`free` in the target process and records a call stack for each
allocation. It's driven by `perfetto`, which is already on the phone, so
there's nothing to install. Android Studio's "Native allocations" profiler is
a GUI over the same thing.

### 5.1 A debuggable build

heapprofd only attaches to apps that are **debuggable** (or `profileable`).
Build one. It installs over the release build and keeps the app's data.
PowerShell:

```powershell
.\build.ps1 -Project <app> -Debug
adb -s <serial> install -r out\<app>-debug.apk
```

The build also writes `out\<app>-debug-symbols\arm64-v8a\libmain.so`: the
unstripped library, with full debug info, needed to turn addresses into function
names and to read type sizes ([§6](#6-why-is-a-type-so-big-sizes-from-dwarf)).

A debug build is cargo's dev profile (`opt-level = 1`, debug assertions on), so its
code is bigger and slower than release ([Pitfalls](#9-pitfalls)). A struct's size
does not change with the profile, so the conclusions carry over.

### 5.2 The config

A Perfetto trace config, in text proto format
(`$S/heapprofd.cfg`):

```
buffers { size_kb: 131072  fill_policy: DISCARD }
data_sources {
  config {
    name: "android.heapprofd"
    heapprofd_config {
      sampling_interval_bytes: 1        # record every allocation (exact, slower)
      process_cmdline: "org.example.app"
      shmem_size_bytes: 33554432        # ring buffer between app and heapprofd
      block_client: true                # app waits instead of dropping samples
    }
  }
}
duration_ms: 30000
```

- `sampling_interval_bytes`: `1` records everything, which suits a startup
  picture. The default (4096) samples statistically and is cheap enough to
  leave running for minutes; use it for leak hunts.
- `process_cmdline` matches the process name. If the trace **starts before
  the app does**, heapprofd catches it from its first allocation. If it
  attaches to a running app, it only sees allocations made after that point.
- Add `continuous_dump_config { dump_phase_ms: 5000 dump_interval_ms: 10000 }`
  to get a dump every 10 s instead of one at the end. Comparing dumps shows
  what grew (`heapprofd-leak.cfg` in the same folder).

### 5.3 Record

```bash
$A shell am force-stop $P
MSYS_NO_PATHCONV=1 $A push $S/heapprofd.cfg /data/local/tmp/heapprofd.cfg
MSYS_NO_PATHCONV=1 $A shell "cat /data/local/tmp/heapprofd.cfg | perfetto --txt -c - \
    -o /data/misc/perfetto-traces/pr_heap.pftrace --background"
sleep 2; $A shell monkey -p $P -c android.intent.category.LAUNCHER 1    # start it under the profiler
sleep 32                                                                # let the trace finish
MSYS_NO_PATHCONV=1 $A pull /data/misc/perfetto-traces/pr_heap.pftrace $S/
$A logcat -d | grep -i heapprofd        # "heapprofd_client initialized" = it attached
```

- `MSYS_NO_PATHCONV=1` stops Git Bash from rewriting `/data/...` into
  `C:/Program Files/Git/data/...`. Without it you get "No such file".
- Traces must be written under `/data/misc/perfetto-traces/`; perfetto can't
  write elsewhere.
- The config goes through `cat ... |` because on recent Android, perfetto
  can't read files from `/data/local/tmp` directly.

### 5.4 Read it

There are three ways:

1. **ui.perfetto.dev** in a browser: open the trace and click the heap
   diamond in the process track to get a flame graph. That's the easiest, but
   our `libmain.so` frames show as addresses unless you symbolize first.
2. **trace_processor_shell** (a download from perfetto.dev): SQL over the
   trace, with symbolization via `PERFETTO_BINARY_PATH`.
3. **Our script**, which needs only Python and the NDK. It decodes the
   protobuf directly and symbolizes `libmain.so` with the NDK's
   `llvm-symbolizer`:

```bash
python -I $S/heapprofd_report.py $S/pr_heap.pftrace \
    --lib libmain.so=out/<app>-debug-symbols/arm64-v8a/libmain.so \
    --top 40 --depth 16 > build/report_startup.txt
```

It prints four views. The first is totals. *Live* = allocated − freed, which
is what's still held at the dump:

```
allocated over the run: 193.7 MB, freed: 166.6 MB, LIVE: 27.1 MB
```

27.1 MB of live data matches smaps' 28 MB of `libc_malloc`, so the profile
saw everything. Over 30 s the app churned through 194 MB of short-lived
allocations. That's normal (strings, temporary vectors, per-frame buffers),
though a very high churn rate costs CPU.

The second view is live bytes by library:

```
      22.40 MB  libmain.so                 <- us
       3.76 MB  libGLESv2_adreno.so        <- the GPU driver (shader compiler etc.)
       0.45 MB  libart.so
```

The third is live bytes by the first "interesting" frame. It skips libc,
libc++ and allocator wrappers, so each line names the code that *decided* to
allocate. DIL's build, as measured (a rdil build names Rust paths instead,
`rdil_render::font::Fonts::load_file` and the like; skip `alloc::` frames the same
way):

```
       9.53 MB  create_<ui::Main>       [dil/app/dil_app.h:146]
       2.37 MB  load_file               [dil/render/dil_font.cpp:744]
       2.04 MB  record_end              [dil/render/dil_draw.cpp:876]
       1.88 MB  make<ui::Main *, ...>   [dil/runtime/dil_pool.h:46]
       1.12 MB  make<ui::Dialog *, ...> [dil/runtime/dil_pool.h:46]
       1.05 MB  add_page                [dil/render/dil_font.cpp:332]
       0.97 MB  record_end              [dil/render/dil_draw.cpp:870]
       0.92 MB  tag_kind                [dil/runtime/dil_reflect.cpp:483]
```

The fourth is the top call stacks in full, leaf first. Here's the biggest one:

```
--- 9.53 MB in 1 allocations
    libc.so      malloc
    libmain.so   create_<ui::Main>  [dil/app/dil_app.h:146:16]
    libmain.so   run_               [dil/app/dil_app_android.cpp:1004:19]
    libmain.so   dil_main           [main.cpp:21:16]
    libmain.so   android_main       [dil/app/dil_app_android.cpp:1083:5]
```

"9.53 MB in **1** allocation" means one object of 9.5 MB. Many small
allocations from the same site would read "in 40,000 allocations" instead,
which points at a different kind of problem: per-item overhead, or a
container that's never cleared.

### How to read a site

For each line, open the source and ask three questions:

- **Is it proportional to something real?** The glyph page `add_page` is a
  1024 × 1024 alpha texture, 1 MB by design. Fine.
- **Is it a copy of something that already exists elsewhere?** `load_file`
  reads `/system/fonts/Roboto-Regular.ttf` (2,371,712 bytes, the exact size of
  the allocation) into a buffer (`std::fs::read` in rdil's
  `rdil_render::font`, a `std::vector` in DIL). The file is already on disk;
  `mmap` would make it clean, shared and droppable instead of 2.4 MB of private
  dirty heap.
- **Does it exist in release?** DIL's `tag_kind` fills a reflection table for the
  live inspector, compiled only into debug builds. rdil's reflection is written only
  where it is asked for (`hooks` in `rdilc::build::Options`: tests and the preview),
  so an app's build carries none.

---

## 6. Why is a type so big: sizes from DWARF

In DIL, heapprofd said `ui::Main` is one 9.5 MB allocation: DIL holds a component's
children **inside it, by value**, so the root holds every screen. To see *why*, the
type's layout was read from the debug info in the unstripped `.so`. The NDK ships
`llvm-dwarfdump`:

```bash
DD="$LOCALAPPDATA/Android/Sdk/ndk/27.0.12077973/toolchains/llvm/prebuilt/windows-x86_64/bin/llvm-dwarfdump.exe"
"$DD" --name=Main --show-children -c out/<app>-debug-symbols/arm64-v8a/libmain.so | head
```
```
0x00083e48: DW_TAG_class_type
              DW_AT_name       ("Main")
              DW_AT_byte_size  (0x00917bc0)        <- 9,534,400 bytes
```

**rdil is built the other way.** A component's items live in one arena
(`cx.tree`), and a child component is an entry in the component store, held by its
parent as a `Handle<T>`: 8 bytes. So no rdil type grows with the screens it holds:
the root is small, and the tree is many allocations, each the size of one
component's own fields. In heapprofd that reads as the arena's and the store's
`Vec`s growing (a few large reallocations), and the cost per item is the arena
entry's size. Ask for those sizes the same way: a Rust struct is a
`DW_TAG_structure_type`, named by its last path segment (`--name=Node`,
`--name=Dialog`). Only the debug build's symbols carry types: a release build's
(`release-sym`) keep line tables only.

`dwarf_layout.py` ranks a type's members by size (it reads Rust structs as well as
C++ classes):

```bash
python -I $S/dwarf_layout.py out/<app>-debug-symbols/arm64-v8a/libmain.so Toolbar --top 5
```

DIL's `Toolbar`, as measured:

```
Toolbar: 704096 bytes, 151 members/bases
    45360  @107256   member n17_       ui::MenuItem
    45360  @152616   member n18_       ui::MenuItem
    ...
```

`dwarf_tree_count.py` expands a DIL type's tree of by-value members, counting
instances of every type inside it. It has nothing to expand in rdil (a child is a
`Handle`); the `items` count of `debug.dil.mem`
([§3](#rdils-own-count)) is rdil's measure of the same thing. DIL's `Main`:

```bash
python -I $S/dwarf_tree_count.py <DIL's libmain.so> Main --top 25
```
```
== ui:: components inside (count, sizeof, count*sizeof incl. children) ==
    159 x    23624 =   3756216  ui::Button
     57 x    45360 =   2585520  ui::MenuItem
    240 x     5272 =   1265280  ui::ElevationShadow
      9 x   111440 =   1002960  ui::SpinBox
== dil:: primitives inside ==
    4147 x    472 =   1957384  dil::ItemContainer
    4791 x    336 =   1609776  dil::Anchors
    2114 x    472 =    997808  dil::Rectangle
     576 x   1360 =    783360  dil::Text
primitives total: 19015 objects, 8071656 bytes
```

Now the 9.3 MB has an explanation, and you can tell which parts are worth
changing ([§8](#an app)).

---

## 7. The other kinds: graphics, Java, code

**Graphics** (`EGL mtrack`, `GL mtrack`, `Gfx dev`): the driver's memory,
invisible to heapprofd. EGL mtrack is the swapchain: width × height × 4 ×
(2 or 3) buffers. GL mtrack is our textures. To find the big textures, count
them in rdil (the glyph atlas pages, decoded images) rather than in the driver.
On some phones, `dumpsys gfxinfo $P` and `dumpsys meminfo -a $P` give more
detail.

**Java heap** (`Dalvik Heap`): for Java/Kotlin apps it's the main one. Take a
heap dump and open it in Android Studio's profiler (or Eclipse MAT):

```bash
$A shell am dumpheap $P /data/local/tmp/pr.hprof
MSYS_NO_PATHCONV=1 $A pull /data/local/tmp/pr.hprof
"$LOCALAPPDATA/Android/Sdk/platform-tools/hprof-conv.exe" pr.hprof pr-mat.hprof   # only for MAT
```

For a rdil app the Java heap is a couple of MB of framework objects and isn't
worth chasing.

**Code** (`.so mmap`): the size of `libmain.so` loaded. It's clean and
file-backed, so it costs little. Shrink it for download size, not RAM (see
[Performance](../PERFORMANCE.md), the size section).

**System-wide view**: `$A shell dumpsys meminfo` with no package lists every
process by PSS. `$A shell cat /proc/meminfo` shows the phone's free memory
and zram swap. `$A logcat -d | grep lowmemorykiller` shows who was killed and
when.

---

## 8. What we found in an app

An app's DIL build, foreground, debug build. Release is a little smaller: no
inspector tables, smaller code.

| what | MB | verdict |
|---|---|---|
| shared framework code (`.jar`, `.oat`, `.art`, system `.so`) | ~75 RSS, ~25 PSS | Android's, not ours |
| window buffers (EGL mtrack) | 29.6 | 3 × 1080×2400×4, as expected |
| **native heap, live** | **27.1** | details below |
| Java heap | 2.6 | framework objects |

Inside the 27.1 MB native heap:

| MB | what | verdict |
|---|---|---|
| 9.5 | `ui::Main`: every screen's tree, built at startup | the big one; see below |
| 3.8 | Adreno driver | not ours |
| 3.0 | paint-cache recordings (`dil_draw.cpp` `record_end`) | caching cost; capped at 32,768 vertices per recording; bounded |
| 3.4 | pool slabs (`dil_pool.h`): Online pages repeater 1.88, dialogs 1.12, lists | real content; freed when the repeater shrinks |
| 2.4 | Roboto-Regular.ttf copied into the heap | could be `mmap`ed: −2.4 MB dirty |
| 1.1 | reflection tables (`tag_kind`) | debug builds only |
| 1.0 | glyph atlas page (1024²) | by design |

**No growth.** Six rounds of tab switching and page swipes on the Online
screen, then six rounds of opening and closing the roaster popup and zooming:
Native Heap Alloc stayed between 41.2 and 42.1 MB with no trend.

**Why `ui::Main` is 9.3 MB:**

- rdilc builds every component **by value and eagerly**. Every screen, dialog
  and menu exists from startup, visible or not: about 19,000 nodes at roughly
  425 bytes each.
- A Material `Button` is a subtree of about 40 nodes (23.6 KB): background
  rectangles, a state layer, an `ElevationShadow` of three `RectangularGlow`
  layers (5.3 KB), an IconLabel, a MouseArea, two Timers. An app has 159
  of them. Material Button makes fewer objects: its shadow is a layer
  effect switched on when needed, not three always-present items.
- **Controls that carried every variant** (as measured; fixed since, on
  2026-10-18). `SpinBox` built both its "row" and its "square" button pairs
  (4 Buttons, 2 shown) and was 111 KB in this app; `MenuItem` built both a
  plain row and a `CheckDelegate` row (45 KB), even for items that can never
  be checked. Since the fix, `SpinBox` keeps its square buttons in an
  element-level `if` block (82 → 43 items; its own `sizeof` 78 → 6 KB),
  `MenuItem` is one delegate row for every kind of item (46 → 26 KB; a closed
  `Menu` 148 → 85 items), and `TimePicker` went 213 → 46 items (183 → 17 KB).
  See `docs/PERFORMANCE.md` for the current table.
- `dil::Anchors` is 336 bytes, in 4,791 places (1.6 MB), mostly a fixed
  `AnchorPick[7]`. Most items use one or two anchors.

**In rdil** the same app holds the same items, in the item arena and the component
store rather than in one root object, so no single allocation is 9.5 MB: look for
the arena's `Vec` and the store's in heapprofd's sites, and read the item count
from `debug.dil.mem`. The per-control findings (variants built and never shown,
shadows always present) are about the controls' `.dil`, which rdil shares with DIL,
so they apply to both.

None of this is a bug, and the app is far from any memory limit. It's the
price of DIL's design (no allocations or lookups at run time, everything laid
out in advance). The cheapest reductions, should they ever matter: `mmap` the
system font and create `ElevationShadow` only when elevation > 0 (building
only the active variant in SpinBox/MenuItem is done; ColorDialog,
MessageDialog and ComboBox still carry their closed bodies by value).

---

## 9. Pitfalls

- **Release builds can't be profiled.** No `run-as`, no smaps, no heapprofd.
  Use `-Debug`, or add `<profileable android:shell="true"/>` to the manifest
  (Android 10+), which allows heapprofd on an optimized build.
- **Background numbers lie.** In the background, an app's Native Heap
  Pss fell to 0.5 MB, with 25 MB under SwapPss. The memory was still owned,
  just compressed into zram. Measure in the foreground.
- **Heap Alloc ≠ live.** `dumpsys` "Heap Alloc" (40.6 MB) includes the
  zygote's pre-fork allocations; heapprofd only sees the app's own (27.1 MB).
  Compare heapprofd with smaps `Private_Dirty` of `libc_malloc` instead.
- **Debug vs release.** A debug build's code is several times larger (DIL's
  `-O0`: 17 MB vs 3.4 MB `libmain.so`; rdil's dev profile is `opt-level = 1`, its
  release `opt-level = "z"`), and its allocations are not quite the release
  build's. Type sizes are the same in both; read them from the debug symbols
  ([§6](#6-why-is-a-type-so-big-sizes-from-dwarf)).
- **malloc_debug may be blocked.** The older route,
  `setprop wrap.<pkg> '"LIBC_DEBUG_MALLOC_OPTIONS=backtrace"'` plus
  `am dumpheap -n`, failed on this Xiaomi ("Failed to set property"). heapprofd
  works everywhere from Android 10 on.
- **Git Bash path rewriting.** Any `adb` argument starting with `/` gets
  turned into a Windows path. Prefix with `MSYS_NO_PATHCONV=1`.
- **Attach late, see little.** heapprofd attached to a running app reports
  only what was allocated afterwards. For "what's in the heap", start the
  trace first and launch the app under it.
- **`input tap` doesn't register** in rdil on this phone; use
  `input swipe x y x y 80`.
- **One allocation vs many.** The "in N allocations" count says whether to
  look at a single big object (sizes, §6) or at per-item overhead and
  containers that never shrink.

---

## 10. Cheat sheet

| I want to... | command |
|---|---|
| a quick size | `$A shell "grep -E 'VmRSS\|RssAnon\|RssFile' /proc/$pid/status"` |
| the honest breakdown | `$A shell dumpsys meminfo $P` (TOTAL PSS, Native Heap) |
| every process by PSS | `$A shell dumpsys meminfo` |
| who got killed | `$A logcat -d \| grep lowmemorykiller` |
| watch growth | loop: do X, then read Native Heap Alloc ([§3](#3-is-it-growing-watching-over-time)) |
| a debuggable APK | `.\build.ps1 -Project <app> -Debug` (PowerShell; symbols in `out\<app>-debug-symbols\`) |
| rdil's own count | `$A shell setprop debug.dil.mem 1`, any input, `$A logcat -d -s dilmem` |
| memory per mapping | `$A shell "run-as $P cat /proc/$pid/smaps"` + the awk in [§4](#4-which-mappings-hold-it-smaps) |
| allocation call sites | `perfetto` + `heapprofd.cfg`, then `heapprofd_report.py` ([§5](#5-who-allocated-it-heapprofd)) |
| a leak's call site | same with `heapprofd-leak.cfg` (dump every 10 s); compare first and last dump |
| sizeof a type | `llvm-dwarfdump --name=<Type> -c libmain.so` (debug symbols) |
| its biggest members | `python -I $S/dwarf_layout.py <so> <Type>` |
| what a DIL component holds | `python -I $S/dwarf_tree_count.py <so> <Class>` (DIL builds only) |
| a Java heap dump | `$A shell am dumpheap $P /data/local/tmp/x.hprof` |
| the allocator | `$A shell getprop ro.malloc.impl` (jemalloc here; scudo on most others) |
