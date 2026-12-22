# 28. Debugging: logs, the preview and rdbg

**Modules:** `debugger` (formatters that show rdil values in Visual Studio
and LLDB; `rdil-dap`, the debug adapter; and rdbg, rdil's own debugger) and
`preview` (the desktop preview).

Something is wrong: a value is not what you expected, a button does nothing,
the layout is off. From the quickest tool to the most thorough:

## 1. Print it

```dil
Debugging : Column {
    property int taps: 0
    Button {
        text: "Tap"
        onClicked: {
            taps += 1
            console.log("taps is now {taps}")
        }
    }
}
```

`console.log(...)` writes to the preview's console, and on Android to
`logcat`:

```powershell
adb logcat -s dil
```

## 2. Look at the screen while it runs: the preview

The desktop preview reloads the screen in place every time a `.dil` file is saved (**hot
reload**), keeping its state where possible, has a layout editor, and an inspector panel:
the screen's properties, the globals, and the element you pick on the screen (turn
**inspect** on in the panel, then click it).

Most layout problems are found here in seconds: select the element, look at
its real `x`, `y`, `width` and `height`. [Debugging a layout
bug](../debugging/DEBUGGING_A_LAYOUT_BUG.md) walks through one.

## 3. Step through it: rdbg

rdbg is a debugger for rdil apps, written in rdil. You set breakpoints on
**`.dil` lines** — a handler, a function, a binding — and step through your
rdil statement by statement, with the call stack and `self`'s properties shown
as rdil, not as generated Rust.

Build it once:

```powershell
cargo build -p rdbg -p rdil-dap                          # in the repository
```

It drives DIL's pinned LLDB (`dil\third_party\lldb`, fetched by DIL's
`tools\dil-debugger\fetch_llvm.sh`), or the `lldb-dap` that `RDIL_LLDB_DAP` names.

Then open your project:

```powershell
.\debugger\rdbg.ps1 -Project samples\hello -Run
```

**Run** (F5) builds a debug build and starts it under the debugger. Click in
the margin to set a breakpoint; F10 steps over, F11 steps in, Shift+F11 steps
out. It can also debug the app on an Android phone.

## 4. In your IDE

A debug build (`.\build.ps1 samples\hello -Platform windows -Debug`, into
`out\hello-win64-debug\`) carries line information that points at the `.dil`
files, so Visual Studio, VS Code or any LLDB/GDB front end shows and stops on
`.dil` lines too. The formatters (the natvis embedded in rdil's PDBs for Visual
Studio, `debugger/lldb/rdil_lldb.py` for LLDB) show rdil's colours, rectangles and ids
readably.

## When the build fails

rdilc's messages give the file, the line, the column and what is wrong, often
with a "did you mean". Read the **first** one first: later errors are often
caused by it.

## Going further

- [Debugging reference](../REFERENCE.md#debugging)
- [Debugging memory on Android](../debugging/DEBUGGING_MEMORY_ON_ANDROID.md)
- [Performance](../PERFORMANCE.md) — when the problem is "too slow"

## You made it

That is every rdil module. From here, the full guides go deeper:
[Creating an app](../CREATING_AN_APP.md) builds a complete app step by step,
and the [reference](../REFERENCE.md) specifies everything.
