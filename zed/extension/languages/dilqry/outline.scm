(block
  name: (identifier) @name) @item

(pair
  key: (identifier) @name
  (#eq? @name "id")
  value: (identifier) @context) @item
