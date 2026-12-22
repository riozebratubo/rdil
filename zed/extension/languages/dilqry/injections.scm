; The SQL of a query: `sql:`, `query:`, `where:`, `set:`, `order:` and the rest
; are strings of SQL. Holes ({name}, {{table}}) are not SQL, so the string's
; text runs are one combined document with the holes left out.

((pair
   key: (identifier) @_key
   value: (string (string_content) @injection.content))
 (#match? @_key "^(sql|query|where|set|order|limit|offset|source|conflict)$")
 (#set! injection.language "sql")
 (#set! injection.combined))

((native_block (raw_content) @injection.content)
  (#set! injection.language "rust"))
