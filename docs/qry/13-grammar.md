# 13. Grammar

The syntax of a `.qry`, in an informal EBNF. `[x]` is optional, `{x}` repeats zero or more
times, `a | b` is a choice, and quoted text is literal. Items in a body are separated by
line breaks or `;`. Comments are `//` and `/* */`. Strings may span lines.

```ebnf
file          = { native | enum | database | block } ;

native        = "native" "{" <Rust text> "}" ;

enum          = "enum" Ident "{" enumValue { ( "," | <line break> ) enumValue } [","] "}" ;
enumValue     = Ident [ "=" ["-"] Int ] ;            (* a whole number an int64 holds, no unit *)

(* ---- the schema ---- *)

database      = "Database" "{" { dbItem } "}" ;
dbItem        = "id" ":" Name
              | "connection" ":" ( "app" | "per_thread" )
              | "source" ":" String
              | "versions" ":" "table" String
              | migration
              | table
              | "function" Ident "(" ( Int | "*" ) ")"      (* 0 to 127 arguments *)
              | "collation" Ident ;

migration     = "Migration" "{" "version" ":" Int  "sql" ":" String "}" ;   (* either order *)

table         = "table" Name "{" { tableItem } "}" ;
tableItem     = "column" colType Name { colAttr }    (* each attribute at most once *)
              | "unique" "(" Name { "," Name } ")"   (* a UNIQUE index over described columns *)
              | "source" ":" String
              | "force"
              | "unchecked" ;
colType       = "int" | "real" | "string" | "bool" | "bytes" ;
colAttr       = "key" | "null" | "default" | "readonly" | "unique" ;

(* ---- blocks ---- *)

block         = Ident "{" { blockItem | nested } "}" ;   (* with nested blocks: a group *)
nested        = Ident "{" { blockItem } "}" ;            (* one level only *)

blockItem     = "id" ":" Name
              | "database" ":" Name
              | "table" ":" Name
              | "query" ":" Template
              | "kind" ":" ( "select" | "insert" | "update" | "upsert" | "delete" )
              | "returns" ":" returns
              | "entity" ":" "native" String [ "boxed" ]
              | "use" Ident [ "." Ident ]
              | property
              | require
              | map
              | "where" ( Fragment [ "when" expr ] | "all" )
              | "set" Fragment
              | "order" ":" Template
              | "limit" ":" ( Int | Ident )
              | "offset" ":" ( Int | Ident )
              | ( "instance" | "instances" ) ":" Ident [ "as" Ident ]
              | "returning" String
              | "conflict" ":" String
              | "into" "model" String [ "key" String ]
              | "unchecked" ;

(* a group may say only "table", "database" and "entity" *)

returns       = "list" | "one" | "exists" | "changes" | "none"
              | "scalar" ( "int" | "real" | "string" | "bool" )
              | "list" valueType [ "?" ]                          (* values, not rows *)
              | "map" valueType "->" valueType [ "?" ] ;          (* a key cannot be "?" *)
valueType     = "int" | "real" | "string" | "bool" | "bytes" ;

property      = "property" propType Ident [ ":" ( "null" | literal ) ] ;
propType      = "int" | "real" | "bool" | "string"
              | "list" "<" ( "int" | "real" | "string" ) ">"
              | Ident ;                                   (* an enum of the file *)
literal       = ["-"] Number | String | "true" | "false" | Ident "." Ident
              | "[" [ literal { "," literal } ] "]" ;

require       = "require" expr String ;

map           = "map" ( "natural" [ "camel" ]
                      | mapLine
                      | "{" { mapLine } "}" ) ;
mapLine       = Name "->" Ident { "on" "null" onNull | "via" String } ;
onNull        = ["-"] Number | String | "true" | "false" | Ident "." Ident ;

Name          = Ident | String ;

(* ---- expressions (require, when, {{ }}) ---- *)

expr          = orExpr [ "?" expr ":" expr ] ;
orExpr        = andExpr { ( "||" | "or" ) andExpr } ;
andExpr       = cmpExpr { ( "&&" | "and" ) cmpExpr } ;
cmpExpr       = addExpr [ ( "==" | "!=" | "<" | "<=" | ">" | ">=" ) addExpr ] ;   (* no chains *)
addExpr       = mulExpr { ( "+" | "-" ) mulExpr } ;
mulExpr       = unary { ( "*" | "/" | "%" ) unary } ;
unary         = ( "!" | "not" | "-" ) unary | primary ;
primary       = Number | String | "true" | "false" | "null"
              | Ident [ "." Ident ]                       (* property, table, Enum.Value, x.length, row.member *)
              | "(" expr ")" ;
```

## SQL text

`Template` (`query:`, `order:`) and `Fragment` (`where`, `set`, and the strings inside a
hole) are strings read as SQL with these pieces:

```ebnf
Template      = { sqlText | bind | hole } ;
Fragment      = { sqlText | bind } ;                      (* no {{ }} *)

bind          = "{" Ident [ "." Ident ] [ ":" ( "int" | "text" ) ] "}" ;   (* "{x:}" is an error *)
hole          = "{{" expr "}}" ;
sqlText       = any text, where "\{" and "\}" are literal braces ;
```

Inside a hole, a fragment string may be written `'...'`, `"..."` or `\"...\"`. An SQL
quote inside a `'...'` fragment is `\'`.

A string's escapes are `\n \t \r \0 \\ \" \' \{ \}`; **any other backslash stays** as the
SQL's own (`LIKE '%\_%'`). SQL text is written in `"..."` or `'...'`, never `` `...` ``.

Numbers: an `Int` anywhere is a whole number an int64 holds (`-9223372036854775808` to
`9223372036854775807`), read exactly. `? :` nests 64 deep at most, and an expression 128
operators deep.

`returning` takes no colon (as `where` and `set` take none).

## Reserved

- In expressions: `and`, `or`, `not`, `true`, `false`, `null`, `table`. None of them can be
  a property name.
- Keywords that start an item: `id`, `database`, `table`, `query`, `returns`, `unchecked`,
  `use`, `property`, `require`, `source`, `connection`, `versions`, `column`, `function`,
  `collation`, `force`, `Migration`, `version`, `sql`, `entity`, `map`, `kind`, `where`,
  `set`, `order`, `limit`, `offset`, `instance`, `instances`, `conflict`, `into`,
  `returning`. (`boxed` is a word of the `entity:` line, and a misplaced one is told
  where it goes.) A block inside a group can't be named any of these, and naming a top-level
  block after one only invites confusion.
- Rust's keywords, and C++'s (C++20's list, so a `.qry` builds for DIL as well), cannot
  name an enum, an enum's value, a block, a group, a Database, or a member of a struct
  rdilc writes: each becomes a Rust name. Nor can `std`, `dil`, `DilQ_`, `name_of` or
  `from_name`, which the generated code uses itself.
- A block or an enum cannot be called `Row`, `Result`, `Done`, `id`, `desc`, `run`,
  `run_raw`, `run_async`, `run_async_`, `run_text` or `land`: every query's struct
  declares those for itself. (`Q` is fine.)
- An `instance:` (or its `as` name) cannot be a property's name, or a property's name with
  `_` after it: the struct holds the property in `<name>_`.
