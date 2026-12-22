#!/usr/bin/env python3
"""Writes probes/<lane>_<nn>_<name>.dil: for each R7 row of the census of 12-08
(kept outside this repository), the smallest source that should reach that refusal, its first line the
message aimed at. helper_*.dil are what some import, not probes.

    python make_probes.py
"""
import io
import os

here = os.path.dirname(os.path.abspath(__file__))
out = os.path.join(here, "probes")
os.makedirs(out, exist_ok=True)

ROW = "struct Row { name: string; n: int }\n"


def screen(body, head="", top=""):
    return "%sScreen : VerticalLayout {\n    id: root\n%s%s}\n" % (top, head, body)


P = {}


def probe(name, aim, text):
    P[name] = "// aim: %s\n%s" % (aim, text)


rows = '    property list<Row> rows: [Row { name: "a" }]\n'
words = '    property list<string> words: ["a", "b"]\n'
tree = ('struct Node { label: string; kids: list<Node> }\n')

# ---- views ----
probe("views_01_delegate_model_tree", "a DelegateModel over a tree", screen(
    "    DelegateModel { id: dm; model: root.t; delegate: Text { text: model.label } }\n    ListView { height: 50; model: dm }\n",
    "    property tree<Node> t\n", tree))
probe("views_02_group_changed", "a DelegateModelGroup's onChanged", screen(
    '    DelegateModel {\n        id: dm\n        model: root.words\n        groups: [ DelegateModelGroup { name: "picked"; onChanged: { root.hits += 1 } } ]\n        delegate: Text { text: modelData }\n    }\n    ListView { height: 50; model: dm }\n',
    words + "    property int hits: 0\n"))
probe("views_03_sort_filter_over_tree", "a sort/filter slot of this kind", screen(
    "    SortFilterModel { id: sf; model: root.t; filter: model.label != \"\" }\n    TreeView { height: 50; model: sf; delegate: Text { text: model.label } }\n",
    "    property tree<Node> t\n", tree))
probe("views_04_block_count_kind", "a block's count of this kind", screen(
    "    for k, v in root.m {\n        Text { text: \"{k} {v}\" }\n    }\n",
    "    property map<string, int> m\n"))
probe("views_05_view_in_block", "a view in a repeated block", screen(
    "    for i in 0..2 {\n        ListView { height: 40; model: root.words; delegate: Text { text: modelData } }\n    }\n", words))
probe("views_05b_table_in_block", "a view in a repeated block (table)", screen(
    "    for i in 0..2 {\n        TableView { height: 40; model: root.words; delegate: Text { text: display } }\n    }\n", words))
probe("views_05c_tree_in_block", "a TreeView in a repeated block", screen(
    "    for i in 0..2 {\n        TreeView { height: 40; model: root.t; columns: [\"label\"]; delegate: Text { text: model.label } }\n    }\n",
    "    property tree<Node> t\n", tree))
probe("views_06_view_over_map", "a view over this kind of model", screen(
    "    ListView { height: 50; model: root.m; delegate: Text { text: modelData } }\n", "    property map<string, int> m\n"))
probe("views_07_delegate_shape", "a view's delegate of this shape", screen(
    "    ListView {\n        height: 50\n        model: root.words\n        Text { text: modelData }\n        Text { text: modelData }\n    }\n", words))
probe("views_08_table_view_events", "a table delegate's view events", screen(
    "    TableView {\n        height: 50\n        model: root.words\n        delegate: Text { text: display; TableView.onPooled: { root.hits += 1 } }\n    }\n",
    words + "    property int hits: 0\n"))
probe("views_09_table_default_display", "display of a field of this type", screen(
    "    TableView { height: 50; model: root.rows; columns: [\"name\", \"tags\"]; delegate: Text { text: display } }\n",
    '    property list<Row> rows\n', "struct Row { name: string; tags: list<string> }\n"))
probe("views_10_gridview_method", "a view's <method>", screen(
    "    GridView { id: g; height: 60; model: root.words; delegate: Text { text: modelData } }\n    Text { text: \"x\"; onClicked: { g.positionViewAtIndex(1, GridView.Center); g.incrementCurrentIndex(); } }\n", words))
probe("views_11_sections_role", "sections over this model or role", screen(
    "    ListView {\n        height: 50\n        model: 3\n        section.property: \"n\"\n        section.delegate: Text { text: section }\n        delegate: Text { text: \"{index}\" }\n    }\n"))
probe("views_12_tree_without_children", "a tree over this list", screen(
    "    TreeView { height: 50; model: root.rows; delegate: Text { text: model.name } }\n", rows, ROW))

# ---- blocks ----
probe("blocks_01_model_kind", "a block over this kind of model", screen(
    "    for c in \"abc\" {\n        Text { text: c }\n    }\n"))
probe("blocks_02_block_own_members", "a block's own properties or functions", screen(
    "    for i in 0..2 {\n        Text {\n            property list<int> seen: [1]\n            function twice() -> int { return seen.length * 2 }\n            text: \"{twice()}\"\n        }\n    }\n"))
probe("blocks_03_keys_on_instance", "Keys on an instance in a repeated block", screen(
    "    for i in 0..2 {\n        Chip { focus: true; Keys.onPressed: { root.hits += 1 } }\n    }\n",
    "    property int hits: 0\n", "Chip : Rectangle { width: 10; height: 10 }\n"))
probe("blocks_04_handler_element", "a handler element, an animation or an attached element in a repeated block", screen(
    "    for i in 0..2 {\n        Rectangle {\n            width: 10\n            height: 10\n            DragHandler { }\n            NumberAnimation on opacity { from: 0; to: 1; duration: 100 }\n        }\n    }\n"))
probe("blocks_05_link_in_block", "a handler of this kind in a repeated block (two-way)", screen(
    "    for i in 0..2 {\n        Stepper { value <=> root.held }\n    }\n",
    "    property int held: 1\n", "Stepper : Rectangle { property int value: 0; width: 10; height: 10 }\n"))
probe("blocks_06_poll_in_copy", "a polled read of this kind", screen(
    "    for i in 0..2 {\n        VerticalLayout {\n            Flickable { id: f; height: 20; Text { text: \"x\" } }\n            Text { text: \"{f.contentY}\" }\n        }\n    }\n"))
probe("blocks_07_active_over_list", "a block's handlers or active over this kind of model", screen(
    "    Repeater {\n        model: root.words\n        active: root.on\n        onItemAdded: { root.hits += 1 }\n        Text { text: modelData }\n    }\n",
    words + "    property bool on: true\n    property int hits: 0\n"))

probe("blocks_08_replace_binding", "a handler replacing a binding in a repeated block", screen(
    "    for i in 0..2 {\n        Rectangle {\n            id: box\n            width: 10 + root.n\n            height: 10\n            onClicked: { box.width = 40 }\n        }\n    }\n",
    "    property int n: 0\n"))

# ---- lang ----
probe("lang_01_alias_of_moved", "an alias of a property a state or an animation moves", screen(
    "    Card { id: c }\n    Text { text: \"{c.o}\" }\n", "",
    "Card : Rectangle {\n    property alias o: box.opacity\n    property bool dim: false\n    width: 20\n    height: 20\n    Rectangle { id: box; width: 10; height: 10; Behavior on opacity { NumberAnimation { } } }\n}\n"))
probe("lang_02_alias_of_element", "an alias of an element or of its geometry", screen(
    "    Card { id: c }\n    Text { text: \"{c.inner.width}\" }\n", "",
    "Card : Rectangle {\n    property alias inner: box\n    width: 20\n    height: 20\n    Rectangle { id: box; width: 10; height: 10 }\n}\n"))
probe("lang_02b_alias_accessor", "an alias of `<name>` (Accessor)", screen(
    "    Card { id: c }\n    Text { text: \"{c.on}\" }\n", "",
    "Card : VerticalLayout {\n    property alias on: t.running\n    Timer { id: t; interval: 100 }\n}\n"))
probe("lang_03_global_alias_link", "an alias, two-way or native-bound property (global)", screen(
    "    Text { text: \"{G.b}\" }\n", "", "global G {\n    property int a: 1\n    property alias b: a\n}\n"))
probe("lang_04_global_dil_function", "a dispatched, replaceable or keyed function of a global", screen(
    "    Text { text: \"{G.twice(2)}\" }\n", "", "global G {\n    function twice(v: int) -> int { return v * 2 }\n}\n"))
probe("lang_05_property_function", "a native, replaceable, dispatched or keyed function", screen(
    "    property function label() -> string { return \"x\" }\n    Text { text: root.label() }\n"))
probe("lang_05b_function_replaced", "a native, replaceable, dispatched or keyed function (given by the holder)", screen(
    "    Chip { function act() { root.hits += 1 } }\n", "    property int hits: 0\n",
    "Chip : Rectangle {\n    property function act() { }\n    width: 10\n    height: 10\n    onClicked: act()\n}\n"))
probe("lang_06_global_controller", "a controller, reflected or routes global", screen(
    "    Text { text: \"x\"; onClicked: { C.ping() } }\n", "", "global C controller {\n    function ping()\n}\n"))
probe("lang_07_native_struct", "a native struct", screen(
    "    property Meta m\n    Text { text: \"{root.m.id}\" }\n", "",
    "native struct Meta class \"app::Meta\" header \"meta.h\" {\n    id: int\n}\n"))
probe("lang_08_type_without_form", "a property of this type", screen(
    "    property table<Row> sheet\n    property tree<Row> t\n    Text { text: \"x\" }\n", "", ROW))
probe("lang_09_global_signal_in_block", "a global's signal heard inside a repeated block", screen(
    "    for i in 0..2 {\n        Text {\n            text: \"x\"\n            Connections { target: Hub; function onPing() { root.hits += 1 } }\n        }\n    }\n    Text { text: \"go\"; onClicked: { Hub.ping() } }\n",
    "    property int hits: 0\n", "global Hub { signal ping() }\n"))
probe("lang_10_element_function", "a function declared on an element", screen(
    "    Text {\n        id: t\n        function shout(s: string) -> string { return s + \"!\" }\n        text: t.shout(\"a\")\n    }\n"))
probe("lang_11_write_into_global_list", "a write into a list or a struct of a global, an instance or a block", screen(
    "    Chip { id: c }\n    Text { text: \"x\"; onClicked: { G.xs.append(1); G.xs[0] = 2; c.ys.append(3) } }\n", "",
    "global G { property list<int> xs: [0] }\nChip : Rectangle { property list<int> ys: [0]; width: 10; height: 10 }\n"))
probe("lang_12_write_attached", "a handler's write to an attached element, a handler or a copy", screen(
    "    Rectangle {\n        id: box\n        width: 10\n        height: 10\n        TapHandler { id: th; onTapped: { th.enabled = false } }\n    }\n    for i in 0..2 {\n        Text { id: row; text: \"x\"; onClicked: { row.color = \"#ff0000\" } }\n    }\n"))
probe("lang_13_sink_read_write", "a read of / a binding of / the property <name> (<sink>)", screen(
    "    Text { id: t; text: \"x\"; wrapMode: root.n > 0 ? Text.WordWrap : Text.NoWrap }\n    Image { id: im; width: 10; height: 10 }\n    Text { text: \"{t.lineCount} {im.status} {t.truncated}\" }\n",
    "    property int n: 0\n"))
probe("lang_14_geometry_of_content", "a geometry read through an instance's content or a ParentChange", screen(
    "    Rectangle { id: a; width: 40; height: 40 }\n    Rectangle {\n        id: b\n        width: 10\n        height: 10\n        states: [ State { name: \"in\"; ParentChange { target: b; parent: a } } ]\n    }\n    Text { text: \"{b.x}\"; onClicked: { b.state = \"in\" } }\n"))
probe("lang_15_popup_size", "a popup's size read", screen(
    "    Popup { id: p; width: 50; height: 50 }\n    Text { text: \"{p.width}\" }\n"))
probe("lang_16_catch_alls", "a read / element method / built-in / call of this kind", screen(
    "    Rectangle { id: box; width: 10; height: 10 }\n    Text {\n        text: \"x\"\n        onClicked: {\n            box.forceActiveFocus()\n            let q = box.contains(Dil.point(1, 1))\n        }\n    }\n"))
probe("lang_17_screen_fact_in_block", "a screen fact read in a repeated block", screen(
    "    for i in 0..2 {\n        Text { id: t; text: \"{t.Window.width}\" }\n    }\n"))
probe("lang_18_bound_enum", "an enum worked out while running", screen(
    "    Row {\n        Rectangle { width: 10; height: 10; transformOrigin: root.n > 0 ? Item.Top : Item.Center }\n    }\n",
    "    property int n: 0\n"))
probe("lang_19_number_model_to_instance", "a number as a model", screen(
    "    Rows { rows: 3 }\n", "",
    "Rows : VerticalLayout {\n    property model<int> rows\n    for r in rows { Text { text: \"{r}\" } }\n}\n"))
probe("lang_20_animation_property", "an animation's <field>", screen(
    "    Item {\n        height: 20\n    Rectangle {\n        width: 10\n        height: 10\n        NumberAnimation on x { to: 10; loops: root.n; easing.amplitude: root.n; duration: root.n }\n        SpringAnimation on y { to: 10; spring: root.n; velocity: root.n }\n    }\n    }\n",
    "    property int n: 1\n"))
probe("lang_21_native_handler_params", "a native handler in a repeated block, or one with parameters", screen(
    "    callback picked(int)\n    onPicked: (n) => native { }\n    Text { text: \"x\"; onClicked: { picked(1) } }\n"))
probe("lang_22_instance_with_repeated_slot", "an instance with a slot of one element per copy", screen(
    "    Card {\n        for i in 0..2 {\n            Text { text: \"{i}\" }\n        }\n    }\n", "",
    "Card : VerticalLayout {\n    default property alias body: inner.data\n    VerticalLayout { id: inner }\n}\n"))
probe("lang_23_state_on_instance", "a state's parent / anchors on an instance or a copy", screen(
    "    Rectangle { id: a; width: 40; height: 40 }\n    Chip { id: c }\n    states: [ State { name: \"in\"; ParentChange { target: c; parent: a } } ]\n    Text { text: \"x\"; onClicked: { root.state = \"in\" } }\n", "",
    "Chip : Rectangle { width: 10; height: 10 }\n"))
probe("lang_24_scroll_in_block", "a scroll position in a repeated block or of an instance", screen(
    "    List { id: l }\n    Text { text: \"{l.contentY}\" }\n", "", "List : Flickable { height: 20; Text { text: \"x\" } }\n"))
probe("lang_25_editor_states", "a state's change / a Binding on this property of an editor", screen(
    "    TextInput {\n        id: f\n        height: 20\n        Binding on text { value: \"b{root.n}\"; when: root.n > 0 }\n    }\n    states: [ State { name: \"s\"; PropertyChanges { target: f; echoMode: TextInput.Password; color: \"#ff0000\" } } ]\n    Text { text: \"x\"; onClicked: { root.state = \"s\"; f.echoMode = root.n > 0 ? TextInput.Password : TextInput.Normal; } }\n",
    "    property int n: 0\n"))
probe("lang_26_validator_bound", "a validator's <name>", screen(
    "    TextInput { height: 20; validator: RegularExpressionValidator { regularExpression: root.rx } }\n",
    "    property regexp rx: /a+/\n"))
probe("lang_27_timer_in_block", "a Timer with onTriggered inside a repeated block", screen(
    "    for i in 0..2 {\n        Rectangle {\n            width: 10\n            height: 10\n            onClicked: t.start()\n            Timer { id: t; interval: 10; onTriggered: { root.hits += 1 } }\n        }\n    }\n",
    "    property int hits: 0\n"))
probe("lang_28_transition_value", "a transition's value read of ViewTransition", screen(
    "    Row {\n        add: Transition { NumberAnimation { property: \"x\"; loops: ViewTransition.index + 1; easing.amplitude: ViewTransition.index } }\n        Rectangle { width: 10; height: 10 }\n    }\n"))
probe("lang_29_operator_types", "the operator <op> on these types", screen(
    "    property point a\n    property color c: \"#ff0000\"\n    property element e\n    Text { text: \"{root.a == Dil.point(1, 2)} {root.c == \\\"#ff0000\\\"}\" }\n"))

# ---- handles ----
card = 'Card : Rectangle {\n    property list<int> xs: [1]\n    property int n: 0\n    signal closed()\n    function bump() { n += 1 }\n    width: 10\n    height: 10\n}\n'
P["helper_card"] = card
probe("handles_01_imported_type", "a read/call/write through a handle of an inline or imported type", 'import "helper_card.dil"\n' + screen(
    "    Column { id: board }\n    Text { text: \"x\"; onClicked: { let c = Card.create(board); c.bump(); c.n = c.n + 1 } }\n"))
probe("handles_02_list_through_handle", "a read of this type through a handle", screen(
    "    Column { id: board }\n    Text { text: \"x\"; onClicked: { let c = Card.create(board); root.k = c.xs.length } }\n",
    "    property int k: 0\n", card))
probe("handles_03_inline_component_shapes", "creating an inline Component, or pushing a page", screen(
    "    Column { id: board }\n    Component { id: made; Text { property string t: \"m\"; text: t } }\n    Loader { id: l }\n    Text { text: \"x\"; onClicked: { let a = made.createObject(board, { t: \"y\" }) } }\n"))
probe("handles_04_inline_of_component", "an inline Component that is a component", screen(
    "    Column { id: board }\n    Component { id: made; Card { } }\n    Text { text: \"x\"; onClicked: { made.createObject(board) } }\n", "", card))
probe("handles_05_writer_from_binding", "a function that writes, called through a handle from a binding", screen(
    "    Column { id: board }\n    property Card held\n    Text { text: \"{root.held.bump()}\" }\n", "", card))
probe("handles_06_imports_with_signals", "a global's signal, or connect(), with a component from another file", 'import "helper_card.dil"\n' + screen(
    "    Card { id: c }\n    Text { text: \"x\"; onClicked: { c.closed.connect(heard) } }\n    function heard() { hits += 1 }\n",
    "    property int hits: 0\n"))
probe("handles_06b_imports_with_create", "creating, with a component from another file", 'import "helper_card.dil"\n' + screen(
    "    Column { id: board }\n    Text { text: \"x\"; onClicked: { Card.create(board) } }\n"))
probe("handles_07_calllater_in_block", "Dil.callLater with a component held in a repeated block", screen(
    "    function settle() { }\n    for i in 0..2 {\n        Card { }\n    }\n    Text { text: \"x\"; onClicked: { Dil.callLater(settle) } }\n", "", card))
probe("handles_08_element_kind", "the element <kind>", screen(
    "    AnimatedImage { width: 10; height: 10 }\n    BusyIndicator { }\n"))
probe("handles_09_text_metrics_case", "a capitalization worked out while running", screen(
    "    TextMetrics { id: tm; text: \"a\"; font.capitalization: root.n > 0 ? Font.AllUppercase : Font.MixedCase }\n    Text { text: \"{tm.width}\" }\n",
    "    property int n: 0\n"))
probe("handles_10_matrix_fields", "a field of / a write into a matrix4x4, Dil.matrix4x4 of a list", screen(
    "    property matrix4x4 m: Dil.matrix4x4([1,0,0,0, 0,1,0,0, 0,0,1,0, 0,0,0,1])\n    Text { text: \"{root.m.m11}\"; onClicked: { root.m.m11 = 2 } }\n"))

# ---- a second try at rows whose first probe never reached the refusal (12-08) ----
item = "Screen : Item {\n    id: root\n    width: 200\n    height: 200\n"
chip = "Chip : Rectangle { width: 10; height: 10 }\n"
probe("views_06b_table_over_range", "a view over this kind of model (table over a range)", screen(
    "    TableView {\n        height: 50\n        for i in 0..3 { Text { text: \"{i}\" } }\n    }\n"))
probe("views_07b_two_roots_in_view_block", "a view's delegate of this shape (two roots in a for)", screen(
    "    ListView {\n        height: 50\n        for w in root.words {\n            Text { text: w }\n            Text { text: w }\n        }\n    }\n", words))
probe("views_09b_display_of_point", "display of this row", screen(
    "    TableView { height: 50; model: root.pts; delegate: Text { text: display } }\n", "    property list<point> pts\n"))
probe("views_11b_sections_over_sortfilter", "sections over this model or role", screen(
    "    SortFilterModel { id: sf; model: root.rows; sortRole: \"name\" }\n    ListView {\n        height: 50\n        model: sf\n        section.property: \"name\"\n        section.delegate: Text { text: section }\n        delegate: Text { text: model.name }\n    }\n",
    rows, ROW))
probe("blocks_01b_delegate_model_in_repeater", "a block over this kind of model", screen(
    "    DelegateModel { id: dm; model: root.words; delegate: Text { text: modelData } }\n    Repeater { model: dm }\n", words))
probe("blocks_07b_repeater_signals_over_list", "a block's handlers or active over this kind of model", screen(
    "    Repeater {\n        model: root.words\n        onItemAdded: { root.hits += 1 }\n        Text { text: modelData }\n    }\n",
    words + "    property int hits: 0\n"))
probe("lang_13b_state_of_sinks", "a state's change / the property <name> (<sink>)", screen(
    "    Image { id: im; width: 10; height: 10 }\n    Text { id: t; text: \"x\" }\n    states: [ State { name: \"s\"; PropertyChanges { target: im; source: \"a.png\" } PropertyChanges { target: t; textFormat: Text.RichText; font.family: \"x\" } } ]\n    Text { text: \"go\"; onClicked: { root.state = \"s\"; im.source = \"b.png\"; t.textFormat = Text.PlainText } }\n"))
probe("lang_14b_geometry_of_reparented", "a geometry read through an instance's content or a ParentChange",
    item + "    Rectangle { id: a; width: 40; height: 40 }\n    Rectangle {\n        id: b\n        width: 10\n        height: 10\n    }\n    states: [ State { name: \"in\"; ParentChange { target: b; parent: a } } ]\n    Text { y: 60; text: \"{b.x}\"; onClicked: { root.state = \"in\" } }\n}\n")
probe("lang_23b_parent_change_of_instance", "a state's parent of an instance or a copy",
    chip + item + "    Rectangle { id: a; width: 40; height: 40 }\n    Chip { id: c }\n    states: [ State { name: \"in\"; ParentChange { target: c; parent: a } } ]\n    Text { y: 60; text: \"x\"; onClicked: { root.state = \"in\" } }\n}\n")
probe("lang_23c_anchor_change_of_instance", "a state's anchors on an instance or a copy",
    chip + item + "    Chip { id: c }\n    states: [ State { name: \"in\"; AnchorChanges { target: c; anchors.right: root.right } } ]\n    Text { y: 60; text: \"x\"; onClicked: { root.state = \"in\" } }\n}\n")
probe("lang_24b_size_of_instance_in_block", "a size measured in a repeated block", screen(
    "    for i in 0..2 {\n        VerticalLayout {\n            Chip { id: c }\n            Text { text: \"{c.implicitWidth}\" }\n        }\n    }\n", "", "Chip : VerticalLayout { Text { text: \"w\" } }\n"))
probe("lang_28b_transition_flag", "a transition's value read of ViewTransition", screen(
    "    Row {\n        add: Transition { NumberAnimation { property: \"x\"; running: ViewTransition.index > 0; alwaysRunToEnd: ViewTransition.index > 1 } }\n        Rectangle { width: 10; height: 10 }\n    }\n"))
probe("lang_29b_operator_elements", "the operator <op> on these types", screen(
    "    property element e\n    property element f\n    property size s\n    property font ft\n    Text { text: \"{root.e == root.f} {root.s != Dil.size(1, 2)} {root.ft == root.ft}\" }\n"))
probe("lang_30_global_reflect", "a reflected or routes global", screen(
    "    Text { text: \"{Cfg.n}\" }\n", "", "global Cfg reflect {\n    property int n: 1\n}\n"))
probe("lang_31_native_type", "a property of this type (native type)", screen(
    "    property VM vm\n    Text { text: \"x\" }\n", "", "native type VM class \"VM\" header \"vm.h\"\n"))
probe("lang_32_native_element", "the element <kind> (native element)", screen(
    "    Gauge { width: 10; height: 10 }\n", "", "native element Gauge : PaintedItem class \"Gauge\" header \"gauge.h\" {\n    value: real\n}\n"))
probe("lang_33_native_object", "the element <kind> (native object)", screen(
    "    Model { id: m }\n    Text { text: \"x\" }\n", "", "native object Model class \"Model\" header \"model.h\" {\n}\n"))
probe("handles_07b_calllater_with_create", "Dil.callLater in a file that creates", screen(
    "    function settle() { }\n    Column { id: board }\n    Card { }\n    Text { text: \"x\"; onClicked: { Card.create(board); Dil.callLater(settle) } }\n", "", card))

# ---- native objects (D54): what the first build left out ----
tally = 'native object Tally class "Counter" header "c.h" {\n    property int count read count write set_count\n    signal bumped(int now)\n    function bump(by: int)\n}\n'
probe("lang_34_object_through_pointer", "a native object's property or function through a pointer", screen(
    "    Tally { id: tally }\n    Text { text: \"{root.held ? root.held.count : -1}\"; onClicked: { root.held = tally; root.held.bump(1); root.held.count = 5 } }\n",
    "    property Tally held\n", tally))
probe("lang_35_object_signal_held", "signals of an object in a held component", screen(
    "    Chip { }\n", "", tally + "Chip : VerticalLayout {\n    property int heard: 0\n    Tally { id: t; onBumped: (now) => { heard = now } }\n    Text { text: \"{heard}\"; onClicked: { t.bump(1) } }\n}\n"))
probe("lang_36_object_in_block", "a native object in a repeated block", screen(
    "    for i in 0..2 {\n        VerticalLayout {\n            Tally { id: t }\n            Text { text: \"{t.count}\" }\n        }\n    }\n", "", tally))

for name, text in P.items():
    with io.open(os.path.join(out, name + ".dil"), "w", encoding="utf-8", newline="\n") as f:
        f.write(text)
print("%d probes in %s" % (len(P) - 1, out))
