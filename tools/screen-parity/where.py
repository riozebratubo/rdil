"""Which run a helper script is asked about: the screens' (out/, run.ps1) or, with
`--style <s>` among its arguments, the controls' in that style (out-controls/<s>/,
controls.ps1)."""
import os

here = os.path.dirname(os.path.abspath(__file__))


def run_of(argv):
    """(out folder, C++ runner, Rust runner, the arguments without the switch)."""
    argv = list(argv)
    if "--style" in argv:
        at = argv.index("--style")
        style = argv[at + 1]
        del argv[at:at + 2]
        out = os.path.join(here, "out-controls", style)
        rs = os.path.join(here, "..", "..", "target", "screen-parity-controls", "release", "screen_run_%s.exe" % style)
    else:
        out = os.path.join(here, "out")
        rs = os.path.join(here, "..", "..", "target", "screen-parity", "release", "screen_run.exe")
    return out, os.path.join(out, "cpp", "Release", "screen_run.exe"), rs, argv
