//! `unused_parens` and `unused_braces`: delimiters around an expression that rustc finds unnecessary, in the places its lint
//! looks at (an `if` / `while` condition, a `match` scrutinee or arm, a `let` scrutinee or value, a `for` iterator, a
//! `return` / `break` value, an assigned value, an index, an argument, a closure's body, a block's value, a const's
//! value), and not where removing them would read differently (a struct literal in a condition, `({ 0 } + 1)`).
//!
//! During this lint's parse, the parser records the written opening delimiters. Report a delimiter only when its
//! position still matches the original source after preprocessing.

use crate::lexer::{ItemKind, SrcItem};
use crate::parse::{Block, Expr, ParsedParens, Stmt};

/// The places rustc's lint looks at
#[derive(Clone, Copy, PartialEq)]
enum At {
    If,
    While,
    Match,
    Arm,
    /// (the scrutinee of `if let` / `while let`)
    Let,
    For,
    Return,
    Break,
    /// (a `let`'s value, an assignment's, a const's)
    Assigned,
    /// (the value of a `let .. else`)
    LetElse,
    Index,
    FnArg,
    MethodArg,
    Closure,
    BlockValue,
}

impl At {
    fn what(self) -> &'static str {
        match self {
            At::If => "`if` condition",
            At::While => "`while` condition",
            At::Match => "`match` scrutinee expression",
            At::Arm => "match arm expression",
            At::Let => "`let` scrutinee expression",
            At::For => "`for` iterator expression",
            At::Return => "`return` value",
            At::Break => "`break` value",
            At::Assigned | At::LetElse => "assigned value",
            At::Index => "index expression",
            At::FnArg => "function argument",
            At::MethodArg => "method argument",
            At::Closure => "closure body",
            At::BlockValue => "block return value",
        }
    }
}

#[derive(Default)]
struct Found {
    braces: bool,
    positions: ParsedParens,
    expressions: Vec<(usize, At)>,
}

/// Whether a struct literal is in e outside other brackets (rustc's contains_exterior_struct_lit; also through `&`,
/// a range and a call's callee, where it does not look)
fn struct_lit(e: &Expr) -> bool {
    match e {
        Expr::Struct(..) => true,
        Expr::Binary(_, l, r, _) | Expr::AssignOp(_, l, r, _) | Expr::Assign(l, r, _) => struct_lit(l) || struct_lit(r),
        Expr::Range(l, r, _) => l.as_deref().is_some_and(struct_lit) || r.as_deref().is_some_and(struct_lit),
        Expr::Unary(_, x, _) | Expr::Cast(x, _) | Expr::Field(x, ..) | Expr::Index(x, ..) | Expr::Try(x) | Expr::Ref(_, x) | Expr::RawRef(_, x) | Expr::MethodCall(x, ..) | Expr::Call(x, _) | Expr::Let(_, x) => struct_lit(x),
        _ => false,
    }
}

/// Whether e ends with a `}` (rustc's expr_trailing_brace, and a macro's call, whose brackets are not known)
fn ends_with_brace(e: &Expr) -> bool {
    match e {
        Expr::Struct(..) | Expr::Block(..) | Expr::Const(..) | Expr::If(..) | Expr::Match(..) | Expr::Loop(..) | Expr::While(..) | Expr::For(..) | Expr::Macro(..) => true,
        Expr::Binary(_, _, r, _) | Expr::Unary(_, r, _) | Expr::Ref(_, r) | Expr::RawRef(_, r) | Expr::Assign(_, r, _) | Expr::AssignOp(_, _, r, _) | Expr::Closure(_, _, _, r, _) | Expr::Range(_, Some(r), _) | Expr::Return(Some(r), _) | Expr::Break(_, Some(r), _) => ends_with_brace(r),
        _ => false,
    }
}

/// Whether rustc keeps the parentheses around e at a place (is_expr_delims_necessary): removing them would change
/// how it reads, or they are kept on purpose (`&raw`). Where it is not sure, kept
fn kept(e: &Expr, at: At) -> bool {
    match e {
        Expr::RawRef(..) => return true,
        Expr::Range(..) if at == At::Let => return true,
        Expr::Binary(op, ..) if matches!(op.as_str(), "&&" | "||") && matches!(at, At::Let | At::LetElse) => return true,
        Expr::Assign(..) if matches!(at, At::Return | At::Break) => return true,
        _ => {}
    }
    if at == At::LetElse && ends_with_brace(e) {
        return true;
    }
    // (`({ 0 } + 1)`: what the operation, the call or the cast starts with would end the statement there; a macro's
    // call may be one)
    let mut x = e;
    loop {
        x = match x {
            Expr::Binary(_, l, ..) | Expr::Call(l, _) | Expr::Cast(l, _) | Expr::Index(l, ..) => l,
            _ => break,
        };
        if matches!(x, Expr::If(..) | Expr::Match(..) | Expr::Block(..) | Expr::Loop(..) | Expr::While(..) | Expr::For(..) | Expr::Const(..) | Expr::Macro(..)) {
            return true;
        }
    }
    if !matches!(at, At::If | At::While | At::Match | At::Let | At::For) {
        return false;
    }
    // (a block follows: a struct literal outside other brackets would take it, and so would what the expression ends
    // with: `if (x == return) {}`, `if (break x) {}`, `for _ in (0..{ 2 }) {}`)
    if struct_lit(e) {
        return true;
    }
    let mut x = e;
    loop {
        x = match x {
            Expr::Unary(_, y, _) | Expr::Binary(_, _, y, _) | Expr::AssignOp(_, _, y, _) | Expr::Assign(_, y, _) | Expr::Ref(_, y) | Expr::RawRef(_, y) => y,
            Expr::Return(..) | Expr::Closure(..) | Expr::Macro(..) => return true,
            Expr::Break(_, v, _) => return v.as_deref().is_some_and(|v| matches!(v, Expr::Block(..) | Expr::Const(..) | Expr::Path(..) | Expr::Struct(..))),
            Expr::Range(_, Some(r), _) => return matches!(**r, Expr::Block(..) | Expr::Const(..)),
            _ => return false,
        };
    }
}

/// The delimiters directly at a place, unless rustc keeps them
fn check(v: &Expr, at: At, out: &mut Found) {
    if out.braces {
        // Blocks used as scrutinees, arm bodies,
        // or closure bodies are intentional even if they contain one expression.
        if matches!(at, At::If | At::While | At::For | At::Assigned | At::Return | At::Break | At::Index | At::FnArg | At::MethodArg | At::BlockValue)
            && let Expr::Block(None, false, b) = v
            && let [Stmt::Expr(inner, false)] = b.stmts.as_slice()
            && let Some(&open) = out.positions.blocks.get(&(b.stmts.as_ptr() as usize))
            && !kept(inner, at)
        {
            out.expressions.push((open, at));
        }
        return;
    }
    let Expr::Paren(inner) = v else { return };
    if kept(inner, at) {
        return;
    }
    if let Some(&open) = out.positions.expressions.get(&(&**inner as *const Expr as usize)) {
        out.expressions.push((open, at));
    }
}

/// A condition: the scrutinee of a `let` in it, or itself
fn cond(c: &Expr, at: At, out: &mut Found) {
    match c {
        Expr::Let(_, x) => check(x, At::Let, out),
        _ => check(c, at, out),
    }
}

/// rustc's check of a statement: a `let`'s value, a block's value
fn stmt_own(s: &Stmt, out: &mut Found) {
    match s {
        Stmt::Let(_, _, Some(e), els, _) if !out.braces => check(e, if els.is_some() { At::LetElse } else { At::Assigned }, out),
        Stmt::Expr(e, false) => check(e, At::BlockValue, out),
        _ => {}
    }
}

/// rustc's check of an expression (UnusedParens::check_expr): an `if let` looks at its block's statements and its
/// `else` there too, a `match` at its arms before its scrutinee
fn own(e: &Expr, out: &mut Found) {
    match e {
        Expr::If(c, t, els) if matches!(**c, Expr::Let(..)) => {
            cond(c, At::If, out);
            for s in &t.stmts {
                stmt_own(s, out);
            }
            if let Some(e) = els {
                delims(e, out);
            }
            return;
        }
        Expr::Match(_, arms) => {
            for a in arms {
                check(&a.body, At::Arm, out);
            }
        }
        _ => {}
    }
    delims(e, out);
}

/// UnusedDelimLint::check_expr: the places an expression has
fn delims(e: &Expr, out: &mut Found) {
    match e {
        Expr::If(c, ..) => cond(c, At::If, out),
        Expr::While(_, c, _) => cond(c, At::While, out),
        Expr::For(_, _, x, _) => check(x, At::For, out),
        Expr::Match(x, _) => check(x, At::Match, out),
        Expr::Return(Some(v), _) => check(v, At::Return, out),
        // (`break 'a ({ .. })`: without them the block would be the loop's label's)
        Expr::Break(l, Some(v), _) if !(l.is_some() && matches!(&**v, Expr::Paren(i) if matches!(**i, Expr::Block(..)))) => check(v, At::Break, out),
        Expr::Index(_, i, _) => check(i, At::Index, out),
        Expr::Assign(_, r, _) | Expr::AssignOp(_, _, r, _) => check(r, At::Assigned, out),
        Expr::Call(_, args) => args.iter().for_each(|a| check(a, At::FnArg, out)),
        Expr::MethodCall(_, _, _, args, _) => args.iter().for_each(|a| check(a, At::MethodArg, out)),
        Expr::Closure(_, _, None, body, _) => check(body, At::Closure, out),
        _ => {}
    }
}

fn block(b: &Block, out: &mut Found) {
    for s in &b.stmts {
        stmt_own(s, out);
        match s {
            Stmt::Let(_, _, init, els, _) => {
                if let Some(e) = init {
                    expr(e, out);
                }
                if let Some(b) = els {
                    block(b, out);
                }
            }
            Stmt::Expr(e, _) => expr(e, out),
            Stmt::Item(item) => {
                if let crate::parse::ItemKind::Fn(_, Some(b)) = &item.kind { block(b, out); }
            }
        }
    }
}

/// An expression's checks, then its parts' in the order rustc's visitor walks them
fn expr(e: &Expr, out: &mut Found) {
    own(e, out);
    match e {
        Expr::Unary(_, x, _) | Expr::Try(x) | Expr::Paren(x) | Expr::Ref(_, x) | Expr::RawRef(_, x) | Expr::Cast(x, _) | Expr::Field(x, ..) | Expr::Let(_, x) | Expr::Closure(_, _, _, x, _) => expr(x, out),
        Expr::Binary(_, l, r, _) | Expr::Assign(l, r, _) | Expr::AssignOp(_, l, r, _) | Expr::Index(l, r, _) | Expr::Repeat(l, r) => {
            expr(l, out);
            expr(r, out);
        }
        Expr::Call(x, args) | Expr::MethodCall(x, _, _, args, _) => {
            expr(x, out);
            args.iter().for_each(|a| expr(a, out));
        }
        Expr::Range(a, b, _) => a.iter().chain(b.iter()).for_each(|x| expr(x, out)),
        Expr::Block(_, _, b) | Expr::Const(b) | Expr::Loop(_, b) => block(b, out),
        Expr::If(c, t, els) => {
            expr(c, out);
            block(t, out);
            if let Some(e) = els {
                expr(e, out);
            }
        }
        Expr::Match(x, arms) => {
            expr(x, out);
            for a in arms {
                if let Some(g) = &a.guard {
                    expr(g, out);
                }
                expr(&a.body, out);
            }
        }
        Expr::While(_, c, b) | Expr::For(_, _, c, b) => {
            expr(c, out);
            block(b, out);
        }
        Expr::Break(_, Some(v), _) | Expr::Return(Some(v), _) => expr(v, out),
        Expr::Tuple(xs) | Expr::Array(xs) => xs.iter().for_each(|x| expr(x, out)),
        Expr::Struct(_, fs, base) => {
            fs.iter().for_each(|f| expr(&f.1, out));
            if let Some(b) = base {
                expr(b, out);
            }
        }
        _ => {}
    }
}

/// The lint's levels at a place: its own (0 allow / expect, 1 warn, 2 deny, 3 forbid) and whether `warnings` is denied,
/// which makes it an error while it is at warn; rustc keeps the two apart (`#[allow(warnings)]` leaves a deny of it,
/// `#[warn(unused_parens)]` is an error under `#![deny(warnings)]`)
pub(super) type Levels = (u8, bool);

/// Whether the lint is an error at those levels
pub(super) fn denied((lv, warnings): Levels) -> bool {
    lv >= 2 || (lv == 1 && warnings)
}

/// The levels after an attribute (super::lint_attr's level and names): a forbid of the lint stays
pub(super) fn apply(at: &mut Levels, level: u8, names: u8) {
    if names & 1 != 0 && at.0 != 3 {
        at.0 = match level {
            2 => 3,
            1 => 2,
            _ if names & 4 != 0 => 1,
            _ => 0,
        };
    }
    if names & 2 != 0 {
        at.1 = level > 0;
    }
}

/// A lint attribute's source position and the interval it governs, in original source bytes.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct ScopedLevel {
    attr: usize,
    start: usize,
    end: usize,
    level: u8,
    names: u8,
}

/// Apply outer scopes from the original text, in source order.
pub(super) fn apply_surrounding(at: &mut Levels, around: &[ScopedLevel], pos: usize) {
    for level in around.iter().filter(|level| level.start <= pos && pos < level.end) {
        apply(at, level.level, level.names);
    }
}

/// Whether text, an item's, is `original` with the items in it moved out (the hoist), whose places are blank, but for the
/// names that the hoist changed
fn text_of_blanked(text: &str, original: &str) -> bool {
    let unhoisted;
    let text = if text.contains("__h") {
        unhoisted = crate::traits::unhoisted_msg(text.to_owned());
        unhoisted.as_str()
    } else {
        text
    };
    let mut written = original.bytes();
    text.bytes().filter(|c| !c.is_ascii_whitespace()).all(|c| written.any(|w| w == c))
        && text.bytes().filter(|&c| c == b'\n').count() == original.bytes().filter(|&c| c == b'\n').count()
}

/// The first unnecessary delimiters in the crate's own fns (on its first `own_lines` lines; all of them at 0) and its
/// consts' and statics' values, where the lint is denied: by the crate's levels, then those of the modules, impls and
/// traits around (levels_around: original byte ranges), then the attributes in the item's text. `line:col: unnecessary
/// ... around ..`, at the opening delimiter
pub(super) fn first_unused(src: &str, src0: &str, items: &[SrcItem], marks: &[(usize, usize)], fixes: &[(u32, u32, i32)], own_lines: usize, lint: &str, crate_levels: Levels, around: &[ScopedLevel],
    locations: &impl Fn() -> Option<crate::macro_spans::MacroSpans>) -> Option<String> {
    let column = |src: &str, at: usize| {
        at - memchr::memrchr(b'\n', &src.as_bytes()[..at]).map_or(0, |i| i + 1)
    };
    let braces = lint == "unused_braces";
    let spans = std::cell::OnceCell::new();
    // (the starts of the lines of the source as written, read once something is found: the crate's own (the items
    // looked at are on them), not its dependencies' megabytes after them)
    let mut lines0: Option<Vec<usize>> = None;
    let own0 = if own_lines == 0 { src0 } else { &src0[..crate::session::line_start_at(src0, own_lines + 1).unwrap_or(src0.len())] };
    let scope_marked = !around.is_empty();
    let mut moved_lines: Vec<_> = marks.iter().map(|&(_, line)| line).collect();
    moved_lines.sort_unstable();
    for it in items.iter().filter(|it| own_lines == 0 || it.line <= own_lines) {
        let text = src.get(it.start..it.end).unwrap_or("");
        // Hoisting blanks nested items in their enclosing function. Reparse the original
        // function when its unchanged boundaries identify the same source range.
        let mut start = it.start;
        let mut end = it.end;
        let mut source = src;
        if !moved_lines.is_empty() && text.contains("fn ") {
            let last = it.line + text.bytes().filter(|&c| c == b'\n').count();
            if moved_lines.get(moved_lines.partition_point(|&line| line < it.line)).is_some_and(|&line| line <= last)
                || text.contains("__h")
            {
                let lines = lines0.get_or_insert_with(|| crate::session::line_starts(own0));
                // (where the line has names that are longer here than they are written)
                let written = |line: usize, at: usize| {
                    let &from = lines.get(line - 1)?;
                    let column = src[..at].bytes().rev().take_while(|&c| c != b'\n').filter(|&c| c & 0xC0 != 0x80).count();
                    let column = crate::srcmap::written_col(fixes, line as u32, column as u32) as usize;
                    src0[from..].char_indices().map(|(i, _)| from + i).chain([src0.len()]).nth(column)
                };
                if let Some(range) = written(it.line, start).zip(written(last, end))
                    && let Some(original) = src0.get(range.0..range.1)
                    && original != text && !original.contains("#[cfg") && text_of_blanked(text, original)
                {
                    start = range.0;
                    end = range.1;
                    source = src0;
                }
            }
        }
        let src = source;
        let text = &src[start..end];
        let body = text[super::leading_attrs(text).len()..].trim_start();
        // (past the visibility: `pub`, `pub(crate)`)
        let body = match body.strip_prefix("pub").map(str::trim_start) {
            Some(r) if r.starts_with('(') => r.find(')').map_or(r, |k| r[k + 1..].trim_start()),
            Some(r) => r,
            None => body,
        };
        // (a const's or a static's value is looked at at the top level, not in an impl or a trait)
        let value = it.kind == ItemKind::Normal && (body.starts_with("const ") || body.starts_with("static "));
        let exprs = value || text.contains("fn ");
        if text.contains("#[cfg") {
            continue;
        }
        let attrs = if text.contains("unused") || text.contains("warnings") { super::lint_attrs(text, lint) } else { vec![] };
        if !denied(crate_levels) && !scope_marked && attrs.is_empty() {
            continue;
        }
        // (parentheses around types, of any item)
        if !text.contains(if braces { '{' } else { '(' }) {
            continue;
        }
        let tokens = crate::lexer::tokenize(text.as_bytes());
        let mut types = if braces { vec![] } else { type_parens(text, &tokens) };
        let mut found = Found { braces, ..Found::default() };
        let mut function_body = false;
        if exprs || braces && text.contains('[') {
            if let Ok((f, mut positions)) = crate::parse::parse_file_with_parens(text) {
                if braces {
                    positions.patterns.clear();
                    types.extend(positions.array_lengths.drain(..).map(|o| (o, "const expression")));
                }
                found.positions = positions;
                match f.items.first().map(|i| &i.kind) {
                    Some(crate::parse::ItemKind::Fn(_, Some(b))) => {
                        function_body = true;
                        block(b, &mut found);
                    }
                    Some(crate::parse::ItemKind::Const(_, _, Some(e)) | crate::parse::ItemKind::Static(_, _, _, e)) if value => {
                        check(e, At::Assigned, &mut found);
                        expr(e, &mut found);
                    }
                    _ => {}
                }
            }
        }
        if found.expressions.is_empty() && found.positions.patterns.is_empty() && types.is_empty() {
            continue;
        }
        let starts: Vec<usize> = crate::session::line_starts(text);
        let l0 = lines0.get_or_insert_with(|| crate::session::line_starts(own0));
        let first_col = column(src, start);
        // A macro can put thousands of candidates on the same long line.
        // Reuse the item's line table instead of scanning the prefix and
        // suffix again at each diagnostic candidate.
        let row_of = |o: usize| starts.partition_point(|&offset| offset <= o) - 1;
        let line_start = |row: usize| if row == 0 { start - first_col } else { start + starts[row] };
        let original_at = |o: usize| {
            let row = row_of(o);
            let column = o - starts[row] + if row == 0 { first_col } else { 0 };
            l0.get(it.line - 1 + row).map(|&ls| ls + column)
        };
        // An item's outer attribute precedes an inner one in its body; a later statement attribute overrides both.
        let local: Vec<_> = attrs.iter().filter_map(|&(a, z, level, names)| {
            Some(ScopedLevel { attr: original_at(a)?, start: original_at(a)?, end: original_at(z)?, level, names })
        }).collect();
        // Inner attributes of an item apply to its signature too. Find this item's body delimiter in
        // the tokens, so a brace in a comment, const argument, or nested block cannot select another item.
        let body_open = if matches!(it.kind, ItemKind::ImplHeader | ItemKind::TraitHeader) {
            tokens.last().filter(|&&(_, a, b)| &text[a..b] == "{").map(|t| t.1)
        } else if function_body && around.iter().any(|l| l.attr > l.start) {
            let mut depth = 0;
            tokens.iter().rev().find_map(|&(_, a, b)| match &text[a..b] {
                "}" => { depth += 1; None }
                "{" => { depth -= 1; (depth == 0).then_some(a) }
                _ => None,
            })
        } else {
            None
        }.and_then(original_at);
        let mut levels: Vec<_> = around.iter().copied().map(|mut l| {
            if body_open == Some(l.start) {
                l.start = original_at(0).unwrap_or(l.start);
            }
            l
        }).chain(local).collect();
        levels.sort_by_key(|l| l.attr);
        let denied_at = |pos: usize| {
            let mut at = crate_levels;
            apply_surrounding(&mut at, &levels, pos);
            denied(at)
        };
        // (the first of the item's: an expression's or a type's, whichever comes first in its text)
        let mut first: Option<(usize, &'static str)> = None;
        let mut placed = |o: usize, what: &'static str, first: &mut Option<(usize, &'static str)>| {
            if first.is_some_and(|f| f.0 <= o) {
                return;
            }
            let abs = start + o;
            let row = row_of(o);
            let ls = line_start(row);
            let line = it.line + row;
            let Some(&ls0) = l0.get(line - 1) else { return };
            // Module flattening can blank a header or closing brace beside the item on this line.
            // Verify the item's own part of the line at its original byte column.
            let from = ls.max(start);
            let to = starts.get(row + 1).map_or(end, |&next| start + next - 1);
            let original = ls0 + (abs - ls);
            if src0.get(ls0 + (from - ls)..ls0 + (to - ls)) == Some(&src[from..to]) {
                if denied_at(original) {
                    *first = Some((o, what));
                }
            } else if !braces && what == At::FnArg.what()
                && let Some(map) = spans.get_or_init(locations)
                && let Some((l, c)) = map.proc_location(abs)
                && l as usize == line && !map.from_template(abs)
                && let Some((offset, '(')) = src0[ls0..].split('\n').next().and_then(|row| row.char_indices().nth(c as usize))
                && denied_at(ls0 + offset)
            {
                // A captured argument retains its own parentheses. The
                // expansion may have inserted spaces and call delimiters.
                *first = Some((o, what));
            }
        };
        for &(o, what) in &types {
            placed(o, what, &mut first);
        }
        for o in found.positions.patterns {
            placed(o, "pattern", &mut first);
        }
        for (o, at) in found.expressions {
            placed(o, at.what(), &mut first);
            if first.is_some_and(|f| f.0 == o) {
                break;
            }
        }
        if let Some((o, what)) = first {
            let abs = start + o;
            let row = row_of(o);
            let ls = line_start(row);
            let line = it.line + row;
            let col = src[ls..abs].chars().count() + 1;
            let delimiters = if braces { "braces" } else { "parentheses" };
            return Some(format!("{line}:{col}: unnecessary {delimiters} around {what}"));
        }
    }
    None
}

/// Past spaces and comments from b[i]
fn skip_space(b: &[u8], mut i: usize) -> usize {
    while i < b.len() {
        match super::literal_or_comment_end(b, i) {
            Some(e) if b[i] == b'/' => i = e,
            _ if b[i].is_ascii_whitespace() => i += 1,
            _ => break,
        }
    }
    i
}

/// Where a source's text starts: past a byte order mark and a `#!` line (not `#![`)
fn head_start(b: &[u8]) -> usize {
    let i = if b.starts_with(b"\xEF\xBB\xBF") { 3 } else { 0 };
    if b[i..].starts_with(b"#!") && super::attribute_open(b, i).is_none() {
        return i + b[i..].iter().position(|&c| c == b'\n').unwrap_or(b.len() - i);
    }
    i
}

/// The crate's levels of the lint: by its inner attributes, in its head (before its first item), in order
pub(super) fn crate_levels(src0: &str, lint: &str) -> Levels {
    crate_levels_in_group(src0, lint, "unused", (1, false))
}

/// The crate's levels of the lint n of a group (`at` its default levels), as crate_levels
pub(super) fn crate_levels_in_group(src0: &str, n: &str, group: &str, mut at: Levels) -> Levels {
    let b = src0.as_bytes();
    let mut i = skip_space(b, head_start(b));
    while let Some((open, true)) = super::attribute_open(b, i) {
        let Some(close) = super::attr_close(b, open) else { break };
        let text: String = src0[open + 1..close].chars().filter(|c| !c.is_whitespace()).collect();
        if let Some((level, names)) = super::lint_attr_in_group(&text, n, group) {
            apply(&mut at, level, names);
        }
        i = skip_space(b, close + 1);
    }
    at
}

/// The levels of a lint in the `unused` group that cover more than the item
/// or statement they are written on, which the items' text does not show, read from the source as written past its
/// literals and comments: one on a `mod` (its header is gone from the flattened text), an `impl` or a `trait` (their
/// members are items of their own), or an inner one past the crate's head. For unused_attributes and unreachable_code also read
/// function and statement scopes, for nested items moved out of their enclosing blocks by hoisting. Each keeps
/// the byte range of its scope and the source order of its attribute. None where what one covers is not known (`#[allow(..)]
/// mod x;`) and an unknown scope should suppress the lint.
pub(super) fn levels_around(src0: &str, offset: usize, lint_name: &str, require_known_scope: bool) -> Option<Vec<ScopedLevel>> {
    levels_around_in_group(src0, offset, lint_name, "unused", require_known_scope)
}

/// levels_around for the lint of a group
pub(super) fn levels_around_in_group(src0: &str, offset: usize, lint_name: &str, group: &str, require_known_scope: bool) -> Option<Vec<ScopedLevel>> {
    levels_around_from(src0, offset, lint_name, group, require_known_scope, true)
}

/// levels_around of a part of a source past its head (its first item's start or later, outside every block): as the
/// whole's scan reads that part
pub(super) fn levels_around_past_head(part: &str, offset: usize, lint_name: &str, require_known_scope: bool) -> Option<Vec<ScopedLevel>> {
    levels_around_from(part, offset, lint_name, "unused", require_known_scope, false)
}

/// levels_around_in_group, from the source's start (in_head) or from a place past its head
fn levels_around_from(src0: &str, offset: usize, lint_name: &str, group: &str, require_known_scope: bool, in_head: bool) -> Option<Vec<ScopedLevel>> {
    let b = src0.as_bytes();
    let id = |c: u8| c == b'_' || c.is_ascii_alphanumeric();
    let skip = |i: usize| skip_space(b, i);
    let word = |i: usize, w: &str| b[i..].starts_with(w.as_bytes()) && !b.get(i + w.len()).is_some_and(|&c| id(c));
    // (the blocks open, and the attributes waiting for the end of theirs: where each is, its `{`, level and names)
    let (mut open, mut waiting, mut out) = (vec![], vec![], vec![]);
    let mut statements = Vec::new();
    // (in the crate's head, before its first item: its inner attributes are the crate's levels (crate_levels))
    let mut head = in_head;
    let mut i = if in_head { head_start(b) } else { 0 };
    while i < b.len() {
        // (past the head, only a literal's or a comment's start, a brace or an attribute's `#` acts)
        if !head && !matches!(b[i], b'r' | b'"' | b'\'' | b'/' | b'{' | b'}' | b'#') {
            i += 1;
            continue;
        }
        if let Some(e) = super::literal_or_comment_end(b, i) {
            head = head && b[i] == b'/';
            i = e.max(i + 1);
            continue;
        }
        match b[i] {
            b'{' => open.push(i),
            b'}' => {
                let o = open.pop()?;
                out.extend(waiting.iter().filter(|w: &&(usize, usize, u8, u8)| w.1 == o).map(|w| ScopedLevel {
                    attr: offset + w.0, start: offset + o, end: offset + i, level: w.2, names: w.3,
                }));
            }
            b'#' => {
                let at = i;
                let Some((bracket, inner)) = super::attribute_open(b, at) else {
                    head = false;
                    i += 1;
                    continue;
                };
                let close = super::attr_close(b, bracket)?;
                i = close + 1;
                let raw = &src0[bracket + 1..close];
                // (one with no `(` names no lint (lint_attr_in_group): its text is not made)
                if !raw.contains('(') {
                    if !inner {
                        head = false;
                    }
                    continue;
                }
                let text = crate::cfg::blank_comments(raw);
                // (without its spaces: as written, when it has none)
                let spaced = !text.is_ascii() || text.bytes().any(|c| matches!(c, b' ' | b'\t' | b'\n' | b'\x0B' | b'\x0C' | b'\r'));
                let text: std::borrow::Cow<str> = if spaced { text.chars().filter(|c| !c.is_whitespace()).collect::<String>().into() } else { text };
                // cfg_attr preserves its expanded attribute entries in the same bracket pair.
                let entries = if text.contains(',') && (text.contains(group) || text.contains(lint_name) || text.contains("warnings")) {
                    crate::cfg::attr_entries(&text)
                } else {
                    Vec::new()
                };
                let one: &str = &text;
                let entries = if entries.is_empty() { std::slice::from_ref(&one) } else { &entries };
                let mut lints = entries.iter().filter_map(|entry| super::lint_attr_in_group(entry, lint_name, group)).peekable();
                if inner {
                    if lints.peek().is_some() {
                        if let Some(&body) = open.last() {
                            waiting.extend(lints.map(|(level, names)| (at, body, level, names)));
                        } else if !head {
                            return None;
                        }
                    }
                    continue;
                }
                head = false;
                if lints.peek().is_none() {
                    continue;
                }
                // (what it is on: past the attributes after it, the visibility and `unsafe`)
                let mut j = skip(i);
                while let Some((bracket, false)) = super::attribute_open(b, j) {
                    j = skip(super::attr_close(b, bracket)? + 1);
                }
                let statement = j;
                if word(j, "pub") {
                    j = skip(j + 3);
                    if b.get(j) == Some(&b'(') {
                        j = skip(j + 1);
                        while b.get(j).is_some_and(|&c| c != b')') {
                            j = skip(j + 1);
                        }
                        if b.get(j) != Some(&b')') {
                            return None;
                        }
                        j = skip(j + 1);
                    }
                }
                if word(j, "unsafe") {
                    j = skip(j + 6);
                }
                if lint_name == "unused_imports" && word(j, "use") {
                    statements.extend(lints.map(|(level, names)| (at, statement, level, names)));
                    continue;
                }
                let container = word(j, "mod") || word(j, "impl") || word(j, "trait") || word(j, "auto");
                if !container {
                    if !matches!(lint_name, "unused_attributes" | "unreachable_code") {
                        continue;
                    }
                    // Function qualifiers, including an optional ABI after extern.
                    while let Some(qualifier) = ["default", "const", "async", "unsafe", "extern"].into_iter().find(|q| word(j, q)) {
                        j = skip(j + qualifier.len());
                        if qualifier == "extern" && b.get(j) == Some(&b'"') {
                            j = skip(super::literal_or_comment_end(b, j)?);
                        }
                    }
                    if !word(j, "fn") {
                        statements.extend(lints.map(|(level, names)| (at, statement, level, names)));
                        continue;
                    }
                }
                // Find the body past delimiters in the signature, including const generic expressions.
                let mut stack = Vec::new();
                while j < b.len() {
                    if let Some(end) = super::literal_or_comment_end(b, j) {
                        j = end.max(j + 1);
                        continue;
                    }
                    let outside = stack.is_empty();
                    match b[j] {
                        b'{' | b';' if outside => break,
                        b'(' => stack.push(b')'),
                        b'[' => stack.push(b']'),
                        b'{' => stack.push(b'}'),
                        b'<' if outside || stack.last() == Some(&b'>') => stack.push(b'>'),
                        b'>' if stack.last() == Some(&b'>') && j > 0 && !matches!(b[j - 1], b'-' | b'=') => { stack.pop(); }
                        c if c != b'>' && stack.last() == Some(&c) => { stack.pop(); }
                        _ => {}
                    }
                    j += 1;
                }
                if b.get(j) == Some(&b'{') {
                    waiting.extend(lints.map(|(level, names)| (at, j, level, names)));
                } else if b.get(j) == Some(&b';') && require_known_scope && lints.any(|(level, _)| level == 0) {
                    return None;
                }
                continue;
            }
            c if !c.is_ascii_whitespace() => head = false,
            _ => {}
        }
        i += 1;
    }
    if !open.is_empty() {
        return None;
    }
    if !statements.is_empty() {
        let ends = crate::parse::statement_ends(src0, statements.iter().map(|&(_, start, _, _)| start)).unwrap_or_default();
        for (i, (at, start, level, names)) in statements.into_iter().enumerate() {
            let end = ends.get(i).copied().flatten().unwrap_or_else(|| super::scope_end(b, start));
            if start < end {
                out.push(ScopedLevel { attr: offset + at, start: offset + start, end: offset + end, level, names });
            }
        }
    }
    out.sort_by_key(|level| level.attr);
    Some(out)
}

/// The `(`s of parenthesized types rustc finds unnecessary in an item's text (its offsets, in order): around a type in a
/// type's place, a parameter's, a result's, a field's, a `let`'s, an alias's, a constant's, an impl's, a where clause's
/// subject, and inside them a generic argument, a reference's or a pointer's pointee, an array's element or a tuple's
/// (`(u8)`, `Vec<(u8)>`, `((u8),)`). Not a tuple or `()`, nor a fn's or a closure trait's parameter list; not `dyn` or
/// `impl` with bounds behind a reference or a pointer, or followed by `+` (the parentheses group them); not a fn pointer
/// type with a binder that is a where clause's whole subject, in a predicate without a binder of its own (`(for<'a>
/// fn(Inv<'a>)): Trait`: without them the binder would be the predicate's, rust-lang/rust#105061). An array type's length
/// in parentheses (`[u8; (3)]`) is a const expression's
fn type_parens(text: &str, t: &[(u8, usize, usize)]) -> Vec<(usize, &'static str)> {
    let b = text.as_bytes();
    let n = t.len();
    let tk = |i: usize| &text[t[i].1..t[i].2];
    let sym = |i: usize, c: u8| i < n && t[i].0 == 1 && b[t[i].1] == c;
    let word = |i: usize, w: &str| i < n && t[i].0 == 0 && tk(i) == w;
    let lifetime = |i: usize| t[i].0 == 0 && t[i].1 > 0 && b[t[i].1 - 1] == b'\'';
    let open = |i: usize| sym(i, b'(') || sym(i, b'[') || sym(i, b'{') || (sym(i, b'<') && !(i > 0 && sym(i - 1, b'<')));
    let close = |i: usize| sym(i, b')') || sym(i, b']') || sym(i, b'}') || (sym(i, b'>') && !(i > 0 && (sym(i - 1, b'-') || sym(i - 1, b'='))));
    // (the token that closes the one at i)
    let matching = |i: usize| -> usize {
        let mut d = 0i32;
        for j in i..n {
            if open(j) {
                d += 1;
            } else if close(j) {
                d -= 1;
                if d == 0 {
                    return j;
                }
            }
        }
        n
    };
    // (the first token from i on, at the depth i is at, that is one of the stops, or end)
    let until = |i: usize, end: usize, stop: &dyn Fn(usize) -> bool| -> usize {
        let mut d = 0i32;
        let mut j = i;
        while j < end {
            if d == 0 && stop(j) {
                return j;
            }
            if open(j) {
                d += 1;
            } else if close(j) {
                if d == 0 {
                    return j;
                }
                d -= 1;
            }
            j += 1;
        }
        end
    };
    let colon = |j: usize| sym(j, b':') && !sym(j + 1, b':') && !(j > 0 && sym(j - 1, b':'));
    // (type spans: (from, to, a where clause's subject in a predicate with no binder of its own))
    let mut spans: Vec<(usize, usize, bool)> = vec![];
    // (a where clause from i (its `where`) to end)
    let where_clause = |i: usize, end: usize, spans: &mut Vec<(usize, usize, bool)>| {
        let mut p = i + 1;
        while p < end {
            let mut s = p;
            let mut own = false;
            if word(s, "for") && sym(s + 1, b'<') {
                s = matching(s + 1) + 1;
                own = true;
            }
            let c = until(s, end, &|j| colon(j) || sym(j, b','));
            if c > s && colon(c) {
                spans.push((s, c, !own));
            }
            let nx = until(c, end, &|j| sym(j, b','));
            p = nx + 1;
        }
    };
    let mut i = 0;
    while i < n {
        if word(i, "fn") && i + 1 < n && t[i + 1].0 == 0 {
            // (a fn's header: its parameters' types, its result, its where clause)
            let mut j = i + 2;
            if sym(j, b'<') {
                j = matching(j) + 1;
            }
            if !sym(j, b'(') {
                i += 1;
                continue;
            }
            let pe = matching(j);
            let mut p = j + 1;
            while p < pe {
                let c = until(p, pe, &|k| colon(k) || sym(k, b','));
                let e = until(c, pe, &|k| sym(k, b','));
                if colon(c) {
                    spans.push((c + 1, e, false));
                }
                p = e + 1;
            }
            let mut k = pe + 1;
            let body = until(k, n, &|x| sym(x, b'{') || sym(x, b';') || word(x, "where"));
            if sym(k, b'-') && sym(k + 1, b'>') {
                k += 2;
                spans.push((k, body, false));
            }
            if word(body, "where") {
                let wend = until(body, n, &|x| sym(x, b'{') || sym(x, b';'));
                where_clause(body, wend, &mut spans);
            }
            i = pe + 1;
            continue;
        }
        if word(i, "as") && sym(i + 1, b'(') {
            // (a cast's type: `x as (u16)`)
            spans.push((i + 1, matching(i + 1) + 1, false));
            i += 1;
            continue;
        }
        if word(i, "let") {
            let e = until(i + 1, n, &|k| sym(k, b'=') || sym(k, b';') || colon(k));
            if colon(e) {
                let te = until(e + 1, n, &|k| (sym(k, b'=') && !sym(k + 1, b'=') && !sym(k + 1, b'>')) || sym(k, b';'));
                spans.push((e + 1, te, false));
            }
            i += 1;
            continue;
        }
        if (word(i, "const") || word(i, "static")) && i + 1 < n && t[i + 1].0 == 0 && !word(i + 1, "fn") {
            let nm = if word(i + 1, "mut") { i + 2 } else { i + 1 };
            if colon(nm + 1) {
                let te = until(nm + 2, n, &|k| (sym(k, b'=') && !sym(k + 1, b'=')) || sym(k, b';'));
                spans.push((nm + 2, te, false));
            }
            i += 1;
            continue;
        }
        if word(i, "type") && i + 1 < n && t[i + 1].0 == 0 {
            let eq = until(i + 2, n, &|k| (sym(k, b'=') && !sym(k + 1, b'=')) || sym(k, b';') || word(k, "where"));
            if sym(eq, b'=') {
                let te = until(eq + 1, n, &|k| sym(k, b';') || word(k, "where"));
                spans.push((eq + 1, te, false));
            }
            i += 1;
            continue;
        }
        if word(i, "impl") && !(i > 0 && (sym(i - 1, b'(') || sym(i - 1, b'<') || sym(i - 1, b',') || sym(i - 1, b'>') || sym(i - 1, b'&') || sym(i - 1, b':'))) {
            // (an impl's header: its trait path, its self type, its where clause)
            let mut j = i + 1;
            if sym(j, b'<') {
                j = matching(j) + 1;
            }
            let body = until(j, n, &|k| sym(k, b'{') || sym(k, b';') || word(k, "where"));
            spans.push((j, body, false));
            if word(body, "where") {
                let wend = until(body, n, &|x| sym(x, b'{') || sym(x, b';'));
                where_clause(body, wend, &mut spans);
            }
            i = body;
            continue;
        }
        if (word(i, "struct") || word(i, "union")) && i + 1 < n && t[i + 1].0 == 0 {
            let mut j = i + 2;
            if sym(j, b'<') {
                j = matching(j) + 1;
            }
            let wh = |k: usize| word(k, "where");
            if wh(j) {
                let wend = until(j, n, &|x| sym(x, b'{') || sym(x, b';') || sym(x, b'('));
                where_clause(j, wend, &mut spans);
                j = wend;
            }
            if sym(j, b'{') || sym(j, b'(') {
                let fe = matching(j);
                let named = sym(j, b'{');
                let mut p = j + 1;
                while p < fe {
                    let e = until(p, fe, &|k| sym(k, b','));
                    // (past the field's attributes and visibility)
                    let mut s = p;
                    while sym(s, b'#') && sym(s + 1, b'[') {
                        s = matching(s + 1) + 1;
                    }
                    if word(s, "pub") {
                        s += 1;
                        if sym(s, b'(') {
                            s = matching(s) + 1;
                        }
                    }
                    if named {
                        let c = until(s, e, &|k| colon(k));
                        if colon(c) {
                            spans.push((c + 1, e, false));
                        }
                    } else if s < e {
                        spans.push((s, e, false));
                    }
                    p = e + 1;
                }
                if !named {
                    let after = fe + 1;
                    if word(after, "where") {
                        let wend = until(after, n, &|x| sym(x, b';'));
                        where_clause(after, wend, &mut spans);
                    }
                }
                i = fe + 1;
                continue;
            }
            i = j;
            continue;
        }
        i += 1;
    }
    let mut out = vec![];
    for (s, e, subject) in spans {
        let e = e.min(n);
        for k in s..e {
            if !sym(k, b'(') {
                continue;
            }
            // (a parameter list: of `fn`, of a closure trait or a path's (`Fn(u8)`), of a tuple struct pattern)
            let mut what = "type";
            if k > s {
                let p = k - 1;
                let args = t[p].0 == 0 && !lifetime(p) && !matches!(tk(p), "mut" | "const" | "dyn" | "impl" | "for" | "as");
                if args || sym(p, b'!') {
                    continue;
                }
                // (an array type's length: a const expression, `[u8; (3)]`)
                if sym(p, b';') {
                    what = "const expression";
                }
            }
            let j = matching(k);
            if j >= e || j == k + 1 {
                continue;
            }
            // (a tuple: a comma at its own depth)
            if until(k + 1, j, &|x| sym(x, b',')) < j {
                continue;
            }
            let first = k + 1;
            let dynlike = word(first, "dyn") || word(first, "impl");
            let behind = k > s && (sym(k - 1, b'&') || lifetime(k - 1) || word(k - 1, "mut") || word(k - 1, "const"));
            let plus_in = until(k + 1, j, &|x| sym(x, b'+')) < j;
            if dynlike && ((behind && plus_in) || sym(j + 1, b'+')) {
                continue;
            }
            // (the whole subject of a where clause's predicate without a binder: a fn pointer type with one keeps it)
            if subject && k == s && j + 1 == e && word(first, "for") {
                continue;
            }
            // (a const expression's parentheses around a block or a literal's sign are another lint's)
            if what != "type" && (sym(first, b'{') || sym(first, b'-')) {
                continue;
            }
            out.push((t[k].1, what));
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}
