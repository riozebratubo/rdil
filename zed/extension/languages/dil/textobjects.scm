(function_declaration
  body: (block "{" (_)* @function.inside "}")) @function.around

(component
  (element_body "{" (_)* @class.inside "}")) @class.around

(enum_declaration
  "{" (_)* @class.inside "}") @class.around

(struct_declaration
  "{" (_)* @class.inside "}") @class.around

(comment)+ @comment.around
