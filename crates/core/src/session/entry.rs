//! Incremental standalone checks for an independent prefix of a function.
//!
//! A successful check records where an ordinary function begins and the
//! types of its copyable scalar arguments. A later check can factor out
//! a sequence of read-only guards. The original program must still have
//! its *whole* success key. Recheck the prefix with the regular parser and
//! type checker, using the resolved argument and result types. Do not join
//! changes across a binding, control-flow, ownership or macro boundary.

use super::{Analysis, Expr, ItemKind, Key, KeyHasher, Pat, Session, Stmt, Ty};
use crate::key::text_key;

const SCALARS: [&str; 14] = ["", "bool", "u8", "i8", "u16", "i16", "u32", "i32", "u64", "i64", "usize", "isize", "u128", "i128"];
const VEC: u8 = SCALARS.len() as u8;
const MAX_ARGS: usize = 8;
const ROW: usize = 8 + MAX_ARGS + 2 + 4;

fn scalar(ty: Ty) -> u8 {
    match ty {
        Ty::Bool => 1, Ty::U8 => 2, Ty::I8 => 3, Ty::U16 => 4, Ty::I16 => 5,
        Ty::U32 => 6, Ty::I32 => 7, Ty::U64 => 8, Ty::I64 => 9, Ty::Usize => 10,
        Ty::Isize => 11, Ty::U128 => 12, Ty::I128 => 13, _ => 0,
    }
}

fn key(s: &Session) -> Key {
    let mut h = KeyHasher::new();
    h.add("standalone-function-entries-2");
    h.add(&s.chk_file_key());
    h.finish()
}

fn enabled(s: &Session, src: &str) -> bool {
    !s.opts.no_cache && !s.opts.test && (64 * 1024..=2 * 1024 * 1024).contains(&src.len())
        && std::env::var_os("ZUSTC_NO_PROG_CACHE").is_none()
}

pub(super) fn save(s: &mut Session, src: &str, a: &Analysis) {
    if s.prog_path.is_none() || !enabled(s, src) || s.root_file.is_none() {
        return;
    }
    if let Some(bytes) = record::<false>(src, a) {
        s.put(key(s), bytes);
    }
}

/// Only the compressed body image uses relative coordinates. Keep the
/// standalone check table directly searchable as before.
pub(super) fn record<const RELATIVE: bool>(src: &str, a: &Analysis) -> Option<Vec<u8>> {
    let (mut previous, mut index) = (0, 0);
    let mut bytes = vec![0; 16];
    bytes.extend_from_slice(&text_key(src.as_bytes()).to_le_bytes());
    bytes.extend_from_slice(&(src.len() as u32).to_le_bytes());
    let direct = crate::key::after_source(&a.src, src).is_some();
    let mut starts = vec![0];
    if !direct {
        starts.extend(memchr::memchr_iter(b'\n', src.as_bytes()).map(|i| i + 1));
    }
    let lengths = !a.prog.names.iter().zip(&a.prog.item_of).zip(&a.prog.sigs).any(|((name, item), sig)| {
        item.is_some_and(|i| i < a.prog.prelude_from) && matches!(name.rsplit("::").next(), Some("len" | "is_empty"))
            && (sig.trait_of.is_some() || sig.impl_trait.is_some()
                || sig.impl_of.is_none_or(|sid| a.prog.is_prelude_struct(sid)))
    });
    for (sig, item) in a.prog.sigs.iter().zip(&a.prog.item_of) {
        let Some(i) = item.filter(|&i| i < a.prog.prelude_from) else { continue };
        let it = &a.items[i as usize];
        let ret = scalar(sig.ret);
        if ret == 0 || !sig.has_body || sig.is_const || sig.is_extern || sig.is_unsafe || sig.foreign_abi
            || sig.params.len() > MAX_ARGS || !matches!(it.kind, ItemKind::Normal | ItemKind::TraitMember(_) | ItemKind::ImplMember(_))
        {
            continue;
        }
        let mut args = [0; MAX_ARGS];
        for (out, ty) in args.iter_mut().zip(&sig.params) {
            *out = match *ty {
                Ty::Ref(_, Ty::Struct(sid)) if lengths && a.prog.is_prelude_struct(*sid)
                    && a.prog.structs[a.prog.base_of(*sid) as usize].name == "Vec" => VEC,
                other => scalar(other),
            };
        }
        if args == [0; MAX_ARGS] { continue; }
        let start = if direct {
            it.start
        } else if let Some(&start) = starts.get(it.line.wrapping_sub(1)) {
            start
        } else { continue };
        let Some(line) = src.get(start..).and_then(|s| s.split_once('\n')).map(|p| p.0) else { continue };
        let header = line.trim();
        let signature = header.strip_prefix("pub ").unwrap_or(header);
        if !signature.starts_with("fn ") || !header.ends_with('{') || header.len() > 512 { continue; }
        // An inferred opaque result could depend on the body.
        if signature.split_once("->").and_then(|(_, tail)| tail.trim_end_matches('{').split_whitespace().next())
            != Some(SCALARS[ret as usize])
        {
            continue;
        }
        if !direct {
            let Some(made) = a.src[it.start..it.end].lines().next() else { continue };
            // Module flattening can qualify both the function name and
            // its argument types. Allow only that one uniform change.
            if made != header {
                let Some((prefix, _)) = made.strip_prefix("pub ").unwrap_or(made).strip_prefix("fn ")
                    .and_then(|s| s.split_once("__")) else { continue };
                if prefix.is_empty() || !prefix.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
                    || header.contains("__") || made.replace(&format!("{prefix}__"), "") != header
                {
                    continue;
                }
            }
        }
        let pos = start as u32;
        let mut at = (start + line.len() + 1) as u32;
        let (mut offset, mut item) = (pos, i);
        if RELATIVE {
            // Signature order need not be source order.
            offset = pos.wrapping_sub(previous);
            at -= pos;
            item = i.wrapping_sub(index);
            (previous, index) = (pos, i);
        }
        bytes.extend_from_slice(&offset.to_le_bytes());
        bytes.extend_from_slice(&at.to_le_bytes());
        bytes.extend_from_slice(&args);
        bytes.push(ret);
        bytes.push(u8::from(direct));
        bytes.extend_from_slice(&item.to_le_bytes());
    }
    if bytes.len() > 36 && independent_file(src) {
        let sum = text_key(&bytes[16..]);
        bytes[..16].copy_from_slice(&sum.to_le_bytes());
        Some(bytes)
    } else { None }
}

// The source digest covers the whole previous file. Check for lints
// and location-sensitive macros once when recording the entries, rather
// than tokenizing or searching the same text again on every edit.
fn independent_file(src: &str) -> bool {
    if ["deny", "forbid", "expect", "line", "column", "track_caller", "include"].iter().any(|s| {
        memchr::memmem::find(src.as_bytes(), s.as_bytes()).is_some()
    }) {
        let tokens = crate::lexer::tokenize_shared(src.as_bytes());
        let words = tokens.iter().map(|&(_, a, z)| &src[a..z]).collect::<Vec<_>>();
        if words.windows(2).any(|p| matches!(p,
            ["line" | "column" | "include" | "include_str" | "include_bytes", "!"]
            | ["deny" | "expect" | "forbid", "("])) || words.contains(&"track_caller")
        {
            return false;
        }
    }
    true
}

// A header on a line of a macro's definition or invocation is not
// evidence that another line in its input would also be a statement.
// Require ordinary enclosing module, trait or impl blocks. The fast
// path is an item split directly out of an unchanged input.
fn ordinary(src: &str, header: usize, direct: bool) -> bool {
    if direct { return true; }
    let t = crate::lexer::tokenize_shared(src.as_bytes());
    let mut stack = Vec::new();
    let mut open = false;
    for &(_, a, b) in t.iter() {
        if a >= header {
            return a == header && stack.iter().all(|v| *v);
        }
        match &src[a..b] {
            "mod" | "trait" | "impl" => open = true,
            "!" | "#" | "fn" | ";" => open = false,
            tok @ ("{" | "(" | "[") => {
                stack.push(open && tok == "{");
                open = false;
            }
            "}" | ")" | "]" => {
                stack.pop();
                open = false;
            }
            _ => {}
        }
    }
    false
}

fn parameter(expr: &Expr, args: &[(&str, u8)]) -> Option<u8> {
    let Expr::Path(None, path) = expr else { return None };
    let [seg] = path.segs.as_slice() else { return None };
    if path.global || !seg.args.is_empty() || seg.fn_args.is_some() { return None; }
    args.iter().find(|x| x.0 == seg.name).map(|x| x.1)
}

// No assignment, binding, call to user code, propagation or borrow
// that could reach the old body. A vector is only observed through
// its length; never move the reference or inspect the element type.
fn independent(expr: &Expr, args: &[(&str, u8)]) -> bool {
    match expr {
        Expr::Paren(inner) => independent(inner, args),
        Expr::Binary(op, x, y, _) if matches!(op.as_str(), "==" | "!=" | "<" | ">" | "<=" | ">=" | "&&" | "||") => {
            independent(x, args) && independent(y, args)
        }
        Expr::Lit(n, _) => matches!(n.as_str(), "true" | "false") || n.bytes().all(|c| c.is_ascii_digit()),
        Expr::MethodCall(x, name, generics, values, _) => {
            matches!(name.as_str(), "len" | "is_empty") && generics.is_empty() && values.is_empty()
                && parameter(x, args) == Some(VEC)
        }
        _ => parameter(expr, args).is_some_and(|x| x != 0 && x < VEC),
    }
}

fn prefix(header: &str, addition: &str, row: &[u8]) -> Option<String> {
    use crate::parse::{ItemKind::Fn, parse_file};
    if !header.bytes().all(|b| b" \t,()&{}<>:_-".contains(&b) || b.is_ascii_alphanumeric())
        || header.matches('{').count() != 1 || header.contains('}')
        || !addition.bytes().all(|b| b" \t\n\r.(){};_=!<>&|".contains(&b) || b.is_ascii_alphanumeric())
        || !addition.trim_end().ends_with(['}', ';']) || addition.matches('(').count() > 64
    {
        return None;
    }
    // Do not allow the insertion to close the original function or
    // leave an open expression for its unchanged first statement.
    let mut stack = Vec::new();
    for c in addition.bytes() {
        match c {
            b'{' => stack.push(b'}'),
            b'(' => stack.push(b')'),
            b'}' | b')' if stack.pop() != Some(c) => return None,
            _ => {}
        }
    }
    if !stack.is_empty() { return None; }
    let file = parse_file(&format!("{header}\n{addition}}}")).ok()?;
    let [item] = file.items.as_slice() else { return None };
    let Fn(sig, Some(block)) = &item.kind else { return None };
    let offset = usize::from(sig.recv.is_some());
    let mut params = Vec::new();
    let mut args = Vec::new();
    for (i, (pat, _)) in sig.params.iter().enumerate() {
        let Pat::Ident(false, _, name, None) = pat else { return None };
        let &ty = row.get(8..8 + MAX_ARGS)?.get(i + offset)?;
        if ty == 0 { continue; }
        let spelling = if ty == VEC { "&Vec<u8>" } else { SCALARS.get(ty as usize)? };
        args.push((name.as_str(), ty));
        params.push(format!("{name}: {spelling}"));
    }
    if block.stmts.is_empty() || !block.stmts.iter().all(|stmt| {
        let Stmt::Expr(Expr::If(cond, yes, None), _) = stmt else { return false };
        let [Stmt::Expr(Expr::Return(Some(value), _), _)] = yes.stmts.as_slice() else { return false };
        independent(cond, &args) && independent(value, &args)
    }) {
        return None;
    }
    let ret = SCALARS.get(row[8 + MAX_ARGS] as usize)?;
    Some(format!("fn __zust_entry({}) -> {ret} {{\n{addition}loop {{}}\n}}\nfn main() {{}}\n", params.join(", ")))
}

fn word(b: &[u8]) -> usize {
    u32::from_le_bytes(b[..4].try_into().unwrap()) as usize
}

pub(super) struct Edit<'a> {
    pub item: usize,
    pub text: &'a str,
    pub original: String,
    unit: String,
}

pub(super) fn insertion<'a, const RELATIVE: bool>(bytes: &[u8], src: &'a str, checked: impl Fn(&str) -> bool) -> Option<Edit<'a>> {
    let (head, rows) = bytes.split_at_checked(36)?;
    let len = word(&head[32..]);
    let delta = src.len().checked_sub(len)?;
    if !(1..=2048).contains(&delta) || head[..16] != text_key(&bytes[16..]).to_le_bytes() {
        return None;
    }
    // Reject ambiguous edits cheaply. The digest of *all* remaining
    // bytes and the caller's success key establish which cut is valid.
    let mut candidates = 0;
    let (mut position, mut index) = (0u32, 0u32);
    for row in rows.chunks_exact(ROW) {
        let (mut start, mut at) = (word(row), word(&row[4..]));
        let mut item = word(&row[ROW - 4..]);
        if RELATIVE {
            position = position.wrapping_add(start as u32);
            index = index.wrapping_add(item as u32);
            start = position as usize;
            at = start.checked_add(at)?;
            item = index as usize;
        }
        if at > len || src.as_bytes().get(at + delta - 1) != Some(&b'\n') { continue; }
        let Some(add) = src.get(at..at + delta) else { continue };
        if !add.trim_start().starts_with("if") { continue; }
        candidates += 1;
        if candidates > 8 { return None; }
        let mut old = String::with_capacity(len);
        old.push_str(&src[..at]);
        old.push_str(&src[at + delta..]);
        if head[16..32] != text_key(old.as_bytes()).to_le_bytes() { continue; }
        let first = old[at..].trim_start().as_bytes().first()?;
        let header = old.get(start..at)?.trim_start();
        if !first.is_ascii_alphabetic() || !checked(&old)
            || !ordinary(&old, at - header.len(), row[ROW - 5] == 1)
        {
            return None;
        }
        return Some(Edit { item, text: add, unit: prefix(header.trim_end(), add, row)?, original: old });
    }
    None
}

impl Session {
    /// Only after loading a single-file crate. The caller checks the
    /// original success key, including all CLI and environment inputs.
    pub fn standalone_prefix_hit(&self, src: &str, checked: impl Fn(&str) -> bool) -> bool {
        if !enabled(self, src) { return false; }
        let Some(edit) = self.disk.get(key(self)).and_then(|data| insertion::<false>(data, src, checked)) else { return false };
        self.valid_entry(&edit)
    }

    pub(super) fn valid_entry(&self, edit: &Edit<'_>) -> bool {
        let mut probe = Session::new(super::Options {
            exits_after: false, no_cache: true, jobs: 1, ..self.opts.clone()
        });
        probe.check(&edit.unit).is_empty()
    }
}
