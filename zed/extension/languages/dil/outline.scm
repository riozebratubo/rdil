; The outline panel and symbol search (cmd-shift-O / ctrl-shift-O).

(component
  name: (identifier) @name) @item

(enum_declaration
  "enum" @context
  name: (identifier) @name) @item

(struct_declaration
  "struct" @context
  name: (identifier) @name) @item

(native_struct_declaration
  "struct" @context
  name: (identifier) @name) @item

(native_type_declaration
  "type" @context
  name: (identifier) @name) @item

(native_element_declaration
  "native" @context
  name: (identifier) @name) @item

(global_declaration
  "global" @context
  name: (identifier) @name) @item

(import_declaration
  "import" @context
  path: (string) @name) @item

(property_declaration
  name: (property_path) @name) @item

(function_declaration
  "function" @context
  name: (identifier) @name) @item

(signal_declaration
  name: (identifier) @name) @item

(id_assignment
  "id" @context
  id: (identifier) @name) @item

(property_assignment
  name: (property_path) @name
  (#match? @name "(^|[.])on[A-Z]")) @item

(state
  name: (identifier) @name) @item
