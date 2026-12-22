; Highlights for DIL queries (.qry). The grammar only nests and quotes; the
; words are DIL's, listed here (dil/compiler/dil_qry_parser.cpp). The SQL inside
; the strings is injected (injections.scm).

(comment) @comment
(string) @string
(escape_sequence) @string.escape
(hole) @punctuation.special
(stray_brace) @string
(number) @number

"native" @keyword
[ "{" "}" ] @punctuation.bracket

; `Database { }`, `Migration { }`, `SaveSetting { }`: the block's name is the
; app's, but `Database`, `Migration` and `Baseline` are DIL's.
(block
  name: (identifier) @keyword
  (#match? @keyword "^(Database|Migration|Baseline)$"))
(block
  name: (identifier) @type
  (#not-match? @type "^(Database|Migration|Baseline)$"))

((identifier) @keyword
  (#match? @keyword "^(id|database|table|query|returns|unchecked|use|property|require|source|connection|versions|column|function|collation|force|version|sql|entity|map|kind|where|set|order|limit|offset|instance|instances|conflict|into|via|on|when|default|readonly|key|exists|natural|camel|ensure|allow|extra|index)$"))

((identifier) @type
  (#match? @type "^(int|real|bool|string|bytes|list|one|all|scalar|changes|select|insert|update|upsert|delete|none|enum)$"))

((identifier) @constant
  (#match? @constant "^(true|false|null)$"))

(punctuation) @punctuation.delimiter
