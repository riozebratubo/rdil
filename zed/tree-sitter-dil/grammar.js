/**
 * tree-sitter grammar for DIL (.dil), the declarative UI language of dil/.
 *
 * Written from dil/compiler/dil_parser.cpp and dil_lexer.cpp, and tested against
 * every .dil file in the repository (zed/tools/grammar-corpus.ps1). It is a
 * highlighting and structure grammar, not a checker: what dilc refuses for
 * reasons of meaning (types, ids, anchors) is dilc's to say, through the
 * language server. Where DIL decides by case or by lookahead -- `border { }` is
 * a group, `Border { }` an element; `x: { a: 1 }` a struct and `x: { f() }` a
 * block -- both are parsed and the queries tell them apart.
 */

const PREC = {
  ternary: 1,
  or: 2,
  and: 3,
  bit_or: 4,
  bit_xor: 5,
  bit_and: 6,
  equality: 7,
  relational: 8,
  shift: 9,
  additive: 10,
  multiplicative: 11,
  as: 12,
  unary: 13,
  postfix: 14,
};

const commaSep = (rule) => optional(commaSep1(rule));
const commaSep1 = (rule) => seq(rule, repeat(seq(',', rule)));
const semi = ($) => optional(';');

module.exports = grammar({
  name: 'dil',

  word: ($) => $.identifier,

  externals: ($) => [$.raw_content, $._same_line],

  extras: ($) => [/\s/, $.comment],

  conflicts: ($) => [
    [$.id_assignment, $._primary],
    [$.element, $.type],
    [$.property_path, $.rows_declaration],
    [$.assignment_statement],
    [$.update_statement],
    [$.let_statement],
    [$.property_path, $.struct_field],
    [$.element_body, $.struct_literal],
    [$.element, $.attached_element],
    [$.update_statement, $.expression_statement],
    [$.expression_statement],
    [$.continue_statement],
    [$.break_statement],
    [$.type],
    [$._member, $.group_block],
    [$.element_body, $.group_block],
    [$.function_declaration],
    [$._primary, $.struct_literal],
    // `name: { ... }` is a struct literal or a block; `Name { ... }` a struct
    // literal or an element; `[ A { } ]` the same again.
    [$.struct_literal, $.element],
    [$._value, $._expression],
    [$.block, $.struct_literal],
    [$.struct_field, $._expression],
    [$.property_path, $._expression],
    [$._primary, $.property_path],
    [$.element, $._primary],
    [$.element, $.group_block],
    [$._statement, $._expression],
    [$.assignment_statement, $._expression],
    [$.member_expression, $.property_path],
    [$.type, $._primary],
    [$.if_statement],
    [$.if_element],
    [$.return_statement],
    [$.state_change, $._expression],
    [$.arrow_function, $._primary],
    [$.parenthesized_expression, $.arrow_function],
    [$.subscript_expression, $.array],
  ],

  rules: {
    source_file: ($) => repeat($._top_level),

    _top_level: ($) =>
      choice(
        $.import_declaration,
        $.enum_declaration,
        $.struct_declaration,
        $.native_struct_declaration,
        $.global_declaration,
        $.native_type_declaration,
        $.native_element_declaration,
        $.native_block,
        $.component,
      ),

    comment: (_) =>
      token(
        choice(seq('//', /[^\n]*/), seq('/*', /[^*]*\*+([^/*][^*]*\*+)*/, '/')),
      ),

    // ---- file scope -----------------------------------------------------------

    import_declaration: ($) => seq('import', field('path', $.string), semi($)),

    native_block: ($) => seq('native', '{', optional($.raw_content), '}'),

    enum_declaration: ($) =>
      seq(
        'enum',
        field('name', $.identifier),
        '{',
        repeat(seq($.enum_member, optional(choice(',', ';')))),
        '}',
      ),

    enum_member: ($) =>
      seq(
        field('name', $.identifier),
        optional(seq('=', field('value', seq(optional('-'), $.number)))),
      ),

    struct_declaration: ($) =>
      seq(
        'struct',
        field('name', $.identifier),
        '{',
        repeat(seq($.field_declaration, optional(choice(',', ';')))),
        '}',
      ),

    native_struct_declaration: ($) =>
      seq(
        'native',
        'struct',
        field('name', $.identifier),
        $.native_binding,
        '{',
        repeat(seq($.field_declaration, optional(choice(',', ';')))),
        '}',
      ),

    field_declaration: ($) =>
      seq(field('name', $.identifier), ':', field('type', $.type)),

    native_binding: ($) =>
      repeat1(seq(choice('class', 'header'), field('value', $.string))),

    native_type_declaration: ($) =>
      seq(
        'native',
        'type',
        field('name', $.identifier),
        $.native_binding,
        semi($),
      ),

    native_element_declaration: ($) =>
      seq(
        'native',
        choice('element', 'object'),
        field('name', $.identifier),
        optional(seq(':', field('base', $.identifier))),
        $.native_binding,
        '{',
        repeat($._native_member),
        '}',
      ),

    _native_member: ($) =>
      choice(
        $.property_declaration,
        $.signal_declaration,
        $.enum_declaration,
        $.function_declaration,
      ),

    global_declaration: ($) =>
      seq(
        'global',
        field('name', $.identifier),
        // `global Cfg reflect { }`: its property table in every build;
        // `global Pins controller { }`: its body-less functions an object's.
        repeat(choice('reflect', 'controller')),
        '{',
        repeat(
          choice(
            $.property_declaration,
            $.function_declaration,
            $.signal_declaration,
          ),
        ),
        '}',
      ),

    // `Card : Rectangle { }`, or `Card { }` for `Card : Item { }`.
    component: ($) =>
      seq(
        field('name', $.identifier),
        optional(seq(':', field('base', $.identifier))),
        $.element_body,
      ),

    // ---- element bodies -------------------------------------------------------

    element_body: ($) => seq('{', repeat($._member), '}'),

    _member: ($) =>
      choice(
        $.id_assignment,
        $.property_declaration,
        $.function_declaration,
        $.signal_declaration,
        $.slot_declaration,
        $.enum_declaration,
        $.animate_declaration,
        $.states_declaration,
        $.rows_declaration,
        $.fragment_block,
        $.for_element,
        $.if_element,
        $.property_assignment,
        $.two_way_binding,
        $.group_block,
        $.attached_element,
        $.element,
        $.native_block,
      ),

    id_assignment: ($) =>
      seq('id', ':', field('id', $.identifier), semi($)),

    // `Rectangle { ... }`, `Behavior on x { ... }`.
    element: ($) =>
      seq(
        field('type', $.identifier),
        optional(seq(alias($.identifier, 'on'), field('target', $.property_path))),
        $.element_body,
      ),

    // `border { color: "#444"; width: 1 }`
    group_block: ($) =>
      seq(
        field('name', $.identifier),
        '{',
        repeat($.property_assignment),
        '}',
      ),

    // `ScrollBar.vertical: ScrollBar { ... }`
    attached_element: ($) =>
      seq(
        field('name', $.property_path),
        ':',
        field('type', $.identifier),
        $.element_body,
        semi($),
      ),

    property_path: ($) => seq($.identifier, repeat(seq('.', $.identifier))),

    property_assignment: ($) =>
      seq(
        field('name', $.property_path),
        ':',
        field('value', $._value),
        semi($),
      ),

    two_way_binding: ($) =>
      seq(
        field('name', $.property_path),
        '<=>',
        field('value', $._expression),
        semi($),
      ),

    // What follows a `name:`: an expression, a block of statements, C++, an
    // element, or a list of elements.
    _value: ($) =>
      choice(
        $._expression,
        $.block,
        $.native_block,
        $.element,
        // A handler's body may be one statement: `onClicked: n = n + 1`.
        $.assignment_statement,
        $.update_statement,
        $.if_statement,
      ),

    // ---- declarations -----------------------------------------------------------

    property_declaration: ($) =>
      seq(
        repeat($.modifier),
        alias($.identifier, 'property'),
        choice(
          // property alias name: target.prop
          seq(
            'alias',
            field('name', $.property_path),
            ':',
            field('target', $.property_path),
          ),
          // property function f(...) { }
          $.function_declaration,
          seq(
            field('type', $.type),
            field('name', $.property_path),
            optional(seq(':', field('value', $._value))),
            optional(seq('<=>', field('twoway', $._expression))),
            optional(seq('bind', field('bind', $.string))),
            optional(seq('read', field('getter', $.identifier))),
            optional(seq('write', field('setter', $.identifier))),
          ),
        ),
        semi($),
      ),

    // `persist(key: expr)`: what tells a repeated block's copies apart.
    modifier: ($) =>
      choice('readonly', 'required', 'default', 'persist',
             seq('persist', '(', 'key', ':', field('key', $._expression), ')')),

    type: ($) =>
      seq(
        $.identifier,
        repeat(seq('.', $.identifier)),
        optional(seq('<', commaSep1($.type), '>')),
      ),

    signal_declaration: ($) =>
      seq(
        choice('signal', 'callback'),
        field('name', $.identifier),
        field('parameters', $.signal_parameters),
        semi($),
      ),

    signal_parameters: ($) => seq('(', commaSep($.signal_parameter), ')'),

    signal_parameter: ($) =>
      choice(
        seq(field('name', $.identifier), ':', field('type', $.type)),
        seq(field('type', $.type), optional(field('name', $.identifier))),
      ),

    function_declaration: ($) =>
      seq(
        'function',
        field('name', $.identifier),
        field('parameters', $.parameters),
        optional(seq('->', field('return_type', $.type))),
        optional(seq(':', 'null')),
        optional($.reads_clause),
        optional(choice(field('body', $.block), $.native_block)),
        semi($),
      ),

    parameters: ($) => seq('(', commaSep($.parameter), ')'),

    parameter: ($) =>
      seq(
        field('name', $.identifier),
        optional(seq(':', field('type', $.type))),
      ),

    reads_clause: ($) =>
      seq('reads', '(', commaSep(choice($._expression, seq('key', $.identifier))), ')',
        optional(seq('notify', $.identifier))),

    slot_declaration: ($) =>
      seq(
        alias($.identifier, 'slot'),
        field('name', $.property_path),
        ':',
        field('holder', $.identifier),
        optional(seq('clicked', $.identifier)),
        semi($),
      ),

    fragment_block: ($) => seq('fragment', '{', optional($.raw_content), '}'),

    // ---- element-level control flow ----------------------------------------------

    for_element: ($) =>
      seq(
        'for',
        field('variable', $.identifier),
        optional(seq('[', field('index', $.identifier), ']')),
        'in',
        field('source', $._expression),
        optional(seq('..', field('end', $._expression))),
        '{',
        repeat(choice($.element, $.native_block)),
        '}',
      ),

    if_element: ($) =>
      prec.right(
        seq(
          'if',
          field('condition', $._expression),
          '{',
          repeat($._member),
          '}',
          optional(
            seq(
              'else',
              choice($.if_element, seq('{', repeat($._member), '}')),
            ),
          ),
        ),
      ),

    // ---- animation and states -----------------------------------------------------

    animate_declaration: ($) =>
      seq(
        alias($.identifier, 'animate'),
        commaSep1($.property_path),
        '{',
        repeat($.animate_option),
        '}',
        semi($),
      ),

    animate_option: ($) =>
      seq(
        field('name', seq($.identifier, repeat(seq('-', $.identifier)))),
        ':',
        field('value', $._expression),
        semi($),
      ),

    states_declaration: ($) =>
      seq(alias($.identifier, 'states'), '[', repeat($.state), ']'),

    state: ($) =>
      seq(
        field('name', $.identifier),
        optional(seq('extends', field('base', $.identifier))),
        optional(seq('when', field('condition', $._expression))),
        ':',
        '{',
        repeat(choice($.state_transition, $.state_change)),
        '}',
        optional(choice(',', ';')),
      ),

    state_transition: ($) =>
      seq(choice('in', 'out'), '{', repeat($.animate_declaration), '}'),

    state_change: ($) =>
      seq(
        field('name', $.property_path),
        ':',
        field('value', $._expression),
        semi($),
      ),

    rows_declaration: ($) =>
      seq(alias($.identifier, 'rows'), field('name', $.identifier), '{', repeat($.row), '}'),

    row: ($) =>
      seq(
        'row',
        field('tag', $.string),
        '{',
        repeat(
          seq(
            field('name', $.identifier),
            ':',
            field('value', $._expression),
            optional(choice(',', ';')),
          ),
        ),
        '}',
        optional(','),
      ),

    // ---- statements ---------------------------------------------------------------

    block: ($) => seq('{', repeat($._statement), '}'),

    _statement: ($) =>
      choice(
        $.let_statement,
        $.if_statement,
        $.for_statement,
        $.c_for_statement,
        $.while_statement,
        $.switch_statement,
        $.return_statement,
        $.break_statement,
        $.continue_statement,
        $.assignment_statement,
        $.update_statement,
        $.block,
        $.native_block,
        $.expression_statement,
        ';',
      ),

    let_statement: ($) =>
      seq(
        choice('let', 'var', 'const'),
        commaSep1($.declarator),
        semi($),
      ),

    declarator: ($) =>
      seq(
        field('name', $.identifier),
        optional(seq(':', field('type', $.type))),
        optional(seq('=', field('value', $._expression))),
      ),

    if_statement: ($) =>
      prec.right(
        seq(
          'if',
          field('condition', $._expression),
          field('consequence', $._statement),
          optional(seq(optional(';'), 'else', field('alternative', $._statement))),
        ),
      ),

    for_statement: ($) =>
      seq(
        'for',
        field('variable', $.identifier),
        'in',
        field('start', $._expression),
        optional(seq('..', field('end', $._expression))),
        $.block,
      ),

    c_for_statement: ($) =>
      seq(
        'for',
        '(',
        optional(choice($.let_statement, $.assignment_statement, $.update_statement, $._expression)),
        ';',
        optional($._expression),
        ';',
        optional(choice($.assignment_statement, $.update_statement, $._expression)),
        ')',
        $._statement,
      ),

    while_statement: ($) =>
      seq('while', field('condition', $._expression), $._statement),

    switch_statement: ($) =>
      seq(
        'switch',
        '(',
        field('value', $._expression),
        ')',
        '{',
        repeat(choice($.switch_case, $.switch_default)),
        '}',
      ),

    switch_case: ($) =>
      seq('case', field('value', $._expression), ':', repeat($._statement)),

    switch_default: ($) => seq('default', ':', repeat($._statement)),

    return_statement: ($) =>
      prec.right(
        seq('return', optional(seq($._same_line, field('value', $._expression))), semi($)),
      ),

    break_statement: (_) => seq('break', optional(';')),
    continue_statement: (_) => seq('continue', optional(';')),

    assignment_statement: ($) =>
      seq(
        field('target', $._expression),
        field('operator', choice('=', '+=', '-=', '*=', '/=', '|=', '&=', '^=', '<<=', '>>=', '>>>=')),
        field('value', $._expression),
        semi($),
      ),

    update_statement: ($) =>
      choice(
        seq(field('target', $._expression), choice('++', '--'), semi($)),
        seq(choice('++', '--'), field('target', $._expression), semi($)),
      ),

    expression_statement: ($) => seq($._expression, semi($)),

    // ---- expressions --------------------------------------------------------------

    _expression: ($) =>
      choice(
        $.ternary_expression,
        $.binary_expression,
        $.unary_expression,
        $.as_expression,
        $._primary,
      ),

    ternary_expression: ($) =>
      prec.right(
        PREC.ternary,
        seq(
          field('condition', $._expression),
          '?',
          field('consequence', $._expression),
          ':',
          field('alternative', $._expression),
        ),
      ),

    binary_expression: ($) => {
      const table = [
        ['||', PREC.or],
        ['&&', PREC.and],
        ['|', PREC.bit_or],
        ['^', PREC.bit_xor],
        ['&', PREC.bit_and],
        ['==', PREC.equality],
        ['!=', PREC.equality],
        ['===', PREC.equality],
        ['!==', PREC.equality],
        ['<', PREC.relational],
        ['>', PREC.relational],
        ['<=', PREC.relational],
        ['>=', PREC.relational],
        ['<<', PREC.shift],
        ['>>', PREC.shift],
        ['>>>', PREC.shift],
        ['+', PREC.additive],
        ['-', PREC.additive],
        ['*', PREC.multiplicative],
        ['/', PREC.multiplicative],
        ['%', PREC.multiplicative],
      ];
      return choice(
        ...table.map(([op, p]) =>
          prec.left(
            p,
            seq(
              field('left', $._expression),
              field('operator', op),
              field('right', $._expression),
            ),
          ),
        ),
      );
    },

    as_expression: ($) =>
      prec.left(PREC.as, seq($._expression, 'as', field('type', $.type))),

    unary_expression: ($) =>
      prec.right(
        PREC.unary,
        seq(field('operator', choice('!', '-', '~', 'typeof')), field('argument', $._expression)),
      ),

    _primary: ($) =>
      choice(
        $.identifier,
        $.number,
        $.string,
        $.template_string,
        $.regex,
        $.boolean,
        $.null,
        $.parenthesized_expression,
        $.array,
        $.struct_literal,
        $.member_expression,
        $.subscript_expression,
        $.call_expression,
        $.arrow_function,
        $.function_expression,
      ),

    boolean: (_) => choice('true', 'false'),
    null: (_) => 'null',

    parenthesized_expression: ($) => seq('(', $._expression, ')'),

    member_expression: ($) =>
      prec(
        PREC.postfix,
        seq(field('object', $._primary), '.', field('property', $.identifier)),
      ),

    subscript_expression: ($) =>
      prec(
        PREC.postfix,
        seq(field('object', $._primary), '[', field('index', $._expression), ']'),
      ),

    call_expression: ($) =>
      prec(
        PREC.postfix,
        seq(field('function', $._primary), field('arguments', $.arguments)),
      ),

    arguments: ($) => seq('(', commaSep($._expression), ')'),

    array: ($) => seq('[', commaSep(choice($._expression, $.element)), optional(','), ']'),

    // `Point { x: 1, y: 2 }`, or `{ a: 1 }` with no name.
    struct_literal: ($) =>
      seq(
        optional(field('type', $.identifier)),
        '{',
        repeat(seq($.struct_field, optional(choice(',', ';')))),
        '}',
      ),

    struct_field: ($) =>
      seq(
        field('name', choice($.identifier, $.string, 'id')),
        ':',
        field('value', $._expression),
      ),

    arrow_function: ($) =>
      prec.right(
        seq(
          choice(
            field('parameter', $.identifier),
            seq('(', commaSep(field('parameter', $.identifier)), ')'),
          ),
          '=>',
          choice($.block, $._expression),
        ),
      ),

    function_expression: ($) =>
      seq('function', field('parameters', $.parameters), $.block),

    // ---- literals -----------------------------------------------------------------

    identifier: (_) => /[A-Za-z_][A-Za-z0-9_]*/,

    number: (_) =>
      token(
        choice(
          /0[xX][0-9a-fA-F]+/,
          seq(
            choice(/[0-9]+(\.[0-9]+)?/, /\.[0-9]+/),
            optional(/[eE][+-]?[0-9]+/),
            optional(choice('px', 'dp', 'sp', 'ms', 's', '%')),
          ),
        ),
      ),

    // "text {expr} more", '...' the same, both with backslash escapes.
    string: ($) =>
      choice(
        seq(
          '"',
          repeat(choice($.string_content, $.escape_sequence, $.interpolation)),
          '"',
        ),
        seq(
          "'",
          repeat(choice($.single_string_content, $.escape_sequence, $.interpolation)),
          "'",
        ),
      ),

    string_content: (_) => token.immediate(prec(1, /[^"\\{\n]+/)),
    single_string_content: (_) => token.immediate(prec(1, /[^'\\{\n]+/)),

    escape_sequence: (_) => token.immediate(seq('\\', /[^\n]/)),

    interpolation: ($) => seq(token.immediate('{'), $._expression, '}'),

    // `${a}:${b}`
    template_string: ($) =>
      seq(
        '`',
        repeat(
          choice(
            $.template_content,
            $.escape_sequence,
            seq(token.immediate('${'), $._expression, '}'),
          ),
        ),
        '`',
      ),

    template_content: (_) => token.immediate(prec(1, /[^`\\$]+|\$/)),

    regex: (_) =>
      token(seq('/', /([^/\\\n\[]|\\.|\[([^\]\\\n]|\\.)*\])+/, '/', /[a-z]*/)),
  },
});
