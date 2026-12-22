/**
 * tree-sitter grammar for DIL's routes files (.nav): the
 * table of pages an app can show, what each takes and the link that opens it.
 *
 *   routes Nav
 *   import "types.dil"
 *   route book(id: int, sort: Sort = Sort.Title) -> BookPage path "book/{id}?sort={sort}"
 *   route picker() -> PickerDialog popup over home
 *   route settings() -> SettingsPage keep
 *
 * Everything dil/compiler/dil_nav_front.cpp parses (NavParser): the `routes`
 * line, imports, routes with typed parameters (int real bool string color
 * list<int> list<string> or an enum/struct a .dil declares), defaults (numbers,
 * strings, true/false, `Enum.Value`, `{}`), and after the page, in any order,
 * `path "..."` (with `{holes}` and `?key={p}`), `popup [over <route>]`,
 * `reload` / `keep`. `;` may end a line. Comments are DIL's. dilc is the
 * checker; this is for colour, folding and the outline.
 */

module.exports = grammar({
  name: 'dilnav',

  word: ($) => $.identifier,

  extras: ($) => [/\s/, $.comment],

  rules: {
    source_file: ($) => repeat(choice($.routes_line, $.import, $.route, ';')),

    comment: (_) =>
      token(choice(seq('//', /[^\n]*/), seq('/*', /[^*]*\*+([^/*][^*]*\*+)*/, '/'))),

    // `routes Nav`: the global every .dil calls the routes by.
    routes_line: ($) => seq('routes', field('name', $.identifier)),

    import: ($) => seq('import', field('file', $.string)),

    route: ($) =>
      seq(
        'route',
        field('name', $.identifier),
        field('parameters', $.parameters),
        '->',
        field('page', $.identifier),
        repeat(choice($.path, $.popup, $.reload)),
      ),

    parameters: ($) => seq('(', optional(seq($.parameter, repeat(seq(',', $.parameter)), optional(','))), ')'),

    parameter: ($) =>
      seq(field('name', $.identifier), ':', field('type', $._type), optional(seq('=', field('default', $._default)))),

    _type: ($) => choice($.list_type, $.type),

    type: ($) => $.identifier,

    list_type: ($) => seq('list', '<', $.type, '>'),

    _default: ($) => choice($.number, $.string, $.boolean, $.enum_value, $.struct_value),

    enum_value: ($) => seq(field('enum', $.identifier), '.', field('value', $.identifier)),

    struct_value: (_) => seq('{', '}'),

    boolean: (_) => choice('true', 'false'),

    path: ($) => seq('path', $.string),

    popup: ($) => seq('popup', optional(seq('over', field('over', $.identifier)))),

    reload: (_) => choice('reload', 'keep'),

    identifier: (_) => /[A-Za-z_][A-Za-z0-9_]*/,

    // 42, -1.5e3, 0x7fffffff, 1e3
    number: (_) =>
      token(seq(optional('-'), choice(/0[xX][0-9a-fA-F]+/, /[0-9]+(\.[0-9]*)?([eE][+-]?[0-9]+)?/, /\.[0-9]+([eE][+-]?[0-9]+)?/))),

    // "book/{id}?sort={sort}": the {holes} are the route's parameters.
    string: ($) => seq('"', repeat(choice($.string_content, $.escape_sequence, $.hole)), '"'),

    string_content: (_) => token.immediate(prec(1, /[^"\\{\n]+|\{/)),

    escape_sequence: (_) => token.immediate(seq('\\', /./)),

    hole: (_) => token.immediate(prec(2, /\{[A-Za-z_][A-Za-z0-9_]*\}/)),
  },
});
