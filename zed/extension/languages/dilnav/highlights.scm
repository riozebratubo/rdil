; Highlights for DIL routes files (.nav, zed/tree-sitter-dilnav).

(comment) @comment

[
  "routes"
  "import"
  "route"
  "path"
  "popup"
  "over"
  "list"
] @keyword

(reload) @keyword
(boolean) @boolean
(number) @number

(string) @string
(escape_sequence) @string.escape
(hole) @variable.special

; `routes Nav`: the global the .dil files call.
(routes_line name: (identifier) @type)

; `route book(...)`: the call `Nav.book(...)`.
(route name: (identifier) @function)
(route page: (identifier) @type)
(popup over: (identifier) @function)

(parameter name: (identifier) @variable.parameter)
(type (identifier) @type.builtin
  (#match? @type.builtin "^(int|real|bool|string|color)$"))
(type (identifier) @type)
(enum_value enum: (identifier) @type value: (identifier) @constant)

"->" @operator
"=" @operator
[ "(" ")" "<" ">" "{" "}" ] @punctuation.bracket
[ ":" "," "." ";" ] @punctuation.delimiter
