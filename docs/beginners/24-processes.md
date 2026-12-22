# 24. Starting programs: Process and rdil::process

**Module:** `rdil-process` — start another program, feed it input, read what
it prints, and learn how it ended. **Switch it on:** the `process`
feature. Desktop only (Windows, Linux, macOS): phones do not let apps
start programs.

A developer tool that runs `git` or `adb`, a front end for a command-line
converter, a launcher: each starts programs and shows their output.

## Before you start

```toml
# Cargo.toml
[features]
default = ["process"]
process = ["rdil/process"]
```

Without the feature, a build that uses it fails to compile (`rdil::process` is not there).

## From a screen: the Process element

```dil
Devices : ColumnLayout {
    property string output: ""
    property string status: ""

    Process {
        id: adb
        onStandardOutputReceived: { output += data }
        onFinished: { status = exitCode == 0 ? "done" : "adb failed ({exitCode})" }
        onErrorOccurred: { status = message }
    }

    Button {
        text: adb.running ? "Running…" : "List devices"
        enabled: !adb.running
        onClicked: {
            output = ""
            adb.startWith("adb", ["devices", "-l"])
        }
    }
    Label { text: status }
    TextArea { Layout.fillWidth: true; Layout.fillHeight: true; readOnly: true; text: output }
}
```

- `startWith(program, arguments)` starts it. The program is a full path or a
  name found on the `PATH`.
- Output arrives in pieces, in `onStandardOutputReceived` (`data`). A line can
  be split between two pieces, so add them up as here.
- `onFinished` runs last, after all the output, with `exitCode` (0 usually
  means success).
- `write(text)` sends it input; `closeWriteChannel()` says there is no more;
  `kill()` stops it.
- When the screen that holds the `Process` goes away, the program is stopped.

## From Rust

```rust
thread_local! {
    /// keep it: when the last copy goes, the program is stopped
    static GIT: std::cell::RefCell<Option<rdil::process::Process>> = const { std::cell::RefCell::new(None) };
}

fn git_status(cx: &mut rdil_ui::Cx, repo: &str) {
    let o = rdil::process::Options {
        program: "git".into(),
        args: vec!["status".into(), "--short".into()],
        cwd: repo.into(),                  // where it runs
        ..Default::default()
    };
    let git = rdil::process::Process::start(cx, &o);
    if !git.valid() {
        show_error(cx, git.error());
        return;
    }
    git.on_stdout(|cx, chunk| append_output(cx, chunk));
    git.on_exit(|cx, code| finished(cx, code));
    GIT.with_borrow_mut(|g| *g = Some(git));
}
```

Every callback runs on the frame thread, so it can change the screen.
`o.env` adds or removes environment variables; `o.merge_stderr` puts error
output in the same stream as normal output.

## Safety notes

- Pass arguments as a **list**, never as one string glued together from user
  input: a list cannot be tricked into running something else.
- By default a started program also dies if your app crashes (on Windows and
  Linux), so nothing is left running behind.

## Going further

- [Starting programs reference](../REFERENCE.md#starting-programs-process-and-rdil_process)
- DIL's `dil/process/test` — its tests

## Next

[25. Layouts from data](25-layouts-from-data.md)
