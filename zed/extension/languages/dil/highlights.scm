; Highlights for DIL (.dil). Capture names are Zed's theme keys.
;
; DIL's keywords are contextual (`property:` and `states:` are ordinary
; properties in element-shaped code), so a few of them reach the tree as anonymous
; nodes made from an identifier; the strings below match those too.

(comment) @comment

; ---- literals ---------------------------------------------------------------

(string) @string
(template_string) @string
(regex) @string.regex
(escape_sequence) @string.escape
(interpolation
  "{" @punctuation.special
  "}" @punctuation.special)
(template_string
  "${" @punctuation.special)

(number) @number
(boolean) @boolean
(null) @constant

; ---- keywords ---------------------------------------------------------------

[
  "import"
  "enum"
  "struct"
  "global"
  "native"
  "element"
  "object"
  "type"
  "class"
  "header"
  "function"
  "signal"
  "callback"
  "slot"
  "property"
  "alias"
  "bind"
  "read"
  "write"
  "reads"
  "key"
  "notify"
  "clicked"
  "let"
  "var"
  "const"
  "if"
  "else"
  "for"
  "while"
  "switch"
  "case"
  "default"
  "return"
  "break"
  "continue"
  "in"
  "out"
  "when"
  "extends"
  "animate"
  "states"
  "rows"
  "row"
  "fragment"
  "as"
  "on"
  "typeof"
] @keyword

(modifier) @keyword
(id_assignment "id" @keyword)

; ---- operators and punctuation ------------------------------------------------

[
  "="
  "+="
  "-="
  "*="
  "/="
  "++"
  "--"
  "=="
  "!="
  "==="
  "!=="
  "<"
  ">"
  "<="
  ">="
  "&&"
  "||"
  "&"
  "|"
  "^"
  "~"
  "<<"
  ">>"
  ">>>"
  "|="
  "&="
  "^="
  "<<="
  ">>="
  ">>>="
  "!"
  "+"
  "-"
  "*"
  "/"
  "%"
  "?"
  "->"
  "=>"
  "<=>"
  ".."
] @operator

[ "(" ")" "[" "]" "{" "}" ] @punctuation.bracket
[ "," ";" ":" "." ] @punctuation.delimiter

; ---- declarations -------------------------------------------------------------
;
; Patterns are written so that no two capture the same node: which of them wins
; when several do differs between highlighters.

(component name: (identifier) @type)
(component base: (identifier) @type)

(enum_declaration name: (identifier) @type)
(enum_member name: (identifier) @constant)
(struct_declaration name: (identifier) @type)
(native_struct_declaration name: (identifier) @type)
(native_type_declaration name: (identifier) @type)
(native_element_declaration name: (identifier) @type)
(native_element_declaration base: (identifier) @type)
(global_declaration name: (identifier) @type)
(field_declaration name: (identifier) @property)
(native_binding value: (string) @string.special)

(import_declaration path: (string) @string.special)

(type (identifier) @type)

(property_declaration name: (property_path (identifier) @property))
(property_declaration target: (property_path (identifier) @property))

(function_declaration name: (identifier) @function)
(signal_declaration name: (identifier) @function)
(signal_parameter name: (identifier) @variable.parameter)
(parameter name: (identifier) @variable.parameter)
(arrow_function parameter: (identifier) @variable.parameter)
(declarator name: (identifier) @variable)
(for_statement variable: (identifier) @variable)
(for_element variable: (identifier) @variable)
(for_element index: (identifier) @variable)

(slot_declaration name: (property_path (identifier) @property))
(slot_declaration holder: (identifier) @variable.special)
(id_assignment id: (identifier) @variable.special)

(state name: (identifier) @label)
(state base: (identifier) @label)
(rows_declaration name: (identifier) @function)
(row tag: (string) @string.special)

; ---- elements and properties ----------------------------------------------------

(element type: (identifier) @type)
(attached_element type: (identifier) @type)
(group_block name: (identifier) @property)
(struct_literal type: (identifier) @type)

; A property's name: `color`, `border.color`, `Layout.fillWidth`, and handlers,
; `onClicked` and `Component.onCompleted`. A leading capital is an attaching
; type. (Property paths of declarations are captured above, not here.)
(property_assignment
  name: (property_path . (identifier) @type (identifier))
  (#match? @type "^[A-Z]"))
(property_assignment
  name: (property_path . (identifier) @property (identifier))
  (#match? @property "^[a-z_]"))
(property_assignment
  name: (property_path (identifier) (identifier) @function.method .)
  (#match? @function.method "^on[A-Z]"))
(property_assignment
  name: (property_path (identifier) (identifier) @property .)
  (#not-match? @property "^on[A-Z]"))
(property_assignment
  name: (property_path . (identifier) @function.method .)
  (#match? @function.method "^on[A-Z]"))
(property_assignment
  name: (property_path . (identifier) @property .)
  (#not-match? @property "^on[A-Z]"))

(two_way_binding name: (property_path (identifier) @property))
(attached_element name: (property_path (identifier) @property))
(state_change name: (property_path (identifier) @property))
(animate_declaration (property_path (identifier) @property))
(element target: (property_path (identifier) @property))
(animate_option name: (identifier) @property)
(row (identifier) @property)
(struct_field name: (identifier) @property)

; ---- expressions -------------------------------------------------------------------

(call_expression function: (identifier) @function)
(call_expression
  function: (member_expression property: (identifier) @function.method))

(member_expression property: (identifier) @property)
(member_expression object: (identifier) @type
  (#match? @type "^[A-Z]"))
