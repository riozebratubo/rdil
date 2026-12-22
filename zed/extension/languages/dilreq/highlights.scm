; Highlights for DIL requests (.req). The grammar only nests and quotes; the
; words are DIL's, listed here (dil/compiler/dil_req_parser.cpp).

(comment) @comment
(string) @string
(escape_sequence) @string.escape
(hole) @punctuation.special
(stray_brace) @string
(number) @number

"native" @keyword
(native_block "{" @punctuation.bracket "}" @punctuation.bracket)

[ "{" "}" ] @punctuation.bracket

; Block names are the app's: `SignUp { ... }`. `result json object { ... }` is a
; block too, whose first word is a keyword.
(block
  name: (identifier) @type
  (#not-match? @type "^(result|member|type|header|param|timeout|body|auth|tls)$"))
(block
  name: (identifier) @keyword
  (#match? @keyword "^(result|member|type|header|param|timeout|body|auth|tls)$"))

((identifier) @keyword
  (#match? @keyword "^(id|use|base|url|verb|header|param|timeout|retry|redirects|cookies|proxy|agent|tls|auth|result|discard|body|type|member|path|pin|into|as|request|connect|read|stall|firstbyte)$"))

((identifier) @function.method
  (#match? @function.method "^(get|post|put|patch|delete|del|head)$"))

((identifier) @type
  (#match? @type "^(string|int|real|bool|raw|file|json|object|list|array|model|bytearray|byte|form|multipart|photo|basic|bearer|digest)$"))

((identifier) @constant
  (#match? @constant "^(on|off|true|false|null|any|first|cleartext|ca)$"))

(punctuation) @punctuation.delimiter
