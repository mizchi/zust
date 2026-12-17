//! Reachability of statements and subexpressions under the `unreachable_code` lint.

use super::{SrcItem, item_pos, own_line, parens, parse_fn};
use crate::acg::strip_paren;
use crate::ast_closure::pat_binds_name_pub;
use crate::fxhash::FxMap;
use crate::lexer::ItemKind;
use crate::parse::{Block, Expr, GArg, Pat, Pos, Stmt, Ty, expr_pos};

const LINT: &str = "unreachable_code";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Call {
    Never,
    AwaitNever,
}

#[cold]
/// own_lines: a workspace crate's own lines (CrateCtx::own_lines; 0 for a program of one crate, whose lines are all
/// its own): the fns past them are its dependencies', which are not linted
pub(super) fn first_error(
    src: &str, original: &str, items: &[SrcItem], marks: &[(usize, usize)], cfg: &crate::cfg::CfgSet, own_lines: usize,
) -> Option<String> {
    // (the lint levels are read only of the crate's own text: the lines it wrote, and the prepared source up to the
    // end of its last item (a top-level one: every block around one of its fns closes before). The dependencies'
    // interfaces after them are as long as the whole source, and no fn of theirs is walked)
    let own_original = if own_lines == 0 { original } else {
        original.match_indices('\n').nth(own_lines - 1).map_or(original, |(end, _)| &original[..end + 1])
    };
    let configured = crate::cfg::strip(own_original, cfg);
    let written = configured.as_deref().unwrap_or(own_original);
    let levels = parens::crate_levels_in_group(src, LINT, "unused", (1, false));
    let inherited = parens::levels_around(written, 0, LINT, false).unwrap_or_default();
    let own_end = if own_lines == 0 { src.len() } else {
        items.iter().filter(|item| own_line(marks, own_lines, item.line)).map(|item| item.end).max().unwrap_or(0).min(src.len())
    };
    // (the crate's lines, and the items hoisted from them past the dependencies' interfaces (prep's hoisting appends
    // the crate's first), each read alone: between them, the interfaces are blocks of their own, `pub mod dep { .. }`,
    // none around a place of the crate's. A whole of megabytes)
    let split = (own_lines != 0).then(|| {
        let own = || items.iter().filter(|item| own_line(marks, own_lines, item.line));
        let hoisted = |item: &&SrcItem| crate::prep::hoisted_at(marks, item.line).is_some();
        let body_end = own().filter(|item| !hoisted(item)).map(|item| item.end).max().unwrap_or(0);
        let tail_start = own().filter(hoisted).map(|item| item.start).min()?;
        (body_end < tail_start && tail_start <= own_end).then_some((body_end, tail_start))
    }).flatten();
    let local = match split {
        Some((body_end, tail_start)) => parens::levels_around(&src[..body_end], 0, LINT, false).and_then(|mut levels| {
            levels.extend(parens::levels_around_past_head(&src[tail_start..own_end], tail_start, LINT, false)?);
            Some(levels)
        }),
        None => parens::levels_around(&src[..own_end], 0, LINT, false),
    }.unwrap_or_default();
    if std::env::var_os("ZUSTC_DEP_PART_VERIFY").is_some() && split.is_some()
        && local != parens::levels_around(&src[..own_end], 0, LINT, false).unwrap_or_default()
    {
        panic!("internal: the crate's unreachable_code levels by part differ from the whole's");
    }
    let written_lines: Vec<_> = crate::session::line_starts(written);
    // A crate can define its own `process::exit` with an ordinary return type.
    let user_process = original.match_indices("process").any(|(at, _)| {
        let ident = |c: char| c.is_alphanumeric() || c == '_';
        let before = original[..at].trim_end();
        at > before.len() && before.strip_suffix("mod").is_some_and(|prefix| !prefix.ends_with(ident))
            && !original[at + 7..].starts_with(ident)
    });
    // (another crate's fn (one of a dependency's, in a workspace crate's source) is only a name in `calls`, the walk
    // being of the crate's own fns: one that is no free fn is not looked at, and one whose text writes no result of
    // `!` is not parsed. The name's entry is the same: `calls` takes a name's fns in any order)
    let ol = if own_lines > 0 { own_lines } else { written_lines.len() };
    // (a fn whose result may be `!`: `-> !`, or an async one's `-> __AsyncFut<!>`. Another `!` (a macro's call, `!=`)
    // makes none)
    let may_be_never = |text: &str| text.match_indices('!').any(|(i, _)| {
        let before = text[..i].trim_end();
        before.ends_with("->") || before.ends_with('<')
    });
    let mut other_fns: Vec<&str> = vec![];
    let functions: Vec<_> = items.iter().filter_map(|item| {
        let text = src.get(item.start..item.end)?;
        text.contains("fn").then_some(())?;
        if !own_line(marks, ol, item.line) {
            if item.kind != ItemKind::Normal {
                return None;
            }
            // (its head only: a dependency's body is no reason to look, `!` and all)
            if !may_be_never(&text[..fn_head_end(text)]) && let Some(name) = fn_item_name(text) {
                other_fns.push(name);
                return None;
            }
        }
        parse_fn(src, item).ok().flatten().map(|function| (item, function))
    }).collect();
    let mut calls = FxMap::default();
    for name in other_fns {
        calls.entry(name).and_modify(|old| *old = None).or_insert(None);
    }
    for (item, function) in &functions {
        if item.kind != ItemKind::Normal {
            continue;
        }
        let result = match &function.sig.ret {
            Some(Ty::Never) => Some(Call::Never),
            Some(Ty::Path(None, path)) if function.sig.quals.iter().any(|qualifier| qualifier == "async")
                && matches!(path.segs.as_slice(), [segment] if segment.name == "__AsyncFut"
                    && matches!(segment.args.as_slice(), [GArg::Ty(Ty::Never)])) => Some(Call::AwaitNever),
            _ => None,
        };
        calls.entry(function.sig.name.as_str()).and_modify(|old| *old = None).or_insert(result);
    }
    for (item, function) in &functions {
        if !own_line(marks, ol, item.line) {
            continue;
        }
        let text = &src[item.start..item.end];
        let body_start = |block: &Block, fallback| block_opening(text, block).unwrap_or(fallback);
        let accepts = |pos: Pos| {
            let offset = offset_at(text, pos)?;
            let (row, col) = item_pos(src, written, marks, item, offset);
            let mut level = levels;
            if let Some(&start) = row.checked_sub(1).and_then(|index| written_lines.get(index)) {
                let content = written[start..].split('\n').next().unwrap_or_default();
                let offset = content.char_indices().nth(col.saturating_sub(1)).map_or(content.len(), |(i, _)| i);
                parens::apply_surrounding(&mut level, &inherited, start + offset);
            }
            parens::apply_surrounding(&mut level, &local, item.start + offset);
            parens::denied(level).then_some((row, col))
        };
        let mut walker = Walker {
            calls: &calls,
            bindings: function.sig.params.iter().map(|(pat, ty)| (pat, never_function(pat, ty))).collect(),
            targets: Vec::new(),
            user_process,
            accepts: &accepts,
            body_start: &body_start,
            diagnostic: None,
        };
        walker.block(&function.block);
        if let Some(error) = walker.diagnostic {
            return Some(error);
        }
    }
    None
}

/// The name of the fn item `text` is, with a body (what parse_fn reads of it): its attributes, visibility and
/// qualifiers, `fn`, its name, and a `}` at its end. None for any other item, or where its head is not read so
/// Where a fn item's head ends: its first `{` after the word `fn` (the text's end without one)
fn fn_head_end(text: &str) -> usize {
    let b = text.as_bytes();
    let ident = |c: u8| c == b'_' || c.is_ascii_alphanumeric();
    let Some(at) = memchr::memmem::find_iter(b, b"fn").find(|&i| (i == 0 || !ident(b[i - 1])) && b.get(i + 2).is_some_and(|c| c.is_ascii_whitespace())) else {
        return text.len();
    };
    memchr::memchr(b'{', &b[at..]).map_or(text.len(), |k| at + k)
}

fn fn_item_name(text: &str) -> Option<&str> {
    let b = text.as_bytes();
    if !text.trim_end().ends_with('}') {
        return None;
    }
    // (the head: up to the first `(`, the parameters' (an attribute's own are skipped with it); the tokens up to the
    // body's `{`, not its text)
    let toks = crate::lexer::tokenize(&b[..fn_head_end(text).min(4096)]);
    let word = |k: usize| toks.get(k).filter(|t| t.0 == 0).map(|t| &text[t.1..t.2]);
    let sym = |k: usize, c: u8| toks.get(k).is_some_and(|t| t.0 == 1 && b[t.1] == c);
    let mut k = 0;
    loop {
        if sym(k, b'#') {
            // (`#[..]`, its brackets balanced)
            k += 1;
            if !sym(k, b'[') {
                return None;
            }
            let mut d = 0;
            loop {
                if sym(k, b'[') {
                    d += 1;
                } else if sym(k, b']') {
                    d -= 1;
                    if d == 0 {
                        break;
                    }
                }
                k += 1;
                if k >= toks.len() {
                    return None;
                }
            }
            k += 1;
            continue;
        }
        match word(k)? {
            "pub" => {
                k += 1;
                if sym(k, b'(') {
                    while !sym(k, b')') {
                        k += 1;
                        if k >= toks.len() {
                            return None;
                        }
                    }
                    k += 1;
                }
            }
            "const" | "async" | "unsafe" | "default" => k += 1,
            "extern" => {
                k += 1;
                if toks.get(k).is_some_and(|t| t.0 == 2) {
                    k += 1;
                }
            }
            "fn" => return word(k + 1).filter(|w| !w.starts_with("r#") && (sym(k + 2, b'(') || sym(k + 2, b'<'))),
            _ => return None,
        }
    }
}

fn never_function(pat: &Pat, ty: &Ty) -> bool {
    matches!(pat, Pat::Ident(false, _, _, None)) && matches!(ty, Ty::Fn(_, output, _) if matches!(**output, Ty::Never))
}

fn offset_at(text: &str, pos: Pos) -> Option<usize> {
    let line = pos.line.checked_sub(1)? as usize;
    let start = if line == 0 { 0 } else { text.match_indices('\n').nth(line - 1)?.0 + 1 };
    let line_text = text[start..].split('\n').next()?;
    Some(start + line_text.char_indices().nth(pos.col as usize).map_or(line_text.len(), |(i, _)| i))
}

fn block_opening(text: &str, block: &Block) -> Option<Pos> {
    let first = block.spos.get(0).or_else(|| match block.stmts.first()? {
        Stmt::Let(.., pos) => Some(*pos),
        Stmt::Expr(expr, _) => Some(expr_pos(expr)),
        Stmt::Item(item) => Some(Pos { line: item.line, col: item.col }),
    })?;
    if block.stmts.is_empty() {
        return Some(first);
    }
    // The AST stores statement starts sparsely. Recover the containing brace
    // only for a body that the lint needs to point at.
    let prefix = &text[..offset_at(text, first)?];
    let mut opens = Vec::new();
    for (_, start, end) in crate::lexer::tokenize(prefix.as_bytes()) {
        match &prefix[start..end] {
            "{" => opens.push(start),
            "}" => { opens.pop(); }
            _ => {}
        }
    }
    Some(crate::parse::pos_at(text, opens.pop()?, Pos { line: 1, col: 0 }))
}

struct Target<'a> {
    label: Option<&'a str>,
    unlabelled: bool,
    exits: bool,
}

struct Walker<'a> {
    calls: &'a FxMap<&'a str, Option<Call>>,
    bindings: Vec<(&'a Pat, bool)>,
    targets: Vec<Target<'a>>,
    user_process: bool,
    accepts: &'a dyn Fn(Pos) -> Option<(usize, usize)>,
    body_start: &'a dyn Fn(&Block, Pos) -> Pos,
    diagnostic: Option<String>,
}

impl<'a> Walker<'a> {
    fn emit(&mut self, pos: Pos, what: &str) {
        if self.diagnostic.is_none() && let Some((line, col)) = (self.accepts)(pos) {
            self.diagnostic = Some(format!("{line}:{col}: unreachable {what}"));
        }
    }

    fn block(&mut self, block: &'a Block) -> bool {
        let start = self.bindings.len();
        let mut diverged = false;
        for (i, statement) in block.stmts.iter().enumerate() {
            if matches!(statement, Stmt::Item(_)) {
                continue;
            }
            if diverged {
                let (pos, what) = match statement {
                    Stmt::Let(.., pos) => (*pos, "statement"),
                    Stmt::Expr(expr, semi) => {
                        let pos = expr_pos(expr);
                        let what = if !semi && i + 1 == block.stmts.len() { "expression" } else { "statement" };
                        (if pos.line == 0 { block.spos.get(i).unwrap_or(pos) } else { pos }, what)
                    }
                    Stmt::Item(_) => unreachable!(),
                };
                self.emit(pos, what);
                break;
            }
            diverged = match statement {
                Stmt::Expr(expr, _) => self.expr(expr),
                Stmt::Let(pat, ty, value, otherwise, _) => {
                    let end = value.as_ref().is_some_and(|value| self.expr(value));
                    if !end && let Some(otherwise) = otherwise {
                        self.block(otherwise);
                    }
                    let never = ty.as_ref().is_some_and(|ty| never_function(pat, ty))
                        || matches!(pat, Pat::Ident(false, false, _, None))
                            && matches!(value.as_ref().map(strip_paren), Some(Expr::Closure(_, _, Some(ty), ..)) if matches!(**ty, Ty::Never));
                    self.bindings.push((pat, never));
                    end
                }
                Stmt::Item(_) => unreachable!(),
            };
        }
        self.bindings.truncate(start);
        diverged
    }

    fn call_kind(&self, callee: &Expr) -> Option<Call> {
        let Expr::Path(None, path) = strip_paren(callee) else { return None };
        let segments = &path.segs;
        if let [name] = segments.as_slice() && !path.global {
            if let Some((_, never)) = self.bindings.iter().rev().find(|(pat, _)| pat_binds_name_pub(pat, &name.name)) {
                return never.then_some(Call::Never);
            }
            return self.calls.get(name.name.as_str()).copied().flatten();
        }
        if let [root, name] = segments.as_slice() && !path.global && root.name == "crate" {
            return self.calls.get(name.name.as_str()).copied().flatten();
        }
        if segments.last().is_some_and(|name| matches!(name.name.as_str(), "exit" | "abort")) {
            match segments.as_slice() {
                [prefix, module, _] if prefix.name == "std" && module.name == "process" => return Some(Call::Never),
                [module, _] if !path.global && !self.user_process && module.name == "process" => return Some(Call::Never),
                _ => {}
            }
        }
        None
    }

    fn then_pattern(&mut self, cond: &'a Expr) {
        match strip_paren(cond) {
            Expr::Let(pat, _) => self.bindings.push((pat, false)),
            Expr::Binary(op, lhs, rhs, _) if op == "&&" => {
                self.then_pattern(lhs);
                self.then_pattern(rhs);
            }
            _ => {}
        }
    }

    fn break_from(&mut self, label: Option<&str>) {
        let mut targets = self.targets.iter_mut().rev();
        let target = match label {
            Some(label) => targets.find(|target| target.label == Some(label)),
            None => targets.find(|target| target.unlabelled),
        };
        if let Some(target) = target {
            target.exits = true;
        }
    }

    fn target(&mut self, label: Option<&'a str>, unlabelled: bool, block: &'a Block) -> (bool, bool) {
        self.targets.push(Target { label, unlabelled, exits: false });
        let end = self.block(block);
        (end, self.targets.pop().unwrap().exits)
    }

    fn sequence(&mut self, mut children: impl Iterator<Item = &'a Expr>, at: Pos, operation: &str) -> bool {
        while let Some(child) = children.next() {
            if self.expr(child) {
                if let Some(next) = children.next() {
                    self.emit(expr_pos(next), "expression");
                } else {
                    self.emit(at, operation);
                }
                return true;
            }
        }
        false
    }

    fn expr(&mut self, expr: &'a Expr) -> bool {
        match expr {
            Expr::Return(value, at) | Expr::Break(_, value, at) => {
                if value.as_deref().is_some_and(|value| self.expr(value)) {
                    self.emit(*at, "expression");
                } else if let Expr::Break(label, ..) = expr {
                    self.break_from(label.as_deref());
                }
                true
            }
            Expr::Continue(..) => true,
            Expr::Macro(path, _, _) => path.segs.last().is_some_and(|seg| {
                matches!(seg.name.as_str(), "panic" | "unreachable" | "todo" | "unimplemented")
            }),
            Expr::Closure(_, params, _, body, _) => {
                let start = self.bindings.len();
                self.bindings.extend(params.iter().map(|(pat, ty)| (pat, ty.as_ref().is_some_and(|ty| never_function(pat, ty)))));
                let targets = std::mem::take(&mut self.targets);
                self.expr(body);
                self.targets = targets;
                self.bindings.truncate(start);
                false
            }
            Expr::Block(Some(label), _, block) => {
                let (end, exits) = self.target(Some(label), false, block);
                end && !exits
            }
            Expr::Block(None, _, block) | Expr::Const(block) => self.block(block),
            Expr::Loop(label, block) => !self.target(label.as_deref(), true, block).1,
            Expr::If(cond, then, otherwise) => {
                if self.expr(cond) {
                    self.emit((self.body_start)(then, expr_pos(cond)), "block in `if` or `while` expression");
                    return true;
                }
                let start = self.bindings.len();
                self.then_pattern(cond);
                let end_then = self.block(then);
                self.bindings.truncate(start);
                let end_else = otherwise.as_deref().is_some_and(|otherwise| self.expr(otherwise));
                end_then && end_else
            }
            Expr::While(label, cond, block) => {
                self.targets.push(Target { label: label.as_deref(), unlabelled: false, exits: false });
                if self.expr(cond) {
                    let exits = self.targets.pop().unwrap().exits;
                    self.emit((self.body_start)(block, expr_pos(cond)), "block in `if` or `while` expression");
                    return !exits;
                }
                self.targets.last_mut().unwrap().unlabelled = true;
                let start = self.bindings.len();
                self.then_pattern(cond);
                self.block(block);
                self.bindings.truncate(start);
                self.targets.pop();
                false
            }
            Expr::For(label, pat, iter, block) => {
                if self.expr(iter) {
                    return true;
                }
                self.bindings.push((pat, false));
                self.target(label.as_deref(), true, block);
                self.bindings.pop();
                false
            }
            Expr::Match(scrutinee, arms) => {
                if self.expr(scrutinee) {
                    if let Some(arm) = arms.first() {
                        self.emit(arm.pos, "arm");
                    }
                    return true;
                }
                let mut ends = true;
                for arm in arms {
                    self.bindings.push((&arm.pat, false));
                    let guard_ends = arm.guard.as_ref().is_some_and(|guard| self.expr(guard));
                    if guard_ends {
                        self.emit(expr_pos(&arm.body), "expression");
                    } else {
                        ends &= self.expr(&arm.body);
                    }
                    self.bindings.pop();
                }
                ends
            }
            Expr::Call(callee, args) => self.sequence(std::iter::once(&**callee).chain(args), expr_pos(expr), "call")
                || self.call_kind(callee) == Some(Call::Never),
            Expr::MethodCall(receiver, _, _, args, span) => {
                self.sequence(std::iter::once(&**receiver).chain(args), span.start, "call")
            }
            Expr::Unary(op, value, _) if op == "await" => self.expr(value)
                || matches!(strip_paren(value), Expr::Call(callee, _) if self.call_kind(callee) == Some(Call::AwaitNever)),
            Expr::Paren(value) | Expr::Let(_, value) | Expr::Unary(_, value, _) | Expr::Ref(_, value)
            | Expr::RawRef(_, value) | Expr::Cast(value, _) | Expr::Field(value, _, _) | Expr::Try(value) => self.expr(value),
            Expr::Binary(op, lhs, rhs, _) if matches!(op.as_str(), "&&" | "||") => {
                if self.expr(lhs) {
                    self.emit(expr_pos(rhs), "expression");
                    true
                } else {
                    let start = self.bindings.len();
                    if op == "&&" { self.then_pattern(lhs); }
                    self.expr(rhs);
                    self.bindings.truncate(start);
                    false
                }
            }
            Expr::Binary(_, lhs, rhs, span) | Expr::Index(lhs, rhs, span) => {
                self.sequence([&**lhs, &**rhs].into_iter(), span.start, "expression")
            }
            Expr::AssignOp(_, lhs, rhs, span) => {
                // Compound assignment's operand order depends on whether it is
                // overloaded. Either operand can prevent the assignment itself.
                let lhs_ends = self.expr(lhs);
                let rhs_ends = self.expr(rhs);
                if lhs_ends || rhs_ends {
                    self.emit(span.start, "expression");
                }
                lhs_ends || rhs_ends
            }
            Expr::Assign(lhs, rhs, _) => self.sequence([&**rhs, &**lhs].into_iter(), expr_pos(lhs), "expression"),
            Expr::Tuple(values) | Expr::Array(values) => self.sequence(values.iter(), expr_pos(expr), "expression"),
            Expr::Repeat(value, _) => self.expr(value),
            Expr::Range(lo, hi, _) => self.sequence(lo.iter().chain(hi).map(Box::as_ref), expr_pos(expr), "expression"),
            Expr::Struct(_, fields, base) => self.sequence(fields.iter().map(|(_, value)| value).chain(base.as_deref()), expr_pos(expr), "expression"),
            _ => false,
        }
    }
}
