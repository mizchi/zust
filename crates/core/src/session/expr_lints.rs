//! Denied expression lints that need the context of the enclosing statement.
use super::{SrcItem, parse_fn, written_syntax};
use crate::parse::{Block, Expr, Pos, Stmt, expr_pos};

const DANGLING: &str = "dangling_pointers_from_temporaries";
const OLD_DANGLING: &str = "temporary_cstring_as_ptr";
const RECURSION: &str = "unconditional_recursion";
const MAP: &str = "map_unit_fn";
const IRREFUTABLE: &str = "irrefutable_let_patterns";
const FALLIBLE: &str = "for_loops_over_fallibles";

pub(super) fn check(src: &str, written: &str, items: &[SrcItem], marks: &[(usize, usize)]) -> Option<String> {
    if ![DANGLING, OLD_DANGLING, MAP, FALLIBLE, RECURSION, IRREFUTABLE].iter().any(|lint| written.contains(lint)) {
        return None;
    }
    let mut functions = vec![];
    let mut owned = vec![];
    let mut unit = vec![];
    for item in items {
        let Ok(Some(f)) = parse_fn(src, item) else { continue };
        match f.sig.ret.as_ref().map(crate::parse::ty_text).as_deref() {
            Some("String" | "CString" | "std::string::String" | "std::ffi::CString") => owned.push(f.sig.name.clone()),
            None | Some("()") => unit.push(f.sig.name.clone()),
            _ => {}
        }
        functions.push((crate::prep::hoisted_at(marks, item.line).unwrap_or(item.line), f));
    }
    let starts = super::line_starts(written);
    for (line, f) in functions {
        let scan = Scan { written, starts: &starts, line, owned: &owned, unit: &unit };
        if written.contains(RECURSION) && f.sig.recv.is_none()
            && let Some(parameters) = f.sig.params.iter().map(|(pat, _)| match pat {
                crate::parse::Pat::Ident(false, _, name, None) if name != &f.sig.name => Some(name.clone()),
                _ => None,
            }).collect::<Option<Vec<_>>>()
            && crate::parse::forwards_to_self(&f.block, &f.sig.name, &parameters)
            && let Some(e) = scan.denied(Pos { line: 1, col: 0 }, RECURSION, "function cannot return without recursing")
        {
            return Some(e);
        }
        if let Some(e) = scan.block(&f.block) {
            return Some(e);
        }
    }
    None
}

struct Scan<'a> {
    written: &'a str,
    starts: &'a [usize],
    line: usize,
    owned: &'a [String],
    unit: &'a [String],
}

fn path(e: &Expr) -> Option<&str> {
    match e {
        Expr::Path(None, p) => Some(&p.segs.last()?.name),
        _ => None,
    }
}

fn constructor(e: &Expr, ty: &str) -> bool {
    matches!(e, Expr::Path(None, p) if matches!(p.segs.as_slice(), [.., owner, name] if owner.name == ty && name.name == "new"))
}

impl Scan<'_> {
    fn denied(&self, pos: Pos, name: &str, message: &str) -> Option<String> {
        if pos.line == 0 { return None; }
        let line = self.line + pos.line as usize - 1;
        let start = *self.starts.get(line - 1)?;
        let byte = self.written[start..].chars().take(pos.col as usize).map(char::len_utf8).sum::<usize>();
        written_syntax::level(self.written, start + byte, name, if name == DANGLING { OLD_DANGLING } else { "" }, 1)
            .then(|| format!("{line}:{}: {message}", pos.col + 1))
    }

    // Only follow operations that preserve the pointer. A call consuming it
    // in the same statement still runs before the owner's drop.
    fn pointer(&self, e: &Expr) -> Option<String> {
        match e {
            Expr::Cast(x, _) | Expr::Paren(x) => self.pointer(x),
            Expr::MethodCall(x, m, _, args, _) if m == "cast" && args.is_empty() => self.pointer(x),
            Expr::MethodCall(x, m, _, args, _) if matches!(m.as_str(), "as_ptr" | "as_mut_ptr") && args.is_empty() => {
                let temporary = match &**x {
                    Expr::Call(f, _) => constructor(f, "String") || constructor(f, "Vec")
                        || path(f).is_some_and(|n| self.owned.iter().any(|s| s == n)),
                    Expr::MethodCall(inner, method, _, _, _) => method == "to_string"
                        || matches!(method.as_str(), "unwrap" | "expect") && matches!(&**inner, Expr::Call(f, _) if constructor(f, "CString")),
                    _ => false,
                };
                if !temporary { return None; }
                self.denied(expr_pos(e), DANGLING, "this creates a dangling pointer because the temporary is dropped at the end of the statement")
            }
            Expr::Macro(p, args, span) if p.segs.last()?.name == "dbg" =>
                crate::ast_closure::macro_args_in(args, span.start)?.iter().find_map(|arg| self.pointer(arg)),
            _ => None,
        }
    }

    fn block(&self, b: &Block) -> Option<String> {
        for (i, stmt) in b.stmts.iter().enumerate() {
            let x = match stmt {
                Stmt::Let(_, _, Some(x), _, _) | Stmt::Expr(x, _) => x,
                _ => continue,
            };
            if !matches!(stmt, Stmt::Expr(_, false)) && let Some(e) = self.pointer(x) { return Some(e); }
            if let Stmt::Expr(Expr::MethodCall(recv, name, _, args, span), true) = stmt
                && name == "map" && matches!(&**recv, Expr::MethodCall(_, iter, ..) if matches!(iter.as_str(), "iter" | "iter_mut" | "into_iter"))
                && let [f] = args.as_slice()
                && path(f).is_some_and(|n| n == "drop" || self.unit.iter().any(|s| s == n))
                && let Some(e) = self.denied(span.start, MAP, "`Iterator::map` call that discards the iterator's values")
            {
                return Some(e);
            }
            if let Some(e) = self.nested(x, b.spos.get(i)) { return Some(e); }
        }
        None
    }

    fn nested(&self, x: &Expr, at: Option<Pos>) -> Option<String> {
        if let Expr::Block(_, _, b) = x { return self.block(b); }
        // Standalone let conditions have no later let-chain operands
        // that can make an otherwise irrefutable condition useful.
        let condition = |cond: &Expr, what: &str| {
            let Expr::Let(pat, value) = cond else { return None };
            if !matches!(&**pat, crate::parse::Pat::Wild)
                && !matches!(&**pat, crate::parse::Pat::Tuple(ps) if ps.iter().all(|p| matches!(p, crate::parse::Pat::Wild)))
            { return None; }
            self.denied(expr_pos(value), IRREFUTABLE, &format!("irrefutable {what} pattern"))
        };
        let issue = match x {
            Expr::If(cond, ..) => condition(cond, "`if let`"),
            Expr::While(_, cond, _) => condition(cond, "`while let`"),
            Expr::Match(_, arms) => arms.iter().filter_map(|arm| arm.guard.as_ref()).find_map(|g| condition(g, "`if let` guard")),
            _ => None,
        };
        if issue.is_some() { return issue; }
        if let Expr::For(_, _, seq, _) = x {
            let mut seq = &**seq;
            loop {
                match seq {
                    Expr::Paren(x) => seq = x,
                    Expr::Block(None, _, b) if let [Stmt::Expr(x, false)] = b.stmts.as_slice() => seq = x,
                    _ => break,
                }
            }
            let option = path(seq) == Some("None") || matches!(seq, Expr::MethodCall(_, m, ..) if m == "next")
                || matches!(seq, Expr::Call(f, _) if path(f) == Some("Some"));
            if option && let Some(e) = self.denied(at.unwrap_or_else(|| expr_pos(seq)), FALLIBLE, "for loop over an `Option`") { return Some(e); }
        }
        let mut error = None;
        crate::ast_closure::each_child_pub(x, &mut |child| {
            if error.is_none() { error = self.nested(child, None); }
        });
        error
    }
}

/// Look up mutable statics after expansion, so a declaration generated by a
/// macro still participates. A raw address and a by-value read do not borrow.
pub(super) fn static_references(
    src: &str, written: &str, items: &[SrcItem], sums: &[crate::types::Summary], marks: &[(usize, usize)], edition: u16,
) -> Option<String> {
    use crate::parse::{ItemKind, Ty};
    let mut statics = Vec::new();
    let mut names = Vec::new();
    // Only summaries that declare statics require their full syntax.
    // A hoisted block-local static cannot shadow another function's parameters.
    for (item, summary) in items.iter().zip(sums) {
        if summary.statics.is_empty() || crate::prep::hoisted_at(marks, item.line).is_some() { continue; }
        let text = &src[item.start..item.end];
        let Ok(file) = crate::parse::parse_file(text) else { continue };
        if let Some(ItemKind::Static(mutable, name, ty, _)) = file.items.into_iter().next().map(|item| item.kind) {
            names.push(name.clone());
            if !mutable { continue; }
            let owner = match ty {
                Ty::Path(None, p) => p.segs.last().map(|seg| seg.name.clone()),
                _ => None,
            };
            statics.push((name, owner));
        }
    }
    if names.is_empty() { return None; }
    // An item that never names a static cannot borrow it or bind a
    // parameter with that name. Avoid reparsing every unrelated body.
    let finders: Vec<_> = names.iter().take(8).map(|n| memchr::memmem::Finder::new(n.as_bytes())).collect();
    let starts = (!statics.is_empty()).then(|| super::line_starts(written)).unwrap_or_default();
    for (item, summary) in items.iter().zip(sums) {
        if summary.fns.is_empty() { continue; }
        let text = &src[item.start..item.end];
        if finders.len() == names.len() && !finders.iter().any(|f| {
            f.find_iter(text.as_bytes()).any(|at| {
                // A simple parameter binding must be followed by a colon,
                // possibly after trivia. Body-only reads need no check.
                !statics.is_empty() || text[at + f.needle().len()..].trim_start().starts_with([':', '/'])
            })
        }) { continue; }
        if statics.is_empty() && !text.contains("fn") { continue; }
        let Ok(Some(f)) = parse_fn(src, item) else { continue };
        let first = crate::prep::hoisted_at(marks, item.line).unwrap_or(item.line);
        // A parameter introduces a binding and cannot shadow a static in
        // the same namespace (E0530), even when the static is immutable.
        if let Some(name) = f.sig.params.iter().find_map(|(pat, _)| match pat {
            crate::parse::Pat::Ident(_, _, name, _) if names.contains(name) => Some(name),
            _ => None,
        }) {
            return Some(format!("{first}:1: function parameters cannot shadow statics (`{name}`) (E0530)"));
        }
        if statics.is_empty() { continue; }
        let mut issue = None;
        fn walk(expr: &Expr, check: &mut impl FnMut(&Expr)) {
            check(expr);
            crate::ast_closure::each_child_pub(expr, &mut |child| walk(child, check));
        }
        for stmt in &f.block.stmts {
            let (Stmt::Let(_, _, Some(expr), ..) | Stmt::Expr(expr, _)) = stmt else { continue };
            walk(expr, &mut |x| {
                if issue.is_some() { return; }
                let (place, mutable, method) = match x {
                    Expr::Ref(mutable, place) => (place.as_ref(), *mutable, None),
                    Expr::MethodCall(place, method, ..) => (place.as_ref(), false, Some(method.as_str())),
                    _ => return,
                };
                let Expr::Path(None, p) = crate::acg::strip_paren(place) else { return };
                if p.segs.len() != 1 && !(p.segs.len() == 2 && matches!(p.segs[0].name.as_str(), "crate" | "self")) { return; }
                let Some(seg) = p.segs.last() else { return };
                let Some((_, owner)) = statics.iter().find(|(name, _)| name == &seg.name) else { return };
                // The synchronization methods take &self even when written
                // with dot syntax. Do not infer autoref for arbitrary methods.
                if method.is_some() && !matches!((owner.as_deref(), method),
                    (Some("Mutex"), Some("lock" | "try_lock" | "is_poisoned"))
                    | (Some("RwLock"), Some("read" | "try_read" | "write" | "try_write" | "is_poisoned")))
                { return; }
                let line = first + (p.pos.line as usize).saturating_sub(1);
                let Some(&start) = starts.get(line.saturating_sub(1)) else { return };
                let col = written[start..].chars().take(p.pos.col as usize).map(char::len_utf8).sum::<usize>();
                if written_syntax::level(written, start + col, "static_mut_refs", "rust_2024_compatibility", if edition >= 2024 { 2 } else { 1 }) {
                    let kind = if mutable { "mutable" } else { "shared" };
                    issue = Some(format!("{line}:{}: creating a {kind} reference to mutable static", p.pos.col + 1));
                }
            });
            if issue.is_some() { return issue; }
        }
    }
    None
}
