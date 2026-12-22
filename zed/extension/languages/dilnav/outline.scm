(routes_line
  "routes" @context
  name: (identifier) @name) @item

(route
  "route" @context
  name: (identifier) @name
  "->" @context
  page: (identifier) @context) @item
