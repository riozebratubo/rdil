# The guides' part of carrying DIL's seventh controls audit (2027-01-01g): they say what
# the fixes changed (DIL's tools/controls-audit/fix_0101d_docs.py, for rdil's docs).
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from edit_lib2 import edit

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', '..')
A = os.path.join(ROOT, 'docs', 'ACCESSIBILITY.md')

edit(A, [(
    """rdil does **not** read a system "reduce motion" or "remove animations" setting
into a property a screen can bind to (see [Known gaps](#15-known-gaps)). Until
it does, make it an app setting. A `Behavior` has an `enabled`:
""",
    """`Screen.reduceMotion` is the system's own setting (since 2027-01-01): Windows'
"Animation effects" off, Android's "Remove animations" (the animator duration
scale at 0), reduce motion on macOS, GNOME's `enable-animations` off.
The controls follow it by themselves: `Theme.followSystemMotion` is true in
every style, and the root `ApplicationWindow` turns `Theme.reduceMotion` on
when the system says so and keeps the two in step at every change (on
macOS the setting is read with the rest of the system's look: a change shows
when the app next reads that). A screen's own animations read
`Screen.reduceMotion`, an app setting, or both. A `Behavior` has an `enabled`:
"""), (
    """- **No reduce-motion or high-contrast property.** The macOS host reads
  `accessibilityDisplayShouldReduceMotion` and `...IncreaseContrast`, the iOS host
  `UIAccessibilityIsReduceMotionEnabled`, the Linux host the portal's
  high-contrast flag — but none of it reaches a property a `.dil` can bind to,
  and Android's animator duration scale and Windows' animation setting are not
  read at all. Use an app setting (step 6).
""",
    """- **No high-contrast property.** The macOS host reads
  `...IncreaseContrast` and the Linux host the portal's high-contrast flag —
  but neither reaches a property a `.dil` can bind to. (Reduce motion does,
  since 2027-01-01: `Screen.reduceMotion`, step 6.)
"""), (
    """| `a11y-no-name` | a `Button` with no text and no `Accessible.name`; a `MouseArea` or `TapHandler` that taps in an element no screen reader can name |
""",
    """| `a11y-no-name` | a `Button` with no text and no `Accessible.name`; a `Slider`, `Dial`, `Tumbler` or `SpinBox` with no `Accessible.name` (it says its value, not what the value is of); a `MouseArea` or `TapHandler` that taps in an element no screen reader can name |
"""), (
    """| `SwipeDelegate` | `Button` | `text` | | |
""",
    """| `SwipeDelegate` | `Button` (one node: the row drawn inside it is not read again) | `text` | | |
"""), (
    """| `TextField` | `EditableText` | `placeholderText` | the text (empty with a password `echoMode`) | |
| `TextArea` | `EditableText` | `placeholderText` | the text | |
| `ComboBox` | `ComboBox` | `placeholderText`, or `currentText` with none | `currentText`; "Invalid entry" before it while `invalid` | |
""",
    """| `TextField` | `EditableText` | `placeholderText`; "Password" (translated) for a masked field with none | the text (empty with a password `echoMode`); "Read only" before it while `readOnly` | |
| `TextArea` | `EditableText` | `placeholderText` | the text; "Read only" before it while `readOnly` | |
| `ComboBox` | `ComboBox`; the rows of its open list are `MenuItem`s | `placeholderText`, or `currentText` with none | `currentText`; "Invalid entry" before it while `invalid` | a row: checkable, checked on the current one |
"""), (
    """| `ColorDialog` | its pickers are Sliders named "Hue", "Alpha", and in the square "Saturation" and "Lightness" (one slider each); the typed fields are named for what they hold ("Hex", "Red", "Hue", "Alpha"…) | | | |
""",
    """| `ColorDialog` | a `Dialog` named by its `title`, or "Select color"; its pickers are Sliders named "Hue", "Alpha", and in the square "Saturation" and "Lightness" (one slider each); the typed fields are named for what they hold ("Hex", "Red", "Hue", "Alpha"…) | | | |
| `DatePickerDialog`, `DateRangePickerDialog`, `TimePickerDialog` | `Dialog` | `title` ("Select date", "Select dates", "Select time") | | |
| `DatePicker` | each day a `Button` | the date in full ("Friday, September 11, 2026") | | checkable, checked on the day picked |
| `TimeSpinner` | Hour, Minute and Second `Slider`s, and a `Button` "AM or PM" | | the button's: "AM" or "PM", whichever is set | |
| `BottomSheet` | its handle a `Button`, read before the sheet's content | "Sheet handle" (translated) | | |
| `PianoKeyboard` | each key a `Button` | the note ("C4", "C#4") | "Pressed" while the key is | |
"""),
])

edit(os.path.join(ROOT, 'docs', 'REFERENCE.md'), [(
    """| `darkMode` | bool | the system dark-mode setting |
""",
    """| `darkMode` | bool | the system dark-mode setting |
| `reduceMotion` | bool | the system's "reduce motion" setting (Windows' animation effects off, Android's "Remove animations", reduce motion on macOS, GNOME's animations off); the controls follow it while `Theme.followSystemMotion` is true |
"""),
])
edit(os.path.join(ROOT, 'docs', 'TARGETS.md'), [(
    """| `darkMode`, `fontScale` | the system's, followed live | the system's, followed live | the system's (Dynamic Type) |
""",
    """| `darkMode`, `fontScale` | the system's, followed live | the system's, followed live | the system's (Dynamic Type) |
| `reduceMotion` | "Remove animations", read every few seconds | "Animation effects" off (Windows), reduce motion (macOS), `enable-animations` off (GNOME) | not read |
"""),
])
print('ok')
