/**
 * tree-sitter grammar for zustscript (crates/zustscript), for the playground's highlighting.
 *
 * It follows src/parse.rs: items (`type`, `enum`, `fn`, `impl`, `extern`, `import type`, `wasm { .. }`, `wasm fn`), blocks,
 * patterns, expressions with `|>`, arrow closures and JSX. The Rust of `wasm { .. }` / `wasm fn` bodies is read as
 * tokens in balanced brackets (enough to color it).
 */

const PREC = { closure: 0, pipe: 1, or: 2, and: 3, cmp: 4, add: 5, mul: 6, cast: 7, unary: 8, postfix: 9 };

const sep = (rule, s) => optional(seq(rule, repeat(seq(s, rule)), optional(s)));
const commaSep = (rule) => sep(rule, ',');

export default grammar({
  name: 'zustscript',

  word: ($) => $.identifier,

  extras: ($) => [/\s/, $.line_comment, $.block_comment],

  conflicts: ($) => [
    [$._expression, $.closure_expression],
    [$.constructor, $.record_expression],
    [$.path_expression, $.record_expression],
    [$.closure_parameter, $._expression],
    // (`A if () => ..`: the guard `()` and an arm, or a closure)
    [$.unit, $.closure_parameters],
    [$._expression, $.single_field_record],
    [$.tuple_type],
    // (`(`: a pattern in a closure's parameter, or an expression)
    [$.path_expression, $.variant_identifier],
    [$.record_expression, $.field_identifier],
    [$.record_pattern, $.record_expression],
    [$._parameter_pattern, $._pattern_one],
    [$._pattern_one, $._expression],
    [$.constructor, $.variant_identifier],
    [$._pattern_one, $._expression, $.closure_parameter],
    [$.tuple_pattern, $.unit],
    [$.anonymous_record_expression, $.field_identifier],
    [$._expression, $.field_identifier],
    [$.block, $.record_pattern],
  ],

  rules: {
    source_file: ($) => repeat($._item),

    _item: ($) =>
      choice(
        $.type_item,
        $.enum_item,
        $.function_item,
        $.extern_item,
        $.extern_type_item,
        $.import_item,
        $.wasm_block,
        $.wasm_function_item,
        $.impl_item,
      ),

    impl_item: ($) =>
      seq('impl', optional($.type_parameters), field('type', $._type), '{', repeat($.function_item), '}'),

    attribute: ($) => seq('@', field('name', alias(choice('js', 'native', 'wasm', 'simd'), $.attribute_name)), optional(seq('(', $.identifier, ')'))),
    visibility: (_) => choice('export', 'pub'),

    type_item: ($) =>
      seq(optional($.visibility), 'type', field('name', $.type_identifier), optional($.type_parameters), '=', field('type', $._type), optional(';')),

    record_type: ($) => seq('{', commaSep($.field_declaration), '}'),
    // (`note?: T`: an optional field)
    field_declaration: ($) => seq(field('name', $.field_identifier), optional('?'), ':', field('type', $._type)),

    // `@tag(kind)`: the property that holds the variant in JS
    tag_attribute: ($) => seq('@', field('name', alias('tag', $.attribute_name)), '(', $.identifier, ')'),
    enum_item: ($) =>
      seq(optional($.tag_attribute), optional($.visibility), 'enum', field('name', $.type_identifier), optional($.type_parameters), '{', commaSep($.variant), '}'),
    variant: ($) =>
      seq(field('name', $._any_variant), optional(choice(seq('(', commaSep($._type), ')'), $.record_type)), optional(seq('->', field('result', $._type))), optional(seq('=', field('tag', $.string)))),

    function_item: ($) =>
      seq(
        optional($.attribute),
        optional($.visibility),
        optional('async'),
        'fn',
        field('name', $.function_identifier),
        optional($.type_parameters),
        $.parameters,
        optional(seq('->', field('result', $._type))),
        field('body', $.block),
      ),
    type_parameters: ($) => seq('<', commaSep(seq($.type_identifier, optional(seq(':', $.type_identifier)))), '>'),
    parameters: ($) => seq('(', commaSep(choice($.self_parameter, $.parameter)), ')'),
    self_parameter: (_) => 'self',
    parameter: ($) => seq(choice(field('name', $.identifier), field('pattern', $._parameter_pattern)), ':', field('type', $._type)),
    // `{ x, y }`, `Point { x, y }`, `(a, b)` in a parameter's place
    _parameter_pattern: ($) => choice($.record_pattern, $.tuple_pattern),

    extern_item: ($) =>
      seq(
        'extern',
        optional(field('module', $.string)),
        'fn',
        field('name', $.function_identifier),
        optional($.type_parameters),
        $.parameters,
        optional(seq('->', field('result', $._type))),
        optional(seq('=', field('js', $.string))),
        ';',
      ),

    // `extern type Url = "URL" { host: String, fn get(k: String) -> Option<String> = "get"; }`
    extern_type_item: ($) =>
      seq(
        'extern',
        optional(field('module', $.string)),
        'type',
        field('name', $.type_identifier),
        optional($.type_parameters),
        optional(seq('=', field('ts', $.string))),
        choice(';', seq('{', repeat(choice($.extern_property, $.extern_method)), '}')),
      ),
    extern_property: ($) =>
      seq(field('name', alias($.identifier, $.field_identifier)), ':', field('type', $._type), optional(seq('=', field('js', $.string))), optional(choice(',', ';'))),
    extern_method: ($) =>
      seq(
        'fn',
        field('name', $.function_identifier),
        $.parameters,
        optional(seq('->', field('result', $._type))),
        optional(seq('=', field('js', $.string))),
        optional(choice(';', ',')),
      ),

    import_item: ($) =>
      seq('import', optional('type'), '{', commaSep(alias($.identifier, $.import_name)), '}', 'from', field('path', $.string), ';'),

    // ---- the wasm layer and native code: Rust, as tokens
    wasm_block: ($) => seq(choice('wasm', 'native'), alias($.rust_braces, $.rust_block)),
    wasm_function_item: ($) =>
      seq(
        optional($.visibility),
        choice('wasm', 'native'),
        'fn',
        field('name', $.function_identifier),
        alias($.rust_parens, $.rust_parameters),
        optional(seq('->', alias(repeat1($._rust_type_token), $.rust_type))),
        field('body', alias($.rust_braces, $.rust_block)),
      ),
    rust_braces: ($) => seq('{', repeat($._rust_token), '}'),
    rust_parens: ($) => seq('(', repeat($._rust_token), ')'),
    rust_brackets: ($) => seq('[', repeat($._rust_token), ']'),
    _rust_type_token: ($) =>
      choice($.primitive_type, alias($.identifier, $.type_identifier), $.rust_keyword, alias($.rust_parens, $.rust_group), alias($.rust_brackets, $.rust_group), $.rust_punct, '<', '>'),
    _rust_token: ($) =>
      choice(
        $.rust_braces,
        $.rust_parens,
        $.rust_brackets,
        $.rust_keyword,
        $.primitive_type,
        $.boolean,
        $.number,
        $.string,
        $.char,
        $.rust_macro,
        $.identifier,
        $.rust_punct,
        '<',
        '>',
        ';',
        ',',
        ':',
        '=',
        '->',
        '=>',
        '.',
      ),
    rust_macro: ($) => seq(field('name', $.identifier), '!'),
    rust_keyword: (_) =>
      choice('let', 'mut', 'fn', 'for', 'in', 'if', 'else', 'return', 'as', 'while', 'loop', 'match', 'struct', 'impl', 'pub', 'use', 'const', 'static', 'dyn', 'self', 'Self', 'break', 'continue', 'where', 'trait', 'enum', 'type', 'unsafe', 'ref', 'move', 'mod', 'crate', 'super'),
    rust_punct: (_) => token(choice('::', '..', '..=', '&&', '||', '==', '!=', '<=', '>=', '+=', '-=', '*=', '/=', '%=', '&', '|', '+', '-', '*', '/', '%', '!', '?', '^', '#', '@', "'")),
    char: (_) => token(seq("'", choice(/[^'\\]/, /\\./, /\\u\{[0-9a-fA-F]+\}/), "'")),

    // ---- types
    _type: ($) => choice($.primitive_type, $.type_identifier, $.generic_type, $.function_type, $.parenthesized_type, $.tuple_type, $.unit_type, $.record_type),
    primitive_type: (_) => choice('i8', 'i16', 'i32', 'i64', 'u8', 'u16', 'u32', 'u64', 'usize', 'isize', 'f32', 'f64', 'bool', 'String', 'str'),
    generic_type: ($) => seq(field('name', $.type_identifier), '<', commaSep($._type), '>'),
    // `(id: i32) => ()`, `(i32) => ()`
    function_type: ($) => prec.right(seq('(', choice(commaSep($._type), commaSep($.named_parameter)), ')', '=>', field('result', $._type))),
    named_parameter: ($) => seq(field('name', $.identifier), ':', field('type', $._type)),
    parenthesized_type: ($) => seq('(', $._type, ')'),
    tuple_type: ($) => seq('(', $._type, ',', commaSep($._type), ')'),
    unit_type: (_) => seq('(', ')'),

    // ---- statements
    block: ($) => seq('{', repeat($._statement), optional(field('tail', $._expression)), '}'),
    _statement: ($) => choice($.let_statement, $.assignment_statement, $.expression_statement, $.empty_statement),
    empty_statement: (_) => ';',
    let_statement: ($) =>
      seq('let', optional($.mutable), field('pattern', $.pattern), optional(seq(':', field('type', $._type))), '=', field('value', $._expression), ';'),
    mutable: (_) => 'mut',
    assignment_statement: ($) =>
      seq(field('left', $._expression), field('operator', choice('=', '+=', '-=', '*=', '/=', '%=')), field('right', $._expression), ';'),
    expression_statement: ($) => choice(seq($._expression, ';'), prec(1, $._block_like)),
    _block_like: ($) => choice($.if_expression, $.match_expression, $.while_expression, $.loop_expression, $.for_expression, $.block, $.handle_expression),

    // ---- patterns
    pattern: ($) => choice($._pattern_one, $.or_pattern),
    or_pattern: ($) => prec.left(seq($._pattern_one, repeat1(seq('|', $._pattern_one)))),
    _pattern_one: ($) =>
      choice(
        $.record_pattern,
        $.wildcard,
        $.identifier,
        $.boolean,
        $.number,
        $.string,
        seq('-', $.number),
        $.tuple_pattern,
        $.variant_pattern,
      ),
    wildcard: (_) => '_',
    record_pattern: ($) =>
      seq(optional(seq(optional(seq(alias($._upper, $.type_identifier), '::')), field('type', alias($._upper, $.type_identifier)))), '{', commaSep(choice($.field_pattern, '..')), '}'),
    field_pattern: ($) => seq(field('name', $.field_identifier), optional(seq(':', $.pattern))),
    tuple_pattern: ($) => seq('(', commaSep($.pattern), ')'),
    variant_pattern: ($) =>
      prec.right(seq(optional(seq(alias($._upper, $.type_identifier), '::')), field('name', $.variant_identifier), optional(seq('(', commaSep($.pattern), ')')))),

    // ---- expressions
    _expression: ($) =>
      choice(
        $.identifier,
        $.constructor,
        $.path_expression,
        $.number,
        $.string,
        $.template_string,
        $.boolean,
        $.unit,
        $.parenthesized_expression,
        $.tuple_expression,
        $.array_expression,
        $.record_expression,
        $.anonymous_record_expression,
        $.call_expression,
        $.field_expression,
        $.index_expression,
        $.unary_expression,
        $.await_expression,
        $.try_expression,
        // (`async` is a name too, unless a closure follows: `async - async_`)
        alias('async', $.identifier),
        $.binary_expression,
        $.pipe_expression,
        $.cast_expression,
        $.closure_expression,
        $.jsx_element,
        $.jsx_self_closing_element,
        $.jsx_fragment,
        $.perform_expression,
        $.break_expression,
        $.continue_expression,
        $.return_expression,
        $._block_like,
      ),

    constructor: ($) => $._upper,
    path_expression: ($) => seq(field('type', alias($._upper, $.type_identifier)), '::', field('name', choice($.identifier, alias($._upper, $.variant_identifier)))),
    unit: (_) => seq('(', ')'),
    parenthesized_expression: ($) => seq('(', $._expression, ')'),
    tuple_expression: ($) => seq('(', $._expression, ',', commaSep($._expression), ')'),
    array_expression: ($) => seq('[', commaSep($._expression), ']'),
    record_expression: ($) =>
      seq(optional(seq(alias($._upper, $.type_identifier), '::')), field('name', alias($._upper, $.type_identifier)), '{', commaSep(choice($.field_initializer, $.base_initializer, alias($.identifier, $.shorthand_field))), '}'),
    field_initializer: ($) => seq(field('name', $.field_identifier), ':', field('value', $._expression)),
    base_initializer: ($) => seq('...', $._expression),
    // `{ x: 1 }`, `{ x, y }`, `{ ...r }` (`{ x }` is a block)
    anonymous_record_expression: ($) =>
      seq(
        '{',
        choice(
          seq(choice($.base_initializer, $.field_initializer), optional(seq(',', commaSep($._record_part)))),
          seq(alias($.identifier, $.shorthand_field), ',', commaSep($._record_part)),
        ),
        '}',
      ),
    _record_part: ($) => choice($.field_initializer, alias($.identifier, $.shorthand_field)),

    arguments: ($) => seq('(', commaSep($._expression), ')'),
    call_expression: ($) => prec(PREC.postfix, seq(field('function', $._expression), $.arguments)),
    field_expression: ($) =>
      prec(PREC.postfix, seq(field('value', $._expression), '.', field('field', choice(alias($.identifier, $.field_identifier), $.number)))),
    index_expression: ($) => prec(PREC.postfix, seq($._expression, '[', $._expression, ']')),
    unary_expression: ($) => prec(PREC.unary, seq(field('operator', choice('-', '!', '*', '&')), $._expression)),
    await_expression: ($) => prec(PREC.unary, seq('await', $._expression)),
    // `e?`
    try_expression: ($) => prec(PREC.postfix, seq($._expression, '?')),
    cast_expression: ($) => prec.left(PREC.cast, seq($._expression, 'as', choice($.primitive_type, $.type_identifier, $.parenthesized_type))),
    binary_expression: ($) =>
      choice(
        ...[
          [PREC.or, '||'],
          [PREC.and, '&&'],
          [PREC.cmp, choice('==', '!=', '<', '<=', '>', '>=')],
          [PREC.add, choice('+', '-')],
          [PREC.mul, choice('*', '/', '%')],
        ].map(([p, op]) => prec.left(p, seq(field('left', $._expression), field('operator', op), field('right', $._expression)))),
      ),
    pipe_expression: ($) =>
      prec.left(
        PREC.pipe,
        seq(
          field('left', $._expression),
          '|>',
          field('right', choice(seq('.', field('method', alias($.identifier, $.method_identifier)), $.arguments), $._expression)),
        ),
      ),
    closure_expression: ($) => prec.right(PREC.closure, seq(optional('async'), $.closure_parameters, '=>', field('body', $._expression))),
    closure_parameters: ($) => seq('(', commaSep($.closure_parameter), ')'),
    closure_parameter: ($) => seq(choice($.identifier, $._parameter_pattern), optional(seq(':', $._type))),

    if_expression: ($) =>
      prec.right(
        seq(
          'if',
          field('condition', choice($._expression, $.let_condition)),
          field('consequence', $.block),
          optional(seq('else', field('alternative', choice($.block, $.if_expression)))),
        ),
      ),
    // `if let Some(x) = e { .. }`
    let_condition: ($) => seq('let', field('pattern', $.pattern), '=', field('value', $._expression)),
    while_expression: ($) => seq('while', field('condition', $._expression), field('body', $.block)),
    loop_expression: ($) => seq('loop', field('body', $.block)),
    for_expression: ($) => seq('for', field('binding', $.identifier), 'in', field('iterable', $._expression), field('body', $.block)),
    match_expression: ($) => seq('match', field('value', $._expression), '{', commaSep($.match_arm), '}'),
    match_arm: ($) => seq(field('pattern', $.pattern), optional(seq('if', field('guard', $._expression))), '=>', field('body', $._expression)),
    handle_expression: ($) => seq('handle', field('body', $._expression), '{', commaSep($.handler_arm), '}'),
    handler_arm: ($) =>
      seq(field('operation', $._any_variant), optional(seq('(', commaSep($.pattern), ')')), ',', field('continuation', $.identifier), '=>', field('body', $._expression)),
    perform_expression: ($) =>
      prec.right(seq('perform', optional(seq(alias($._upper, $.type_identifier), '::')), field('operation', $._any_variant), optional($.arguments))),
    break_expression: (_) => 'break',
    continue_expression: (_) => 'continue',
    return_expression: ($) => prec.right(seq('return', optional($._expression))),

    // ---- JSX
    jsx_element: ($) => seq($.jsx_opening_element, repeat($._jsx_child), $.jsx_closing_element),
    jsx_fragment: ($) => seq('<', '>', repeat($._jsx_child), '<', '/', '>'),
    jsx_opening_element: ($) => seq('<', field('name', $.jsx_tag), repeat($.jsx_attribute), '>'),
    jsx_closing_element: ($) => seq('<', '/', field('name', $.jsx_tag), '>'),
    jsx_self_closing_element: ($) => seq('<', field('name', $.jsx_tag), repeat($.jsx_attribute), '/', '>'),
    jsx_tag: ($) => seq($.identifier, repeat(seq('.', $.identifier))),
    jsx_attribute: ($) =>
      seq(field('name', alias($.identifier, $.jsx_attribute_name)), optional(seq('=', field('value', choice($.string, $.jsx_expression, alias($.jsx_record, $.jsx_expression)))))),
    // (`style={{ color }}`: a record in an attribute)
    jsx_record: ($) => seq('{', alias($.single_field_record, $.anonymous_record_expression), '}'),
    single_field_record: ($) => prec.dynamic(1, seq('{', alias($.identifier, $.shorthand_field), '}')),
    jsx_expression: ($) => seq('{', optional($._expression), '}'),
    _jsx_child: ($) => choice($.jsx_text, $.jsx_expression, $.jsx_element, $.jsx_self_closing_element),
    jsx_text: (_) => token(prec(-1, /[^{}<>]+/)),

    // ---- names and literals
    identifier: (_) => /[\p{L}_][\p{L}\p{N}_]*/u,
    _upper: (_) => token(prec(1, /\p{Lu}[\p{L}\p{N}_]*/u)),
    type_identifier: ($) => alias($.identifier, $.type_identifier),
    field_identifier: ($) => alias($.identifier, $.field_identifier),
    function_identifier: ($) => alias($.identifier, $.function_identifier),
    variant_identifier: ($) => alias($._upper, $.variant_identifier),
    // (an operation of an effect may be lowercase: `perform toString`)
    _any_variant: ($) => choice($.variant_identifier, alias($.identifier, $.variant_identifier)),

    boolean: (_) => choice('true', 'false'),
    number: (_) => token(seq(/[0-9][0-9_]*/, optional(seq('.', /[0-9][0-9_]*/)), optional(seq(/[eE][+-]?/, /[0-9]+/)), optional(/(i8|i16|i32|i64|u8|u16|u32|u64|usize|isize|f32|f64)/))),
    string: (_) => token(seq('"', repeat(choice(/[^"\\]/, /\\./)), '"')),
    // `hi ${name}`: text, escapes and `${..}` holes
    template_string: ($) =>
      seq('`', repeat(choice(alias($._template_chars, $.string_fragment), $.escape_sequence, $.template_substitution)), '`'),
    _template_chars: (_) => token.immediate(/([^`\\$]|\$[^{`\\$])+|\$/),
    escape_sequence: (_) => token.immediate(/\\./),
    template_substitution: ($) => seq(token.immediate('${'), $._expression, '}'),

    line_comment: (_) => token(seq('//', /[^\n]*/)),
    block_comment: (_) => token(seq('/*', /[^*]*\*+([^/*][^*]*\*+)*/, '/')),
  },
});
