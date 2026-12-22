# Which of the members the shipped controls share each control takes: rdil's copy of
# DIL's tests/controls-core/api_matrix.py, run with rdilc over controls (the fork,
# D4/D58) and held to the same table, api-matrix.txt (a copy of DIL's).
#
# One tiny .dil per (control, member) -- the member written on an instance,
# read in a function or called -- compiled with dilc alone: accepted or
# refused. The table that comes out is compared with api-matrix.txt, so a
# control that loses a member fails, and one that gains one says so (run
# api-matrix-test.ps1 -Update and commit the table).
#
#   python api_matrix.py <rdilc> <controls dir> <work dir> <table> [--update]
#
# The table is the controls review of 2026-11-15's finding as much as a test:
# the columns that are not full are where the controls are not yet alike.
import concurrent.futures
import os
import subprocess
import sys

CONTROLS = """AbstractButton Button ToolButton RoundButton DelayButton CheckBox RadioButton Switch
CheckDelegate ItemDelegate SwipeDelegate MenuItem MenuBarItem TabButton ComboBox SpinBox Slider
RangeSlider Dial Tumbler TextField TextArea Label ProgressBar BusyIndicator PageIndicator Pane
Frame GroupBox Page ToolBar TabBar MenuBar Popup Dialog Menu Drawer ToolTip SwipeView StackView
SplitView MenuSeparator TimePicker ColorDialog MessageDialog FileDialog FolderDialog""".split()

# name, a member written on the instance
WRITES = [
    ('padding', '4'), ('horizontalPadding', '4'), ('verticalPadding', '4'), ('leftPadding', '4'),
    ('rightPadding', '4'), ('topPadding', '4'), ('bottomPadding', '4'), ('spacing', '4'),
    ('topInset', '1'), ('bottomInset', '1'), ('leftInset', '1'), ('rightInset', '1'),
    ('font.pixelSize', '12'), ('font.family', '"x"'), ('font.weight', '700'), ('font.bold', 'true'),
    ('font.italic', 'true'), ('font.underline', 'true'), ('font.strikeout', 'true'),
    ('font.capitalization', 'Font.AllUppercase'),
    ('fontSize', '12'), ('textColor', '"#f00"'), ('color', '"#f00"'), ('hoverEnabled', 'false'),
    ('text', '"t"'), ('icon.source', '""'), ('icon.color', '"#f00"'), ('icon.width', '10'),
    ('icon.height', '10'), ('display', 'Display.IconOnly'), ('cornerRadius', '3'),
    ('background', '"#f00"'), ('background{}', 'Rectangle { }'), ('contentItem{}', 'Item { }'),
    ('indicator{}', 'Item { }'), ('handle{}', 'Item { }'),
    ('checkable', 'true'), ('checked', 'true'), ('autoRepeat', 'true'), ('autoRepeatDelay', '100'),
    ('autoExclusive', 'true'), ('down', 'true'), ('highlighted', 'true'), ('flat', 'true'),
    ('wheelEnabled', 'true'), ('modal', 'true'), ('dim', 'true'), ('closePolicy', 'Popup.NoAutoClose'),
    ('margin', '4'), ('title', '"t"'), ('live', 'true'), ('stepSize', '1'), ('from', '0'), ('to', '1'),
    ('value', '0'), ('wrap', 'true'), ('orientation', 'Dil.Vertical'), ('currentIndex', '0'),
    ('interactive', 'false'), ('editable', 'true'),
]
READS = """pressed down hovered visualFocus mirrored pressX pressY position visualPosition opened
count""".split()
# onClicked is left out: every element takes it (a plain tap handler), so it
# says nothing about a control having a `clicked` of its own.
HANDLERS = """Toggled PressAndHold Released Canceled DoubleClicked Moved Accepted Rejected Opened
Closed AboutToShow AboutToHide Activated Triggered""".split()
CALLS = """click() toggle() open() close() increase() decrease() incrementCurrentIndex()
decrementCurrentIndex() setCurrentIndex(0)""".split()


def members():
    out = []
    for name, value in WRITES:
        out.append((name, '%s: %s' % (name.replace('{}', ''), value), ''))
    for name in READS:
        out.append(('read ' + name, '', 'let v = c.%s' % name))
    for name in HANDLERS:
        out.append(('on' + name, 'on%s: { root.n += 1 }' % name, ''))
    for call in CALLS:
        out.append((call, '', 'c.' + call))
    return out


def main():
    dilc, controls_dir, work, table = sys.argv[1:5]
    update = '--update' in sys.argv[5:]
    rows = members()
    jobs = []
    for control in CONTROLS:
        folder = os.path.join(work, control)
        os.makedirs(folder, exist_ok=True)
        for i, (name, body, statement) in enumerate(rows):
            path = os.path.join(folder, 'm%d.dil' % i)
            src = 'Matrix%s%d : Item {\n    id: root\n    property int n: 0\n    %s {\n        id: c\n        %s\n    }\n' % (
                control, i, control, body)
            if statement:
                src += '    function go() { %s }\n' % statement
            src += '}\n'
            with open(path, 'w', newline='\n') as f:
                f.write(src)
            jobs.append((control, name, path))

    def compile_one(job):
        control, name, path = job
        # rdilc's whole compile: sema, then the Rust (exit 0 only when both went through)
        r = subprocess.run([dilc, path, '--emit-rust', path + '.rs', '--controls', controls_dir, '--style', 'material'],
                           capture_output=True, text=True)
        return control, name, r.returncode == 0

    takes = {}
    with concurrent.futures.ThreadPoolExecutor(os.cpu_count() or 4) as pool:
        for control, name, ok in pool.map(compile_one, jobs):
            takes.setdefault(name, set())
            if ok:
                takes[name].add(control)

    lines = ['# member: the controls that take it (tests/controls-core/api_matrix.py; material style).',
             '# %d controls: %s' % (len(CONTROLS), ' '.join(CONTROLS))]
    for name, _, _ in rows:
        have = [c for c in CONTROLS if c in takes[name]]
        lines.append('%s: %s' % (name, ' '.join(have) if have else '-'))
    text = '\n'.join(lines) + '\n'

    if update:
        with open(table, 'w', newline='\n') as f:
            f.write(text)
        print('wrote %s (%d members x %d controls)' % (table, len(rows), len(CONTROLS)))
        return 0

    want = {}
    with open(table) as f:
        for line in f:
            if line.startswith('#') or ':' not in line:
                continue
            name, _, rest = line.rstrip('\n').partition(': ')
            want[name] = set() if rest.strip() == '-' else set(rest.split())
    lost, gained = [], []
    for name, _, _ in rows:
        if name not in want:
            gained.append('%s: not in the table' % name)
            continue
        for c in sorted(want[name] - takes[name]):
            lost.append('%s no longer takes %s' % (c, name))
        for c in sorted(takes[name] - want[name]):
            gained.append('%s now takes %s' % (c, name))
    for line in lost:
        print('FAIL ' + line)
    for line in gained:
        print('FAIL ' + line + ' (api-matrix-test.ps1 -Update, and commit api-matrix.txt)')
    print('%d members x %d controls: %d lost, %d not in the table' % (len(rows), len(CONTROLS), len(lost), len(gained)))
    return 1 if lost or gained else 0


if __name__ == '__main__':
    sys.exit(main())
