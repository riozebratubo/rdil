# The guides' part of carrying DIL's eighth controls audit (2027-01-01g): they say what the
# fixes changed, as DIL's do (its docs were edited by hand there), and the theme reference is
# taken from DIL's regenerated one.
#
#     python tools/controls-dev/carry_0101e_guides.py
import os
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
from edit_lib2 import edit

ROOT = os.path.join(HERE, '..', '..')


def d(*p):
    return os.path.join(ROOT, 'docs', *p)


edit(d('ANIMATION.md'), [(
    '| endless spin or sweep | stop when not visible |',
    '| endless spin or sweep | stop when not visible, and when nothing of them can be seen: scrolled out of a view '
    'that clips, on a `SwipeView` page that is not the one up, faded to `opacity: 0` |')])
edit(d('controls', '06-indicators.md'), [(
    """Stopped (`running: false`), it is not drawn and **asks for no frames**: an
idle screen with a stopped indicator costs nothing.""",
    """Stopped (`running: false`), it is not drawn and **asks for no frames**: an
idle screen with a stopped indicator costs nothing. The same goes for one
nobody can see: hidden, scrolled out of a view that clips, on a `SwipeView`
page that is not the one up, or in something faded to `opacity: 0`. It
starts again when it comes into sight (so do `LoadingIndicator`, an
indeterminate `ProgressBar` and a `Skeleton`).""")])
edit(d('controls', '05-sliders-and-pickers.md'), [(
    """at the bottom. `tinted: true` with a `tint` colour draws it in ink of its own,
for a slider on a coloured bar.""",
    """at the bottom. A `tint` colour draws it in ink of its own, for a slider on a
coloured bar (`tinted` follows a `tint` that is written; white itself needs
`tinted: true`).""")])
edit(d('controls', '02-buttons.md'), [(
    '| `outline`, `outlineWidth` | `Theme.buttonOutline`, `buttonOutlineWidth` | a rim |',
    '| `outline`, `outlineWidth` | `Theme.buttonOutline`, `buttonOutlineWidth` | a rim; an `outline` colour written '
    'alone is 1 dp wide |')])
edit(d('TESTING.md'), [(
    """`s.frames(n)` there. It's still deterministic, because the animation runs on
the virtual clock.""",
    """`s.frames(n)` there. It's still deterministic, because the animation runs on
the virtual clock. (One that is running where nothing of it can be seen --
scrolled out of a clipping view, on a `SwipeView` page not shown -- is idle.)""")])

subprocess.run([sys.executable, os.path.join(HERE, 'theme_reference_from_dil.py')], check=True, stdin=subprocess.DEVNULL)
print('ok')
