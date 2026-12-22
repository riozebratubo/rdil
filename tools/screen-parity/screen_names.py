"""What a line of screens.txt is called in the runners, the scripts and the reports: the
file's base name. Two of DIL's cases may share one (tests/<dir>/cases/<name>.dil): the
first by path keeps it, another is <dir>_<name>."""
import glob
import os

# DIL's checkout: DIL_ROOT, else the one beside rdil
repo = os.path.normpath(os.environ.get("DIL_ROOT") or os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "..", "dil"))


def screen_name(rel):
    rel = rel.replace("\\", "/")
    base = os.path.basename(rel)[:-4]
    parts = rel.split("/")
    if parts[0] == "tests" and len(parts) == 4:
        same = sorted(p.replace("\\", "/") for p in glob.glob(os.path.join(repo, "tests", "*", "cases", base + ".dil")))
        if len(same) > 1 and not same[0].endswith(rel):
            return parts[1].replace("-", "_") + "_" + base
    return base
