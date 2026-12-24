//! A naked function owns its complete entry sequence. Do not lower its
//! signature as a Rust body or synthesize a VaList for it.
use super::*;
use crate::parse::{Expr, Stmt};
use crate::macro_text::{split_top, strip_delims};

pub struct NakedBody {
    pub text: String,
    pub symbols: Vec<String>,
}

pub(super) fn compile(prog: &Program, sig: &FnSig, f: &ItemFn, line_base: u32) -> R<(Compiled, Vec<u32>)> {
    let bad = || "expected a single naked_asm! in a naked function".to_owned();
    let [Stmt::Expr(Expr::Macro(path, group, _), _)] = f.block.stmts.as_slice() else { return Err(bad()) };
    if path.segs.last().is_none_or(|s| s.name != "naked_asm") { return Err(bad()); }
    if prog.target != crate::target::Target::X86_64Linux { return Err("naked functions require x86-64 Linux".into()); }
    let mut lines = Vec::new();
    let mut ids = vec![];
    let mut symbols = vec![];
    for part in split_top(strip_delims(group).ok_or_else(bad)?, ",").ok_or_else(bad)? {
        let part = part.trim();
        if part.is_empty() { continue; }
        if let Some(path) = part.strip_prefix("sym ") {
            let Expr::Path(None, p) = crate::parse::parse_expr(path)? else { return Err("expected function path for sym".into()) };
            let Some(id) = prog.fn_by_p(&PPath::of(&p), sig.impl_of) else { return Err(format!("unknown function `{path}`")) };
            if prog.sigs[id as usize].is_generic() { return Err("generic naked assembly symbol is not supported".into()); }
            ids.push(id);
            symbols.push(sym_name('f', id));
        } else if let Ok(Expr::Lit(lit, _)) = crate::parse::parse_expr(part)
            && let Some((false, bytes)) = crate::lit::str_lit(&lit)
            && ids.is_empty()
        {
            lines.push(String::from_utf8(bytes).map_err(|_| bad())?);
        } else { return Err("unsupported operand in naked assembly".into()); }
    }
    let mut text = lines.join("\n");
    for i in 0..ids.len() {
        let label = format!("__zust_sym_{i}");
        if !text.contains("{}") { return Err("unused naked assembly operand".into()); }
        text = text.replacen("{}", &label, 1);
    }
    for line in text.lines().map(str::trim).filter(|s| !s.is_empty()) {
        let label = line.strip_suffix(':').is_some_and(|s| s.starts_with(".L") && s.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.')));
        if !label && (!line.as_bytes()[0].is_ascii_alphabetic() || !line.bytes().all(|c|
            c.is_ascii_alphanumeric() || b" \t.,[]+-*_".contains(&c)))
        { return Err("expected an instruction or local label in naked assembly".into()); }
    }
    if text.trim().is_empty() { return Err(bad()); }
    Ok((Compiled {
        naked: Some(Box::new(NakedBody { text, symbols })), va_start: None,
        rec: crate::ir::Recorder::new(vec![], vec![]), late: vec![], datas: vec![], data_relocs: vec![],
        data_syms: vec![], vtables: vec![], infos: vec![], loc_used: false, loc_trap: None, line_base,
    }, ids))
}
