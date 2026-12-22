# 2. The rdil language

**Module:** `rdil-ui` (the box model, bindings and elements every screen is
made of) and `rdilc` (the compiler, which reads what you write).

This page teaches the five words you will use on every screen: **element**,
**property**, **binding**, **handler** and **function**. Every example compiles;
paste one into your app's `.dil` file in place of the component there (keep
the name `main.rs` runs) and open the preview to try it.

## Elements: what is on the screen

An element is one thing on the screen — a rectangle, a piece of text, a button.
You write its type, then its settings between `{ }`:

```dil
Card : Item {
    Rectangle {
        width: 200
        height: 100
        color: "steelblue"
        radius: 12

        Text {
            anchors.centerIn: parent
            text: "Hello"
            color: "white"
        }
    }
}
```

- `Card : Item { ... }` declares a **component**: a piece of screen with a name
  of its own, built on an `Item` (an invisible box that holds things). Your
  whole screen is a component; so is any reusable part of it.
- Elements inside another element are its **children**. The `Text` is inside
  the `Rectangle`, so it is drawn on top of it and moves with it.
- Each line `name: value` sets a **property** of the element.
- Sizes are in **dp** ("density-independent pixels"): 100 is about the same
  size on every phone, whatever its resolution.

## Properties of your own

A component can keep values of its own. Each has a type:

```dil
Profile : Column {
    property string name: "Ada"
    property int    age: 36
    property real   weight: 62.5
    property bool   member: true
    property color  accent: "#7a5af0"

    Text { text: name }
    Text { text: "Age {age}" }
}
```

| type | holds | example |
| --- | --- | --- |
| `int` | a whole number | `42`, `-1` |
| `real` | a number with a fraction | `1.5`, `0.25` |
| `bool` | yes or no | `true`, `false` |
| `string` | text | `"Hello"` |
| `color` | a colour | `"#ff8800"`, `"steelblue"`, `"transparent"` |
| `list<T>` | several values of one type | `[1, 2, 3]`, `["a", "b"]` |

A type never changes: an `int` is always a whole number. Writing
`property int age: "old"` stops the build and says where. This is what lets
rdil catch mistakes before the app runs.

`"Age {age}"` puts a value inside text. Anything between `{ }` in a string is
worked out and written in.

## Bindings: values that keep themselves up to date

When a property's value is written in terms of other properties, it is a
**binding**, and it stays true for as long as the app runs:

```dil
Thermometer : Column {
    property real celsius: 21
    property real fahrenheit: celsius * 9 / 5 + 32
    property bool hot: celsius > 30

    Text { text: "{celsius} °C is {fahrenheit} °F" }
    Text {
        text: hot ? "Hot!" : "Fine"
        color: hot ? "red" : "black"
    }
    Slider {
        from: -10; to: 45
        value: celsius
        onMoved: { celsius = value }
    }
}
```

Move the slider: `celsius` changes, and then — without any code of yours —
`fahrenheit`, `hot`, both texts and the colour change too. You never write
"when celsius changes, update the label". You say what the label **is**, and
rdil keeps it so.

`a ? b : c` means "if `a` then `b`, otherwise `c`".

rdilc works out at build time which bindings read which properties, so when
`celsius` changes it re-computes exactly those, and nothing else. A screen that
is not changing does no work at all.

## Handlers: what happens when something happens

A **handler** is a block of statements that runs when something happens — a
tap, a timer, a value changing. Its name starts with `on`:

```dil
Counter : Column {
    property int count: 0

    Text { text: "Count: {count}" }

    Button {
        text: "Add one"
        onClicked: { count += 1 }
    }

    Button {
        text: "Reset"
        onClicked: {
            count = 0
            console.log("reset")
        }
    }
}
```

The difference between a binding and a handler matters:

- A **binding** (`text: "Count: {count}"`) only **reads**. It may not change
  anything.
- A **handler** (`onClicked: { ... }`) may **change** things: assign
  properties, call functions.

So "the label shows the count" is a binding, and "a tap adds one" is a handler.

Every property has a change handler too, named `on<Name>Changed` with the name
capitalised:

```dil
Watcher : Column {
    property int count: 0
    property string log: ""

    onCountChanged: { log = "count is now {count}" }

    Button { text: "+1"; onClicked: { count += 1 } }
    Text { text: log }
}
```

## ids: naming an element

To read one element's property from another, give it an `id`:

```dil
Mirror : Column {
    spacing: 8

    TextField {
        id: input
        placeholderText: "Type something"
    }

    Text { text: "You typed: {input.text}" }
    Text { text: "{input.text.length} characters" }
}
```

An id starts with a lower-case letter. It is a name inside this component only.

## Functions

A function is a named piece of logic. Its parameters and its result have types:

```dil
Prices : Column {
    property real price: 19.9
    property int quantity: 3

    function total(p: real, n: int) -> real {
        return p * n
    }

    function label(n: int) -> string {
        if n == 0 { return "nothing" }
        if n == 1 { return "one item" }
        return "{n} items"
    }

    Text { text: "{label(quantity)}: {total(price, quantity)}" }
    Button { text: "One more"; onClicked: { quantity += 1 } }
}
```

A function that only reads may be used in a binding, as `label()` and `total()`
are here. One that changes something may only be called from a handler.

## Statements

Inside handlers and functions you write ordinary statements:

```dil
Statements : Column {
    property int total: 0
    property list<int> scores: [3, 5, 8]

    Button {
        text: "Add up"
        onClicked: {
            let sum = 0
            for s in scores {
                sum += s
            }
            if sum > 10 {
                total = sum
            } else {
                total = 0
            }
        }
    }
    Text { text: "Total: {total}" }
}
```

- `let name = value` makes a local variable.
- `for x in list { }` runs once per item; `for i in 0..10 { }` counts 0 to 9.
- `if ... { } else { }` chooses. No brackets are needed around the condition.
- `while`, `break`, `continue` and `return` work as in most languages.

## Showing things several times, or only sometimes

`for` and `if` also work **between elements**, to make several copies of an
element or to show one only while something holds:

```dil
Fruit : Column {
    property list<string> fruit: ["apple", "pear", "plum"]
    property bool showHint: true

    for f in fruit {
        Text { text: "• {f}" }
    }

    if showHint {
        Text { text: "Tap a fruit to choose it"; color: "gray" }
    }

    Button {
        text: "Add a fig"
        onClicked: { fruit.append("fig"); showHint = false }
    }
}
```

When the list grows, a new `Text` appears; when `showHint` becomes false, the
hint goes away. Again you only describe the result.

## Callbacks: a component telling its user something

A reusable component reports events with a `signal` (or `callback`, the same
thing), and the screen that uses it handles it with `on<Name>`:

```dil
Stepper : Row {
    property int value: 0
    signal changed(int newValue)

    Button { text: "-"; onClicked: { value -= 1; changed(value) } }
    Text { text: "{value}" }
    Button { text: "+"; onClicked: { value += 1; changed(value) } }
}

Order : Column {
    property string note: ""
    Stepper {
        onChanged: { note = "now {newValue}" }
    }
    Text { text: note }
}
```

## Comments

`//` starts a comment that runs to the end of the line; `/* ... */` can span
lines. rdilc ignores both.

## What rdilc makes of it

You do not need this to write screens, but it explains the rules. For each
component, rdilc writes a Rust struct. Each property becomes a getter and a
setter: `count()` and `set_count()`. Each function becomes a method. The
dependency between `fahrenheit` and `celsius` is worked out at build time and
written down as a table, so at run time a change costs almost nothing.
[Native code in Rust](../FROM_DIL_TO_RDIL.md#4-native-code-in-rust) shows this from the Rust side.

## Common mistakes

| rdilc says | what to do |
| --- | --- |
| `'f' assigns 'n', so a binding cannot call it; call it from a handler` | a binding may only read; move the change into a handler |
| `'Text' has no property 'colr'; did you mean 'color'?` | a typo; [rdil controls](../controls/README.md) lists every control's properties |
| `'abc' is not a number; an int takes one` | the value does not fit the property's type |
| `unknown name 'foo'` | the id is misspelt, or the element is in another component |
| `property 'height' has the same name as Column's own 'height'` | a property of yours may not reuse a name the element already has; pick another |

## Next

[3. Layout and controls](03-layout-and-controls.md) — putting things where you
want them, and the ready-made buttons, fields and lists.
