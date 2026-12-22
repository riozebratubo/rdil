/**
 * tree-sitter grammar for DIL's two block languages, .req (the requests an app
 * makes, dil::net::req) and .qry (the queries it runs, dil::sql::qry).
 *
 * Both are `Name { keyword value ... }` files whose lines start with a word of
 * their own -- `verb post`, `param raw string "Base"`, `returns: scalar int` --
 * so this grammar keeps only what is shared, the nesting, the strings with their
 * `{holes}`, the comments and the `native { }` C++, and leaves the words to the
 * highlight queries of each language. dilc is the checker; this is for colour,
 * folding, the outline and the SQL inside a query's strings.
 */

module.exports = grammar({
  name: 'dilblocks',

  word: ($) => $.identifier,

  externals: ($) => [$.raw_content],

  extras: ($) => [/\s/, $.comment],

  conflicts: ($) => [
    [$.native_block, $._atom],
    [$.native_block, $.block],
    [$.native_block, $.block, $._atom],[$._atom, $.block], [$._atom, $.pair]],

  rules: {
    source_file: ($) => repeat($._item),

    _item: ($) => choice($.native_block, $.block, $.group, $.pair, $._atom),

    comment: (_) =>
      token(
        choice(seq('//', /[^\n]*/), seq('/*', /[^*]*\*+([^/*][^*]*\*+)*/, '/')),
      ),

    native_block: ($) =>
      prec.dynamic(
        1,
        seq('native', '{', optional($.raw_content), '}'),
      ),

    // `Service { ... }`, `Migration { ... }`, `result json object { ... }`
    block: ($) =>
      seq(
        field('name', $.identifier),
        repeat(choice($.identifier, alias('native', $.identifier), $.string, $.number)),
        '{',
        repeat($._item),
        '}',
      ),

    // `{ ... }` with no name.
    group: ($) => seq('{', repeat($._item), '}'),

    // `id: servicejson`, `query: "SELECT ..."`
    pair: ($) => seq(field('key', $.identifier), ':', field('value', $._atom)),

    // `native` is a keyword only before a brace: `type native "app::Person"`.
    _atom: ($) =>
      choice($.identifier, alias('native', $.identifier), $.string, $.number, $.punctuation),

    identifier: (_) => /[A-Za-z_][A-Za-z0-9_]*/,

    number: (_) => token(seq(/[0-9]+(\.[0-9]+)?/, optional(choice('ms', 's')))),

    punctuation: (_) => token(prec(-1, /[^\s\w"{}]/)),

    // "text {hole} more", across lines (SQL is written that way).
    string: ($) =>
      seq(
        '"',
        repeat(choice($.string_content, $.escape_sequence, $.hole, $.stray_brace)),
        '"',
      ),

    string_content: (_) => token.immediate(prec(1, /[^"\\{]+/)),

    escape_sequence: (_) => token.immediate(seq('\\', /./)),

    stray_brace: (_) => token.immediate('{'),

    // {name}, {{table}}
    hole: (_) => token.immediate(prec(2, /\{\{?[^{}"\n]*\}\}?/)),
  },
});
