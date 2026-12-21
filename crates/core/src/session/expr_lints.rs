//! Denied expression lints that need the context of the enclosing statement.
use super::{SrcItem, parse_fn, written_syntax};
use crate::parse::{Block, Expr, Pos, Stmt, expr_pos};

const DANGLING: &str = "dangling_pointers_from_temporaries";
const OLD_DANGLING: &str = "temporary_cstring_as_ptr";
const RECURSION: &str = "unconditional_recursion";
const MAP: &str = "map_unit_fn";
const FALLIBLE: &str = "for_loops_over_fallibles";

pub(super) fn check(src: &str, written: &str, items: &[SrcItem], marks: &[(usize, usize)]) -> Option<String> {
    if ![DANGLING, OLD_DANGLING, MAP, FALLIBLE, RECURSION].iter().any(|lint| written.contains(lint)) {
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
