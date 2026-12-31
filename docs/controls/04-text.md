# 4. Text

**Label** shows text in the Theme's colour and size. **TextField** is one line
to type in, **TextArea** any number of lines. **SpinBox** is a number with a
button at each end, which can also be typed. **CodeView** shows source code,
read only, with a gutter. The editing itself -- the caret, the selection, the
handles, the phone's keyboard -- is rdil's `TextInput` and `TextEdit`, described
under [Text editing](../REFERENCE.md#text-editing) in the reference; these
controls put the style's box around it.

![Text controls in material](images/text-material.png)

## Label

A `Text` that takes its colour and size from the Theme -- what a screen would
otherwise write on every line of text it has.

```dil
Header : VerticalLayout {
    property string title: "Morning roast"
    property string subtitle: "Ethiopia, washed"
    spacing: 2

    Label { text: title; fontSize: Theme.titleFontSize }
    Label { text: subtitle; color: Theme.onSurfaceVariant }
}
```

`wrapMode`, `elide` and the alignments are **strings** holding the name
writes after the dot -- `wrapMode: "WordWrap"`, `elide: "ElideRight"`,
`horizontalAlignment: "center"` -- and the long spelling
(`wrapMode: Text.WordWrap`) is accepted too:

```dil
Note : VerticalLayout {
    property string body: "A paragraph that is longer than the screen is wide, so it wraps onto as many lines as it needs, word by word."
    property string path: "/storage/emulated/0/Android/data/com.example.notes/files/backups/2026-10-19.zip"
    width: fill
    spacing: 8

    Label { width: fill; text: body; wrapMode: "WordWrap" }
    Label { width: fill; text: path; elide: "ElideMiddle" }
    Label { width: fill; text: body; wrapMode: "WordWrap"; maximumLineCount: 2; elide: "ElideRight" }
    Label { text: "section"; font.capitalization: "AllUppercase"; font.weight: 600 }
}
```

An elided or wrapped Label needs a **width** -- `width: fill` in a layout --
because a Label left to itself is as wide as its text.

| property | default | |
|---|---|---|
| `text` | `""` | rich text and complex scripts as a Text takes them |
| `color` | `Theme.labelColor` (`Material.foreground`), `disabledText` while disabled | |
| `fontSize`, `font.pixelSize` | `Theme.fontSize` | |
| `font.family`, `font.weight`, `font.bold`, `font.italic`, `font.underline`, `font.strikeout` | | |
| `font.capitalization` | `"MixedCase"` | `"AllUppercase"`, `"AllLowercase"`, `"Capitalize"`: what is shown; `text` stays as written |
| `wrapMode` | `"NoWrap"` | `"WordWrap"`, `"WrapAnywhere"`, `"Wrap"` |
| `elide` | `"ElideNone"` | `"ElideLeft"`, `"ElideMiddle"`, `"ElideRight"`; rdil's own `"ElideMiddleStart"` and `"ElideMiddleEnd"` put the … a quarter or three quarters along |
| `maximumLineCount` | | stop after this many lines |
| `lineHeight` | | a multiple of the font's line |
| `horizontalAlignment` | `"start"` | `"center"`, `"end"` |
| `verticalAlignment` | `"center"` | `"start"`, `"end"` |
| `padding`, `leftPadding`... | 0 | room round the text, which grows the box |
| `hyphenation`, `hyphenationLanguage` | | see the reference's *Complex text* |
| `Material.foreground` | `Theme.labelColor` | A Label inherits it from what it is written in -- a ToolBar's colours its Labels |

Accessible role `StaticText`, name its text.

## TextField

One line to type in.

### Typing into state

```dil
Greeting : VerticalLayout {
    property string name: ""
    spacing: 8

    TextField {
        placeholderText: "Your name"
        text: name
        onTextEdited: { name = text }
    }
    Label { text: name == "" ? "Hello!" : "Hello, {name}!" }
}
```

`onTextEdited` is said for every change **the person makes** -- a key, a paste,
a word picked from the keyboard's suggestions -- and not for a change the app
makes by writing `text`. That is what makes the round trip safe: the field
shows `name`, the person types, the handler writes `name`, and the field's
`text` was already that. Use `onTextChanged` when you want every change,
whoever made it.

### A form

The signals a field says, and what they are for:

| callback | said when | use it to |
|---|---|---|
| `textEdited()` | every edit by the person | keep state in step, filter a list as they type |
| `accepted()` | Return, or *Done* on the phone's keyboard, **and the text is acceptable** to the validator | submit, or move to the next field |
| `editingFinished()` | Return as above, or the field **loses focus** | validate, save a draft |

```dil
SignIn : VerticalLayout {
    property string user: ""
    property string password: ""
    property bool   remember: true
    readonly property bool ready: user.trim() != "" && password.length >= 8
    property int    attempts: 0

    function signIn() { attempts += 1 }

    width: fill
    padding: 16
    spacing: 12

    TextField {
        id: userField
        placeholderText: "Email"
        inputMethodHints: Dil.ImhEmailCharactersOnly | Dil.ImhNoAutoUppercase
        text: user
        onTextEdited: { user = text }
        onAccepted: { passwordField.forceActiveFocus() }
    }
    TextField {
        id: passwordField
        placeholderText: "Password (8 characters or more)"
        echoMode: "Password"
        text: password
        onTextEdited: { password = text }
        onAccepted: { if ready { signIn() } }
    }
    CheckBox { text: "Stay signed in"; checked: remember; onToggled: { remember = checked } }
    Button {
        text: "Sign in"
        highlighted: true
        enabled: ready
        onClicked: { signIn() }
    }
}
```

- `inputMethodHints` picks the phone's keyboard: `Dil.ImhDigitsOnly`,
  `Dil.ImhFormattedNumbersOnly`, `Dil.ImhEmailCharactersOnly`,
  `Dil.ImhUrlCharactersOnly`, `Dil.ImhDialableCharactersOnly`,
  `Dil.ImhNoAutoUppercase`, `Dil.ImhNoPredictiveText`, `Dil.ImhSensitiveData`...
  joined with `|`.
- `echoMode` is `"Normal"`, `"Password"`, `"PasswordEchoOnEdit"` or
  `"NoEcho"`; `passwordCharacter` changes the dot.
- `forceActiveFocus()` on a field reaches the editor inside it (and raises the
  keyboard).

### Validating

A **validator** refuses what does not fit as it is typed, and `accepted` is
only said when what is there is acceptable:

```dil
Pin : VerticalLayout {
    property int pin: -1
    spacing: 8

    TextField {
        id: pinField
        placeholderText: "4-digit PIN"
        inputMethodHints: Dil.ImhDigitsOnly
        maximumLength: 4
        validator: RegularExpressionValidator { regularExpression: /[0-9]{4}/ }
        color: pinField.acceptableInput || pinField.text == "" ? Theme.onSurface : Theme.error
        onAccepted: { pin = parseInt(pinField.text) }
    }
    Label { text: pin < 0 ? "No PIN yet" : "PIN set" }
}
```

`IntValidator { bottom; top }`, `DoubleValidator { bottom; top; decimals }` and
`RegularExpressionValidator { regularExpression }` are as usual; `acceptableInput`
says whether the text passes; `inputMask` takes the mask characters
(`inputMask: "99:99"`) -- see the reference's
[Text editing](../REFERENCE.md#text-editing).

### Things inside a field

What is written inside a TextField is drawn **over** the box and placed with
anchors -- a clear button at the end:

```dil
Search : VerticalLayout {
    property string query: ""

    TextField {
        id: search
        placeholderText: "Search"
        rightPadding: 44
        text: query
        onTextEdited: { query = text }
        ToolButton {
            anchors.right: parent.right
            anchors.verticalCenter: parent.verticalCenter
            visible: query != ""
            text: "x"
            Accessible.name: "Clear"
            onClicked: { query = ""; search.forceActiveFocus() }
        }
    }
}
```

`rightPadding: 44` keeps the text clear of the button. The button takes its
own presses; the rest of the box still focuses the field.

### How it looks

The box around the editor is the style's **TextFieldBox**:

| style | the box |
|---|---|
| material | Material 3's filled field: rounded top corners, a line along the foot that thickens to 2 dp in the accent with focus |
| materialyou | the same, in the scheme's colours |
| material2 | the outlined text field with a **floating label**: the placeholder rides up onto the outline when the field has focus or text |
| fluent | WinUI's text box: a rim, and an accent line along the bottom with focus |
| cupertino | a 10 dp rounded well of the tertiary system fill, no rim |
| simple | an outlined box |

The colours are `color` (the text; `textColor` is the older name and follows
it), `placeholderColor`, and `Material.accent` (the outline and label with
focus); the size is `fontSize` and the paddings (`padding` is the horizontal
one, `verticalPadding` the vertical). `floatingLabel` turns the floating
label on or off in any style. `filledContainer: true` is
`Material.containerStyle: Material.Filled` where the style draws it
(material2).

In material2 and materialp a floating label rides up onto the outline, half
of it **above** the field's own bounds, so a field is the same height as a
SpinBox or ComboBox beside it. A field that is first in a ScrollView -- which
always clips -- writes `topInset: field.labelOverhang` to take that overhang
into its bounds. The other styles have no outline to break for the label
(`Theme.textFieldLabelAbove`): there it floats above the box in room of the
field's own, so a field with a floating label is that much taller, whether
the label is up or not.

A `readOnly` field shows a quieter box (`Theme.readOnlyBoxOpacity`) and does
not answer the pointer's hover; its text keeps its ink.

`background:` replaces the box, `contentItem:` the editor.

### TextField reference

| property | type | | |
|---|---|---|---|
| `text` | string | settable | |
| `placeholderText` | string | | shown while empty |
| `readOnly` | bool | false | selectable, not editable; no keyboard |
| `maximumLength` | int | | |
| `inputMask`, `validator` | | | see above |
| `echoMode`, `passwordCharacter` | string | `"Normal"` | |
| `inputMethodHints` | int | | the keyboard |
| `horizontalAlignment` | string | `"start"` | `"center"`, `"end"` |
| `cursorPosition`, `selectByMouse`, `persistentSelection`, `autoScroll`, `activeFocusOnPress` | | | the editor's |
| `font.pixelSize`, `font.family`, `font.weight`, `font.bold`, `font.italic`, `font.strikeout`, `font.underline`, `font.capitalization` | | | Label's whole set, `Font.*` included; also on TextArea, ComboBox and SpinBox. `font.capitalization` is how the text is drawn: `text` and `displayText` stay as typed |
| `color`, `textColor`, `placeholderColor` | color | | |
| `fontSize`, `font.pixelSize`, `font.family` | | `Theme.inputFontSize` | |
| `padding`, `verticalPadding`, `leftPadding`, `rightPadding`, `topPadding`, `bottomPadding` | real | the style's | |
| `floatingLabel`, `filledContainer`, `topInset` | | | the box (above) |
| `Material.accent` | color | `Theme.primary` | |
| read only | | | `length`, `displayText`, `acceptableInput`, `selectedText`, `selectionStart`, `selectionEnd`, `preeditText`, `inputMethodComposing`, `canUndo`, `canRedo`, `canPaste`, `contentWidth`, `hovered`, `visualFocus`, `labelOverhang`, `floated`, `mirrored` |

Functions: `clear()`, `selectAll()`, `select(start, end)`, `deselect()`,
`cut()`, `copy()`, `paste()`, `undo()`, `redo()`, `insert(position, text)`,
`remove(start, end)`, `positionAt(x)`, and every item's `forceActiveFocus()`.
Callbacks: `textEdited`, `accepted`, `editingFinished`. Slots: `background`,
`contentItem`. Accessible role `EditableText`; its description is the text
unless `echoMode` hides it.

## TextArea

Any number of lines. It wraps by word (`wrapMode: "WordWrap"` is its default)
and is as tall as its text -- at least a TextField tall -- until it is given a
height of its own; then its text scrolls inside the box and the style's scroll
bar shows while it moves.

```dil
Journal : VerticalLayout {
    property string entry: ""
    width: fill
    padding: 16
    spacing: 8

    Label { text: "{entry.length} characters"; color: Theme.onSurfaceVariant }
    TextArea {
        height: 160
        placeholderText: "What happened today?"
        text: entry
        onTextChanged: { entry = text }
    }
}
```

A TextArea says only `editingFinished` (Return makes a new line), so state
follows it through `onTextChanged`.

### A document that scrolls

A read-only TextArea in a ScrollView is a document: the view scrolls it, the
text is selectable and copyable, and no keyboard comes up.

```dil
Licence : ScrollView {
    property string licence: "Permission is hereby granted, free of charge, to any person obtaining a copy of this software..."
    TextArea {
        readOnly: true
        text: licence
        background: Item { }
    }
}
```

`background: Item { }` takes the box away. In a ScrollView the area fills the
view, the view scrolls it, and a bare ScrollView it is the only child of is
handed the area's own scroll bar.

### A log

`append(text)` adds a paragraph at the end -- a log view:

```dil
Log : VerticalLayout {
    property int lines: 0
    spacing: 8

    TextArea { id: log; readOnly: true; height: 200; font.family: "monospace" }
    Button {
        text: "Add a line"
        onClicked: { lines += 1; log.append("line {lines}: all good") }
    }
}
```

What it adds to a TextField's properties:

| property | default | |
|---|---|---|
| `wrapMode` | `"WordWrap"` | `"NoWrap"`, `"WrapAnywhere"`, `"Wrap"` |
| `lineHeight`, `lineHeightMode` | 1, `"ProportionalHeight"` | a multiple of the line, or dp with `"FixedHeight"` |
| `bounce` | true | text pulled past its ends springs back; false stops at the ends |
| `copyReplace` | `[]` | pairs `[from, to, from, to...]` swapped in what copy and cut put on the clipboard |
| `font.underline`, `font.strikeout` | false | |
| read only | | `contentHeight`, `lineCount` |

and the functions `append(text)`, `positionAt(x, y)`,
`positionToRectangle(pos)`. It has no `maximumLength`, `echoMode`,
`validator`, `accepted` or `textEdited` -- those are one line's.

## SpinBox

A whole number, with a button at each end; holding a button repeats.

```dil
Copies : HorizontalLayout {
    property int copies: 1
    spacing: 12

    Label { text: "Copies"; alignment: "center" }
    SpinBox {
        from: 1
        to: 99
        value: copies
        onValueModified: { copies = value }
    }
}
```

`valueModified` is said when **the person** changed the value -- a button, a
key, a typed number -- and not when the app writes `value`, so it is the
spin box's `textEdited`. `value` is always kept inside the range, as
setValue does.

### Typed, stepped, wrapped

```dil
Countdown : HorizontalLayout {
    property int minutes: 5
    property int seconds: 0
    spacing: 4

    SpinBox { from: 0; to: 99; value: minutes; editable: true; onValueModified: { minutes = value } }
    Label { text: ":"; alignment: "center" }
    SpinBox {
        from: 0
        to: 55
        stepSize: 5
        wrap: true
        value: seconds
        onValueModified: { seconds = value }
    }
}
```

- `editable: true` lets the number be typed; it is read when the field loses
  focus or Return is pressed. A number past an end is clamped into the range;
  anything that is not a number goes back to what it was.
- `stepSize` is how far a button or an arrow key moves it.
- `wrap: true` steps past `to` back to `from` and the other way -- a minutes
  picker. A typed or written value is still clamped.
- `from` may be more than `to`: the range runs backwards and *up*
  still steps toward `to`.

### Showing it your way

`textFromValue` and `valueFromText` are **function properties**: an
instance gives a body of its own. A spin box over tenths, shown as a decimal:

```dil
Gain : HorizontalLayout {
    property int tenths: 15    // 1.5
    spacing: 8

    Label { text: "Gain"; alignment: "center" }
    SpinBox {
        from: 0
        to: 50
        value: tenths
        editable: true
        textFromValue: function(value, locale) {
            return (value / 10.0).toFixed(1) + " x"
        }
        valueFromText: function(text, locale) {
            return Math.round(parseFloat(text) * 10)
        }
        onValueModified: { tenths = value }
    }
}
```

`displayText` reads back what `textFromValue` gives for the current value.
Unwritten, what may be typed is SpinBox default: **whole numbers from
`from` to `to`** (a `.` is refused as it is typed, a minus only when the range
goes below zero). A `validator:` written on a SpinBox (`IntValidator`,
`DoubleValidator`) replaces that, with the validator's own defaults for what it
leaves out (a `DoubleValidator`'s 1000 decimals, no bounds) -- so a SpinBox whose
`textFromValue` shows decimals writes a `DoubleValidator`.

Up and Down step it while the step can be made (`up.pressed` / `down.pressed`
show while the key is held); at the end of a range that does not wrap,
the key goes on to what is around it. Its text takes Label's whole `font.*` set
(below).

### How it looks

The style decides (`Theme.spinBoxOutlined`): `material`, `materialyou` and
`simple` draw a **row** -- a button, the number, a button -- on a filled box;
`material2`, `fluent` and `cupertino` draw the number in a text field's
outline with a `-` and a `+` square at each end. It stands the same height as
a TextField either way. `up.pressed`, `up.hovered`, `down.pressed` and
`down.hovered` say what each end is doing; `up.indicator:` is not taken
(the style draws the ends).

### SpinBox reference

| property | type | default | |
|---|---|---|---|
| `from`, `to` | int | 0, 99 | |
| `value` | int | 0 | kept in range |
| `stepSize` | int | 1 | |
| `editable` | bool | false | |
| `wrap` | bool | false | |
| `textFromValue`, `valueFromText` | function | | how the number is shown and read |
| `displayText` | string | | read only |
| `background`, `textColor`, `indicatorColor`, `cornerRadius`, `fontSize` | | the style's | |
| `upEnabled`, `downEnabled` | bool | | read only: whether each end can still move |
| `up.pressed`, `up.hovered`, `down.pressed`, `down.hovered` | bool | | read only |
| `visualFocus`, `hoverEnabled`, `mirrored`, `outlined` | | | |

Functions `increase()` and `decrease()` (a step, bounded, with no
`valueModified` -- the app moved it, not the person). Callback
`valueModified`. Up and Down step it from the keyboard; it is one tab stop,
and an editable one types from it. Slot `contentItem` (the field).

## CodeView

Read-only source text with a gutter -- line numbers, a marker column and an
arrow -- in a fixed-width face. It is what DILdbg shows code in, and it fits a
diff, a log or a stack trace. It knows no language: the colouring is the
app's, handed over line by line.

![A CodeView](images/code-material.png)

```dil
Source : Item {
    property list<CodeLine> code: [
        CodeLine { text: "int main() {'{'}", spans: [CodeSpan { start: 0, length: 3, color: "#1e88e5" }] },
        CodeLine { text: "    return 0;", spans: [CodeSpan { start: 4, length: 6, color: "#8e24aa" }] },
        CodeLine { text: "{'}'}", spans: [] }
    ]
    property list<int> breakpoints: []
    property int stoppedAt: 2

    function toggle(line: int) {
        var b: list<int> = breakpoints
        let at = b.indexOf(line)
        if at >= 0 { b.removeAt(at) } else { b.append(line) }
        breakpoints = b
    }

    CodeView {
        anchors.fill: parent
        lines: code
        markers: breakpoints
        currentLine: stoppedAt
        onGutterClicked: { toggle(line) }
    }
}
```

- A **`CodeLine`** is a line's `text` and its `spans`; a **`CodeSpan`** is
  `{ start, length, color }` in code points from the line's start, in order and
  not overlapping. What no span covers is drawn in `textColor`. The structs are
  declared in the control's own file, so a screen that writes `CodeView` can
  name them, and its Rust fills them as the `CodeLine` struct rdilc writes.
- A tab in a line runs to the next multiple of `tabSize` columns (4), whatever
  colours the line is cut into; a span's `start` and `length` count the tab as
  the one character it is.
- A `{` or `}` in a string literal is the start of an interpolation; write
  `{'{'}` and `{'}'}` for the braces themselves, as above.
- `markers` (a dot) and `hollowMarkers` (a ring) are 1-based line numbers --
  a debugger's breakpoints, bound and not yet bound. `currentLine` gets an
  arrow and a highlight, `selectedLine` a quieter one; 0 is none.
- `revealLine(n)` scrolls line n into view, a third of the way down when it
  was not. `gutterClicked(line)`, `lineClicked(line)` and
  `lineDoubleClicked(line)` say which line.
- Rows are a ListView's, made only for the lines in view: a file of many
  thousand lines costs what a screenful does. Long lines scroll sideways while
  the gutter stays put. A row is as wide as its text draws, so a line of wide
  characters (CJK, emoji) widens the view when it is drawn.
- **Keys and selection.** A click or Tab gives it the keyboard. Up and Down
  move `selectedLine`; Page Up and Page Down move a screenful; Home and End go to
  the first and last line; Left and Right scroll sideways. A click selects a line.
  Shift+click or Shift with those keys makes a range (`selectionFirst` ..
  `selectionLast`), Ctrl+A selects all lines, Escape goes back to one line, and
  Ctrl+C copies the lines (`selectedText()`). A `selectedLine` the app writes is
  a single line again.

| property | default |
|---|---|
| `lines` | `[]` |
| `markers`, `hollowMarkers` | `[]` |
| `currentLine`, `selectedLine` | 0 |
| `lineNumbers` | true |
| `tabSize` | 4 |
| `fontFamily`, `fontSize` | `"monospace"`, `Theme.fontSize` |
| `textColor`, `background`, `gutterColor`, `gutterTextColor`, `markerColor`, `currentColor`, `arrowColor`, `selectedColor` | Theme's `text`, `base`, `alternateBase`, `placeholderText`, `error`, `accent`, `highlight` |
| read only | `lineHeight`, `charWidth`, `gutterWidth`, `longest` |

## Putting it together: an edit form

A form that edits a record: fields bound to the record, a spin box for a
number, validation that enables the Save button, and Return walking from field
to field.

```dil
struct Coffee {
    name: string
    origin: string
    grams: int
    notes: string
}

CoffeeForm : VerticalLayout {
    property Coffee coffee: Coffee { name: "", origin: "", grams: 18, notes: "" }
    readonly property bool valid: coffee.name.trim() != "" && coffee.grams > 0
    property int saves: 0

    function save() { saves += 1 }

    width: fill
    padding: 16
    spacing: 12

    TextField {
        id: nameField
        placeholderText: "Name"
        text: coffee.name
        onTextEdited: { coffee.name = text }
        onAccepted: { originField.forceActiveFocus() }
    }
    TextField {
        id: originField
        placeholderText: "Origin"
        text: coffee.origin
        onTextEdited: { coffee.origin = text }
    }
    HorizontalLayout {
        spacing: 12
        Label { text: "Dose (g)"; alignment: "center"; stretch: 1 }
        SpinBox {
            from: 5
            to: 40
            value: coffee.grams
            editable: true
            onValueModified: { coffee.grams = value }
        }
    }
    TextArea {
        placeholderText: "Tasting notes"
        height: 120
        text: coffee.notes
        onTextChanged: { coffee.notes = text }
    }
    Button {
        text: "Save"
        highlighted: true
        enabled: valid
        onClicked: { save() }
    }
}
```

The record is one `struct` property, and each control edits one field of it
(`coffee.name = text`). A struct is one value to the dependency graph, so
`valid` -- which reads two of its fields -- is worked out again whenever any
field changes.

Next: [Sliders and pickers](05-sliders-and-pickers.md).
