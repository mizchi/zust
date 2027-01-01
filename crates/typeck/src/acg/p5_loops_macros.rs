use super::*;
use crate::fxhash::FxSet as HashSet;

use crate::acg::clif::MemFlagsData;
use crate::parse::{Block as PBlock, Expr, GArg, Pat, Path, Stmt, TokKind, tokenize};
use crate::types::{Ty, intern};

/// Symbol namespaces of anonymous data / statics / vtables (the same numbers as codegen.rs)
pub const NS_DATA: u32 = 1;
pub const NS_STATIC: u32 = 2;
pub const NS_VTABLE: u32 = 3;

// --- Text of macro tokens (in place of syn's ToTokens) -----------------------

pub(crate) use crate::macro_text::lit_macro_text;
use crate::macro_text::{macro_arg_texts, split_top, strip_delims, tokens_text};

pub(super) struct AsmOperand {
    name: Option<String>,
    inout: bool,
    discard: bool,
    byte_register: bool,
    xmm_register: bool,
    pub(super) value: Expr,
    pub(super) split: Option<Box<Expr>>,
}

pub(super) enum SyscallOutput {
    Tied,
    Split(Box<Expr>),
}

#[derive(Clone, Copy)]
pub(super) enum X86Transfer {
    Load,
    Store,
    PortIn,
    PortOut,
}

impl X86Transfer {
    pub(super) fn has_output(self) -> bool {
        matches!(self, Self::Load | Self::PortIn)
    }
}

pub(super) enum AsmEffect {
    Barrier,
    LockedNot(clif::Type),
    ScalarSqrt(Ty),
    ScalarFma(Ty),
    AccumulatorCall { width: u32, input: bool },
    LinuxSyscall { registers: Vec<usize>, output: Option<SyscallOutput> },
    X86Transfer { transfer: X86Transfer, width: u32 },
    ConditionalMove {
        nonzero: bool,
        comparison_bits: Option<u32>,
        move_bits: u32,
    },
}

/// A single x86 call with a tied or split accumulator. All other register
/// combinations fall through to the unsupported assembly diagnostic.
fn parse_accumulator_call(parts: &[String], base: Sp) -> Option<(AsmEffect, Vec<AsmOperand>)> {
    let [_, target, data] = parts else { return None };
    let target = target.trim();
    let parse = |text: &str| crate::parse::parse_expr_at(text.trim(), base).ok();
    let callee = if let Some(path) = target.strip_prefix("sym ") {
        let path = parse(path)?;
        if !matches!(&path, Expr::Path(..)) { return None }
        path
    } else {
        let tokens = tokenize(target).ok()?;
        let [dir, open, reg, close, first, ..] = tokens.as_slice() else { return None };
        if dir.text != "in" || open.text != "(" || reg.text != "reg" || close.text != ")" { return None }
        parse(&target[first.lo as usize..])?
    };
    let tokens = tokenize(data).ok()?;
    let [dir, open, reg, close, first, ..] = tokens.as_slice() else { return None };
    if open.text != "(" || close.text != ")" { return None }
    let input = match dir.text.as_str() { "inout" => true, "out" => false, _ => return None };
    let width = match reg.text.as_str() { "\"rax\"" => 64, "\"al\"" => 8, _ => return None };
    let tail = &data[first.lo as usize..];
    let (value, split) = if let Some((src, dest)) = tail.split_once("=>") {
        if !input { return None }
        (parse(src)?, Some(Box::new(parse(dest)?)))
    } else { (parse(tail)?, None) };
    let operand = |value, inout, split| AsmOperand {
        value, inout, split, name: None, discard: false, xmm_register: false, byte_register: false,
    };
    Some((AsmEffect::AccumulatorCall { width, input }, vec![operand(callee, false, None), operand(value, input, split)]))
}

fn parse_linux_syscall(
    parts: &[String], source: &str, mut offset: usize, base: crate::parse::Pos,
) -> Option<(AsmEffect, Vec<AsmOperand>)> {
    const REGISTERS: &[&str] = &["\"rax\"", "\"rdi\"", "\"rsi\"", "\"rdx\"", "\"r10\"", "\"r8\"", "\"r9\""];
    const NOSTACK: u8 = 1;
    const PRESERVES_FLAGS: u8 = 2;
    const READONLY: u8 = 4;
    const NORETURN: u8 = 8;
    let [instruction, parts @ ..] = parts else { return None };
    offset += instruction.len() + 1;
    let (ud2, parts) = match parts.split_first() {
        Some((trap, rest)) if trap.trim() == "\"ud2\"" => {
            offset += trap.len() + 1;
            (true, rest)
        }
        _ => (false, parts),
    };
    let mut registers = Vec::new();
    let mut operands = Vec::new();
    let mut output = None;
    let mut clobbers = 0u32;
    let mut options = 0u8;
    for (index, part) in parts.iter().enumerate() {
        let start = offset;
        offset += part.len() + 1;
        if part.trim().is_empty() && index + 1 == parts.len() {
            break;
        }
        let tokens = tokenize(part).ok()?;
        let [direction, open, inner @ .., last] = tokens.as_slice() else { return None };
        if open.text != "(" {
            return None;
        }
        if direction.text == "options" {
            if last.text != ")" {
                return None;
            }
            for entry in inner.chunks(2) {
                let bit = match entry[0].text.as_str() {
                    "nostack" => NOSTACK,
                    "preserves_flags" => PRESERVES_FLAGS,
                    "readonly" => READONLY,
                    "noreturn" => NORETURN,
                    _ => return None,
                };
                if options & bit != 0 || entry.get(1).is_some_and(|t| t.text != ",") {
                    return None;
                }
                options |= bit;
            }
            continue;
        }
        let [register, close, tail @ ..] = inner else { return None };
        if close.text != ")" {
            return None;
        }
        let register = register.text.as_str();
        if matches!(direction.text.as_str(), "out" | "lateout") {
            let bit = match register {
                "\"rcx\"" => 1,
                "\"r11\"" => 2,
                "\"r9\"" => 4,
                _ => {
                    let xmm = register.strip_prefix("\"xmm")?.strip_suffix('"')?.parse::<u32>().ok()?;
                    if xmm >= 16 {
                        return None;
                    }
                    1 << (3 + xmm)
                }
            };
            if !tail.is_empty() || last.text != "_" || clobbers & bit != 0 {
                return None;
            }
            clobbers |= bit;
            continue;
        }
        let slot = REGISTERS.iter().position(|&name| name == register)?;
        if registers.contains(&slot) {
            return None;
        }
        let read = |from: usize, to: usize| {
            let pos = crate::parse::pos_at(source, start + from, base);
            crate::parse::parse_expr_at(&part[from..to], pos).ok()
        };
        let expr_start = tail.first().unwrap_or(last).lo as usize;
        let value = match direction.text.as_str() {
            "in" if slot != 0 || ud2 => read(expr_start, part.len())?,
            "inout" | "inlateout" if slot == 0 && !ud2 => {
                let mut depth = 0i32;
                let arrow = tail.windows(2).position(|t| {
                    match t[0].kind {
                        TokKind::Open => depth += 1,
                        TokKind::Close => depth -= 1,
                        _ => {}
                    }
                    depth == 0 && t[0].text == "=" && t[1].text == ">"
                });
                if let Some(arrow) = arrow {
                    let out_start = tail.get(arrow + 2).unwrap_or(last).lo as usize;
                    output = Some(SyscallOutput::Split(Box::new(read(out_start, part.len())?)));
                    read(expr_start, tail[arrow].lo as usize)?
                } else {
                    output = Some(SyscallOutput::Tied);
                    read(expr_start, part.len())?
                }
            }
            _ => return None,
        };
        registers.push(slot);
        operands.push(AsmOperand {
            split: None, name: None, inout: false, discard: false, byte_register: false, xmm_register: false, value,
        });
    }
    if !registers.contains(&0) || options & NOSTACK == 0 || (options & NORETURN != 0) != ud2
        || ud2 && (clobbers != 0 || options & (PRESERVES_FLAGS | READONLY) != 0)
        || !ud2 && (clobbers & 3 != 3 || output.is_none())
        || clobbers & 4 != 0 && registers.contains(&6)
    {
        return None;
    }
    Some((AsmEffect::LinuxSyscall { registers, output }, operands))
}

/// Parse x86 moves through a register address and the immediate-width DX/AX port instructions.
fn parse_x86_transfer(
    parts: &[String], source: &str, offset: usize, base: crate::parse::Pos,
) -> Option<(AsmEffect, Vec<AsmOperand>)> {
    let [template, first, second, rest @ ..] = parts else { return None };
    let template_text = template.trim().strip_prefix('"')?.strip_suffix('"')?;
    let mut words = template_text.split_ascii_whitespace();
    let instruction = words.next()?;
    let destination = words.next()?.strip_suffix(',')?;
    let operand = words.next()?;
    if words.next().is_some() {
        return None;
    }
    let (transfer, written) = match (instruction, destination, operand) {
        ("mov", data, "[{}]") => (X86Transfer::Load, data),
        ("mov", "[{}]", data) => (X86Transfer::Store, data),
        ("in", data, "dx") => (X86Transfer::PortIn, data),
        ("out", "dx", data) => (X86Transfer::PortOut, data),
        _ => return None,
    };
    let is_port = matches!(transfer, X86Transfer::PortIn | X86Transfer::PortOut);
    let (width, register) = match (is_port, written) {
        (false, "{}") => (8, "reg_byte"),
        (false, "{:x}") => (16, "reg"),
        (false, "{:e}") => (32, "reg"),
        (false, "{:r}") => (64, "reg"),
        (true, "al") => (8, "\"al\""),
        (true, "ax") => (16, "\"ax\""),
        (true, "eax") => (32, "\"eax\""),
        _ => return None,
    };
    let rest = if rest.last().is_some_and(|part| part.trim().is_empty()) { &rest[..rest.len() - 1] } else { rest };
    if let [options] = rest {
        let tokens = tokenize(options).ok()?;
        let [operator, open, entries @ .., close] = tokens.as_slice() else { return None };
        if operator.text != "options" || open.text != "(" || close.text != ")" {
            return None;
        }
        for entry in entries.chunks(2) {
            if !(matches!(entry[0].text.as_str(), "nostack" | "preserves_flags") || is_port && entry[0].text == "nomem"
                || !is_port && transfer.has_output() && entry[0].text == "readonly")
                || entry.get(1).is_some_and(|token| token.text != ",")
            {
                return None;
            }
        }
    } else if !rest.is_empty() {
        return None;
    }

    let operand_at = |text: &str, offset, direction, register| {
        let tokens = tokenize(text).ok()?;
        let [dir, open, reg, close, value, ..] = tokens.as_slice() else { return None };
        if dir.text != direction || open.text != "(" || reg.text != register || close.text != ")" {
            return None;
        }
        let start = value.lo as usize;
        let at = crate::parse::pos_at(source, offset + start, base);
        let value = crate::parse::parse_expr_at(&text[start..], at).ok()?;
        Some(AsmOperand { split: None, name: None, inout: false, discard: false, byte_register: false, xmm_register: false, value })
    };
    let first_offset = offset + template.len() + 1;
    let second_offset = first_offset + first.len() + 1;
    let (address, data) = if matches!(transfer, X86Transfer::Load) {
        (operand_at(second, second_offset, "in", "reg")?, operand_at(first, first_offset, "out", register)?)
    } else {
        let address_register = if is_port { "\"dx\"" } else { "reg" };
        let data_direction = if transfer.has_output() { "out" } else { "in" };
        (operand_at(first, first_offset, "in", address_register)?, operand_at(second, second_offset, data_direction, register)?)
    };
    Some((AsmEffect::X86Transfer { transfer, width }, vec![address, data]))
}

/// The type of an x86 `lock not` memory operand addressed by the macro's only register.
fn asm_locked_not(template: &str) -> Option<clif::Type> {
    let mut words = template.split_ascii_whitespace();
    if words.next()? != "lock" || words.next()? != "not" {
        return None;
    }
    let ty = match words.next()? {
        "byte" => types::I8,
        "word" => types::I16,
        "dword" => types::I32,
        "qword" => types::I64,
        _ => return None,
    };
    if words.next()? != "ptr" {
        return None;
    }
    let register = words.next()?.strip_prefix("[{")?.strip_suffix("}]")?;
    (words.next().is_none() && !register.contains(['{', '}', ':'])).then_some(ty)
}

/// Whether each register operand is mentioned by a template placeholder. Escaped braces are literal text.
fn asm_operands_used(templates: &[String], operands: &[AsmOperand]) -> Option<()> {
    let mut used = vec![false; operands.len()];
    let mut implicit = 0;
    for template in templates {
        let mut rest = template.as_str();
        while let Some(i) = rest.find(['{', '}']) {
            rest = &rest[i..];
            if rest.starts_with("{{") || rest.starts_with("}}") {
                rest = &rest[2..];
                continue;
            }
            let close = rest.strip_prefix('{')?.find('}')? + 1;
            let reference = &rest[1..close];
            let name = match reference.split_once(':') {
                Some((name, modifier)) if matches!(modifier, "l" | "x" | "e" | "r") => name,
                Some(_) => return None,
                None => reference,
            };
            let idx = if name.is_empty() {
                let idx = implicit;
                implicit += 1;
                idx
            } else if let Ok(idx) = name.parse::<usize>() {
                idx
            } else {
                operands.iter().position(|operand| operand.name.as_deref() == Some(name))?
            };
            if name.is_empty() || name.as_bytes()[0].is_ascii_digit() {
                if operands.get(idx)?.name.is_some() {
                    return None;
                }
            }
            *used.get_mut(idx)? = true;
            rest = &rest[close + 1..];
        }
    }
    used.iter().all(|&v| v).then_some(())
}

/// The supported x86 register forms of `test` or `xor` followed by a conditional move.
fn asm_conditional_move(
    templates: &[String], operands: &[AsmOperand],
) -> Option<AsmEffect> {
    let [compare, move_] = templates else { return None };
    if operands.iter().any(|operand| operand.name.is_some()) {
        return None;
    }
    let mut words = move_.split_ascii_whitespace();
    let nonzero = match words.next()? {
        "cmovnz" | "cmovne" => true,
        "cmovz" | "cmove" => false,
        _ => return None,
    };
    let dest = words.next()?;
    let source = words.next()?;
    if words.next().is_some() {
        return None;
    }

    let mut words = compare.split_ascii_whitespace();
    let comparison_bits = match (words.next()?, words.next()?, words.next()?) {
        ("test", "{0},", "{0}") => None,
        ("xor", "{0:x},", "{1:x}") => Some(16),
        ("xor", "{0:e},", "{1:e}") => Some(32),
        ("xor", "{0:r},", "{1:r}") => Some(64),
        _ => return None,
    };
    if words.next().is_some() {
        return None;
    }

    let input = |operand: &AsmOperand| !operand.inout && !operand.discard && !operand.byte_register;
    let output = |operand: &AsmOperand| operand.inout && !operand.discard && !operand.byte_register;
    let move_bits = match (comparison_bits, operands) {
        (None, [test, target, new]) if test.byte_register && !test.inout && !test.discard
            && output(target) && input(new) =>
        {
            match (dest, source) {
                ("{1:x},", "{2:x}") => 16,
                ("{1:e},", "{2:e}") => 32,
                ("{1:r},", "{2:r}") => 64,
                _ => return None,
            }
        }
        (Some(_), [lhs, rhs, target, new]) if lhs.discard && !lhs.byte_register
            && input(rhs) && output(target) && input(new) =>
        {
            match (dest, source) {
                ("{2:x},", "{3:x}") => 16,
                ("{2:e},", "{3:e}") => 32,
                ("{2:r},", "{3:r}") => 64,
                _ => return None,
            }
        }
        _ => return None,
    };
    Some(AsmEffect::ConditionalMove { nonzero, comparison_bits, move_bits })
}

/// The scalar x86 floating-point instructions with a tied first operand.
fn asm_scalar_float(templates: &[String], operands: &[AsmOperand]) -> Option<AsmEffect> {
    let [template] = templates else { return None };
    let (instruction, written) = template.trim().split_once(char::is_whitespace)?;
    let names: Vec<_> = operands.iter().enumerate().map(|(index, operand)| {
        let name = operand.name.clone().unwrap_or_else(|| index.to_string());
        format!("{{{name}}}")
    }).collect();
    let references: Vec<_> = written.split(',').map(str::trim).collect();
    if operands.iter().enumerate().any(|(index, operand)| !operand.xmm_register || operand.discard || operand.inout != (index == 0)) {
        return None;
    }
    match (instruction, names.as_slice(), references.as_slice()) {
        ("sqrtss" | "sqrtsd", [x], [destination, source]) if destination == x && source == x => {
            Some(AsmEffect::ScalarSqrt(if instruction == "sqrtss" { Ty::F32 } else { Ty::F64 }))
        }
        ("vfmadd213ss" | "vfmadd213sd", [x, y, z], [destination, a, b]) if destination == x && a == y && b == z => {
            Some(AsmEffect::ScalarFma(if instruction.ends_with("ss") { Ty::F32 } else { Ty::F64 }))
        }
        ("vfmaddss" | "vfmaddsd", [x, y, z], [destination, a, b, c]) if destination == x && a == x && b == y && c == z => {
            Some(AsmEffect::ScalarFma(if instruction.ends_with("ss") { Ty::F32 } else { Ty::F64 }))
        }
        _ => None,
    }
}

fn asm_comment(template: &str) -> bool {
    let mut rest = template.trim();
    while !rest.is_empty() {
        rest = match rest.strip_prefix("/*") {
            Some(comment) => {
                let Some(end) = comment.find("*/") else { return false };
                &comment[end + 2..]
            }
            // (zeroize uses "# {}" as a compiler barrier)
            None if rest.starts_with('#') || rest.starts_with("//") => rest.find('\n').map_or("", |i| &rest[i..]),
            None => return false,
        }.trim();
    }
    true
}

/// Parse supported inline assembly with `reg` inputs and tied register outputs.
pub(super) fn parse_asm(g: &str, base: crate::parse::Pos) -> Option<(AsmEffect, Vec<AsmOperand>)> {
    let inner = strip_delims(g)?;
    let parts = split_top(inner, ",")?;
    if parts.first().is_some_and(|template| template.trim() == "\"call {}\"") {
        return parse_accumulator_call(&parts, base);
    }
    if parts.first().is_some_and(|template| template.trim() == "\"syscall\"") {
        return parse_linux_syscall(&parts, g, g.find(inner)?, base);
    }
    if parts.first().is_some_and(|template| template.trim().strip_prefix('"')
        .is_some_and(|text| text.starts_with("mov ") || text.starts_with("in ") || text.starts_with("out ")))
        && let Some(transfer) = parse_x86_transfer(&parts, g, g.find(inner)?, base)
    {
        return Some(transfer);
    }
    let mut templates = vec![];
    let mut operands: Vec<AsmOperand> = vec![];
    let mut options = vec![];
    let mut offset = g.find(inner)?;
    let mut template_done = false;
    for (index, part) in parts.iter().enumerate() {
        let original = offset;
        offset += part.len() + 1;
        let trimmed = part.trim();
        if trimmed.is_empty() {
            if index + 1 != parts.len() {
                return None;
            }
            continue;
        }
        if matches!(trimmed.as_bytes().first(), Some(b'"' | b'r'))
            && let Some(template) = crate::parse::parse_expr(trimmed).ok().as_ref().and_then(str_lit)
        {
            if template_done {
                return None;
            }
            templates.push(template);
            continue;
        }
        if templates.is_empty() {
            return None;
        }
        template_done = true;
        let toks = tokenize(part).ok()?;
        let k = if toks.len() > 2 && toks[0].kind == TokKind::Ident && toks[1].text == "=" { 2 } else { 0 };
        let dir = toks.get(k)?.text.as_str();
        if dir == "options" && k == 0 {
            let [_, open, list @ .., close] = toks.as_slice() else { return None };
            if open.text != "(" || close.text != ")" {
                return None;
            }
            for entry in list.chunks(2) {
                let option = entry[0].text.as_str();
                if !matches!(option, "nomem" | "readonly" | "nostack" | "preserves_flags" | "pure")
                    || entry.get(1).is_some_and(|t| t.text != ",") || options.contains(&option.to_owned())
                {
                    return None;
                }
                options.push(option.to_owned());
            }
            continue;
        }
        let inout = match dir {
            "in" => false,
            "inout" | "inlateout" => true,
            _ => return None,
        };
        let name = (k == 2).then(|| toks[0].text.clone());
        if operands.iter().any(|operand| operand.name.is_some() && (name.is_none() || operand.name == name)) {
            return None;
        }
        if toks.get(k + 1)?.text != "(" || toks.get(k + 3)?.text != ")" {
            return None;
        }
        let (byte_register, xmm_register) = match toks.get(k + 2)?.text.as_str() {
            "reg" => (false, false),
            "reg_byte" => (true, false),
            "xmm_reg" => (false, true),
            _ => return None,
        };
        let expression = toks.get(k + 4..)?;
        let from = expression.first()?.lo as usize;
        let (end, discard, split) = match expression.windows(2).position(|pair| pair[0].text == "=" && pair[1].text == ">") {
            Some(arrow) if inout => {
                let output = expression.get(arrow + 2)?;
                let discard = output.text == "_" && expression.len() == arrow + 3;
                let split = if discard {
                    None
                } else {
                    let start = output.lo as usize;
                    let at = crate::parse::pos_at(g, original + start, base);
                    Some(Box::new(crate::parse::parse_expr_at(&part[start..], at).ok()?))
                };
                (expression[arrow].lo as usize, discard, split)
            }
            Some(_) => return None,
            None => (part.len(), false, None),
        };
        let at = crate::parse::pos_at(g, original + from, base);
        let value = crate::parse::parse_expr_at(&part[from..end], at).ok()?;
        operands.push(AsmOperand { name, inout, discard, byte_register, xmm_register, value, split });
    }
    if templates.is_empty() || options.iter().any(|x| x == "nomem") && options.iter().any(|x| x == "readonly") {
        return None;
    }
    asm_operands_used(&templates, &operands)?;

    let effect = if operands.iter().any(|operand| operand.xmm_register) {
        if !options.iter().any(|option| option == "pure") || !options.iter().any(|option| option == "nomem") {
            return None;
        }
        asm_scalar_float(&templates, &operands)?
    } else if let Some(effect) = asm_conditional_move(&templates, &operands) {
        if options.iter().any(|x| x == "preserves_flags")
            || !options.iter().any(|x| x == "pure") || !options.iter().any(|x| x == "nomem")
        {
            return None;
        }
        effect
    } else {
        // (`pure` only of a comment that writes back what it reads, constant_time_eq's optimizer_hide, `asm!("/* {0} */",
        // inlateout(reg) value, options(pure, nomem, ..))`: the value as it was. rustc wants an output of a pure one)
        let pure = options.iter().any(|x| x == "pure");
        let pure_barrier = templates.iter().all(|template| asm_comment(template)) && operands.iter().any(|operand| operand.inout);
        if operands.iter().any(|operand| operand.discard || operand.byte_register) || pure && !pure_barrier {
            return None;
        }
        if let [template] = templates.as_slice()
            && let Some(ty) = asm_locked_not(template)
        {
            if !matches!(operands.as_slice(), [operand] if !operand.inout)
                || options.iter().any(|x| x == "nomem" || x == "readonly")
            {
                return None;
            }
            AsmEffect::LockedNot(ty)
        } else if templates.iter().all(|template| asm_comment(template)) {
            AsmEffect::Barrier
        } else {
            return None;
        }
    };
    if !matches!(effect, AsmEffect::Barrier) && operands.iter().any(|o| o.split.is_some()) {
        return None;
    }
    Some((effect, operands))
}

/// The text of `stringify!(tokens)` / `concat!("a", 1, 'c', true, stringify!(x))`, unquoted
/// The contents, if the expression is a string literal
fn str_lit(e: &Expr) -> Option<String> {
    match e {
        Expr::Lit(t, _) => match lit::lit(t) {
            Some(Lit::Str(s)) => Some(s),
            _ => None,
        },
        _ => None,
    }
}

fn let_stmt(name: &str, init: Expr) -> Stmt {
    Stmt::Let(Pat::Ident(false, false, name.to_string(), None), None, Some(init), None, Default::default())
}

/// The std trait whose method a comparison method's name is, of those whose impls (std's for primitives, a derive's)
/// have no fn the path could name: `eq` and `ne` of PartialEq, `partial_cmp`, `lt`, `le`, `gt` and `ge` of
/// PartialOrd, `cmp`, `max` and `min` of Ord
fn std_cmp_trait(name: &str) -> Option<&'static str> {
    Some(match name {
        "eq" | "ne" => "PartialEq",
        "partial_cmp" | "lt" | "le" | "gt" | "ge" => "PartialOrd",
        "cmp" | "max" | "min" => "Ord",
        _ => return None,
    })
}

/// An integer, a float, `bool` or `char`: a type whose `From` impls are std's only
fn scalar(t: Ty) -> bool {
    t.is_int() || t.is_float() || matches!(t, Ty::Bool | Ty::Char)
}

/// std's lossless `From` impls among the integers, floats, bool and char (`impl From<u8> for u32`, `From<i16> for
/// i64`, `From<u32> for i64`, `From<bool> for u8`, `From<char> for u32`, `From<u8> for char`, `From<f32> for f64`,
/// `From<u16> for f32`, `From<u32> for f64`): usize takes u8 and u16, isize i8, i16 and u8, and neither converts into
/// another integer or a float
fn std_int_from(from: Ty, to: Ty) -> bool {
    let width = |t: Ty| match t {
        Ty::I8 | Ty::U8 => 8,
        Ty::I16 | Ty::U16 => 16,
        Ty::I32 | Ty::U32 => 32,
        Ty::I64 | Ty::U64 => 64,
        Ty::I128 | Ty::U128 => 128,
        _ => 0,
    };
    match (from, to) {
        (Ty::Bool, t) => t.is_int() || t.is_float(),
        (Ty::Char, t) => matches!(t, Ty::U32 | Ty::U64 | Ty::U128),
        (Ty::F32, Ty::F64) => true,
        (f, Ty::F32) => matches!(f, Ty::I8 | Ty::U8 | Ty::I16 | Ty::U16),
        (f, Ty::F64) => matches!(f, Ty::I8 | Ty::U8 | Ty::I16 | Ty::U16 | Ty::I32 | Ty::U32),
        (Ty::U8, Ty::Char) => true,
        (f, Ty::Usize) => matches!(f, Ty::U8 | Ty::U16),
        (f, Ty::Isize) => matches!(f, Ty::I8 | Ty::I16 | Ty::U8),
        (f, t) => width(f) > 0 && width(f) < width(t) && (t.signed() || !f.signed()),
    }
}

/// A value path no reading answers, named as written, as rustc's E0425 / E0433 name theirs: ``cannot find value
/// `core::char::REPLACEMENT_CHARACTER` (unsupported path)`` (#265). `<T as Tr>::C` keeps its qualified self (the
/// trait's path is the segments before the last). Made only here, on the error, so the readings above pay nothing
#[cold]
#[inline(never)]
fn unsupported_path<T>(q: Option<&crate::parse::Ty>, p: &Path) -> R<T> {
    let path = match (q, p.segs.split_last()) {
        (Some(q), Some((last, []))) => format!("<{}>::{}", crate::parse::ty_text(q), last.name),
        (Some(q), Some((last, tr))) => {
            let tr = Path { call_origin: None, global: p.global, segs: tr.to_vec(), pos: p.pos };
            format!("<{} as {}>::{}", crate::parse::ty_text(q), crate::parse::path_text(&tr), last.name)
        }
        _ => crate::parse::path_text(p),
    };
    err(SP, format!("cannot find value `{path}` (unsupported path)"))
}

/// The walk of hoist_index_bases (outside the function: zustc's hoisting of nested items cannot handle an impl)
struct HoistScan {
    /// Index chains seen: (root name, receiver expressions (`x`, `x[i]`, ..), whether on an assignment's left side)
    chains: Vec<(String, Vec<Expr>, bool)>,
    /// Names seen in a form other than a chain (method receiver, &mut, as a value, inside a macro, binding)
    other: HashSet<String>,
    assigned: HashSet<String>,
    bail: bool,
}
fn hoist_root(e: &Expr) -> Option<String> {
    match e {
        Expr::Path(_, p) => ident_of(p).map(|i| i.to_string()),
        Expr::Index(b, _, _) => hoist_root(b),
        Expr::Paren(p) => hoist_root(p),
        _ => None,
    }
}
fn hoist_chain(e: &Expr, out: &mut Vec<Expr>) -> bool {
    match e {
        Expr::Path(_, p) if ident_of(p).is_some() => {
            out.push(e.clone());
            true
        }
        Expr::Index(b, ix, _) if !matches!(&**ix, Expr::Range(..)) => {
            if !hoist_chain(b, out) {
                return false;
            }
            out.push(e.clone());
            true
        }
        _ => false,
    }
}
impl HoistScan {
    fn visit_expr(&mut self, e: &Expr) {
        match e {
            Expr::Index(_, ix, _) if !matches!(&**ix, Expr::Range(..)) => {
                let mut c = vec![];
                if hoist_chain(e, &mut c) {
                    c.pop(); // (the outermost index is the element itself: the receivers stop before it)
                    self.chains.push((hoist_root(e).unwrap(), c, false));
                    // Look inside the index expressions too
                    let mut x = e;
                    while let Expr::Index(b, ix, _) = x {
                        self.visit_expr(ix);
                        x = b;
                    }
                    return;
                }
                self.walk(e);
            }
            Expr::Assign(l, r, _) => {
                self.assign_target(l);
                self.visit_expr(r);
            }
            Expr::AssignOp(_, l, r, _) => {
                self.assign_target(l);
                self.visit_expr(r);
            }
            Expr::Path(_, p) => {
                if let Some(i) = ident_of(p) {
                    self.other.insert(i.to_string());
                }
            }
            Expr::Closure(..) => self.bail = true,
            Expr::Macro(_, g, _) => self.visit_macro(g),
            _ => self.walk(e),
        }
    }
    /// Visits the child expressions and patterns (in place of syn::visit::visit_expr)
    fn walk(&mut self, e: &Expr) {
        match e {
            Expr::Let(p, x) => {
                self.visit_pat(p);
                self.visit_expr(x);
            }
            Expr::Match(x, arms) => {
                self.visit_expr(x);
                for a in arms {
                    self.visit_pat(&a.pat);
                    if let Some(g) = &a.guard {
                        self.visit_expr(g);
                    }
                    self.visit_expr(&a.body);
                }
            }
            Expr::For(_, p, x, b) => {
                self.visit_pat(p);
                self.visit_expr(x);
                self.visit_block(b);
            }
            Expr::Block(_, _, b) | Expr::Const(b) | Expr::Loop(_, b) => self.visit_block(b),
            Expr::If(c, t, el) => {
                self.visit_expr(c);
                self.visit_block(t);
                if let Some(el) = el {
                    self.visit_expr(el);
                }
            }
            Expr::While(_, c, b) => {
                self.visit_expr(c);
                self.visit_block(b);
            }
            _ => crate::ast_closure::each_child_pub(e, &mut |c| self.visit_expr(c)),
        }
    }
    fn visit_block(&mut self, b: &PBlock) {
        for s in &b.stmts {
            match s {
                Stmt::Let(p, _, init, els, ..) => {
                    self.visit_pat(p);
                    if let Some(e) = init {
                        self.visit_expr(e);
                    }
                    if let Some(b) = els {
                        self.visit_block(b);
                    }
                }
                Stmt::Expr(e, _) => self.visit_expr(e),
                Stmt::Item(_) => {}
            }
        }
    }
    fn visit_pat(&mut self, p: &Pat) {
        match p {
            Pat::Ident(_, _, n, _) => {
                self.other.insert(n.clone());
                self.assigned.insert(n.clone());
            }
            Pat::Lit(e) => self.visit_expr(e),
            Pat::Range(a, b, _) => {
                if let Some(a) = a {
                    self.visit_expr(a);
                }
                if let Some(b) = b {
                    self.visit_expr(b);
                }
            }
            Pat::Tuple(ps) | Pat::TupleStruct(_, ps) | Pat::Or(ps, _) | Pat::Slice(ps) => {
                for p in ps {
                    self.visit_pat(p);
                }
            }
            Pat::Struct(_, fs, _) => {
                for f in fs {
                    self.visit_pat(&f.1);
                }
            }
            Pat::Ref(_, x) => self.visit_pat(x),
            Pat::Macro(t) => self.visit_macro(t),
            Pat::Wild | Pat::Rest | Pat::Path(_) => {}
        }
    }
    fn visit_macro(&mut self, g: &str) {
        // (every name in a macro's arguments counts as "not a chain")
        if let Ok(toks) = tokenize(g) {
            for t in toks {
                if t.kind == TokKind::Ident {
                    self.other.insert(t.text);
                }
            }
        }
    }
    fn assign_target(&mut self, t: &Expr) {
        let mut c = vec![];
        if matches!(t, Expr::Index(..)) && hoist_chain(t, &mut c) {
            c.pop();
            self.chains.push((hoist_root(t).unwrap(), c, true));
            let mut x = t;
            while let Expr::Index(b, ix, _) = x {
                self.visit_expr(ix);
                x = b;
            }
        } else {
            if let Some(r) = hoist_root(t) {
                self.assigned.insert(r.clone());
                self.other.insert(r);
            }
            self.visit_expr(t);
        }
    }
}

/// The `copied` and `cloned` of the adapters a loop's iterator is written with, in their order, and where each name is
fn copying_adapters<'e>(e: &'e Expr, out: &mut Vec<(&'e str, crate::parse::Pos)>) {
    match e {
        Expr::Paren(e) => copying_adapters(e, out),
        Expr::MethodCall(recv, name, _, args, sp) if args.is_empty() => {
            copying_adapters(recv, out);
            if matches!(name.as_str(), "copied" | "cloned") {
                out.push((name, sp.at));
            }
        }
        _ => {}
    }
}

impl Cx<'_> {
    // --- for loops ------------------------------------------------------

    /// `for pat in &x { .. }` / `for pat in &mut x { .. }`: x is borrowed until the loop ends (a hidden local holds
    /// the loan; it is read when the loop is left)
    /// `for x in mk().iter().cloned()` (a Vec or an array a call makes, under adapters): the value goes to a local of
    /// the loop's own block first, `{ let t = mk(); for x in t.iter().cloned() { .. } }`, so it is dropped when the
    /// loop is done (its elements, which a borrowed loop leaves in it; its buffer, which a loop by value empties)
    fn for_temp_base<'a>(&self, e: &'a Expr) -> Option<(&'a Expr, Expr)> {
        match strip_paren(e) {
            Expr::MethodCall(r, name, tf, args, sp) if args.is_empty() && matches!(name.as_str(), "iter" | "iter_mut" | "into_iter" | "copied" | "cloned" | "enumerate" | "rev") => {
                let (base, inner) = self.for_temp_base(r)?;
                Some((base, Expr::MethodCall(Box::new(inner), name.clone(), tf.clone(), vec![], *sp)))
            }
            // A borrowed result of `?` needs its temporary typed before choosing IntoIterator.
            Expr::Ref(mutable, inner) if matches!(strip_paren(inner), Expr::Try(_)) => {
                let (base, inner) = self.for_temp_base(inner)?;
                Some((base, Expr::Ref(*mutable, Box::new(inner))))
            }
            // (`for a in addr.to_socket_addrs()?` with a method whose result is not known before the call is made (a
            // trait's method of a slice or a number, `impl ToSocketAddrs for &[SocketAddr]`): the value goes to the
            // local first, and the loop is by what the local then is, an iterator or a sequence)
            x @ Expr::Try(inner) if matches!(strip_paren(inner), Expr::MethodCall(..) | Expr::Call(..)) && self.peek(x).is_none() => {
                let mut pe = path_expr("for#tmp");
                if let Expr::Path(_, p) = &mut pe {
                    p.pos = expr_start(x);
                }
                Some((x, pe))
            }
            x @ (Expr::Call(..) | Expr::MethodCall(..) | Expr::Macro(..) | Expr::Array(..)) => {
                let t = self.peek(x)?;
                let seq = match t {
                    Ty::Array(..) => true,
                    Ty::Struct(sid) => self.vec_fields(sid).is_some(),
                    _ => false,
                };
                // (the local is where the value was written: a borrow of it (`for ref x in [s]`) is reported there; an
                // array literal's first element's)
                let at = match x {
                    Expr::Array(xs) if !xs.is_empty() => expr_start(&xs[0]),
                    _ => expr_start(x),
                };
                let mut pe = path_expr("for#tmp");
                if let Expr::Path(_, p) = &mut pe {
                    p.pos = at;
                }
                seq.then(|| (x, pe))
            }
            _ => None,
        }
    }

    /// The Option or the Result of std's that e, a reference to one, points to (also through more references), and how many
    /// derefs reach it
    fn option_behind(&self, e: &Expr) -> Option<(Ty, usize)> {
        let (mut t, mut derefs) = (self.peek(e)?, 0);
        while let Ty::Ref(_, inner) = t {
            (t, derefs) = (*inner, derefs + 1);
        }
        let Ty::Struct(sid) = t else { return None };
        (derefs > 0 && matches!(self.std_struct_name(sid), "Option" | "Result")).then_some((t, derefs))
    }

    /// What a `for` loop goes over: for `r.into_iter()` with r a reference to a collection, an Option or a Result of
    /// std's (`m.into_iter()` of an `m: &HashMap<K, V>`, std's `IntoIterator for &HashMap<K, V>`) the reference itself,
    /// as `for x in m` goes over it
    fn iterated<'a>(&self, e: &'a Expr) -> &'a Expr {
        if let Expr::MethodCall(receiver, name, turbofish, args, _) = strip_paren(e)
            && name == "into_iter" && turbofish.is_empty() && args.is_empty()
            && let Some(Ty::Ref(_, Ty::Struct(sid))) = self.peek(receiver)
            && self.prog.struct_item.get(self.prog.base_of(*sid) as usize).is_some_and(|&i| i >= self.prog.prelude_from)
            && self.prog.std_method(*sid, "next").is_none()
            && (self.prog.method(*sid, "iter").is_some() || matches!(self.std_struct_name(*sid), "HashMap" | "BTreeMap" | "HashSet" | "BTreeSet"
                | "VecDeque" | "LinkedList" | "BinaryHeap" | "Option" | "Result"))
        {
            return receiver;
        }
        e
    }

    /// Whether t is an Rc or an Arc of a Vec, an array or a slice (`Rc<Vec<T>>`, `Arc<Rc<[T]>>`, `Rc<Box<[T]>>`), whose
    /// `iter` a loop goes through by index
    fn rc_of_seq(&self, t: Ty) -> bool {
        let Some((_, mut inner)) = self.prog.rc_receiver(t) else { return false };
        while let Ty::Ref(_, target) | Ty::Box(target) = inner {
            inner = *target;
        }
        match inner {
            Ty::Array(..) | Ty::Slice(_) => true,
            Ty::Struct(sid) => self.vec_fields(sid).is_some() || self.rc_of_seq(inner),
            _ => false,
        }
    }

    /// `for x in b.into_iter()`, also under the adapters that keep the elements, with b a `Box`, or an array before edition
    /// 2021: the loop over what rustc's lookup takes. A box of an iterator is one; that of a slice gives `&T` before
    /// edition 2024, as an array (not its box) before 2021 does (`iter`); any other is gone through to its value (`(*b).into_iter()`),
    /// and a value of which only the reference is an `IntoIterator` is borrowed. And `for x in b` with a box of an
    /// iterator
    fn loop_through_box(&mut self, f: &Expr) -> R<Option<&'static Expr>> {
        let Expr::For(label, fpat, fexpr, fbody) = f else { return Ok(None) };
        let mut chain: Vec<(&String, crate::parse::Span)> = vec![];
        let mut base: &Expr = fexpr;
        loop {
            match base {
                Expr::MethodCall(recv, name, _, args, sp) if args.is_empty()
                    && matches!(name.as_str(), "iter" | "iter_mut" | "into_iter" | "copied" | "cloned" | "enumerate" | "rev") =>
                {
                    chain.push((name, *sp));
                    base = recv;
                }
                Expr::Paren(inner) => base = inner,
                _ => break,
            }
        }
        let called = match chain.last() {
            Some((name, _)) if *name == "into_iter" => true,
            None => false,
            _ => return Ok(None),
        };
        let Some(written) = self.peek(base).filter(|t| matches!(t, Ty::Box(_) | Ty::Array(..))) else { return Ok(None) };
        let prog = self.prog;
        let mut t = written;
        let mut place = base.clone();
        let mut name = "into_iter";
        // (the type of each expression put around the receiver, the outermost last)
        let mut around: Vec<Ty> = vec![];
        while let Ty::Box(inner) = t && !matches!(inner, Ty::Slice(_) | Ty::Dyn(_) | Ty::Array(..)) {
            let iterator = prog.implements(*inner, "Iterator");
            if !called && !iterator {
                return match inner {
                    Ty::Struct(sid) if !prog.is_placeholder(*sid) && !prog.has_param(t) =>
                        Err(self.at(expr_start(base), format!("`{}` is not an iterator (E0277)", prog.tn(*inner)))),
                    _ => Ok(None),
                };
            }
            place = Expr::Paren(Box::new(Expr::Unary("*".into(), Box::new(place), Default::default())));
            t = *inner;
            around.push(t);
        }
        let by_bound = called && self.into_iter_by_bound(base, written);
        match t {
            Ty::Box(Ty::Slice(_)) if called && self.edition() < 2024 && !by_bound => name = "iter",
            Ty::Array(..) if called && t == written && self.edition() < 2021 && self.user_code && !by_bound => name = "iter",
            Ty::Struct(sid) if called && t != written && prog.std_method(sid, "into_iter").is_none() && prog.std_method(sid, "next").is_none()
                && prog.trait_fn_for("IntoIterator", "into_iter", Ty::Ref(false, intern(t))).is_some() =>
            {
                place = Expr::Paren(Box::new(Expr::Ref(false, Box::new(place))));
                around.push(Ty::Ref(false, intern(t)));
            }
            _ if t == written => return Ok(None),
            _ => {}
        }
        let mut iterable = place;
        for (k, (adapter, sp)) in chain.iter().rev().enumerate() {
            let adapter = if k == 0 { name.to_string() } else { adapter.to_string() };
            iterable = Expr::MethodCall(Box::new(iterable), adapter, vec![], vec![], *sp);
        }
        let made = self.keep_expr(Expr::For(label.clone(), fpat.clone(), Box::new(iterable), fbody.clone()));
        let Expr::For(_, _, iterable, body) = made else { unreachable!() };
        // (inference's types are by address: of the copies as of what was written)
        let mut copy: &Expr = iterable;
        for _ in 0..chain.len() {
            let Expr::MethodCall(inner, ..) = copy else { break };
            copy = inner;
        }
        for &t in around.iter().rev() {
            for _ in 0..2 {
                self.lets.insert(copy as *const Expr as usize, t);
                let (Expr::Paren(inner) | Expr::Ref(_, inner) | Expr::Unary(_, inner, _)) = copy else { break };
                copy = inner;
            }
        }
        let (mut original, mut copied) = (vec![], vec![]);
        expr_type_keys(base, &mut original);
        expr_type_keys(copy, &mut copied);
        block_type_keys(fbody, &mut original);
        block_type_keys(body, &mut copied);
        if original.len() == copied.len() {
            copy_types(&mut self.lets, original, copied);
        }
        Ok(Some(made))
    }

    pub(crate) fn for_(&mut self, f: &Expr) -> R<V> {
        if let Some(through) = self.loop_through_box(f)? {
            return self.for_(through);
        }
        if let Expr::For(label, fpat, fexpr, fbody) = f {
            // Evaluate a computed range once, then let the usual subslice
            // path track the borrow for the duration of the loop.
            if let Expr::Ref(mutable, inner) = strip_paren(fexpr)
                && let Some((mut stmts, ix)) = self.call_range_index(strip_paren(inner))
            {
                let seq = Expr::Ref(*mutable, Box::new(ix));
                stmts.push(Stmt::Expr(Expr::For(label.clone(), fpat.clone(), Box::new(seq), fbody.clone()), false));
                let blk = self.keep_expr(Expr::Block(None, false, crate::parse::Block { stmts, spos: Default::default() }));
                return self.expr(blk, None);
            }
            if let Some((base, rebuilt)) = self.for_temp_base(fexpr) {
                let at = expr_start(fexpr);
                let blk = Expr::Block(
                    None,
                    false,
                    crate::parse::Block {
                        stmts: vec![
                            Stmt::Let(Pat::Ident(false, true, "for#tmp".into(), None), None, Some(base.clone()), None, at),
                            Stmt::Expr(Expr::For(label.clone(), fpat.clone(), Box::new(rebuilt), fbody.clone()), false),
                        ],
                        spos: Default::default(),
                    },
                );
                let blk = self.keep_expr(blk);
                // Inference keys are addresses. Moving the iterable into the
                // temporary also copies nested expressions and the loop body.
                if let Expr::Block(_, _, block) = blk
                    && let [Stmt::Let(_, _, Some(init), _, _), Stmt::Expr(Expr::For(_, _, _, body), _)] = &block.stmts[..]
                {
                    let (mut original, mut copied) = (vec![], vec![]);
                    expr_type_keys(base, &mut original);
                    expr_type_keys(init, &mut copied);
                    block_type_keys(fbody, &mut original);
                    block_type_keys(body, &mut copied);
                    copy_types(&mut self.lets, original, copied);
                }
                return self.expr(blk, None);
            }
            self.presplit_loop(None, fbody);
        }
        let mut temp = None;
        let mut items = None;
        let mut subslice_loan = None;
        if let Expr::For(_, _, fexpr, _) = f {
            let fexpr = self.iterated(fexpr);
            // (`for x in v.iter()` / `v.iter_mut()`, through `copied` / `cloned` / `enumerate` / `rev`: a loan of v for
            // the loop, as `&v` / `&mut v`)
            let mut base = strip_paren(fexpr);
            let mut by_iter = None;
            // (through `copied` / `cloned`: the items are copies, which hold what v holds, not the loan of v)
            let mut copies = false;
            while let Expr::MethodCall(r, name, _, args, _) = base {
                if !args.is_empty() {
                    break;
                }
                match name.as_str() {
                    "copied" | "cloned" | "enumerate" | "rev" => {
                        copies |= matches!(name.as_str(), "copied" | "cloned");
                        base = strip_paren(r);
                    }
                    "iter" | "iter_mut" => {
                        // (`(&v).iter()`: of v, as `v.iter()`)
                        by_iter = Some(match strip_paren(r) {
                            Expr::Ref(m, x) if is_place_expr(x) => (strip_paren(x), *m || name == "iter_mut"),
                            x => (x, name == "iter_mut"),
                        });
                        break;
                    }
                    _ => break,
                }
            }
            // (not a program's own `iter` whose result the signature says borrows nothing of its receiver
            // (hashbrown's `fn iter(&self) -> RawIter<T>`, of raw pointers): its loan ends with the call, and
            // `for item in self.table.iter() { self.table.erase(item) }` is fine)
            let own_iter_free = |cx: &Self, inner: &Expr, m: bool| -> bool {
                let Some(Ty::Struct(sid)) = cx.peek(inner).map(|t| cx.strip_refs(t)) else { return false };
                let base = cx.prog.base_of(sid);
                let user = cx.prog.struct_item.get(base as usize).is_some_and(|&i| i < cx.prog.prelude_from);
                user && cx.prog.method(sid, if m { "iter_mut" } else { "iter" }).is_some_and(|id| !cx.bk_ret_from(id, 0))
            };
            let by_iter = by_iter.filter(|&(inner, m)| !own_iter_free(self, inner, m));
            // (not a struct of the program's that derefs to the slice, `a.data.iter_mut()` with `impl DerefMut for
            // BigDigits` (num-bigint): its deref_mut call borrows the place itself, after this loan would)
            let user_deref = |cx: &Self, inner: &Expr| {
                matches!(cx.peek(inner), Some(t @ Ty::Struct(sid)) if cx.vec_fields(sid).is_none()
                    && cx.prog.method(sid, "iter").is_none() && cx.prog.std_method(sid, "deref").is_some() && !cx.rc_of_seq(t))
            };
            if let (true, Some((inner, m))) = (self.bk_on(), by_iter.filter(|x| is_place_expr(x.0) && !user_deref(self, x.0))) {
                let t0 = self.bk.call_temps.len();
                self.bk.recv_deref = true;
                let lo = self.bk_for_loan(inner, m);
                self.bk.recv_deref = false;
                if let Some(ln) = lo {
                    let mut it = self.bk_for_items(inner, ln);
                    self.bk_call_temp_all(&it);
                    if copies {
                        it.retain(|s| !matches!(s, borrowck::Src::Loan(_)));
                    }
                    items = Some(it);
                }
                if self.bk.call_temps.len() > t0 {
                    temp = Some(t0);
                }
            }
            // (of a subslice, `v[1..].iter_mut()`, or of a value no local holds, `self.items().iter_mut()`: only whether
            // it may be borrowed mutably)
            if let Some((inner, true)) = by_iter.filter(|x| !is_place_expr(x.0)) {
                self.bk_mut_builtin_recv(inner);
            }
            // for_inner lowers a borrowed map to iter_mut(). The iterator
            // already holds the exclusive loan of the map through the loop.
            if let (true, Expr::Ref(m, inner)) = (self.bk_on(), strip_paren(fexpr))
                && !(*m && matches!(self.peek(inner), Some(Ty::Struct(sid))
                    if matches!(self.std_struct_name(sid), "HashMap" | "BTreeMap")))
            {
                // A subslice's bounds and address are evaluated before the loop holds its loan.
                let t0 = self.bk.call_temps.len();
                if let Some(ln) = self.bk_for_loan(inner, *m) {
                    let it = self.bk_for_items(inner, ln);
                    if matches!(strip_paren(inner), Expr::Index(_, bounds, _) if matches!(&**bounds, Expr::Range(..))) {
                        subslice_loan = Some(ln);
                    } else {
                        self.bk_call_temp_all(&it);
                    }
                    items = Some(it);
                }
                if subslice_loan.is_some() || self.bk.call_temps.len() > t0 {
                    temp = Some(t0);
                }
            }
        }
        // Moving a Vec into a loop transfers borrows stored in its
        // elements. The iterator does not borrow the Vec itself.
        // A reference to a sequence a loop goes over (`for x in s` of `let s = &v;`) keeps what it borrows as well.
        let held = |cx: &mut Self, expr: &Expr| match cx.peek(expr) {
            Some(Ty::Struct(sid)) if matches!(strip_paren(expr), Expr::Path(None, _)) => cx.vec_fields(sid).is_some_and(|(_, _, elem)| cx.bk_ty(elem).1),
            Some(t @ Ty::Ref(..)) if is_place_expr(expr) => match cx.strip_refs(t) {
                Ty::Array(..) | Ty::Slice(_) => true,
                Ty::Struct(sid) => cx.vec_fields(sid).is_some(),
                _ => false,
            },
            _ => false,
        };
        if self.bk_on() && items.is_none() && let Expr::For(_, _, expr, _) = f && held(self, expr) {
            let mut srcs = vec![];
            self.bk_direct_pub(expr, &mut srcs);
            // Advancing the iterator reads its remaining elements even
            // when this iteration's binding goes unused. The read at the
            // loop head lets an unconditional break end the borrow early.
            let before = self.bk.call_temps.len();
            if self.bk_for_hold(&srcs) {
                temp = Some(before);
                items = Some(srcs);
            }
        }
        // (an entry for every loop, empty for one over a value: its items hold nothing of an enclosing loop's)
        self.bk.for_items.push(items.unwrap_or_default());
        self.bk.for_temps.push(temp);
        let st0 = self.bk.stmt_temps.len();
        let r = self.for_inner(f, subslice_loan).map_err(|error| {
            if let Expr::For(_, pat, _, body) = f
                && matches!(&**pat, Pat::Ref(..)) && error.starts_with("the size for values of type")
                && let Some((pattern, _)) = body.spos.for_header()
            {
                return self.at(pattern, error);
            }
            // An empty iterator supplies no element type. Point at the
            // method lookup that needs the loop binding's concrete type.
            if error.contains("type annotations needed for an empty array")
                && let Expr::For(_, pat, _, block) = f
            {
                let mut bindings = vec![];
                crate::ast_closure::pat_idents(pat, &mut bindings);
                for stmt in &block.stmts {
                    let crate::parse::Stmt::Expr(Expr::MethodCall(receiver, ..), _) = stmt else { break };
                    if let Expr::Path(None, p) = strip_paren(receiver)
                        && let [name] = p.segs.as_slice() && bindings.contains(&name.name)
                    {
                        return self.at(p.pos, format!("type annotations needed for `{}` (E0282)", name.name));
                    }
                }
            }
            error
        });
        // (the temporaries of the iterator's expression go away with the loop, a terminating scope: after it, before
        // the locals of a block whose tail it is)
        self.bk_temps_end(st0);
        self.bk.for_items.pop();
        if let Some(Some(t0)) = self.bk.for_temps.pop() {
            self.bk_for_temps_end(t0);
        }
        r
    }

    /// What an item of a loop over `&v` / `v.iter()` holds: the loop's loan of v, and what v holds (its own
    /// references, `for s in &names` with `names: Vec<&str>`)
    fn bk_for_items(&mut self, v: &Expr, ln: u32) -> Vec<borrowck::Src> {
        let mut out = vec![borrowck::Src::Loan(ln)];
        if let Some((p, _)) = self.bk_place(v) {
            if self.bk.locals[p.local as usize].refs {
                out.push(borrowck::Src::Local(p.local));
            }
        }
        out
    }

    fn for_inner(&mut self, f: &Expr, subslice_loan: Option<u32>) -> R<V> {
        let Expr::For(label, fpat, fexpr, fbody) = f else { unreachable!() };
        let fexpr = self.iterated(fexpr);
        // `for p in opt.iter() { .. }` (Option, with no iterator in the prelude): a loop of at most one turn,
        // `for _ in 0..1 { if let Some(__x) = &opt { let p = __x; .. } }` (`into_iter`: the Option itself)
        // (`for x in Some(1)` / `for x in ok_value`: the Option / Result itself, as `into_iter`)
        let opt_res = |cx: &Self, sid: u32| matches!(cx.prog.structs[cx.prog.base_of(sid) as usize].name.as_str(), "Option" | "Result");
        let direct: Option<(&Expr, &str)> = match self.peek(fexpr) {
            Some(Ty::Struct(sid)) if opt_res(self, sid) => Some((fexpr, "into_iter")),
            // (`for x in &opt` / `for x in &mut opt`, and `for x in o` of an `o: &Option<T>`: as its iter / iter_mut,
            // std's `IntoIterator for &Option<T>` and `&mut Option<T>`)
            Some(Ty::Ref(m, Ty::Struct(sid))) if opt_res(self, *sid) => match strip_paren(fexpr) {
                Expr::Ref(_, inner) => Some((&**inner, if m { "iter_mut" } else { "iter" })),
                _ => Some((fexpr, "__exr_by_ref")),
            },
            _ => None,
        };
        let call: Option<(&Expr, &str)> = match strip_paren(fexpr) {
            Expr::MethodCall(recv, m, _, margs, _) if margs.is_empty() && matches!(m.as_str(), "iter" | "iter_mut" | "into_iter") => Some((&**recv, m.as_str())),
            _ => direct,
        };
        // (`for x in Ok::<_, ()>(1)`: a constructor of the prelude's Option / Result, whose type is not peeked)
        let ctor_of = |cx: &Self, e: &Expr| -> Option<&'static str> {
            let Expr::Call(f, a) = strip_paren(e) else { return None };
            let Expr::Path(None, p) = &**f else { return None };
            let last = &p.segs.last()?.name;
            let qualified = p.segs.len() == 1 || (p.segs.len() == 2 && matches!(p.segs[0].name.as_str(), "Option" | "Result"));
            (a.len() == 1 && qualified && cx.lookup(last).is_none()).then_some(())?;
            match last.as_str() {
                "Some" => Some("Option"),
                "Ok" | "Err" => Some("Result"),
                _ => None,
            }
        };
        let call = call.or_else(|| ctor_of(self, fexpr).map(|_| (fexpr, "into_iter")));
        if let Some((recv, m)) = call {
            {
                // (`o.iter()` / `o.iter_mut()` of an `o: &Option<T>`: of what the reference points to)
                let through = match m {
                    "iter" | "iter_mut" => self.option_behind(recv),
                    _ => None,
                };
                let peeked = match through.map(|(t, _)| t).or_else(|| self.peek(recv)) {
                    Some(Ty::Struct(sid)) => Some((self.prog.structs[self.prog.base_of(sid) as usize].name.as_str(), self.prog.self_method(sid, m).is_none())),
                    Some(Ty::Ref(mt, Ty::Struct(sid))) if m == "__exr_by_ref" => {
                        Some((self.prog.structs[self.prog.base_of(*sid) as usize].name.as_str(), self.prog.self_method(*sid, if mt { "iter_mut" } else { "iter" }).is_none()))
                    }
                    _ => ctor_of(self, recv).filter(|_| m == "into_iter").map(|n| (n, true)),
                };
                if let Some((tyname, true)) = peeked {
                    if matches!(tyname, "Option" | "Result") {
                        let ctor = if tyname == "Option" { "Some" } else { "Ok" };
                        // (the inference's types are kept by address: the copies' as the originals')
                        let (mut original, mut copied) = (vec![], vec![]);
                        let base = Box::new(recv.clone());
                        expr_type_keys(recv, &mut original);
                        expr_type_keys(&base, &mut copied);
                        let body = fbody.clone();
                        block_type_keys(fbody, &mut original);
                        block_type_keys(&body, &mut copied);
                        copy_types(&mut self.lets, original, copied);
                        let place = (0..through.map_or(0, |(_, derefs)| derefs)).fold(Expr::Paren(base), |place, _| {
                            Expr::Paren(Box::new(Expr::Unary("*".into(), Box::new(place), crate::parse::Span::default())))
                        });
                        let scrut = match m {
                            "iter" => Expr::Ref(false, Box::new(place)),
                            "iter_mut" => Expr::Ref(true, Box::new(place)),
                            _ => place,
                        };
                        let some = Pat::TupleStruct(path_of(ctor), vec![Pat::Ident(false, false, "__exr_ox".into(), None)]);
                        // (the loop's pattern binds the item where the iterable is written, as rustc reports a move out
                        // of it: `for &a in x.iter()` with `x: Option<Box<_>>` is E0507 at `x.iter()`)
                        let at = expr_start(fexpr);
                        let mut item = path_expr("__exr_ox");
                        if let Expr::Path(_, p) = &mut item {
                            p.pos = at;
                        }
                        let stmts = vec![Stmt::Let((**fpat).clone(), None, Some(item), None, at), Stmt::Expr(Expr::Block(None, false, body), false)];
                        let iflet = Expr::If(Box::new(Expr::Let(Box::new(some), Box::new(scrut))), crate::parse::Block { stmts, spos: Default::default() }, None);
                        // (with no `break` / `continue` in the body, no loop: a value moved in is not moved in a loop)
                        let dbg = format!("{fbody:?}");
                        if label.is_none() && !dbg.contains("Break(") && !dbg.contains("Continue(") {
                            let st = Expr::Block(None, false, crate::parse::Block { stmts: vec![Stmt::Expr(iflet, true)], spos: Default::default() });
                            let st: &Expr = self.keep_expr(st);
                            return self.expr(st, None);
                        }
                        let range = Expr::Range(Some(Box::new(Expr::Lit("0usize".into(), Default::default()))), Some(Box::new(Expr::Lit("1usize".into(), Default::default()))), false);
                        let lp = Expr::For(label.clone(), Box::new(Pat::Wild), Box::new(range), crate::parse::Block { stmts: vec![Stmt::Expr(iflet, false)], spos: Default::default() });
                        let lp: &Expr = self.keep_expr(lp);
                        return self.for_inner(lp, subslice_loan);
                    }
                }
            }
        }
        // (the label is kept without its leading `'`, as syn's ident is)
        self.pending_label = label.as_ref().map(|l| l.trim_start_matches('\'').to_string());
        // Peel the adapters (`.rev()` / `.enumerate()` / `.iter()` ...) from the outside
        let mut e: &Expr = fexpr;
        let mut adapters = vec![];
        loop {
            match e {
                Expr::MethodCall(recv, name, _, args, _)
                    if args.is_empty() && matches!(name.as_str(), "iter" | "iter_mut" | "into_iter" | "copied" | "cloned" | "enumerate" | "rev") =>
                {
                    adapters.push(name.clone());
                    e = recv;
                }
                Expr::Paren(p) => e = p,
                _ => break,
            }
        }
        adapters.reverse();
        // (`for x in v[1..].iter()`: a range index becomes a reference (the autoref of a method call))
        if let (Expr::Index(_, ix, _), Some(first)) = (e, adapters.first()) {
            if matches!(&**ix, Expr::Range(..)) {
                e = self.keep_expr(Expr::Ref(first == "iter_mut", Box::new(e.clone())));
            }
        }
        // (each rev turns the order round: two of them leave it)
        let rev = adapters.iter().filter(|&a| a == "rev").count() % 2 != 0;
        // enumerate() numbers the iterator as it exists at that step, before any later rev(): of each, whether that one
        // goes backward
        let mut backward = false;
        let numbers: Vec<bool> = adapters.iter().filter_map(|a| {
            backward ^= a == "rev";
            (a == "enumerate").then_some(backward)
        }).collect();
        // (a range's numbers count its turns: one numbered before a rev() goes through its iterator)
        if let Expr::Range(..) = e && (numbers.is_empty() || numbers == [rev]) {
            return self.for_range(f, e, rev, !numbers.is_empty());
        }
        // Not an array, slice or Vec: an Iterator, `while let Some(pat) = it.next() { .. }`
        let base_ty = self.peek(match e {
            Expr::Ref(_, x) => x,
            e => e,
        });
        // (an owned Vec, whatever its elements: the loop takes its buffer, so that the place can be assigned in the
        // body (#1291: `for x in xs.into_iter() { xs = vec![..] }` read the new Vec, its old buffer freed))
        let owned_vec = match base_ty {
            Some(Ty::Struct(sid)) if !matches!(e, Expr::Ref(..))
                && self.prog.struct_item.get(self.prog.base_of(sid) as usize).is_some_and(|&i| i >= self.prog.prelude_from) =>
            {
                self.vec_fields(sid)
            }
            _ => None,
        };
        let mut bt = base_ty;
        while let Some(Ty::Ref(_, i)) = bt {
            // A record with an unsized tail still supplies its own iterator.
            if bt.is_some_and(|t| t.is_fat()) && !matches!(*i, Ty::Struct(_)) {
                break;
            }
            bt = Some(*i);
        }
        // (`for x in c.borrow().iter()` / `for x in g.iter_mut()` with g a guard (`Ref<Vec<T>>`) of a Vec or an array:
        // the elements of what it guards, indexed through its deref; a guard that is a temporary lives to the end
        // of the statement, after the loop)
        let guard_seq = match (bt, adapters.first().map(|a| a.as_str())) {
            (Some(t), Some(a @ ("iter" | "iter_mut"))) => match self.guard_of(t) {
                Some((sid, target, gm)) if matches!(target, Ty::Array(..)) || matches!(target, Ty::Struct(v) if self.vec_fields(v).is_some()) => {
                    if a == "iter_mut" && !gm {
                        let g = self.prog.tn(Ty::Struct(sid));
                        return err(expr_start(e), format!("cannot borrow data in dereference of `{g}` as mutable (E0596)"));
                    }
                    true
                }
                // (and `s.iter()` of an Rc or an Arc of one, `s: Rc<Vec<T>>`, `Arc<[T]>`)
                None if self.rc_of_seq(t) => {
                    if a == "iter_mut" {
                        let g = self.prog.tn(t);
                        return err(expr_start(e), format!("cannot borrow data in an `{g}` as mutable (E0596)"));
                    }
                    true
                }
                _ => false,
            },
            _ => false,
        };
        // (a method or function call of unknown type (`s.split(' ')` and so on) counts as an iterator too)
        let iterator = match bt {
            Some(Ty::Struct(sid)) => self.vec_fields(sid).is_none() && !guard_seq,
            // An owned or mutably borrowed Iterator trait object also advances through next().
            Some(Ty::Ref(_, Ty::Dyn(_)) | Ty::Box(Ty::Dyn(_)) | Ty::Dyn(_)) => {
                let mut recv = self.peek(fexpr);
                while let Some(Ty::Ref(true, inner @ (Ty::Ref(true, _) | Ty::Box(_)))) = recv {
                    recv = Some(*inner);
                }
                matches!(recv, Some(Ty::Ref(true, Ty::Dyn(tr)) | Ty::Box(Ty::Dyn(tr)))
                    if self.prog.bound_implies(tr, &["Iterator"], false, 0))
            }
            None => matches!(e, Expr::MethodCall(..) | Expr::Call(..)),
            _ => false,
        };
        if iterator {
            // `for (k, v) in &map`: without a next, go through iter() / iter_mut() / into_iter()
            // (a placeholder bounded by Iterator (`I: Iterator<Item = u8>`, through a supertrait too) is its own
            // iterator: std's blanket `impl<I: Iterator> IntoIterator for I` gives it, whose `into_iter` a placeholder
            // has not)
            let struct_has_next = |cx: &Self, t: Option<Ty>| match t {
                Some(Ty::Struct(s)) => {
                    cx.prog.std_method(s, "next").is_some()
                        || cx.prog.structs[s as usize].placeholder.as_ref().is_some_and(|bs| bs.iter().any(|b| cx.prog.bound_implies(b, &["Iterator"], false, 0)))
                }
                _ => true,
            };
            // (`m.iter_mut()` is judged by the type of the whole expression, not by the peeled m)
            let has_next = struct_has_next(self, bt) || matches!(strip_paren(fexpr), Expr::MethodCall(..))
                && struct_has_next(self, self.peek(fexpr).map(|t| self.strip_refs(t)));
            let input = match (strip_paren(fexpr), base_ty) {
                (Expr::Ref(m, _), Some(t)) => Some(Ty::Ref(*m, intern(t))),
                (_, t) => t,
            };
            // The shared and mutable reference implementations are distinct overloads.
            let borrowed_iter = input.filter(|t| adapters.is_empty() && matches!(t, Ty::Ref(_, Ty::Struct(_))))
                .and_then(|t| self.prog.trait_fn_for("IntoIterator", "into_iter", t));
            let user_into = borrowed_iter.is_some() || matches!(input, Some(Ty::Struct(s)) if self.prog.std_method(s, "into_iter").is_some());
            // (`for x in s` of `s: &&HashMap<K, V>`: a reference to a reference to a collection is none)
            if adapters.is_empty() && !has_next && !user_into
                && let Some(t @ Ty::Ref(_, Ty::Ref(_, Ty::Struct(s)))) = self.peek(fexpr)
                && self.prog.struct_item.get(self.prog.base_of(*s) as usize).is_some_and(|&i| i >= self.prog.prelude_from)
                && self.prog.trait_fn_for("IntoIterator", "into_iter", t).is_none()
            {
                let n = self.prog.tn(t).replace('#', "");
                return Err(self.at(expr_start(fexpr), format!("`{n}` is not an iterator (E0277)")));
            }
            // (a struct of the program's with a `next` of its own, but no Iterator impl nor `into_iter`: `for x in bogus`
            // is rustc's E0277 at the expression)
            if let Some(Ty::Struct(s)) = bt {
                let user = self.prog.struct_item.get(s as usize).is_some_and(|&i| i < self.prog.prelude_from);
                if user && has_next && !user_into && !matches!(strip_paren(fexpr), Expr::MethodCall(..)) && !self.prog.implements(Ty::Struct(s), "Iterator") {
                    let n = self.prog.tn(Ty::Struct(s)).replace('#', "");
                    return Err(self.at(fbody.spos.for_header().map_or_else(|| expr_start(fexpr), |(_, pos)| pos), format!("`{n}` is not an iterator (E0277)")));
                }
            }
            // (nor is one with a method `into_iter` that is not IntoIterator's, or `for x in &w` with an `iter` alone)
            if !has_next && !user_into && self.user_code && let Some(t) = self.peek(fexpr) && let Ty::Struct(s) = self.strip_refs(t)
                && self.prog.struct_item.get(self.prog.base_of(s) as usize).is_some_and(|&i| i < self.prog.prelude_from)
                && self.prog.structs[s as usize].placeholder.is_none() && !self.prog.has_param(t) && !self.prog.user_traits.contains("IntoIterator")
                && match t {
                    Ty::Ref(mutable, inner) => self.prog.trait_fn_for("IntoIterator", "into_iter", t).is_none()
                        && !matches!(inner, Ty::Ref(..)) && !(mutable && self.prog.implements(*inner, "Iterator")),
                    _ => self.prog.trait_fn_for("IntoIterator", "into_iter", t).is_none() && !self.prog.implements(t, "Iterator"),
                }
            {
                let n = self.prog.tn(t).replace('#', "");
                return Err(self.at(fbody.spos.for_header().map_or_else(|| expr_start(fexpr), |(_, pos)| pos), format!("`{n}` is not an iterator (E0277)")));
            }
            // (`for x in &it` of an iterator, `&v.iter().enumerate()`: a shared reference is none, std's blanket impl
            // being for `&mut I` (E0277 at the expression))
            if let (Expr::Ref(false, inner), Some(Ty::Struct(s))) = (strip_paren(fexpr), bt)
                && borrowed_iter.is_none()
                && self.prog.std_method(s, "next").is_some()
                && self.prog.std_method(s, "into_iter").is_none()
                && let Some(it @ Ty::Ref(..)) = self.peek(inner).map(|t| Ty::Ref(false, intern(t)))
                && self.strip_refs(it) == Ty::Struct(s)
            {
                let n = self.prog.tn(it).replace('#', "");
                return Err(self.at(fbody.spos.for_header().map_or_else(|| expr_start(fexpr), |(_, pos)| pos), format!("`{n}` is not an iterator (E0277)")));
            }
            let paren = |x: &Expr| Expr::Paren(Box::new(x.clone()));
            let via: Option<Expr> = if has_next {
                None
            } else if let Some(id) = borrowed_iter {
                let callee = path_expr(&self.prog.names[id as usize]);
                Some(Expr::Call(Box::new(callee), vec![fexpr.clone()]))
            } else {
                let fe = fexpr;
                // (a field's receiver unparenthesized: its read is at the field, where the loop's loan of it is
                // (for_), `for (k, v) in &mut self.inner` of a map (multimap's retain))
                let recv = |inner: &Expr| if matches!(inner, Expr::Field(..)) { inner.clone() } else { paren(inner) };
                Some(match strip_paren(fe) {
                    Expr::Ref(true, inner) => mcall(recv(inner), "iter_mut", vec![]),
                    Expr::Ref(false, inner) => mcall(recv(inner), "iter", vec![]),
                    e if adapters.is_empty() && matches!(input, Some(Ty::Ref(true, _))) => mcall(paren(e), "iter_mut", vec![]),
                    e if adapters.is_empty() && matches!(input, Some(Ty::Ref(false, _))) => mcall(paren(e), "iter", vec![]),
                    e => mcall(paren(e), "into_iter", vec![]),
                })
            };
            let src_e: &Expr = match via {
                Some(v) => {
                    let v = self.keep_expr(v);
                    if let Some(t) = input { self.keep_to_std(v, t); }
                    v
                }
                None => match self.tuple_adapter(fexpr, fpat) {
                    Some(iter) => self.keep_expr(iter),
                    None => fexpr,
                },
            };
            self.scopes.push(vec![]);
            // (the iterator holds what the iterable expression borrows: `for x in &mut xs { xs.push(1) }`)
            self.bk_frame();
            let previous = borrowed_iter.filter(|_| !has_next).map(|id| self.keep_overload.replace(Some(id)));
            let zip_expr = strip_paren(src_e);
            let zip = self.bk_on()
                && matches!(zip_expr, Expr::MethodCall(_, method, _, _, _) if method == "zip")
                && matches!(&**fpat, Pat::Tuple(parts) if parts.iter().all(|part|
                    matches!(part, Pat::Ident(false, _, _, None) | Pat::Wild | Pat::Rest)));
            let saved_zip = zip.then(|| self.bk.zip_for_sources.replace((zip_expr as *const Expr as usize, None)));
            let first_loan = self.bk.loans.len();
            let r = self.expr(src_e, None);
            let zip_sources = saved_zip.and_then(|saved| std::mem::replace(&mut self.bk.zip_for_sources, saved))
                .and_then(|(_, sources)| sources);
            if let Some(previous) = previous {
                self.keep_overload.set(previous);
            }
            // The iterator holds these loans for the loop. A for expression
            // returns (), so they cannot flow into an enclosing block's tail.
            let srcs = self.bk_frame_end_quiet();
            // Keep the full iterator holder. Only the two bindings of a Zip item get narrower sources.
            let zip_sources = zip_sources.filter(|fields| srcs.iter().all(|src| fields.iter().any(|field| field.contains(src))));
            let (v, t) = r?;
            if t == Ty::Never {
                self.pop_scope();
                return Ok((None, Ty::Never));
            }
            // (`for _ in s` with s: `&mut S` and an `impl IntoIterator for &mut S` (or a `&mut` iterator):
            // `IntoIterator::into_iter(s)` takes a type parameter, so s is moved, not reborrowed, as for a `&mut Vec`)
            if self.bk_on() && adapters.is_empty() && is_place_expr(fexpr) && matches!(self.peek(fexpr), Some(Ty::Ref(true, _))) {
                self.bk_acc(fexpr, crate::acg::borrowck::Acc::Move);
            }
            self.bind("__exr_it".into(), t, v);
            self.bk_def_named("__exr_it", &srcs, src_e);
            // The iterator keeps the vector borrowed until the loop exits.
            // A mapped item can copy the reference stored in the vector.
            let excluded = if self.bk_on() {
                self.map_storage_loans(&self.collected_map_slots(zip_expr), first_loan)
            } else { Vec::new() };
            self.bk_iter_items_excluding("__exr_it", &srcs, &excluded);
            // Give diagnostics on the synthesized next call the loop
            // pattern's position, with the iterable as a fallback.
            let mut iter = path_expr("__exr_it");
            if let Expr::Path(_, p) = &mut iter {
                p.pos = fbody.spos.for_header().map_or_else(|| expr_start(fexpr), |(pattern, _)| pattern);
            }
            let call: &Expr = self.keep_expr(mcall(iter, "next", vec![]));
            // (the loop takes Iterator's `next`, not an inherent one of the iterator's type beside it: object's
            // `for node in &mut self.node_iter` with `NodeIterator::next(&mut self) -> Result<Option<..>>`)
            if let Ty::Struct(_) | Ty::Ref(true, Ty::Struct(_)) = t {
                self.keep_to_std(call, t);
            }
            let pat = Pat::TupleStruct(path_of("Some"), vec![(**fpat).clone()]);
            let written_item = self.gen_iter_item(fexpr, 0);
            let r = self.while_let_parts(&pat, call, fbody, "for", zip_sources, written_item);
            self.pop_scope();
            r?;
            return Ok((None, Ty::Unit));
        }
        // Loop over an array / slice by index
        let (by_ref, base_e): (Option<bool>, &Expr) = match e {
            Expr::Ref(m, x) => (Some(*m), x),
            _ => (None, e),
        };
        // `&a[lo..hi]` is a subslice (evaluated with its reference)
        let sub = matches!(base_e, Expr::Index(_, ix, _) if matches!(&**ix, Expr::Range(..)));
        // (a number, `bool` or `char` is no iterator: `for _ in *x` of `x: &mut i32`, E0277 at the expression)
        if let Some(t) = self.peek(e).filter(|t| t.is_int() || t.is_float() || matches!(t, Ty::Bool | Ty::Char)) {
            let n = self.prog.tn(t).replace('#', "");
            return Err(self.at(expr_start(e), format!("`{n}` is not an iterator (E0277)")));
        }
        // (nor is a reference to a reference to a sequence, `for x in s` of `s: &&Vec<T>`)
        if adapters.is_empty() && let Some(t @ Ty::Ref(_, Ty::Ref(..))) = self.peek(fexpr) {
            let n = self.prog.tn(t).replace('#', "");
            return Err(self.at(expr_start(fexpr), format!("`{n}` is not an iterator (E0277)")));
        }
        // (a range written with no reference, `for x in v[1..]`: the unsized slice, no iterator (E0277), as rustc)
        if by_ref.is_none() && sub {
            if let Expr::Index(b, _, _) = e {
                let el = match self.peek(b).map(|t| self.strip_refs(t)) {
                    Some(Ty::Array(el, _) | Ty::Slice(el)) => Some(format!("[{}]", self.prog.tn(*el))),
                    Some(Ty::Struct(sid)) if self.vec_fields(sid).is_some() => self.vec_fields(sid).map(|f| format!("[{}]", self.prog.tn(f.2))),
                    Some(Ty::Str) => Some("str".into()),
                    Some(Ty::Struct(sid)) if self.prog.structs[self.prog.base_of(sid) as usize].name == "String" => Some("str".into()),
                    _ => None,
                };
                if let Some(n) = el {
                    return Err(self.at(expr_start(e), format!("`{n}` is not an iterator (E0277)")));
                }
            }
        }
        let take_vec = owned_vec.filter(|_| adapters.first().is_none_or(|a| a == "into_iter"));
        // A consumed Vec's capacity can exceed its length, and neither is
        // available from the loop's start/end indices after iteration.
        let custom = self.global_hook("__exr_global_box_free").is_some();
        let mut capacity = None;
        let (ptr, len, elem) = if let Some((ptr_off, len_off, elem)) = take_vec {
            let (base, off) = if is_place_expr(base_e) && self.const_of(base_e).is_none() {
                let Place::Mem(base, off, _) = self.place(base_e)? else {
                    return err(expr_start(base_e), "owned Vec needs an address");
                };
                (base, off)
            } else {
                let (addr, ty) = self.expr(base_e, None)?;
                if ty == Ty::Never {
                    return Ok((None, Ty::Never));
                }
                (addr.ok_or("owned Vec needs an address")?, 0)
            };
            let ptr_off = off + ptr_off as i32;
            let len_off = off + len_off as i32;
            let ptr = self.load_pointer_word(base, ptr_off);
            let len = self.load_pointer_word(base, len_off);
            if custom && let Some(Ty::Struct(sid)) = base_ty {
                let field = self.prog.structs[sid as usize].fields.iter().find(|f| f.0 == "cap").ok_or("Vec needs a capacity")?;
                capacity = Some(self.load_pointer_word(base, off + field.2 as i32));
            }
            // Transfer the allocation and elements to the loop. The emptied Vec's drop is a no-op.
            let zero = self.b.ins().iconst(PTR, 0);
            self.store_scalar(Ty::Usize, zero, base, ptr_off);
            self.store_scalar(Ty::Usize, zero, base, len_off);
            (ptr, len, elem)
        } else {
            // (what a base that is no place borrows, `s.as_bytes()`, `(&v)`, `[&a, &b]`, is borrowed until the loop ends,
            // and its items hold it)
            let borrows = self.bk_on() && self.bk.for_items.last().is_some_and(|items| items.is_empty());
            let before = self.bk.call_temps.len();
            if borrows {
                self.bk_frame();
            }
            let base_of = if sub { e } else { base_e };
            let mutably = !self.prog.deref_mut_of.is_empty() && (by_ref == Some(true) || adapters.iter().any(|a| a == "iter_mut")) && self.through_deref_mut(base_of);
            let mut_recv = std::mem::replace(&mut self.mut_recv, if mutably { strip_paren(base_of) as *const Expr as usize } else { 0 });
            let base = self.indexable(base_of);
            self.mut_recv = mut_recv;
            if borrows {
                let mut sources = self.bk_frame_end_quiet();
                if base.is_ok() && self.bk_for_hold(&sources) {
                    if let Some(held @ None) = self.bk.for_temps.last_mut() {
                        *held = Some(before);
                    }
                    if adapters.iter().any(|a| matches!(a.as_str(), "copied" | "cloned")) {
                        sources.retain(|source| !matches!(source, borrowck::Src::Loan(_)));
                    }
                    if let Some(items) = self.bk.for_items.last_mut() {
                        *items = sources;
                    }
                }
            }
            base?
        };
        if let Some(loan) = subslice_loan {
            let held = self.bk.for_items.last().filter(|items| !items.is_empty()).cloned();
            self.bk_call_temp_all(&held.unwrap_or_else(|| vec![borrowck::Src::Loan(loan)]));
        }
        let mut mode = by_ref;
        let base_is_ref = by_ref.is_none() && matches!(self.peek(base_e), Some(Ty::Ref(..)));
        if base_is_ref {
            mode = Some(matches!(self.peek(base_e), Some(Ty::Ref(true, _))));
            // (`for n in v` with v: &mut Vec<T>: `IntoIterator::into_iter(v)` takes a type parameter, so v is moved,
            // not reborrowed: used after, E0382)
            if adapters.is_empty() && is_place_expr(base_e) && matches!(self.peek(base_e), Some(Ty::Ref(true, _))) {
                self.bk_acc(base_e, crate::acg::borrowck::Acc::Move);
            }
        }
        // (`copied` / `cloned` of the elements themselves, references an array or a Vec by value holds: `for x in
        // refs.into_iter().cloned()` of a `Vec<&String>`, and each past the first of a loop over references, `for x in
        // refs.iter().copied().cloned()`; whether each clones)
        let mut through: Vec<bool> = vec![];
        for a in &adapters {
            match a.as_str() {
                "iter" => mode = Some(false),
                "iter_mut" => mode = Some(true),
                "copied" | "cloned" => {
                    if mode.is_none() {
                        through.push(a == "cloned");
                    }
                    mode = None;
                }
                _ => {}
            }
        }
        // (`copied` is of a Copy, `cloned` of a Clone: the loop would read a String's bytes twice. Each asks it of what
        // the reference it gets points to)
        if mode.is_none() && adapters.iter().any(|a| matches!(a.as_str(), "copied" | "cloned")) {
            let mut copying = vec![];
            copying_adapters(fexpr, &mut copying);
            let first = copying.len().saturating_sub(through.len());
            // (after an `enumerate` the items are pairs, no references)
            let paired = adapters.iter().position(|a| a == "enumerate").map(|k| adapters[..k].iter().filter(|a| matches!(a.as_str(), "copied" | "cloned")).count());
            let mut of = elem;
            for (k, &(name, at)) in copying.iter().enumerate() {
                if paired.is_some_and(|paired| k >= paired) {
                    return err(at, "type mismatch: expected an iterator of `&_`, but it yields pairs of `enumerate` (E0271)");
                }
                if k >= first {
                    let Ty::Ref(false, inner) = of else {
                        return err(at, format!("type mismatch: expected an iterator of `&_`, but it yields `{}` (E0271)", self.prog.tn(of)));
                    };
                    of = *inner;
                }
                let tr = if name == "copied" { "Copy" } else { "Clone" };
                if self.prog.names_placeholder(of, 0) {
                    if let Some(message) = self.prog.tdb.caller_lacks(self.prog, of, tr, "", None, &[], &[]) {
                        return err(at, message);
                    }
                } else if matches!(of, Ty::Str | Ty::Slice(_) | Ty::Dyn(_))
                    || if name == "copied" { super::p1_expr::marker_surely_lacks(self.prog, of, tr) } else { self.prog.surely_not_clone(of, 1) }
                {
                    return err(at, format!("the trait bound `{}: {tr}` is not satisfied (E0277)", self.prog.tn(of)));
                }
            }
        }
        // (`for x in &[S { .. }]`: the array is a temporary the loop borrows; it is dropped at the end of the
        // statement, after the loop)
        if mode.is_some() && !sub && !is_place_expr(base_e) && self.needs_drop(elem) {
            if let Some(at @ Ty::Array(..)) = self.peek(base_e) {
                self.own_temp(ptr, at);
            }
        }
        // By value (`for x in arr`): the elements move into x, so the array is not dropped.
        // A Vec gets length 0 here, so its drop only frees the buffer
        // (`v.iter().copied()` / `.cloned()`: the elements are copied out of a borrow, v stays as it is)
        let borrowed = adapters.iter().any(|a| matches!(a.as_str(), "iter" | "iter_mut") || through.is_empty() && matches!(a.as_str(), "copied" | "cloned"));
        if mode.is_none() && !borrowed {
            let vec = match self.peek(base_e) {
                Some(Ty::Struct(sid)) => self.vec_fields(sid),
                _ => None,
            };
            if take_vec.is_none() {
                if let (Some((_, lo, _)), true) = (vec, is_place_expr(base_e)) {
                    if let Place::Mem(a, o, _) = self.place(base_e)? {
                        let z = self.b.ins().iconst(types::I64, 0);
                        self.store_scalar(Ty::Usize, z, a, o + lo as i32);
                    }
                } else if self.needs_drop(elem) {
                    self.mark_moved(base_e);
                }
            }
            // (the borrow check: `into_iter` takes the Vec / array, which is not used after (E0382). The elements are
            // read by the loop itself, not through it)
            if is_place_expr(base_e) && self.peek(base_e).is_some_and(|t| !matches!(t, Ty::Ref(..)) && !self.bk_ty(t).0) {
                self.bk_acc(base_e, crate::acg::borrowck::Acc::Move);
            }
        }
        // A loop that took ownership of the sequence also drops the items it never visits.
        let tail = if take_vec.is_some() || mode.is_none() && !borrowed
            && matches!(base_ty, Some(Ty::Array(..))) && self.needs_drop(elem)
        {
            self.scopes.push(vec![]);
            Some(self.own_for_tail(ptr, len, elem, take_vec.is_some(), if custom { Some(capacity.unwrap_or(len)) } else { None }))
        } else {
            None
        };
        let i = self.b.declare_var(types::I64);
        let start = if rev { len } else { self.b.ins().iconst(types::I64, 0) };
        self.b.def_var(i, start);
        let head = self.b.create_block();
        let body = self.b.create_block();
        let step = self.b.create_block();
        let exit = self.b.create_block();
        self.b.ins().jump(head, &[]);
        self.b.switch_to_block(head);
        self.bk_for_head();
        let iv = self.b.use_var(i);
        let c = if rev { self.b.ins().icmp_imm_u(IntCC::UnsignedGreaterThan, iv, 0) } else { self.b.ins().icmp(IntCC::UnsignedLessThan, iv, len) };
        self.b.ins().brif(c, body, &[], exit, &[]);
        self.b.switch_to_block(body);
        let idx = if rev {
            let v = self.b.ins().iadd_imm_s(iv, -1);
            self.b.def_var(i, v);
            v
        } else {
            iv
        };
        // (the elements not visited yet, for the tail's drop: none to drop, only the buffer to free, when they need no
        // drop)
        if let Some(tail) = tail.filter(|_| self.needs_drop(elem)) {
            if rev {
                self.b.ins().stack_store(idx, tail, FOR_TAIL_END);
            } else {
                let next = self.b.ins().iadd_imm_s(idx, 1);
                self.b.ins().stack_store(next, tail, FOR_TAIL_START);
            }
        }
        let addr = self.elem_addr(ptr, idx, elem);
        // (`v.iter().cloned()`: each element is cloned (`Clone::clone` of a reference to it, a user's `Clone` too), not
        // copied bit for bit; a primitive's clone is its copy)
        let prim = matches!(elem, Ty::I8 | Ty::I16 | Ty::I32 | Ty::I64 | Ty::I128 | Ty::Isize | Ty::U8 | Ty::U16 | Ty::U32 | Ty::U64 | Ty::U128 | Ty::Usize | Ty::F32 | Ty::F64 | Ty::Bool | Ty::Char | Ty::Unit | Ty::Ref(false, _));
        let clone_elems = mode.is_none() && borrowed && through.is_empty() && adapters.iter().any(|a| a == "cloned") && !prim
            // (of a type with the caller's parameters in it, what gives it Clone is judged above, a where clause too)
            && !self.prog.names_placeholder(elem, 0);
        let (val, vt) = match mode {
            Some(m) => (Some(addr), Ty::Ref(m, intern(elem))),
            None if !through.is_empty() => {
                let (mut val, mut vt) = self.read(Place::Mem(addr, 0, elem));
                for &clone in &through {
                    let Ty::Ref(false, inner) = vt else { break };
                    (val, vt) = if clone && !self.prog.names_placeholder(*inner, 0) {
                        self.bind("__exr_cl".into(), vt, val);
                        let ce = self.keep_expr(mcall(path_expr("__exr_cl"), "clone", vec![]));
                        self.keep_to_std(ce, *inner);
                        self.expr(ce, Some(*inner))?
                    } else if let Some(reference) = val {
                        self.read(Place::Mem(reference, 0, *inner))
                    } else {
                        (None, *inner)
                    };
                }
                (val, vt)
            }
            None if clone_elems => {
                self.bind("__exr_cl".into(), Ty::Ref(false, intern(elem)), Some(addr));
                let ce = self.keep_expr(mcall(path_expr("__exr_cl"), "clone", vec![]));
                self.keep_to_std(ce, elem);
                self.expr(ce, Some(elem))?
            }
            None => self.read(Place::Mem(addr, 0, elem)),
        };
        // (`for (i, x) in v.iter().enumerate()`: binds i and x separately, without building a pair)
        let tuple_pat = matches!(&**fpat, Pat::Tuple(t) if t.len() == 2);
        let (mut val, mut vt) = (val, vt);
        for (k, &backward) in numbers.iter().enumerate() {
            let number = if backward {
                let last = self.b.ins().iadd_imm_s(len, -1);
                self.b.ins().isub(last, idx)
            } else {
                idx
            };
            if tuple_pat && k + 1 == numbers.len() {
                self.pending_pair = Some((number, val, vt));
                (val, vt) = (None, Ty::Unit);
            } else {
                (val, vt) = self.make_pair(number, val, vt)?;
            }
        }
        self.for_body(f, val, vt, step, exit)?;
        self.b.switch_to_block(step);
        if !rev {
            let iv = self.b.use_var(i);
            let nx = self.b.ins().iadd_imm_s(iv, 1);
            self.b.def_var(i, nx);
        }
        self.b.ins().jump(head, &[]);
        self.b.switch_to_block(exit);
        if tail.is_some() {
            self.pop_scope();
        }
        Ok((None, Ty::Unit))
    }

    /// Builds the (usize, T) for enumerate in a temporary
    pub(crate) fn make_pair(&mut self, idx: Value, v: Option<Value>, t: Ty) -> R<V> {
        let base = self.prog.tuple_base(2);
        let inst = self.prog.instantiate(base, vec![Ty::Usize, t])?;
        let tt = Ty::Struct(inst);
        let a = self.temp(tt);
        let f = self.prog.structs[inst as usize].fields.clone();
        self.write(Place::Mem(a, f[0].2 as i32, Ty::Usize), Some(idx));
        self.write(Place::Mem(a, f[1].2 as i32, t), v);
        Ok((Some(a), tt))
    }

    /// Loop body: binds the value to the pattern, runs the body, and goes to step (the continue target)
    /// E0005: the pattern of a `for` must cover the element type (`for Some(x) in xs` does not)
    pub(crate) fn for_pat_check(&self, p: &Pat, t: Ty) -> R<()> {
        if self.user_code && !super::plainly_irrefutable(p) {
            self.lit_pat_type_check(p, t)?;
            if let Some(w) = self.non_exhaustive_pats(&[p], t) {
                let pos = match p {
                    Pat::Path(path) | Pat::TupleStruct(path, _) | Pat::Struct(path, _, _) => path.pos,
                    _ => SP,
                };
                return Err(self.at(pos, format!("refutable pattern in `for` loop binding: `{w}` not covered (E0005)")));
            }
        }
        Ok(())
    }

    /// A pattern coverage does not model (`[Some(x)]`): tested at run time, a trap where it does not match, so nothing
    /// binds from a payload that is not there
    pub(crate) fn runtime_pat_guard(&mut self, p: &Pat, place: Place) -> R<()> {
        if self.user_code && !super::plainly_irrefutable(p) && self.coverage(&[p], place.ty()).is_none() {
            let trap = self.b.create_block();
            self.pat_test(p, place, trap)?;
            let cur = self.b.create_block();
            self.b.ins().jump(cur, &[]);
            self.b.switch_to_block(trap);
            self.b.ins().trap(TrapCode::unwrap_user(2));
            self.b.switch_to_block(cur);
        }
        Ok(())
    }

    /// A `for` loop's item (at place, owned by the pass) after its pattern p bound from it (ob, pv0: the owning
    /// bindings and the moved parts before): what p did not move out of it is dropped at the end of the pass, as the
    /// temporary of `match next() { Some(p) => body }` is (`for (_, v) in pairs`, `for (n, _) in pairs`)
    fn for_item_rest(&mut self, place: Place, ob: usize, pv0: (usize, usize)) {
        let Place::Mem(a, 0, t) = place else { return };
        if matches!(t, Ty::Ref(..)) || !self.needs_drop(t) {
            return;
        }
        // (the bindings' scope is the innermost: own_rest takes the one around it, as release_outer leaves it)
        let top = self.scopes.pop();
        if self.owned_binds > ob {
            let parts = self.pat_parts(place, pv0);
            self.own_rest(Loc::Ptr(a), t, parts);
        } else {
            // (nothing that is dropped moved out: all of it, as a temporary scrutinee no pattern moved from)
            let flag = self.new_flag(true);
            let depth = self.scopes.len();
            self.temps.push(Owned { loc: Loc::Ptr(a), ty: t, flag, depth, off: 0, extendable: true });
        }
        if let Some(top) = top {
            self.scopes.push(top);
        }
    }

    pub(crate) fn for_body(&mut self, f: &Expr, val: Option<Value>, vt: Ty, step: Block, exit: Block) -> R<()> {
        let Expr::For(_, fpat, fexpr, fbody) = f else { unreachable!() };
        let written_item = self.gen_iter_item(fexpr, 0);
        // (what the pattern leaves of the item: dropped at the end of each pass, after the bindings)
        let (t_rest, bk_rest) = (self.temps.len(), self.bk.stmt_temps.len());
        self.scopes.push(vec![]);
        let to_place = |this: &mut Self, val: Option<Value>, vt: Ty| match val {
            Some(a) if vt.is_agg() => Place::Mem(a, 0, vt),
            Some(v) => {
                let var = this.b.declare_var(clif_ty(vt).unwrap());
                this.b.def_var(var, v);
                Place::Var(var, vt)
            }
            None => Place::Zst(vt),
        };
        if let (Some((idx, v, t)), Pat::Tuple(tp)) = (self.pending_pair.take(), &**fpat) {
            let pi = to_place(self, Some(idx), Ty::Usize);
            self.for_pat_check(&tp[0], Ty::Usize)?;
            self.runtime_pat_guard(&tp[0], pi)?;
            let pv = to_place(self, v, t);
            self.for_pat_check(&tp[1], t)?;
            self.runtime_pat_guard(&tp[1], pv)?;
            // (`for (ref i, ref x) in v.iter().enumerate()`: the pair is a temporary of the iteration too)
            let srcs0 = self.bk_for_item_srcs(t);
            let saved = self.bk_for_item_begin(f, t);
            let (ob, pv0) = (self.owned_binds, (self.pat_moved.len(), self.pat_vars.len()));
            let r = self.pat_bind(&tp[0], pi, BindMode::Move).and_then(|_| self.pat_bind(&tp[1], pv, BindMode::Move));
            self.bk_for_item_end(saved);
            self.bk.bind_srcs = srcs0;
            r?;
            self.bind_written_item(fpat, written_item);
            self.for_item_rest(pv, ob, pv0);
        } else {
            let place = to_place(self, val, vt);
            self.rg_for_item(f, vt);
            self.for_pat_check(fpat, place.ty())?;
            self.runtime_pat_guard(fpat, place)?;
            let srcs0 = self.bk_for_item_srcs(place.ty());
            let saved = self.bk_for_item_begin(f, place.ty());
            let (ob, pv0) = (self.owned_binds, (self.pat_moved.len(), self.pat_vars.len()));
            let r = self.pat_bind(fpat, place, BindMode::Move);
            self.bk_for_item_end(saved);
            self.bk.bind_srcs = srcs0;
            r?;
            self.bind_written_item(fpat, written_item);
            self.for_item_rest(place, ob, pv0);
            self.rg.pat = None;
        }
        let bound = self.pending_bound.take();
        let nb = self.loop_bounds.len();
        if let (Some(h), Pat::Ident(by_ref, mutable, name, _)) = (bound, &**fpat) {
            if !*mutable && !*by_ref {
                if let Some((l, _)) = self.lookup(name) {
                    self.loop_bounds.push((l, h));
                }
            }
        }
        self.loops.push(Loop {
            cont: step,
            brk: exit,
            breaks: 0,
            label: self.pending_label.take(),
            val: None,
            is_block: false,
            // break drops the scope of the pattern's bindings too
            depth: self.scopes.len() - 1,
            temps: t_rest,
            borrow_temps: bk_rest,
            no_value: Some("for"),
        });
        let (_, bt) = self.block(fbody, Some(Ty::Unit))?;
        self.loops.pop();
        self.loop_bounds.truncate(nb);
        self.pop_scope();
        if bt != Ty::Never {
            // (a body with a value: at its tail, as rustc points)
            self.same(block_end_pos(fbody), bt, Ty::Unit)?;
            self.drop_temps(t_rest);
            self.b.ins().jump(step, &[]);
        } else {
            self.temps.truncate(t_rest);
            self.b.ins().trap(TrapCode::unwrap_user(1));
        }
        Ok(())
    }

    /// Advance one element, skipping the surrogate interval in either direction for a char range.
    fn range_step(&mut self, value: Value, ty: Ty, rev: bool) -> Value {
        let next = self.b.ins().iadd_imm_s(value, if rev { -1 } else { 1 });
        if ty != Ty::Char {
            return next;
        }
        let (from, to) = if rev { (0xe000, 0xd7ff) } else { (0xd7ff, 0xe000) };
        let crosses_gap = self.b.ins().icmp_imm_u(IntCC::Equal, value, from);
        let to = self.b.ins().iconst(types::I32, to);
        self.b.ins().select(crosses_gap, to, next)
    }

    /// `for i in lo..hi` / `lo..=hi` / `(lo..hi).rev()`
    pub(crate) fn for_range(&mut self, f: &Expr, rg: &Expr, rev: bool, enumerate: bool) -> R<V> {
        let Expr::For(_, fpat, _, fbody) = f else { unreachable!() };
        let Expr::Range(start, end, closed) = rg else { unreachable!() };
        let Some(lo_e) = start else {
            // (`..10` / `..=10` is no iterator, E0277)
            let r = if *closed { "RangeToInclusive" } else { "RangeTo" };
            let el = match end.as_deref() {
                Some(e) if super::p2_call::is_int_lit(e) => "{integer}".to_string(),
                Some(e) => self.peek(e).map_or("_".to_string(), |t| self.prog.tn(t).replace('#', "")),
                None => "_".to_string(),
            };
            return Err(self.at(expr_start(rg), format!("`{r}<{el}>` is not an iterator (E0277)")));
        };
        // `for i in 0..`: an inclusive range up to the type's maximum (it never ends in practice)
        if end.is_none() && rev {
            return err(SP, "cannot reverse an unbounded range");
        }
        let hint = self.peek(lo_e).or_else(|| end.as_ref().and_then(|h| self.peek(h)));
        // An unsuffixed start is side-effect free and can take the type of the end
        // once the end is lowered, even if inference had defaulted both to i32.
        let end_value = if matches!(hint, None | Some(Ty::I32)) && super::p2_call::is_unsuffixed_int_lit(lo_e) {
            end.as_deref().filter(|hi| !super::p2_call::is_unsuffixed_int_lit(hi)).map(|hi| self.expr(hi, hint)).transpose()?
        } else {
            None
        };
        if end_value.is_some_and(|(_, ty)| ty == Ty::Never) {
            return Ok((None, Ty::Never));
        }
        let hint = end_value.map(|(_, ty)| ty).filter(|ty| ty.is_int()).or(hint);
        let (lo, lt) = self.expr(lo_e, hint)?;
        if !lt.is_int() && lt != Ty::Char {
            return err(SP, "range bounds must be integers");
        }
        let lo = lo.unwrap();
        let (hi, inclusive) = match end {
            Some(hi_e) => {
                let (hi, ht) = match end_value {
                    Some(value) => value,
                    None => self.expr(hi_e, Some(lt))?,
                };
                self.same(SP, ht, lt)?;
                (hi.unwrap(), *closed)
            }
            None => (self.int_const(lt, self.prog.prim_assoc_const(lt, "MAX").unwrap()), true),
        };
        let s = lt.signed();
        let ct = clif_ty(lt).unwrap();
        let lt_cc = if s { IntCC::SignedLessThan } else { IntCC::UnsignedLessThan };
        let le_cc = if s { IntCC::SignedLessThanOrEqual } else { IntCC::UnsignedLessThanOrEqual };
        // (`for k in 0..3`: with a lower bound >= 0 and a constant upper bound, k is below that bound)
        self.pending_bound = match (self.iconst_of(lo), self.iconst_of(hi)) {
            (Some(l), Some(h)) if l >= 0 && h >= 0 => Some(h as u64 + inclusive as u64),
            _ => None,
        };
        // -O: unrolls a loop of a small constant count (up to 4) (`for k in 0..3`: k is constant, indexes fold)
        if self.prog.opt && !enumerate {
            if let (Some(l), Some(h)) = (self.iconst_of(lo), self.iconst_of(hi)) {
                let h = h + inclusive as i64;
                if l <= h && h - l <= 4 {
                    // (E0005 also for a loop that runs no time: `for 0 in 0..0 {}`)
                    if let Expr::For(_, fp, _, _) = f {
                        self.for_pat_check(fp, lt)?;
                    }
                    let bound = self.pending_bound;
                    // (each unrolled turn is the loop its label names: `continue 'inner` in every copy of the body)
                    let label = self.pending_label.clone();
                    let exit = self.b.create_block();
                    let vals: Vec<i64> = if rev { (l..h).rev().collect() } else { (l..h).collect() };
                    for v in vals {
                        let step = self.b.create_block();
                        let iv = self.b.ins().iconst(ct, v);
                        self.pending_bound = bound;
                        self.pending_label = label.clone();
                        self.for_body(f, Some(iv), lt, step, exit)?;
                        self.b.switch_to_block(step);
                    }
                    self.b.ins().jump(exit, &[]);
                    self.b.switch_to_block(exit);
                    return Ok((None, Ty::Unit));
                }
            }
        }
        let i = self.b.declare_var(ct);
        // (the enumerate counter; not counted without enumerate)
        let n = self.b.declare_var(types::I64);
        let z = self.b.ins().iconst(types::I64, 0);
        self.b.def_var(n, z);
        let head = self.b.create_block();
        let body = self.b.create_block();
        let step = self.b.create_block();
        let exit = self.b.create_block();
        // Whether it is empty
        let nonempty = self.b.ins().icmp(if inclusive { le_cc } else { lt_cc }, lo, hi);
        // Current value: from lo going forward, from the last element going backward
        let upper = if inclusive { hi } else { self.range_step(hi, lt, true) };
        let first = if rev { upper } else { lo };
        self.b.def_var(i, first);
        self.b.ins().brif(nonempty, head, &[], exit, &[]);
        self.b.switch_to_block(head);
        // -O: reads the start and length of index receivers the loop does not change, before the loop
        let nh = self.hoisted.len();
        if self.prog.opt {
            self.hoist_index_bases(fbody, Some(fpat), None)?;
        }
        self.b.ins().jump(body, &[]);
        self.b.switch_to_block(body);
        let iv = self.b.use_var(i);
        let tuple_pat = matches!(&**fpat, Pat::Tuple(t) if t.len() == 2);
        let (val, vt) = if enumerate && tuple_pat {
            let nv = self.b.use_var(n);
            self.pending_pair = Some((nv, Some(iv), lt));
            (None, Ty::Unit)
        } else if enumerate {
            let nv = self.b.use_var(n);
            self.make_pair(nv, Some(iv), lt)?
        } else {
            (Some(iv), lt)
        };
        self.for_body(f, val, vt, step, exit)?;
        self.b.switch_to_block(step);
        let iv = self.b.use_var(i);
        if enumerate {
            let nv = self.b.use_var(n);
            let nn = self.b.ins().iadd_imm_s(nv, 1);
            self.b.def_var(n, nn);
        }
        // Leave after the last element is processed (no overflow even for lo..=MAX)
        let last = if rev { lo } else { upper };
        let done = self.b.ins().icmp(IntCC::Equal, iv, last);
        let nx = self.range_step(iv, lt, rev);
        let cont = self.b.create_block();
        self.b.ins().brif(done, exit, &[], cont, &[]);
        self.b.switch_to_block(cont);
        self.b.def_var(i, nx);
        self.b.ins().jump(body, &[]);
        self.b.switch_to_block(exit);
        self.hoisted.truncate(nh);
        Ok((None, Ty::Unit))
    }

    /// In the loop's body, an index receiver `x` / `x[i]` (x a local Vec, i a variable the body does not change)
    /// that does not change in the loop has its start and length read here (before the loop), for indexable to use.
    /// Not changing: in the body, x appears only as `x[..]..` (a read, or a scalar element assignment), x and i
    /// are not rebound, no macro or closure holds x. The body checks i of `x[i]` (with the comparison made before)
    /// (the key in hoisted is the Debug string of the receiver expression, `format!("{e:?}")`)
    pub(crate) fn hoist_index_bases(&mut self, body: &PBlock, pat: Option<&Pat>, cond: Option<&Expr>) -> R<()> {
        let mut sc = HoistScan { chains: vec![], other: Default::default(), assigned: Default::default(), bail: false };
        sc.visit_block(body);
        if let Some(p) = pat {
            sc.visit_pat(p);
        }
        if let Some(c) = cond {
            sc.visit_expr(c);
        }
        if sc.bail {
            return Ok(());
        }
        // An assigned element must be a scalar (assigning a row, `c[i] = vec![]`, changes the receiver)
        let mut bad: HashSet<String> = sc.other.clone();
        for (r, c, is_assign) in &sc.chains {
            if *is_assign {
                let full = c.last().map(|b| format!("{b:?}"));
                let _ = full;
                // (the left side's type: the receiver's element type)
                // (follows element types from the root's type, once per index)
                let elem_of = |this: &Self, t: Ty| -> Option<Ty> {
                    match this.strip_refs(t) {
                        Ty::Struct(sid) => this.vec_fields(sid).map(|f| f.2),
                        Ty::Array(e, _) | Ty::Slice(e) => Some(*e),
                        _ => None,
                    }
                };
                let mut t = self.lookup(r).map(|x| x.1);
                for _ in 0..c.len() {
                    t = t.and_then(|t| elem_of(self, t));
                }
                let elem_scalar = t.is_some_and(|t| !t.is_agg());
                if !elem_scalar {
                    bad.insert(r.clone());
                }
            }
        }
        let mut done: HashSet<String> = Default::default();
        for (r, c, _) in sc.chains.clone() {
            if bad.contains(&r) {
                continue;
            }
            // The root is a local Vec that exists before the loop
            // (a `&Vec` / `&mut Vec` argument too: if the body changes it, that shows as a method call or an assignment)
            let Some((_, rt)) = self.lookup(&r) else { continue };
            let Ty::Struct(rsid) = self.strip_refs(rt) else { continue };
            if self.vec_fields(rsid).is_none() {
                continue;
            }
            for (k, b) in c.iter().enumerate() {
                let key = format!("{b:?}");
                if done.contains(&key) || self.hoisted.iter().any(|h| h.0 == key) {
                    continue;
                }
                if k == 0 {
                    let (base, len, elem) = self.indexable(b)?;
                    self.hoisted.push((key.clone(), base, len, elem, None));
                    done.insert(key);
                    continue;
                }
                // `x[i]`: i is a variable from before the loop, which the body neither assigns nor rebinds
                let Expr::Index(_, ix, _) = b else { break };
                let Expr::Path(_, ip) = &**ix else { break };
                let Some(iname) = ident_of(ip).map(|i| i.to_string()) else { break };
                if sc.assigned.contains(&iname) || self.lookup(&iname).is_none() {
                    break;
                }
                let pkey = format!("{:?}", c[k - 1]);
                let Some(&(_, pb, pl, pe, _)) = self.hoisted.iter().rev().find(|h| h.0 == pkey) else { break };
                let Ty::Struct(esid) = pe else { break };
                let Some((po, lo, ee)) = self.vec_fields(esid) else { break };
                let (iv, it) = self.expr(ix, Some(Ty::Usize))?;
                let (Some(iv), Ty::Usize) = (iv, it) else { break };
                // (out of range: no read; the read goes to a dummy area, and the check in the body panics)
                let ok = self.b.ins().icmp(IntCC::UnsignedLessThan, iv, pl);
                let at = self.elem_addr(pb, iv, pe);
                let dummy = self.temp(pe);
                let addr = self.b.ins().select(ok, at, dummy);
                let rb = self.load_pointer_word(addr, po as i32);
                let rl = self.load_pointer_word(addr, lo as i32);
                self.hoisted.push((key.clone(), rb, rl, ee, Some((ok, pl, iv))));
                done.insert(key);
            }
        }
        Ok(())
    }

    // --- panic / macros / `?` ---------------------------------------------

    /// Panics if cond is set, for an arithmetic check (kind: 0 add, 1 sub, 2 mul, 3 div by zero, 4 rem by zero,
    /// 5 (unused), 6 negation, 7 shift left, 8 shift right, 9 division overflow, 10 remainder overflow)
    pub(crate) fn ovf_panic(&mut self, cond: Value, kind: u8, span: Sp) {
        self.cond_panic(cond, kind, span, None);
    }

    /// A panic with std's message for a check that is not an overflow (`(-4i32).isqrt()`), at span when cond holds
    pub(crate) fn msg_panic(&mut self, cond: Value, msg: &str, span: Sp) {
        self.cond_panic(cond, 12, span, Some(msg.to_string()));
    }

    fn cond_panic(&mut self, cond: Value, kind: u8, span: Sp, msg: Option<String>) {
        // A std program: a conditional trap (the handler main registers ends it as a panic, with 101).
        // It adds no branch or block, so a check costs one instruction to compile
        if self.prog.panic_handler.is_none() {
            let code = self.trap_site(kind, span, msg);
            self.b.ins().trapnz(cond, code);
            return;
        }
        // (with a `#[panic_handler]`, call it)
        let cont = self.b.create_block();
        let pb = self.b.create_block();
        self.b.set_cold_block(pb);
        self.b.ins().brif(cond, pb, &[], cont, &[]);
        self.b.switch_to_block(pb);
        self.panic_call(span);
        self.b.switch_to_block(cont);
    }

    /// Takes one panic trap code and records the place (kind, line, column) and message (the table goes in the .o,
    /// and the handler main registers looks it up by the faulting address). With too many, code 4, with no place
    /// (line in the file, 1-based column) of a span
    /// (there is no Span now (Sp = 0), so the line is computed as 0 (+ line_base) and the column as 0 (+ 1))
    pub(crate) fn loc(&mut self, span: Sp) -> (u32, u32) {
        self.loc_used = true;
        (span.line + self.origin.line_base, span.col + 1)
    }

    /// The line constants used by index checks and tracked calls can be
    /// moved with the containing body if the backend identifies every
    /// materialization. A different origin or any other use of loc()
    /// makes the entire body position-dependent as before.
    pub(crate) fn call_pos(&mut self, span: Sp) -> (u32, u32) {
        let base = self.origin.line_base;
        if self.inl.editable.get().is_none() || span.col >= 0xffff || self.loc_trap.is_some_and(|v| v != base) {
            return self.loc(span);
        }
        self.loc_trap = Some(base);
        (span.line + base, span.col + 1)
    }

    pub(crate) fn line_operand(&mut self, value: i64, shift: u32) -> Value {
        let ty = if shift == 0 { types::I32 } else { types::I64 };
        let raw = value & i64::MAX;
        if self.loc_used || self.inl.editable.get().is_none() || raw > i32::MAX as i64 {
            self.loc_used = true;
            return self.b.ins().iconst(ty, value);
        }
        // Source literals always have positive line numbers. Reserve zero
        // for the compiler's own line, shifted by 16 for a packed caller.
        let op = self.b.m.ops.len();
        let v = self.b.ins().iconst(ty, raw);
        self.b.m.literals.push((op, 0, shift));
        if value < 0 {
            let flag = self.b.ins().iconst(types::I64, i64::MIN);
            self.b.ins().bor(v, flag)
        } else {
            v
        }
    }

    pub(crate) fn trap_site(&mut self, kind: u8, span: Sp, msg: Option<String>) -> TrapCode {
        let k = self.traps.len();
        if k >= TRAP_SITE_MAX {
            return TrapCode::unwrap_user(4);
        }
        self.restore_caller();
        let info = if self.caller_loc {
            (kind as u32) << 27
        } else {
            // (the crate mark in the line's high bits is not in the trap table: lines are shifted when the .o is written)
            // (a place only here moves with its item: Blob::trap_base, unless the table has places of two origins)
            let base = self.origin.line_base;
            match self.loc_trap {
                None => self.loc_trap = Some(base),
                Some(b) if b != base => self.loc_used = true,
                _ => {}
            }
            let (l, c) = (span.line + base, span.col + 1);
            let l = l & 0xFFFFF;
            ((kind as u32) << 27) | (l.min(0xFFFF) << 11) | c.min(0x7FF)
        };
        let m = match msg {
            Some(m) => {
                let bytes = m.into_bytes();
                let start = self.data_start(&bytes);
                match (start..self.datas.len()).find(|&i| self.datas[i] == bytes) {
                    Some(i) => i as u32,
                    None => {
                        self.datas.push(bytes);
                        self.datas.len() as u32 - 1
                    }
                }
            }
            None => u32::MAX,
        };
        self.traps.push((info, m));
        TrapCode::unwrap_user(TRAP_SITE_BASE + k as u8)
    }

    /// In a user `#[track_caller]` fn, before a panic: `__EXR_CALLER` back to where the fn was called (a call in
    /// the body may have stored its own)
    pub(crate) fn restore_caller(&mut self) {
        if let (Some((v, t)), Some(&ci), Some(&ti)) = (self.caller_in, self.prog.const_index.get("__EXR_CALLER"), self.prog.const_index.get("__EXR_CALLER_TAB")) {
            let a = self.static_sym(ci);
            self.b.ins().store(mf(), v, a, 0);
            let a = self.static_sym(ti);
            self.b.ins().store(mf(), t, a, 0);
        }
    }

    /// Before a call to a user `#[track_caller]` fn: where it is called (line << 16 | column), marked (bit 63) as
    /// counted in this crate's panic table, whose address goes in `__EXR_CALLER_TAB` (the callee may be another
    /// crate's). In a `#[track_caller]` fn, where that one was called (restore_caller)
    pub(crate) fn store_tc_caller(&mut self, loc: i64) {
        if self.caller_in.is_some() {
            self.restore_caller();
            return;
        }
        let ix = &self.prog.const_index;
        let (Some(&ci), Some(&ti), Some(&tt)) = (ix.get("__EXR_CALLER"), ix.get("__EXR_CALLER_TAB"), ix.get("__EXR_TRAP_TABLE")) else { return };
        let v = self.line_operand(loc | i64::MIN, 16);
        let a = self.static_sym(ci);
        self.b.ins().store(mf(), v, a, 0);
        let t = self.static_sym(tt);
        let a = self.static_sym(ti);
        self.b.ins().store(mf(), t, a, 0);
    }

    /// The value, if it is an integer constant (to skip the division-by-zero check of `x % 4`)
    pub(crate) fn iconst_of(&self, v: Value) -> Option<i64> {
        self.b.iconst_value(v)
    }

    pub(crate) fn custom_panic_caller_helper(&self) -> Option<u32> {
        if self.prog.panic_handler.is_none() { return None; }
        let name = if self.prog.target.is_wasm() { "__exr_swap_wasm_panic_caller" } else { "__exr_swap_panic_caller" };
        self.prog.index.get(name).copied()
    }

    pub(crate) fn swap_custom_panic_caller(&mut self, location: Value) -> Option<Value> {
        let id = self.custom_panic_caller_helper()?;
        let f = self.fref(id, &self.prog.sigs[id as usize]);
        let call = self.b.ins().call(f, &[location]);
        self.b.inst_results(call).first().copied()
    }

    /// Panics: calls the `#[panic_handler]` if there is one (it does not return), and traps otherwise
    pub(crate) fn panic_call(&mut self, span: Sp) -> V {
        if let Some(h) = self.prog.panic_handler {
            let sig = self.prog.sigs[h as usize].clone();
            let info_ty = match sig.params.first() {
                Some(Ty::Ref(_, t)) => **t,
                _ => Ty::U8,
            };
            let info = if let Ty::Struct(sid) = info_ty
                && self.prog.struct_item.get(sid as usize).is_some_and(|&item| item >= self.prog.std_items_from)
                && let Some((Ty::Ptr(..), offset)) = self.prog.field(sid, "_location")
            {
                if let Some(location) = self.panic_location(span) {
                    let info = self.temp(info_ty);
                    self.b.ins().store(mf(), location, info, offset as i32);
                    info
                } else {
                    self.data_addr(vec![0; self.prog.size_align(info_ty).0 as usize])
                }
            } else {
                self.temp(info_ty)
            };
            let f = self.fref(h, &sig);
            self.b.ins().call(f, &[info]);
        }
        self.b.ins().trap(TrapCode::unwrap_user(3));
        self.dead()
    }

    /// Store the source location for a custom panic handler that has access to PanicInfo::location.
    pub(crate) fn panic_location(&mut self, span: Sp) -> Option<Value> {
        let Some((caller, declaration)) = self.custom_panic_caller else { return self.lexical_panic_location(span) };
        // A call through an ordinary function pointer erases tracking and uses the function's declaration.
        let fallback = self.lexical_panic_location(declaration).or_else(|| self.lexical_panic_location(span));
        let Some(fallback) = fallback else { return Some(caller) };
        let present = self.b.ins().icmp_imm(IntCC::NotEqual, caller, 0);
        Some(self.b.ins().select(present, caller, fallback))
    }

    fn lexical_panic_location(&mut self, span: Sp) -> Option<Value> {
        if span.line == 0 || !self.prog.index.contains_key("PanicInfo::location") { return None; }
        let source = self.prog.panic_source.as_ref()?;
        let (combined_line, column) = self.origin.diagnostic_pos(span);
        if combined_line > source.own_lines { return None; }
        let (file, line) = source.map.locate(combined_line);
        let column = source.map.fix_col(combined_line, column);
        let &loc = self.prog.struct_index.get("Location")?;
        let (file_ty, file_off) = self.prog.field(loc, "file")?;
        let (_, line_off) = self.prog.field(loc, "line")?;
        let (_, column_off) = self.prog.field(loc, "column")?;
        let place = self.temp(Ty::Struct(loc));
        let file = self.str_const(file);
        let dst = self.b.ins().iadd_imm(place, i64::from(file_off));
        self.copy(dst, file, file_ty);
        let line = self.b.ins().iconst(types::I32, i64::from(line));
        let column = self.b.ins().iconst(types::I32, i64::from(column));
        self.b.ins().store(mf(), line, place, line_off as i32);
        self.b.ins().store(mf(), column, place, column_off as i32);
        Some(place)
    }

    /// `vec![a, b, c]` / `vec![x; n]`: expands to Vec::with_capacity and push. plain: a `let` without a type is given it
    pub(crate) fn vec_macro(&mut self, p: &Path, g: &crate::parse::MacroArguments, expected: Option<Ty>, plain: bool) -> R<V> {
        let span = SP;
        let first_open = self.elems_first_open(expected, true);
        let mut elem = match expected {
            Some(Ty::Struct(sid)) => self.vec_fields(sid).map(|f| f.2),
            // When the Vec is borrowed as a slice, its element type is the slice's element type.
            Some(Ty::Slice(e)) if !has_hole(self.prog, *e) => Some(*e),
            _ => None,
        };
        let body = self.macro_args_of(g).and_then(|args| args.first().copied())
            .or_else(|| crate::ast_closure::vec_body_in(g, self.mbase).map(|e| &*self.keep_expr(e)));
        if let Some(Expr::Repeat(x, n)) = body {
            let (xv, xt) = self.expr(x, elem)?;
            let (nv, nt) = self.expr(n, Some(Ty::Usize))?;
            self.same(SP, nt, Ty::Usize)?;
            // (`from_elem<T: Clone>`, whatever n is)
            if self.user_code && (self.env_rigid || !self.prog.holds_placeholder(xt, 0)) && self.prog.lacks_clone_trait(xt) {
                let code = if self.env_rigid { super::RIGID_REPEAT_BOUND } else { "(E0277)" };
                return err(expr_start(x), format!("the trait bound `{}: Clone` is not satisfied {code}", self.prog.tn(xt)));
            }
            let nv = nv.unwrap();
            // (elements that need drop, or have a hand-written Clone, are cloned into place: `Vec::new()` + `resize(n, x)`)
            if !self.clone_trivial(xt, 0) && (self.needs_drop(xt) || self.prog.index.contains_key("Vec::resize")) {
                let Some(xv) = xv else { return Ok((None, Ty::Never)) };
                if !self.prog.index.contains_key("Vec::resize") {
                    return err(SP, "`vec![x; n]` needs a `Copy` element");
                }
                let (v, vt) = self.call_named("Vec::new", vec![xt], &[], span)?;
                let v = v.unwrap();
                let vr = if vt.is_agg() { v } else { unreachable!() };
                self.call_named("Vec::resize", vec![xt], &[(vr, Ty::Ref(true, intern(vt))), (nv, Ty::Usize), (xv, xt)], span)?;
                return Ok((Some(v), vt));
            }
            let (v, vt) = self.call_named("Vec::with_capacity", vec![xt], &[(nv, Ty::Usize)], span)?;
            let v = v.unwrap();
            // (`vec![(); n]`: a `()` has no value to write, and the length is n, as with std; the push loop below
            // would push nothing)
            if xv.is_none() && xt == Ty::Unit && let Ty::Struct(vsid) = vt && let Some((_, lo, _)) = self.vec_fields(vsid) {
                self.store_scalar(Ty::Usize, nv, v, lo as i32);
                return Ok((Some(v), vt));
            }
            // Writes straight into the allocation and sets the length to n at the end (no push calls, no capacity checks)
            if let (Some(xv), Ty::Struct(vsid)) = (xv, vt) {
                if let Some((po, lo, _)) = self.vec_fields(vsid) {
                    let (es, _) = self.prog.size_align(xt);
                    let p = self.load_pointer_word(v, po as i32);
                    // (1-byte elements (`vec![true; n]` / `vec![0u8; n]`) use memset)
                    if es == 1 && clif_ty(xt) == Some(types::I8) && self.prog.index.contains_key("__exr_memset") {
                        let c = self.b.ins().uextend(types::I32, xv);
                        self.call_named("__exr_memset", vec![], &[(p, Ty::Ptr(true, intern(Ty::U8))), (c, Ty::I32), (nv, Ty::Usize)], span)?;
                        self.store_scalar(Ty::Usize, nv, v, lo as i32);
                        return Ok((Some(v), vt));
                    }
                    let i = self.b.declare_var(types::I64);
                    let z = self.b.ins().iconst(types::I64, 0);
                    self.b.def_var(i, z);
                    let head = self.b.create_block();
                    let body = self.b.create_block();
                    let done = self.b.create_block();
                    self.b.ins().jump(head, &[]);
                    self.b.switch_to_block(head);
                    let iv = self.b.use_var(i);
                    let more = self.b.ins().icmp(IntCC::UnsignedLessThan, iv, nv);
                    self.b.ins().brif(more, body, &[], done, &[]);
                    self.b.switch_to_block(body);
                    let off = self.b.ins().imul_imm_s(iv, es.max(1) as i64);
                    let a = self.b.ins().iadd(p, off);
                    if es > 0 {
                        self.write(Place::Mem(a, 0, xt), Some(xv));
                    }
                    let next = self.b.ins().iadd_imm_s(iv, 1);
                    self.b.def_var(i, next);
                    self.b.ins().jump(head, &[]);
                    self.b.switch_to_block(done);
                    self.store_scalar(Ty::Usize, nv, v, lo as i32);
                    return Ok((Some(v), vt));
                }
            }
            // for i in 0..n { v.push(x) }
            let i = self.b.declare_var(types::I64);
            let z = self.b.ins().iconst(types::I64, 0);
            self.b.def_var(i, z);
            let head = self.b.create_block();
            let body = self.b.create_block();
            let done = self.b.create_block();
            self.b.ins().jump(head, &[]);
            self.b.switch_to_block(head);
            let iv = self.b.use_var(i);
            let more = self.b.ins().icmp(IntCC::UnsignedLessThan, iv, nv);
            self.b.ins().brif(more, body, &[], done, &[]);
            self.b.switch_to_block(body);
            if let Some(xv) = xv {
                self.call_prelude_inherent("Vec::push", vec![xt], &[(v, Ty::Ref(true, intern(vt))), (xv, xt)], span)?;
            }
            let next = self.b.ins().iadd_imm_s(iv, 1);
            self.b.def_var(i, next);
            self.b.ins().jump(head, &[]);
            self.b.switch_to_block(done);
            return Ok((Some(v), vt));
        }
        let kept: Vec<&Expr> = match body {
            Some(Expr::Array(xs)) => xs.iter().collect(),
            _ => self.macro_args(p, g)?.into_iter().map(|a| &*self.keep_expr(a)).collect(),
        };
        // (elements that are distinct closures with no captures and one signature: their fn pointer, as for an array)
        let is_clo = |t: Option<Ty>| matches!(t, Some(Ty::Struct(s)) if self.prog.closure_of_struct.contains_key(&self.prog.base_of(s)));
        let mut lubbed = false;
        // (also over the first element's `&String`, which inference may have given)
        let string_ref = |t: Option<Ty>| matches!(t, Some(Ty::Ref(_, Ty::Struct(s))) if self.prog.struct_index.get("String") == Some(&self.prog.base_of(*s)));
        if (plain || expected.is_none()) && let Some(array) = body {
            self.elements_hinted(array)?;
        }
        if elem.is_none() && let Some(array @ Expr::Array(_)) = body {
            elem = self.met(array);
        }
        if elem.is_none() || string_ref(elem) {
            if let Some(t) = self.str_refs_lub(&kept) {
                elem = Some(t);
            }
        }
        if elem.is_none() || is_clo(elem) {
            if let Some(f) = self.closures_lub(&kept) {
                elem = Some(f);
                lubbed = true;
                self.lub_fnptr += 1;
            }
        }
        let mut vals = vec![];
        let mut prefix = vec![];
        let count = kept.len();
        for (k, a) in kept.into_iter().enumerate() {
            // (`vec![&f()]`: a macro's arguments are not extended, the temporary goes away with the statement)
            let d0 = self.bk.direct.len();
            if self.bk_on() && !self.bk.macro_let {
                borrowck::direct_ref(self.prog, a, &mut self.bk.direct);
            }
            let moved = k == 0 && self.elem_first_hint(first_open, a, elem);
            let want = elem;
            let r = self.expr(a, elem);
            self.bk.direct.truncate(d0);
            let r = r.and_then(|(v, t)| if t == Ty::Never { Ok((v, t)) } else { match elem { Some(e) => self.same(SP, t, e).map(|_| (v, t)), None => Ok((v, t)) } });
            let (v, t) = match r {
                Ok(x) => x,
                Err(er) => {
                    if lubbed {
                        self.lub_fnptr -= 1;
                    }
                    return Err(er);
                }
            };
            if t == Ty::Never {
                if lubbed {
                    self.lub_fnptr -= 1;
                }
                return Ok((None, Ty::Never));
            }
            // (an element coerced to the type known before it, the expected one's or the first element's: a place of a
            // `&mut` is reborrowed, and the Vec holds the loan (`vec![v, w]`, then `*w = 1` while it lives, E0506))
            if let (Some(w @ Ty::Ref(..)), false) = (want, moved) {
                self.bk_reborrow_let(a, w);
            }
            if elem.is_none() {
                elem = Some(t);
            }
            if self.cleanup_head.is_some() && k + 1 < count && let Some(value) = v {
                let index = self.temps.len();
                if self.own_temp(value, t).is_some() { prefix.push(index); }
            }
            vals.push(v);
        }
        self.finish_prefix(prefix);
        if lubbed {
            self.lub_fnptr -= 1;
        }
        let Some(e) = elem else {
            return err(span, "type annotations needed for an empty `vec![]`");
        };
        let n = self.b.ins().iconst(types::I64, vals.len() as i64);
        let (v, vt) = self.call_named("Vec::with_capacity", vec![e], &[(n, Ty::Usize)], span)?;
        let v = v.unwrap();
        for x in vals {
            // (an element of a type with no value, `vec![(), ()]`, is pushed too: the Vec counts it)
            let x = match x {
                Some(x) => x,
                None if !e.is_agg() && clif_ty(e).is_none() => self.b.ins().iconst(types::I8, 0),
                None => continue,
            };
            self.call_prelude_inherent("Vec::push", vec![e], &[(v, Ty::Ref(true, intern(vt))), (x, e)], span)?;
        }
        Ok((Some(v), vt))
    }

    pub(crate) fn macro_args(&self, p: &Path, g: &crate::parse::MacroArguments) -> R<Vec<Expr>> {
        match crate::ast_closure::macro_args_in(g, self.mbase) {
            Some(v) => Ok(v),
            None => {
                // (the parser's own error for an argument that is no expression: `assert!({one! two})`)
                let inner = g.get(1..g.len().saturating_sub(1)).unwrap_or("");
                for part in split_top(inner, ",").unwrap_or_default() {
                    // (`L:C: expected one of ..` with a token there, `end of input: expected one of ..` at the end)
                    if let Err(e) = crate::parse::parse_expr(&part) {
                        if let Some(i) = e.find("expected one of") {
                            return err(SP, e[i..].trim().to_string());
                        }
                    }
                }
                let name = p.segs.last().map(|s| s.name.as_str()).unwrap_or("");
                err(SP, format!("cannot parse the arguments of `{name}!`"))
            }
        }
    }

    /// Record which format_args! buffers a let owns, including those in extending block tails.
    pub(crate) fn mark_format_args_scopes(&mut self, initializer: &Expr) -> usize {
        fn collect(prog: &Program, e: &Expr, found: &mut impl FnMut(&Expr)) {
            fn tail(block: &crate::parse::Block) -> Option<&Expr> {
                match block.stmts.last() {
                    Some(Stmt::Expr(tail, false)) => Some(tail),
                    _ => None,
                }
            }

            match e {
                Expr::Macro(p, ..) if p.segs.last().is_some_and(|s| s.name == "format_args") => {
                    found(e);
                }
                Expr::Paren(x) | Expr::Ref(_, x) | Expr::Cast(x, _) => collect(prog, x, found),
                Expr::Tuple(xs) | Expr::Array(xs) => {
                    for x in xs {
                        collect(prog, x, found);
                    }
                }
                Expr::Call(f, xs) if borrowck::is_ctor_path(prog, f) => {
                    for x in xs {
                        collect(prog, x, found);
                    }
                }
                Expr::Struct(_, fields, _) => {
                    for (_, value) in fields {
                        collect(prog, value, found);
                    }
                }
                Expr::Block(_, _, block) => {
                    if let Some(e) = tail(block) {
                        collect(prog, e, found);
                    }
                }
                Expr::If(_, first, second) => {
                    if let Some(e) = tail(first) {
                        collect(prog, e, found);
                    }
                    if let Some(e) = second {
                        collect(prog, e, found);
                    }
                }
                Expr::Match(_, arms) => {
                    for arm in arms {
                        collect(prog, &arm.body, found);
                    }
                }
                _ => {}
            }
        }

        let start = self.format_args_scopes.len();
        let depth = self.scopes.len() - 1;
        collect(self.prog, initializer, &mut |expr| {
            let loan = if self.bk_on() && self.bk.level >= 2 {
                self.string_ty().ok().map(|ty| self.bk_format_args_loan(expr, ty, Some(depth)))
            } else {
                None
            };
            self.format_args_scopes.push((expr as *const Expr as usize, depth, loan));
        });
        start
    }

    /// Supported macros: panic! / unreachable! / todo! / unimplemented! / assert! / assert_eq! /
    /// assert_ne! (and the debug_ forms) / matches!. Messages are not formatted
    pub(crate) fn macro_(&mut self, p: &Path, g: &crate::parse::MacroArguments, expected: Option<Ty>, original: Option<&Expr>) -> R<V> {
        let name = p.segs.last().map(|s| s.name.clone()).unwrap_or_default();
        match name.as_str() {
            crate::ast_summary::STATIC_CALLBACK_MACRO => {
                let Some(ty @ Ty::Fn(_)) = expected else {
                    return err(SP, "an initializer callback needs a function pointer type");
                };
                let callback = Expr::Macro(p.clone(), g.clone(), Default::default());
                let data = crate::ast_consteval::eval(self.prog, &callback, ty)?;
                let address = self.data_addr_val(data)?;
                Ok((Some(self.b.ins().load(PTR, mf(), address, 0)), ty))
            }
            "vec" => {
                let start = self.bk_mark();
                let value = self.vec_macro(p, g, expected, original.is_some_and(|e| self.is_plain_init(e)))?;
                // The element expressions exist only while expanding vec!.
                // Preserve their loans for the later return-value check.
                if let Some(call) = original && self.bk_on() && self.bk.in_ret != 0 && self.bk_ty(value.1).1
                    && let Some(srcs) = self.bk.frames.last().and_then(|frame| frame.get(start..))
                    && !srcs.is_empty()
                {
                    self.bk.returned_calls.insert(call as *const Expr as usize, srcs.to_vec());
                }
                Ok(value)
            }
            "format" | "print" | "println" | "eprint" | "eprintln" | "write" | "writeln" => self.fmt_macro(p, g, &name),
            // `dbg!(e)`: prints `[file:line:col] e = {:#?}` to stderr and returns e
            "dbg" => {
                let args = self.macro_args(p, g)?;
                let (sl, sc) = self.loc(self.mstart);
                // (`dbg!()`: only the place)
                if args.is_empty() {
                    let ex = Expr::Macro(path_of("eprintln"), format!("(\"[src/main.rs:{sl}:{sc}]\")").into(), crate::parse::Span::default());
                    let ex: &Expr = self.keep_expr(ex);
                    return self.expr(ex, expected);
                }
                // (each argument: printed and given back; `dbg!(a, b)` is the tuple of them, of the arguments as parsed,
                // whose types inference recorded)
                let texts = macro_arg_texts(g);
                let one = |e: &Expr, t: &str| {
                    let head = format!("[src/main.rs:{sl}:{sc}] {} = ", tokens_text(t));
                    let mut body = Expr::Block(
                        None,
                        false,
                        PBlock {
                            stmts: vec![
                                Stmt::Expr(Expr::Macro(path_of("eprintln"), format!("(\"{{}}{{:#?}}\", {head:?}, &__exr_dbg)").into(), crate::parse::Span::default()), true),
                                Stmt::Expr(path_expr("__exr_dbg"), false),
                            ],
                            spos: Default::default(),
                        },
                    );
                    // A borrowed temporary must live until the surrounding
                    // statement ends. Match on that borrow. For other values
                    // keep the let binding, which records moves of places.
                    if !matches!(strip_paren(e), Expr::Ref(..)) && let Expr::Block(_, _, b) = &mut body {
                        b.stmts.insert(0, let_stmt("__exr_dbg", e.clone()));
                        return body;
                    }
                    let arm = crate::parse::Arm {
                        pat: Pat::Ident(false, false, "__exr_dbg".into(), None),
                        pos: expr_start(e), guard: None, body,
                    };
                    Expr::Match(Box::new(e.clone()), vec![arm])
                };
                let blocks: Vec<Expr> = args.iter().enumerate().map(|(i, e)| one(e, texts.get(i).map(|s| s.as_str()).unwrap_or(""))).collect();
                let ex = if blocks.len() == 1 { blocks.into_iter().next().unwrap() } else { Expr::Tuple(blocks) };
                let ex: &Expr = self.keep_expr(ex);
                // Cloning the operand into the expansion changes its address.
                // Register temporary borrows on the expanded expressions so
                // a result stored past this statement still gets E0716.
                let mark = self.bk.direct.len();
                let extended = self.bk.extended.len();
                if self.bk_on() {
                    let items = match ex { Expr::Tuple(items) => &items[..], _ => std::slice::from_ref(ex) };
                    for item in items {
                        if let Expr::Match(operand, _) = item {
                            let temps = if self.bk.macro_let { &mut self.bk.extended } else { &mut self.bk.direct };
                            borrowck::direct_ref(self.prog, operand, temps);
                        }
                    }
                }
                let result = if let Expr::Match(operand, arms) = ex && expected.is_some() {
                    self.bk_frame();
                    let place = self.scrut_place(operand, expected, &[&arms[0].pat]);
                    let sources = self.bk_frame_end_quiet();
                    place.and_then(|p| match p {
                        Some(place) => self.match_with_scrutinee(ex, expected, Some((place, sources))),
                        None => Ok((None, Ty::Never)),
                    })
                } else {
                    self.expr(ex, expected)
                };
                self.bk.direct.truncate(mark);
                self.bk.extended.truncate(extended);
                result
            }
            "panic" | "unreachable" | "todo" | "unimplemented" => {
                if self.prog.panic_handler.is_none() {
                    // Message: a plain string as it is; with a format, formatted first; then panics through a prelude function
                    let args = self.macro_args(p, g)?;
                    if self.user_code && (self.const_fn || self.const_initializer) {
                        if args.len() > 1 && !matches!(args.as_slice(), [fmt, _] if str_lit(fmt).as_deref() == Some("{}")) {
                            return err(p.pos, "cannot call non-const formatting macro in const contexts (E0015)");
                        }
                        if let [arg @ Expr::Lit(_, at)] = args.as_slice() && str_lit(arg).is_none() {
                            return err(*at, "argument to panic!() in a const context must have type &str");
                        }
                    }
                    if self.user_code && self.edition() >= 2021 && let Some(arg @ Expr::Lit(_, at)) = args.get(0)
                        && str_lit(arg).is_none()
                    {
                        return err(*at, "format argument must be a string literal");
                    }
                    if name == "panic" && let [Expr::Call(f, inputs)] = args.as_slice()
                        && inputs.is_empty() && let Expr::Path(None, path) = strip_paren(f)
                        && matches!(path.segs.as_slice(), [.., tr, method] if tr.name == "Default" && tr.args.is_empty() && method.name == "default")
                        && self.lookup("Default").is_none()
                    {
                        return err(path.pos, "type annotations needed for the panic payload (E0283)");
                    }
                    // In the 2015/2018 panic macro, a lone argument is a
                    // payload. Non-string payloads do not require Display.
                    if self.edition() < 2021 && name == "panic"
                        && let [arg] = args.as_slice() && str_lit(arg).is_none()
                        && !matches!(arg, Expr::Macro(..))
                        && self.peek(arg).is_some_and(|t| !matches!(t, Ty::Ref(_, Ty::Str)) && !matches!(t, Ty::Struct(s) if self.std_struct_name(s) == "String"))
                    {
                        let (v, ty) = self.expr(arg, None)?;
                        if ty == Ty::Never { return Ok(self.dead()); }
                        if let Some(v) = v && self.prog.index.contains_key("__core_panic_any") {
                            self.call_named("__core_panic_any", vec![ty], &[(v, ty)], p.pos)?;
                        }
                        let code = self.trap_site(12, self.mstart, Some("Box<dyn Any>".into()));
                        self.b.ins().trap(code);
                        return Ok(self.dead());
                    }
                    let head = match name.as_str() {
                        "unreachable" => "internal error: entered unreachable code",
                        "todo" => "not yet implemented",
                        "unimplemented" => "not implemented",
                        _ => "",
                    };
                    let lit = match args.first().and_then(str_lit) {
                        Some(s) if args.len() == 1 && (!s.contains('{')
                            || self.edition() < 2021 && matches!(name.as_str(), "panic" | "unreachable")) => Some(s),
                        _ => None,
                    };
                    // (a program without the formatting parts (using no formatting) prints only the format string's fixed part)
                    let lit = if lit.is_none() && !self.prog.index.contains_key("__exr_panic_fmt") {
                        match args.first().and_then(str_lit) {
                            Some(v) => {
                                let fixed = v.split('{').next().unwrap_or("").trim_end_matches(": ").to_string();
                                if fixed.is_empty() { None } else { Some(fixed) }
                            }
                            _ => None,
                        }
                    } else {
                        lit
                    };
                    if !args.is_empty() && lit.is_none() {
                        if self.prog.index.contains_key("__exr_panic_fmt") {
                            let (s, st) = if self.edition() < 2021 && args.len() == 1
                                && matches!(name.as_str(), "panic" | "unreachable") && str_lit(&args[0]).is_none()
                            {
                                // Before 2021 a single expression is the payload,
                                // not a format string. unreachable! displays it.
                                let fmt = self.keep_expr(Expr::Lit("\"{}\"".into(), p.pos));
                                self.fmt_macro_args(vec![fmt, &args[0]], "format")?
                            } else {
                                let message = g.clone();
                                self.takes_message_args(&message, g, 0);
                                let e: &Expr = self.keep_expr(Expr::Macro(path_of("format"), message, crate::parse::Span { start: self.mstart, at: self.mbase }));
                                self.expr(e, None)?
                            };
                            if let Some(s) = s {
                                let pre = if head.is_empty() { String::new() } else { format!("{head}: ") };
                                let pv = self.str_const(&pre);
                                let (sl, sc) = if self.caller_loc {
                                    (0, 0)
                                } else {
                                    let (l, c) = self.loc(self.mstart);
                                    (l as i64, c as i64)
                                };
                                let l = self.b.ins().iconst(types::I32, sl);
                                let c = self.b.ins().iconst(types::I32, sc);
                                self.restore_caller();
                                let sref = Ty::Ref(false, intern(Ty::Str));
                                self.call_named("__exr_panic_fmt", vec![Ty::Unit], &[(pv, sref), (s, Ty::Ref(false, intern(st))), (l, Ty::U32), (c, Ty::U32)], SP)?;
                            }
                            self.b.ins().trap(TrapCode::unwrap_user(3));
                            return Ok(self.dead());
                        }
                    }
                    let msg = match (lit, head) {
                        (Some(m), "") => m,
                        (Some(m), h) => format!("{h}: {m}"),
                        (None, "") => "explicit panic".to_string(),
                        (None, h) => h.to_string(),
                    };
                    let code = self.trap_site(12, self.mstart, Some(msg));
                    self.b.ins().trap(code);
                    return Ok(self.dead());
                }
                Ok(self.panic_call(self.mstart))
            }
            "assert" | "debug_assert" => {
                let args = self.macro_args(p, g)?;
                if self.user_code && self.edition() >= 2021 && let Some(arg @ Expr::Lit(_, at)) = args.get(1)
                    && str_lit(arg).is_none()
                {
                    return err(*at, "format argument must be a string literal");
                }
                let Some(c) = args.first() else {
                    return err(SP, "assert! needs a condition");
                };
                // (a message to format, `assert!(n <= max, "{} over {}", n, max)` / `"{n} over"`: `if !(c) { panic!(..) }`,
                // the panic at the assert's place)
                let texts = macro_arg_texts(g);
                let fmt = match args.get(1) {
                    Some(m) => args.len() > 2 || str_lit(m).is_some_and(|s| s.contains(['{', '}'])),
                    None => false,
                };
                if fmt && texts.len() >= 2 {
                    let (message, at) = crate::ast_closure::macro_tail_after(g, 1, self.mbase)
                        .unwrap_or_else(|| (format!("({})", texts[1..].join(",")).into(), self.mbase));
                    let sp = crate::parse::Span { start: self.mstart, at };
                    self.takes_message_args(&message, g, 1);
                    let pm = Expr::Macro(path_of("panic"), message, sp);
                    let not = Expr::Unary("!".into(), Box::new(Expr::Paren(Box::new(c.clone()))), crate::parse::Span::default());
                    let body = crate::parse::Block { stmts: vec![crate::parse::Stmt::Expr(pm, true)], spos: Default::default() };
                    let e: &Expr = self.keep_expr(Expr::If(Box::new(not), body, None));
                    self.expr(e, None)?;
                    return Ok((None, Ty::Unit));
                }
                // The condition in assert! is negated before it is tested.
                // An overloaded Not may itself produce the required bool.
                let overloaded = self.prog.impld_traits.contains("Not");
                let negate = overloaded && matches!(self.peek(c), Some(Ty::Struct(sid)) if self.prog.std_method(sid, "not").is_some());
                let c: &Expr = self.keep_expr(if negate {
                    Expr::Unary("!".into(), Box::new(c.clone()), crate::parse::Span::default())
                } else { c.clone() });
                let (cv, ct) = self.expr(c, Some(Ty::Bool))?;
                self.same(SP, ct, Ty::Bool)?;
                if let Some(cv) = cv {
                    let cv = if negate { self.b.ins().icmp_imm_u(IntCC::Equal, cv, 0) } else { cv };
                    let text = tokens_text(texts.first().map(|s| s.as_str()).unwrap_or(""));
                    let msg = match args.get(1).and_then(str_lit) {
                        Some(s) if args.len() == 2 => s,
                        _ => format!("assertion failed: {text}"),
                    };
                    self.panic_unless_at(cv, 12, self.mstart, Some(msg));
                }
                Ok((None, Ty::Unit))
            }
            "assert_eq" | "assert_ne" | "debug_assert_eq" | "debug_assert_ne" => {
                let args = self.macro_args(p, g)?;
                if self.user_code && self.edition() >= 2021 && let Some(arg @ Expr::Lit(_, at)) = args.get(2)
                    && str_lit(arg).is_none()
                {
                    return err(*at, "format argument must be a string literal");
                }
                if args.len() < 2 {
                    return err(SP, format!("{name}! needs two arguments"));
                }
                // Compare as `a == b` / `a != b` (structural comparison, a hand-written eq, String and &str too)
                let (a, b) = (&args[0], &args[1]);
                if self.user_code && let (Some(lhs), Some(rhs)) = (self.peek(a), self.peek(b))
                    && matches!((lhs, rhs), (Ty::Ref(_, Ty::Array(..)), Ty::Array(..)) | (Ty::Array(..), Ty::Ref(_, Ty::Array(..))))
                {
                    return Err(self.at(self.mstart, format!("can't compare `{}` with `{}` (E0277)", self.prog.tn(lhs), self.prog.tn(rhs))));
                }
                // (`assert_eq!(foo, foo)` of a fn item, whose own type, `fn() {foo}`, has no PartialEq: E0369 at the
                // macro, as std's `*left_val == *right_val`)
                if self.user_code && let Some(item) = self.fn_item_value(a).filter(|&f| !self.prog.sigs[f as usize].is_generic()) {
                    let op = if name.ends_with("_eq") { "==" } else { "!=" };
                    return Err(self.at(self.mstart, format!("binary operation `{op}` cannot be applied to type `{}` (E0369)", self.fn_item_ty_shown(item))));
                }
                // (a range index, `mockdata[..n]`, as it is: `&(mockdata[..n])` would take the unsized slice by value; `&mockdata[..n]`
                // borrows it, as std's `match (&$left, &$right)` does)
                let paren = |x: &Expr| match strip_paren(x) {
                    i @ Expr::Index(_, ix, _) if matches!(**ix, Expr::Range(..)) => i.clone(),
                    _ => Expr::Paren(Box::new(x.clone())),
                };
                // With formatting available, also prints the left / right values ({:?}) as rustc does (a, b evaluated once)
                if self.prog.panic_handler.is_none() && self.prog.index.contains_key("__exr_panic_fmt") {
                    // (a side whose `{:?}` the failure's message needs and a type of the program's lacks: at the
                    // macro, not at the message built below, whose positions are its own text's)
                    for x in [a, b] {
                        if let Some(l) = self.peek(x).and_then(|t| self.debug_lacking(t, false, 0)) {
                            return Err(self.at(self.mstart, self.debug_lacking_error(l)));
                        }
                    }
                    let op = if name.ends_with("_eq") { "==" } else { "!=" };
                    let (l, c) = if self.caller_loc { (0u32, 0u32) } else { self.loc(self.mstart) };
                    // (the references compared where one side is a range index, an unsized slice: `&[u8; 16] == &[u8]`, as
                    // std's `*left_val == *right_val` compares the unsized places)
                    let range_ix = |x: &Expr| matches!(strip_paren(x), Expr::Index(_, ix, _) if matches!(**ix, Expr::Range(..)));
                    let by_ref = range_ix(a) || range_ix(b);
                    let deref = |n: &str| if by_ref { path_expr(n) } else { Expr::Unary("*".into(), Box::new(path_expr(n)), crate::parse::Span::default()) };
                    let cmp = Expr::Binary(op.to_string(), Box::new(deref("__exr_l")), Box::new(deref("__exr_r")), crate::parse::Span::default());
                    let fail_src = if args.len() > 2 {
                        let fmt = format!("assertion `left {op} right` failed: {{}}\n  left: {{:?}}\n right: {{:?}}");
                        format!("{{ let __exr_m = (); __exr_panic_fmt::<()>(\"\", &format!({fmt:?}, __exr_m, __exr_l, __exr_r), {l}u32, {c}u32); }}")
                    } else {
                        let fmt = format!("assertion `left {op} right` failed\n  left: {{:?}}\n right: {{:?}}");
                        format!("{{ __exr_panic_fmt::<()>(\"\", &format!({fmt:?}, __exr_l, __exr_r), {l}u32, {c}u32); }}")
                    };
                    let Expr::Block(_, _, mut fail) = crate::parse::parse_expr(&fail_src)? else {
                        return err(SP, "internal: cannot build the assert_eq! message");
                    };
                    if args.len() > 2 {
                        let (message, at) = crate::ast_closure::macro_tail_after(g, 2, self.mbase)
                            .unwrap_or_else(|| (format!("({})", macro_arg_texts(g)[2..].join(",")).into(), self.mbase));
                        let sp = crate::parse::Span { start: self.mstart, at };
                        self.takes_message_args(&message, g, 2);
                        fail.stmts[0] = let_stmt("__exr_m", Expr::Macro(path_of("format"), message, sp));
                    }
                    // (a number literal only on the left: the right goes first and gives the left its type (`assert_eq!(2, n)`))
                    let num_lit = |e: &Expr| matches!(e, Expr::Lit(t, _) if matches!(lit::lit(t), Some(Lit::Int(_) | Lit::Float(_))));
                    let lets = if num_lit(a) && !num_lit(b) {
                        vec![let_stmt("__exr_r", Expr::Ref(false, Box::new(paren(b)))), let_stmt("__exr_l", Expr::Ref(false, Box::new(paren(a))))]
                    } else {
                        vec![let_stmt("__exr_l", Expr::Ref(false, Box::new(paren(a)))), let_stmt("__exr_r", Expr::Ref(false, Box::new(paren(b))))]
                    };
                    let mut stmts = lets;
                    stmts.push(Stmt::Expr(Expr::If(Box::new(Expr::Unary("!".into(), Box::new(Expr::Paren(Box::new(cmp))), crate::parse::Span::default())), fail, None), false));
                    let e: &Expr = self.keep_expr(Expr::Block(None, false, PBlock { stmts, spos: Default::default() }));
                    // Both operands belong to one assertion expression. Their
                    // temporary receivers live through comparison and formatting,
                    // just as the generated shared references do.
                    if self.bk_on() && let Expr::Block(_, _, block) = e {
                        for stmt in &block.stmts[..2] {
                            if let Stmt::Let(_, _, Some(init), _, _) = stmt {
                                borrowck::direct_ref_recv(self.prog, init, &mut self.bk.extended);
                            }
                        }
                    }
                    // The generated let no longer points at the argument tree inference solved.
                    // Preserve inferred array and numeric types for the generated temporaries.
                    if let Some(args) = self.macro_args_of(g) {
                        let inferred = |i: usize| args.get(i).and_then(|e| self.lets.get(&(*e as *const Expr as usize))).copied();
                        let (i0, i1) = (inferred(0), inferred(1));
                        if let (Some(ty @ Ty::Array(_, 0)), Expr::Block(_, _, block)) = (i1, e)
                            && matches!(strip_paren(b), Expr::Array(items) if items.is_empty())
                            && !self.prog.has_param(ty) && !has_hole(self.prog, ty)
                        {
                            let right = usize::from(!num_lit(a) || num_lit(b));
                            let key = crate::ast_infer::stmt_key(&block.stmts[right]);
                            self.lets.insert(key, Ty::Ref(false, intern(ty)));
                        }
                        if let (Some(lhs), Some(rhs), Expr::Block(_, _, blk)) = (i0, i1, e)
                            && matches!(lhs, Ty::Dyn(_)) != matches!(rhs, Ty::Dyn(_))
                        {
                            // (an object against a value of another type, `assert_eq!(*f, 1)` of an `f: &dyn Foo` with
                            // `trait Foo: PartialEq<i32>`: the other side keeps its own type, as `==` takes it. The
                            // object's is its place's, which the code generator reads itself)
                            let l = if num_lit(a) && !num_lit(b) { 1 } else { 0 };
                            let (at, t) = if matches!(lhs, Ty::Dyn(_)) { (1 - l, rhs) } else { (l, lhs) };
                            self.lets.insert(crate::ast_infer::stmt_key(&blk.stmts[at]), Ty::Ref(false, intern(t)));
                        }
                        if let (Some(lhs), Some(rhs), Expr::Block(_, _, blk)) = (i0, i1, e) {
                            if (rhs.is_int() || rhs.is_float()) && self.prog.numeric_eq_rhs(lhs, rhs.is_float()) == Some(rhs) {
                                let r = if num_lit(a) && !num_lit(b) { 0 } else { 1 };
                                self.lets.insert(crate::ast_infer::stmt_key(&blk.stmts[r]), Ty::Ref(false, intern(rhs)));
                            }
                        }
                    }
                    self.expr(e, Some(Ty::Unit))?;
                    return Ok((None, Ty::Unit));
                }
                let op = if name.ends_with("_eq") { "==" } else { "!=" };
                let e: &Expr = self.keep_expr(Expr::Binary(op.to_string(), Box::new(paren(a)), Box::new(paren(b)), crate::parse::Span::default()));
                let (c, ct) = self.expr(e, Some(Ty::Bool))?;
                self.same(SP, ct, Ty::Bool)?;
                if let Some(c) = c {
                    let op = if name.ends_with("_eq") { "==" } else { "!=" };
                    self.panic_unless_at(c, 12, self.mstart, Some(format!("assertion `left {op} right` failed")));
                }
                Ok((None, Ty::Unit))
            }
            "matches" => {
                let (e, pat, guard) = crate::ast_closure::matches_parts_in(g, self.mbase).ok_or("matches!: cannot parse `(expr, pattern)`")?;
                // (use the same expression type inference read, if there is one: its type records are looked up by address)
                let kept = self.macro_args_of(g);
                let e = kept.as_ref().and_then(|v| v.first()).copied().unwrap_or_else(|| self.keep_expr(e));
                let guard = kept.as_ref().and_then(|v| v.get(1)).copied().or_else(|| guard.map(|g| self.keep_expr(g)));
                // (a reparsed expression: type inference records are looked up by position)
                self.in_fmt_args += 1;
                let expected = self.qualified_pattern_literal_ty(e, &[&pat]);
                let sc = self.scrutinee_as(e, expected);
                self.in_fmt_args -= 1;
                let Some(place) = sc? else {
                    return Ok((None, Ty::Never));
                };
                let no = self.b.create_block();
                let merge = self.b.create_block();
                let res = self.b.append_block_param(merge, types::I8);
                self.pat_test(&pat, place, no)?;
                self.scopes.push(vec![]);
                // (the bindings only serve the guard: no move out of the scrutinee and no drop (its temporary drops))
                let n_owned = self.owned.len();
                self.pat_bind(&pat, place, BindMode::Move)?;
                self.owned.truncate(n_owned);
                if let Some(g) = guard {
                    if let Some(c) = self.guard_condition(g)? {
                        self.require(c, no);
                    }
                }
                self.pop_scope();
                let one = self.b.ins().iconst(types::I8, 1);
                self.b.ins().jump(merge, &[one]);
                self.b.switch_to_block(no);
                let zero = self.b.ins().iconst(types::I8, 0);
                self.b.ins().jump(merge, &[zero]);
                self.b.switch_to_block(merge);
                let _ = expected;
                Ok((Some(res), Ty::Bool))
            }
            // `offset_of!(Type, field)` / `offset_of!(Type, a.b)`: the field's offset in the layout
            "offset_of" => {
                let a = macro_arg_texts(g);
                let [ty, fields] = a.as_slice() else {
                    return err(SP, "`offset_of!` takes a type and a field");
                };
                let Ok(Expr::Cast(_, pt)) = crate::parse::parse_expr(&format!("0 as {ty}")) else {
                    return err(SP, "`offset_of!`: cannot read the type");
                };
                let mut t = self.parse_ty(&pt)?;
                let mut off = 0u32;
                for f in fields.split('.') {
                    let f = f.trim();
                    let Ty::Struct(sid) = t else {
                        return err(SP, format!("`offset_of!`: `{}` has no fields", self.prog.tn(t)));
                    };
                    let Some((ft, fo)) = self.prog.field(sid, f) else {
                        return err(SP, format!("no field `{f}` on type `{}`", self.prog.tn(t)));
                    };
                    if ft.is_unsized() || matches!(ft, Ty::Struct(id) if self.prog.struct_tail_unsized(id, 0)) {
                        return err(SP, format!("the size for values of type `{}` cannot be known at compilation time (E0277)", self.prog.tn(ft)));
                    }
                    off += fo;
                    t = ft;
                }
                Ok((Some(self.b.ins().iconst(types::I64, off as i64)), Ty::Usize))
            }
            // `addr_of!(p)` / `addr_of_mut!(p)`: `&raw const p` / `&raw mut p`
            "addr_of" | "addr_of_mut" => {
                let a = macro_arg_texts(g);
                let Some(x) = a.first() else {
                    return err(SP, format!("`{name}!` takes a place"));
                };
                // (the `&raw` type inference read, kept by the invocation: the place's subexpressions with their types)
                if let Some(args) = self.macro_args_of(g)
                    && let [raw @ Expr::RawRef(..)] = args.as_slice()
                {
                    return self.expr(raw, expected.filter(|t| matches!(t, Ty::Ptr(..))));
                }
                // (`&x` as a raw pointer: the same address)
                let src = if name == "addr_of_mut" { format!("&mut ({x})") } else { format!("&({x})") };
                let e = crate::parse::parse_expr_at(&src, self.mbase)?;
                let e: &Expr = self.keep_expr(e);
                let want = expected.filter(|t| matches!(t, Ty::Ptr(..)));
                self.raw_ref += 1;
                let r = self.expr(e, want);
                self.raw_ref -= 1;
                match r? {
                    (v, Ty::Ref(m, i)) => Ok((v, Ty::Ptr(m, i))),
                    r => Ok(r),
                }
            }
            // `try!(e)` (2015): `e?`
            "r#try" | "try" => {
                if let Some(args) = self.macro_args_of(g) && let [e @ Expr::Try(_)] = args.as_slice() {
                    return self.expr(e, expected);
                }
                let args = self.macro_args(p, g)?;
                let Some(x) = args.into_iter().next() else {
                    return err(SP, "`try!` takes an expression");
                };
                let e: &Expr = self.keep_expr(Expr::Try(Box::new(x)));
                self.expr(e, expected)
            }
            // `ready!(e)` (std::task): `match e { Poll::Ready(t) => t, Poll::Pending => return Poll::Pending }`, the
            // tree type inference read where there is one
            "ready" => {
                let e: &Expr = match self.macro_args_of(g) {
                    Some(v) if !v.is_empty() => v[0],
                    _ => {
                        let m = crate::ast_closure::ready_match_in(g, self.mbase).ok_or("`ready!` takes one expression")?;
                        self.keep_expr(m)
                    }
                };
                self.expr(e, expected)
            }
            // `stringify!(tokens)` / `concat!("a", 1, 'c', true)` / `line!()` / `column!()`: literals
            "stringify" | "concat" | "line" | "column" => {
                let text = match name.as_str() {
                    "stringify" | "concat" => match lit_macro_text(name.as_str(), g) {
                        Ok(t) => format!("{t:?}"),
                        Err(e) => return err(SP, e),
                    },
                    _ => {
                        self.loc_used = true;
                        // (the place as written: a body's items are moved, and their names before it on its line renamed)
                        let (l, c) = self.origin.diagnostic_pos(self.mstart);
                        let (l, c) = self.prog.trait_import_position(l, c);
                        let v = if name == "line" { l } else { c };
                        let e: &Expr = self.keep_expr(Expr::Lit(format!("{v}u32"), crate::parse::Pos::default()));
                        return self.expr(e, expected);
                    }
                };
                let e: &Expr = self.keep_expr(Expr::Lit(text, crate::parse::Pos::default()));
                self.expr(e, expected)
            }
            // `assert_matches!(e, pat)`: `assert!(matches!(e, pat))`; `format_args!(..)`: the formatted String
            "assert_matches" | "debug_assert_matches" => {
                let e: &Expr = self.keep_expr(Expr::Macro(path_of("assert"), g.rewrap(0, g.len(), "(matches!", ")"), crate::parse::Span::default()));
                self.expr(e, expected)
            }
            // (an `Arguments` that holds the text, where the prelude has it: its Debug is the text as Display gives it,
            // as std's (proc-macro2's `debug.field("lit", &format_args!("{}", self.repr))` prints no quotes))
            "format_args" => {
                if self.prog.index.contains_key("__exr_fmt_literal_arguments")
                    && let Ok(arguments) = self.macro_args(p, g)
                    && let [literal] = arguments.as_slice()
                    && let Some(text) = str_lit(literal)
                    && let Ok(parts) = super::p7_fmt_hash_cmp::parse_fmt(&text, 0, &mut Vec::new(), self.mbase)
                {
                    let text = parts.into_iter().map(|part| match part {
                        super::p7_fmt_hash_cmp::FmtPiece::Lit(text) => Some(text),
                        super::p7_fmt_hash_cmp::FmtPiece::Arg { .. } => None,
                    }).collect::<Option<String>>();
                    if let Some(text) = text {
                        let literal = Expr::Lit(format!("{text:?}"), crate::parse::Pos::default());
                        let call = self.keep_expr(Expr::Call(Box::new(path_expr("__exr_fmt_literal_arguments")), vec![literal]));
                        return self.expr(call, None);
                    }
                }
                // (at the call's own place: the arguments read again are where inference read them, so a closure in
                // them, `format_args!("{:?}", o.map(|x| x + 1))`, is the one it typed)
                let fmt = Expr::Macro(path_of("format"), g.clone(), crate::parse::Span { start: self.mstart, at: self.mbase });
                if !self.prog.index.contains_key("__exr_fmt_arguments") {
                    let e = self.keep_expr(fmt);
                    return self.expr(e, None);
                }

                self.rg_late_on();
                let took = self.rg.last_took;
                let kept = self.keep.len();
                let scope = original.and_then(|original| {
                    let key = original as *const Expr as usize;
                    self.format_args_scopes.iter().rev().find(|&&(k, ..)| k == key).copied()
                });
                let fmt = Box::new(fmt);
                let key = &*fmt as *const Expr as usize;
                let e = self.keep_expr(Expr::Call(Box::new(path_expr("__exr_fmt_arguments")), vec![Expr::Ref(false, fmt)]));
                let saved = std::mem::replace(&mut self.format_args_backing, scope.map(|(_, depth, _)| (key, depth)));
                let result = self.expr(e, None);
                self.format_args_backing = saved;
                let value = result?;
                if let Some(original) = original {
                    self.rg_alias_lowered(original, took, kept, Some(value.1));
                    if self.bk_on() && self.bk.level >= 2 {
                        let loan = match scope.and_then(|(_, _, loan)| loan) {
                            Some(loan) => loan,
                            None => self.bk_format_args_loan(original, self.string_ty()?, None),
                        };
                        self.bk_use_temp_loan(original as *const Expr as usize, loan);
                    }
                }
                Ok(value)
            }
            // `compile_error!("msg")`: the error it names, here
            "compile_error" => {
                let args = self.macro_args(p, g)?;
                match args.first().and_then(str_lit) {
                    Some(m) => err(SP, m),
                    None => err(SP, "compile_error! takes a string literal"),
                }
            }
            // `option_env!("X")`: no build-time environment here
            "option_env" => {
                let args = self.macro_args(p, g)?;
                if args.len() != 1 {
                    return err(SP, "option_env! takes 1 argument");
                }
                if str_lit(&args[0]).is_none() {
                    return err(SP, "argument must be a string literal");
                }
                // (always an `Option<&'static str>`)
                let ob = *self.prog.struct_index.get("Option").ok_or("Option is not available")?;
                let t = Ty::Struct(self.prog.instantiate(ob, vec![Ty::Ref(false, intern(Ty::Str))])?);
                let e: &Expr = self.keep_expr(path_expr("None"));
                self.expr(e, Some(t))
            }
            // `cfg!(..)` left by the cfg pass: `version(..)` (unstable), or a cfg! the pass did not reach
            "cfg" if g.to_string().contains("version") => err(SP, "`cfg(version)` is experimental and subject to change (E0658)"),
            // `compile_error!("msg")`: the error, as written
            "compile_error" => {
                let args = self.macro_args(p, g)?;
                match args.first().and_then(|a| str_lit(a)) {
                    Some(m) => err(SP, m),
                    None => err(SP, "compile_error! takes 1 argument"),
                }
            }
            // `env!("X")` left by the preprocessor (macros::expand_env): X is not set
            "env" => {
                let args = self.macro_args(p, g)?;
                // (`env!("X", "message")`: the message is the error)
                match (args.first().and_then(|a| str_lit(a)), args.get(1).and_then(|a| str_lit(a))) {
                    (Some(_), Some(m)) => err(SP, m),
                    (Some(n), None) => err(SP, format!("environment variable `{n}` not defined at compile time")),
                    (None, _) => err(SP, "expected string literal"),
                }
            }
            // `is_x86_feature_detected!("avx2")`: no detection at run time, so only what every x86-64 has (sse, sse2):
            // a caller takes its fallback (memchr's sse2 routines instead of its avx2 ones)
            "is_x86_feature_detected" => {
                let args = self.macro_args(p, g)?;
                let Some(f) = args.first().and_then(|a| str_lit(a)) else {
                    return err(SP, "is_x86_feature_detected! takes a string literal");
                };
                let v = self.b.ins().iconst(types::I8, matches!(f.as_str(), "sse" | "sse2" | "fxsr") as i64);
                Ok((Some(v), Ty::Bool))
            }
            // (x86's unsigned `div` with the dividend in rdx:rax, num-bigint's div_wide: as Rust, a block that divides
            //  the wide value and assigns the quotient and remainder places, which inference read too; likewise an SSE2
            //  instruction on xmm registers, constant_time_eq's `pcmpeqb {a}, {b}`: the intrinsic's call, asm_sse2)
            "asm" if let Some(src) = crate::ast_closure::asm_rust(g) => {
                if self.user_code && self.unsafe_ok == 0 && self.mstart.line != 0 {
                    return err(self.mstart, "use of inline assembly is unsafe and requires unsafe function or block (E0133)");
                }
                if self.const_fn || self.const_initializer {
                    let place = if self.const_fn { "constant functions" } else { "constant initializers" };
                    return err(self.mstart, format!("inline assembly is not allowed in {place} (E0015)"));
                }
                if self.prog.target != crate::target::Target::X86_64Linux {
                    return err(self.mstart, "this inline assembly requires x86-64");
                }
                let e = crate::parse::parse_expr_at(&src, self.mbase)?;
                let e: &Expr = self.keep_expr(e);
                self.expr(e, None)
            }
            "asm" => {
                let Some((effect, operands)) = parse_asm(g, self.mbase) else {
                    return err(self.mstart, "macro `asm!` is not supported");
                };
                if self.user_code && self.unsafe_ok == 0 && self.mstart.line != 0 {
                    return err(self.mstart, "use of inline assembly is unsafe and requires unsafe function or block (E0133)");
                }
                if self.const_fn || self.const_initializer {
                    let place = if self.const_fn { "constant functions" } else { "constant initializers" };
                    return err(self.mstart, format!("inline assembly is not allowed in {place} (E0015)"));
                }
                if let AsmEffect::AccumulatorCall { width, input } = effect {
                    return self.accumulator_call(width, input, operands);
                }
                if let AsmEffect::LinuxSyscall { registers, output } = effect {
                    return self.linux_syscall_asm(registers, operands, output);
                }
                if let AsmEffect::X86Transfer { transfer, width } = effect {
                    return self.x86_transfer_asm(transfer, width, operands);
                }
                if let AsmEffect::LockedNot(width) = effect {
                    if self.prog.target != crate::target::Target::X86_64Linux {
                        return err(self.mstart, "`lock not` inline assembly requires x86-64");
                    }
                    let mut operands = operands.into_iter();
                    let operand = operands.next().expect("locked not has one input");
                    let e: &Expr = self.keep_expr(operand.value);
                    let (address, ty) = self.expr(e, None)?;
                    if ty == Ty::Never {
                        return Ok((None, Ty::Never));
                    }
                    let address_type = ty.is_int() && ty.bits() == 64
                        || matches!(ty, Ty::Ptr(_, inner) | Ty::Ref(_, inner) if !inner.is_fat());
                    let Some(address) = address.filter(|_| address_type) else {
                        return err(self.mstart, format!("cannot use value of type `{}` as an x86-64 assembly address", self.prog.tn(ty)));
                    };
                    self.b.ins().atomic_not(width, address);
                    return Ok((None, Ty::Unit));
                }
                let conditional_move = matches!(effect, AsmEffect::ConditionalMove { .. });
                let scalar_float = matches!(effect, AsmEffect::ScalarSqrt(_) | AsmEffect::ScalarFma(_));
                if (conditional_move || scalar_float) && self.prog.target != crate::target::Target::X86_64Linux {
                    return err(self.mstart, "this inline assembly requires x86-64");
                }
                let mut outputs = vec![];
                let mut values = vec![];
                for operand in operands {
                    let e: &Expr = self.keep_expr(operand.value);
                    let at = expr_start(e);
                    let (place, value, ty) = if operand.inout && !operand.discard && operand.split.is_none() {
                        let constant = self.const_of(e).is_some_and(|id| self.prog.consts[id as usize].stat.is_none());
                        if !is_place_expr(e) || constant {
                            return err(at, "invalid asm output");
                        }
                        if let Some(message) = self.immutable_static(e) {
                            return err(at, message);
                        }
                        self.bk.place_depth += 1;
                        let mutable = std::mem::replace(&mut self.bk.place_mut, true);
                        let place = self.place(e);
                        self.bk.place_mut = mutable;
                        self.bk.place_depth -= 1;
                        let place = place?;
                        self.bk_acc(e, borrowck::Acc::Modify);
                        let (value, ty) = self.read(place);
                        (Some(place), value, ty)
                    } else {
                        let (value, ty) = self.expr(e, None)?;
                        (None, value, ty)
                    };
                    if ty == Ty::Never {
                        return Ok((None, Ty::Never));
                    }
                    if conditional_move || scalar_float {
                        values.push((place, value, ty));
                        continue;
                    }
                    let legal = ty.is_int() && (16..=64).contains(&ty.bits()) || ty.is_float() || matches!(ty, Ty::Fn(_))
                        || matches!(ty, Ty::Ptr(_, inner) | Ty::Ref(_, inner) if !inner.is_fat());
                    if !legal {
                        return err(self.mstart, format!("cannot use value of type `{}` for inline assembly", self.prog.tn(ty)));
                    }
                    if place.is_some() || operand.split.is_some() {
                        let saved = Place::Mem(self.temp(ty), 0, ty);
                        self.write(saved, value);
                        outputs.push((place, operand.split, saved));
                    }
                }
                if let AsmEffect::ConditionalMove { nonzero, comparison_bits, move_bits } = effect {
                    let bad_operands = || err(self.mstart, "unsupported operands for conditional move inline assembly");
                    let cc = if nonzero { IntCC::NotEqual } else { IntCC::Equal };
                    let condition = match (comparison_bits, values.as_slice()) {
                        (None, [(None, Some(test), ty), ..]) if ty.is_int() && ty.bits() == 8 => {
                            self.b.ins().icmp_imm(cc, *test, 0)
                        }
                        (Some(width), [(None, Some(lhs), lt), (None, Some(rhs), rt), ..])
                            if lt.is_int() && rt.is_int() && lt.bits() == width && rt.bits() == width =>
                        {
                            self.b.ins().icmp(cc, *lhs, *rhs)
                        }
                        _ => return bad_operands(),
                    };
                    let [.., (Some(place), Some(current), current_ty), (None, Some(new), new_ty)] = values.as_slice()
                    else { return bad_operands() };
                    // Only the low bits of a wider register are read back into a narrow Rust operand.
                    if !current_ty.is_int() || !new_ty.is_int() || current_ty.bits() != new_ty.bits()
                        || !(16..=move_bits).contains(&current_ty.bits())
                    {
                        return bad_operands();
                    }
                    let selected = self.b.ins().select(condition, *new, *current);
                    self.write(*place, Some(selected));
                    return Ok((None, Ty::Unit));
                }
                if let AsmEffect::ScalarSqrt(expected) | AsmEffect::ScalarFma(expected) = effect {
                    let bad_operands = || err(self.mstart, format!("scalar floating-point inline assembly expects `{}` operands", self.prog.tn(expected)));
                    if values.iter().any(|(_, value, ty)| value.is_none() || *ty != expected) {
                        return bad_operands();
                    }
                    let [first, rest @ ..] = values.as_slice() else { return bad_operands() };
                    let (Some(place), Some(x), _) = *first else { return bad_operands() };
                    let result = match rest {
                        [] => self.b.ins().sqrt(x),
                        [(_, Some(y), _), (_, Some(z), _)] => {
                            // Both backends use libm's single-rounding operation for the asm.
                            let symbol = if expected == Ty::F32 { "fmaf" } else { "fma" };
                            let function = self.b.import_function(symbol, vec![clif_ty(expected).unwrap()]);
                            let call = self.b.ins().call(function, &[x, *y, *z]);
                            self.b.inst_results(call)[0]
                        }
                        _ => return bad_operands(),
                    };
                    self.write(place, Some(result));
                    return Ok((None, Ty::Unit));
                }
                // Keep the compiler barrier even when the template contains no machine instructions.
                self.b.ins().fence();
                // Evaluate split output places after all inputs, in source
                // order. An output may overwrite a later operand's input.
                for (place, split, saved) in outputs {
                    let (value, ty) = self.read(saved);
                    let place = if let Some(output) = split {
                        let output = self.keep_expr(*output);
                        let place = self.asm_output_place(output)?;
                        let other = place.ty();
                        let integer = |t: Ty| t.is_int() || matches!(t, Ty::Ptr(..) | Ty::Ref(..) | Ty::Fn(_));
                        if ty != other && !(integer(ty) && integer(other) && clif_ty(ty) == clif_ty(other) && !other.is_fat()) {
                            return err(expr_start(output), "incompatible types for asm inout argument");
                        }
                        self.bk_assign(output, &[]);
                        place
                    } else {
                        place.expect("tied asm output")
                    };
                    self.write(place, value);
                }
                Ok((None, Ty::Unit))
            }
            _ => err(SP, format!("macro `{name}!` is not supported")),
        }
    }

    fn accumulator_call(&mut self, width: u32, input: bool, operands: Vec<AsmOperand>) -> R<V> {
        if self.prog.target != crate::target::Target::X86_64Linux {
            return err(self.mstart, "this inline assembly requires x86-64 Linux");
        }
        let [callee, data] = <[AsmOperand; 2]>::try_from(operands).ok().expect("call operands");
        let target: &Expr = self.keep_expr(callee.value);
        let (Some(address), Ty::Fn(_)) = self.expr(target, None)? else {
            return err(self.mstart, "expected a function pointer as assembly call target");
        };
        let expr: &Expr = self.keep_expr(data.value);
        let dest: &Expr = match data.split { Some(e) => self.keep_expr(*e), None => expr };
        let place = self.asm_output_place(dest)?;
        let valid = |t: Ty| t.is_int() && t.bits() == width;
        if !valid(place.ty()) { return err(self.mstart, "invalid accumulator output type"); }
        let initial = if input {
            let (value, ty) = if std::ptr::eq(expr, dest) {
                self.bk_acc(expr, borrowck::Acc::Modify);
                self.read(place)
            } else { self.expr(expr, Some(place.ty()))? };
            let Some(value) = value.filter(|_| valid(ty)) else { return err(self.mstart, "invalid accumulator input type") };
            if width == 8 { self.b.ins().uextend(PTR, value) } else { value }
        } else { self.b.ins().iconst(PTR, 0) };
        let function = self.b.import_function("__exr_x86_call_rax", vec![PTR]);
        let call = self.b.ins().call(function, &[address, initial]);
        let result = self.b.inst_results(call)[0];
        let result = if width == 8 { self.b.ins().ireduce(types::I8, result) } else { result };
        self.bk_assign(dest, &[]);
        self.write(place, Some(result));
        Ok((None, Ty::Unit))
    }

    fn linux_syscall_asm(&mut self, registers: Vec<usize>, operands: Vec<AsmOperand>, output: Option<SyscallOutput>) -> R<V> {
        if self.prog.target != crate::target::Target::X86_64Linux {
            return err(self.mstart, "syscall inline assembly requires x86-64 Linux");
        }
        let register_type = |ty: Ty| match ty {
            Ty::Ptr(_, inner) if !inner.is_fat() => Some(PTR),
            ty if ty.is_int() && (16..=64).contains(&ty.bits()) => clif_ty(ty),
            _ => None,
        };
        let zero = self.b.ins().iconst(PTR, 0);
        let mut args = [zero; 7];
        let mut tied = None;
        for (slot, operand) in registers.into_iter().zip(operands) {
            let e: &Expr = self.keep_expr(operand.value);
            let (value, ty) = if slot == 0 && matches!(output, Some(SyscallOutput::Tied)) {
                let place = self.asm_output_place(e)?;
                self.bk_acc(e, borrowck::Acc::Modify);
                tied = Some((e, place));
                self.read(place)
            } else {
                self.expr(e, None)?
            };
            if ty == Ty::Never {
                return Ok((None, Ty::Never));
            }
            let (Some(value), Some(reg_type)) = (value, register_type(ty)) else {
                return err(expr_start(e), format!("cannot use type {} as a syscall register", self.prog.tn(ty)));
            };
            args[slot] = if reg_type == PTR { value } else { self.b.ins().uextend(PTR, value) };
        }
        let function = self.b.import_function("__exr_x86_linux_syscall", vec![PTR]);
        let call = self.b.ins().call(function, &args);
        let Some(output) = output else {
            // A noreturn asm block traps if the kernel returns to its ud2.
            self.b.ins().trap(TrapCode::unwrap_user(1));
            return Ok((None, Ty::Never));
        };
        let result = self.b.inst_results(call)[0];
        let (e, place) = match output {
            SyscallOutput::Tied => tied.expect("syscall with tied rax"),
            SyscallOutput::Split(output) => {
                let e: &Expr = self.keep_expr(*output);
                (e, self.asm_output_place(e)?)
            }
        };
        let ty = place.ty();
        let Some(reg_type) = register_type(ty) else {
            return err(expr_start(e), format!("cannot use type {} as a syscall output", self.prog.tn(ty)));
        };
        let result = if reg_type == PTR { result } else { self.b.ins().ireduce(reg_type, result) };
        self.bk_assign(e, &[]);
        self.write(place, Some(result));
        Ok((None, Ty::Unit))
    }

    fn x86_transfer_asm(&mut self, transfer: X86Transfer, width: u32, operands: Vec<AsmOperand>) -> R<V> {
        if self.prog.target != crate::target::Target::X86_64Linux {
            return err(self.mstart, "this inline assembly requires x86-64");
        }
        let [address, data] = <[AsmOperand; 2]>::try_from(operands).ok().expect("x86 transfer operands");
        let address: &Expr = self.keep_expr(address.value);
        let data: &Expr = self.keep_expr(data.value);
        // In a memory load, the output place appears before the input and is evaluated first.
        let early_output = if matches!(transfer, X86Transfer::Load) { Some(self.asm_output_place(data)?) } else { None };
        let (value, ty) = self.expr(address, None)?;
        if ty == Ty::Never {
            return Ok((None, Ty::Never));
        }
        let register = |ty: Ty, width| ty.is_int() && ty.bits() == width
            || width == 64 && matches!(ty, Ty::Ptr(_, inner) | Ty::Ref(_, inner) if !inner.is_fat());
        let address_width = if matches!(transfer, X86Transfer::PortIn | X86Transfer::PortOut) { 16 } else { 64 };
        let Some(address_value) = value.filter(|_| register(ty, address_width)) else {
            return err(expr_start(address), format!("inline assembly address must use a {address_width}-bit register"));
        };
        let name = match transfer {
            X86Transfer::Load => "load",
            X86Transfer::Store => "store",
            X86Transfer::PortIn => "in",
            X86Transfer::PortOut => "out",
        };
        let symbol = format!("__exr_x86_asm_{name}{width}");
        let invalid_data = || err(expr_start(data), format!("inline assembly data must use a {width}-bit register"));
        if transfer.has_output() {
            let output = match early_output {
                Some(place) => place,
                None => self.asm_output_place(data)?,
            };
            if !register(output.ty(), width) {
                return invalid_data();
            }
            let function = self.b.import_function(&symbol, vec![clif_ty(output.ty()).unwrap()]);
            let call = self.b.ins().call(function, &[address_value]);
            let result = self.b.inst_results(call)[0];
            self.bk_assign(data, &[]);
            self.write(output, Some(result));
        } else {
            let (value, ty) = self.expr(data, None)?;
            if ty == Ty::Never {
                return Ok((None, Ty::Never));
            }
            let Some(value) = value.filter(|_| register(ty, width)) else { return invalid_data() };
            let function = self.b.import_function(&symbol, vec![]);
            self.b.ins().call(function, &[address_value, value]);
        }
        Ok((None, Ty::Unit))
    }

    fn asm_output_place(&mut self, e: &Expr) -> R<Place> {
        if !is_place_expr(e) || self.const_of(e).is_some_and(|id| self.prog.consts[id as usize].stat.is_none()) {
            return err(expr_start(e), "invalid asm output");
        }
        if let Some(message) = self.immutable_static(e) {
            return err(expr_start(e), message);
        }
        self.bk.place_depth += 1;
        let mutable = std::mem::replace(&mut self.bk.place_mut, true);
        let place = self.place(e);
        self.bk.place_mut = mutable;
        self.bk.place_depth -= 1;
        place
    }

    /// Index check: out of range, panics with `index out of bounds: the len is L but the index is I`.
    /// The values go in the message, so it branches to a prelude function, no trap (one calling block per function
    /// is shared, and takes the length, index and place as block arguments)
    pub(crate) fn index_check(&mut self, ok: Value, len: Value, i: Value, span: Sp) {
        if self.prog.panic_handler.is_some() || !self.prog.index.contains_key("__exr_panic_index") {
            self.panic_unless_at(ok, 12, span, Some("index out of bounds".into()));
            return;
        }
        // (the same index and length check has already passed in the same block)
        let key = match self.iconst_of(len) {
            Some(n) => LenKey::Const(n),
            None => LenKey::Val(len),
        };
        let cur = self.b.current_block();
        if self.checked.0 != cur {
            self.checked = (cur, vec![]);
        }
        if self.checked.1.contains(&(i, key)) {
            return;
        }
        // -O: a cold block per place, which makes the place constants (the hot path keeps no constants in registers)
        if self.prog.opt {
            let pb = self.b.create_block();
            self.b.set_cold_block(pb);
            let cont = self.b.create_block();
            self.b.ins().brif(ok, cont, &[], pb, &[]);
            self.b.switch_to_block(pb);
            let (sl, sc) = if self.caller_in.is_some() { (0, 0) } else { self.loc(span) };
            let ln = self.b.ins().iconst(types::I32, sl as i64);
            let cl = self.b.ins().iconst(types::I32, sc as i64);
            self.restore_caller();
            let _ = self.call_named("__exr_panic_index", vec![Ty::Unit], &[(len, Ty::Usize), (i, Ty::Usize), (ln, Ty::U32), (cl, Ty::U32)], span);
            self.b.ins().trap(TrapCode::unwrap_user(3));
            self.b.switch_to_block(cont);
            let prev = std::mem::take(&mut self.checked.1);
            self.checked = (Some(cont), prev);
            self.checked.1.push((i, key));
            return;
        }
        let mut first = None;
        let pb = match self.index_panic_block {
            Some(b) => b,
            None => {
                let pb = self.b.create_block();
                self.b.set_cold_block(pb);
                let l = self.b.append_block_param(pb, types::I64);
                let x = self.b.append_block_param(pb, types::I64);
                let ln = self.b.append_block_param(pb, types::I32);
                let cl = self.b.append_block_param(pb, types::I32);
                first = Some((l, x, ln, cl));
                self.index_panic_block = Some(pb);
                pb
            }
        };
        let (ln, sc) = if self.caller_in.is_some() {
            (self.b.ins().iconst(types::I32, 0), 0)
        } else {
            let (sl, sc) = self.call_pos(span);
            (self.line_operand(sl as i64, 0), sc)
        };
        let cl = self.b.ins().iconst(types::I32, sc as i64);
        let cont = self.b.create_block();
        self.b.ins().brif(ok, cont, &[], pb, &[len, i, ln, cl]);
        // Finish the source block before switching to the shared cold
        // block. Cranelift requires a terminator even on the first check.
        if let Some((l, x, ln, cl)) = first {
            self.b.switch_to_block(pb);
            self.restore_caller();
            let _ = self.call_named("__exr_panic_index", vec![Ty::Unit], &[(l, Ty::Usize), (x, Ty::Usize), (ln, Ty::U32), (cl, Ty::U32)], span);
            self.b.ins().trap(TrapCode::unwrap_user(3));
        }
        self.b.switch_to_block(cont);
        let prev = std::mem::take(&mut self.checked.1);
        self.checked = (Some(cont), prev);
        self.checked.1.push((i, key));
    }

    /// Panics if cond is false (kind and msg are the panic message in a std program)
    pub(crate) fn panic_unless_at(&mut self, cond: Value, kind: u8, span: Sp, msg: Option<String>) {
        if self.prog.panic_handler.is_none() {
            let code = self.trap_site(kind, span, msg);
            self.b.ins().trapz(cond, code);
            return;
        }
        self.panic_unless_with_span(cond, span);
    }

    /// Panics if cond is false
    pub(crate) fn panic_unless(&mut self, cond: Value) {
        self.panic_unless_with_span(cond, SP);
    }

    fn panic_unless_with_span(&mut self, cond: Value, span: Sp) {
        let ok = self.b.create_block();
        let bad = self.b.create_block();
        self.b.ins().brif(cond, ok, &[], bad, &[]);
        self.b.switch_to_block(bad);
        self.panic_call(span);
        self.b.switch_to_block(ok);
    }

    pub(crate) fn tag_eq(&mut self, tag: Value, discr: i128) -> Value {
        if self.b.value_type(tag) == types::I128 {
            let value = self.int_const(Ty::I128, discr);
            self.b.ins().icmp(IntCC::Equal, tag, value)
        } else {
            self.b.ins().icmp_imm_s(IntCC::Equal, tag, discr as i64)
        }
    }

    pub(crate) fn load_tag(&mut self, addr: Value, offset: i32, inst: u32) -> Value {
        let sd = &self.prog.structs[inst as usize];
        if self.prog.tagless_enum(inst) {
            return self.int_const(sd.tag, sd.variants[0].discr);
        }
        if sd.nullable_fn_pointer {
            let pointer = self.load_pointer_word(addr, offset);
            return self.b.ins().icmp_imm(IntCC::NotEqual, pointer, 0);
        }
        // The empty variant may be either the first or second variant.
        if let Some((at, scalar, none, empty)) = sd.discriminant_niche() {
            let (tag, ct) = (clif_ty(sd.tag).unwrap(), clif_ty(scalar).unwrap());
            let raw = self.b.ins().load(ct, mf(), addr, offset + at as i32);
            let none = self.int_const(scalar, i128::from(none));
            let cond = if empty == 0 { IntCC::NotEqual } else { IntCC::Equal };
            let some = self.b.ins().icmp(cond, raw, none);
            return if tag == types::I8 { some } else { self.b.ins().uextend(tag, some) };
        }
        self.b.ins().load(clif_ty(sd.tag).unwrap(), mf(), addr, offset)
    }

    pub(crate) fn store_tag(&mut self, addr: Value, inst: u32, vi: usize) {
        let sd = &self.prog.structs[inst as usize];
        let discr = sd.variants[vi].discr;
        if self.prog.tagless_enum(inst) { return; }
        if let Some((at, scalar, none, empty)) = sd.discriminant_niche() {
            if discr == i128::from(empty) {
                let value = self.int_const(scalar, i128::from(none));
                self.b.ins().store(mf(), value, addr, at as i32);
            }
            return;
        }
        let tag = if sd.nullable_fn_pointer {
            // The Some payload is the function pointer itself.
            if discr != 0 {
                return;
            }
            self.scalar_storage_type(Ty::Usize, PTR)
        } else {
            clif_ty(sd.tag).unwrap()
        };
        let value = if tag == types::I128 { self.int_const(sd.tag, discr) } else { self.b.ins().iconst(tag, discr as i64) };
        self.b.ins().store(mf(), value, addr, 0);
    }

    /// Context for a conversion or a generic function item under `?`.
    fn try_operand_hint(&self, operand: &Expr, output: Option<Ty>) -> Option<Ty> {
        let operand = strip_paren(operand);
        let known = |&ty: &Ty| !self.prog.has_param(ty) && !has_hole(self.prog, ty);
        // The collection around a tuple comes from the outer context,
        // even if a Result alias hides it behind a placeholder (R<_>).
        if let Expr::MethodCall(_, method, generics, args, _) = operand
            && method == "collect" && args.is_empty()
            && let Some(out @ Ty::Struct(vector)) = output
            && self.std_struct_name(vector) == "Vec"
            && let [GArg::Ty(target)] = generics.as_slice()
            && let Ok(Ty::Struct(wrapper)) = self.parse_ty(target)
            && matches!(self.std_struct_name(wrapper), "Result" | "Option")
        {
            let mut args = self.prog.structs[wrapper as usize].args.clone();
            if args.first() == Some(&Ty::Param(crate::program::HOLE)) {
                args[0] = out;
                return self.prog.instantiate(self.prog.base_of(wrapper), args).ok().map(Ty::Struct);
            }
        }
        if let Expr::MethodCall(receiver, method, generics, args, _) = operand
            && method == "try_into" && generics.is_empty() && args.is_empty()
            && let Some(target) = output.filter(known)
            && let Some(source) = self.peek(receiver)
            && !matches!(self.strip_refs(source), Ty::Struct(sid) if self.prog.std_method(sid, "try_into").is_some())
            && let Some((_, result, _)) = self.prog.std_try_into_via_try_from(source, target)
        {
            return Some(result);
        }
        let args = match operand {
            Expr::Call(_, args) | Expr::MethodCall(_, _, _, args, _) => args,
            _ => return None,
        };
        let inferred = self.lets.get(&(operand as *const Expr as usize)).copied();
        if output.is_none() && inferred.is_none() {
            return None;
        }
        let Ty::Struct(ret) = self.ret else { return None };
        let base = self.prog.base_of(ret);
        let method = match operand {
            Expr::MethodCall(_, name, generics, _, _) if output.is_some() && args.is_empty() && generics.is_empty() => {
                Some(name)
            }
            _ => None,
        };
        if method.is_none() && !args.iter().any(|arg| self.fn_item(strip_paren(arg)).is_some_and(|item| self.prog.sigs[item as usize].is_generic())) {
            return None;
        }
        let family = self.std_struct_name(ret);
        // Inference can resolve the operand's error through a unique `From`
        // impl. Keep that source type when lowering a generic call.
        let resolved = inferred.filter(|&ty| {
            matches!(ty, Ty::Struct(id) if self.prog.base_of(id) == base
                && output.is_none_or(|want| self.prog.structs[id as usize].args.first() == Some(&want))) && known(&ty)
        });
        if let Some(name) = method {
            if let Some(result) = output.and_then(|ty| self.blanket_result_hint(operand, ty)) {
                return Some(result);
            }
            // A no-argument method may still be inferred by the normal method lookup.
            // Give it a hint only when inference has resolved the whole operand.
            let resolved = resolved?;
            return (matches!(family, "Result" | "Option") && self.prog.fns_named(name).is_some_and(|methods| methods.iter().any(|&method| {
                let sig = &self.prog.sigs[method as usize];
                sig.has_self && sig.is_generic()
                    && matches!(sig.ret, Ty::Struct(result) if self.prog.base_of(result) == base
                        && self.prog.structs[result as usize].args.first().is_some_and(|&ty| self.prog.has_param(ty)))
            }))).then_some(resolved);
        }
        if family == "Result" && let Some(ty) = resolved {
            return Some(ty);
        }
        let output = output.filter(known)?;
        let args = match family {
            "Result" => vec![output, Ty::Param(crate::program::HOLE)],
            "Option" => vec![output],
            _ => return None,
        };
        self.prog.instantiate(base, args).ok().map(Ty::Struct)
    }

    /// `None?` / `Err(e)?` whose output nothing decides: rustc's `?` is a `match` whose other arm returns, so the output
    /// is a diverging variable that falls back to `()` (cannot-infer-closure's `Err(a)?;`). `None` gets an `Option` of
    /// the expected type, what inference found, or `()`; `Err(..)` has adt_value fill only the output it left open
    fn try_fallback_hint(&mut self, operand: &Expr, expected: Option<Ty>) -> Option<Ty> {
        let operand = strip_paren(operand);
        match operand {
            Expr::Path(None, p) if p.segs.len() == 1 && p.segs[0].name == "None" && p.segs[0].args.is_empty() && self.lookup("None").is_none() => {
                let base = *self.prog.struct_index.get("Option")?;
                let known = |t: Ty| !self.prog.has_param(t) && !has_hole(self.prog, t);
                if let Some(&t @ Ty::Struct(id)) = self.lets.get(&(operand as *const Expr as usize))
                    && self.prog.base_of(id) == base
                    && known(t)
                {
                    return Some(t);
                }
                let out = expected.filter(|&t| known(t)).unwrap_or(Ty::Unit);
                self.prog.instantiate(base, vec![out]).ok().map(Ty::Struct)
            }
            Expr::Call(f, args) if args.len() == 1 && matches!(&**f, Expr::Path(None, p) if p.segs.last().is_some_and(|s| s.name == "Err" && s.args.is_empty())) => {
                self.try_ok_fallback = true;
                None
            }
            _ => None,
        }
    }

    /// Prove the `From` conversion of a generic `?` from its declared bounds.
    #[cold]
    fn try_from_bound(&self, target: Ty, source: Ty) -> bool {
        let prog = self.prog;
        if !prog.any_placeholder()
            || !(prog.holds_placeholder(target, 0) || prog.holds_placeholder(source, 0))
            || !self.insts.lock().unwrap().lenient
        {
            return false;
        }

        self.declared_from_bound(target, source)
    }

    /// A standard From<Source> bound on the caller's target type.
    pub(super) fn declared_from_bound(&self, target: Ty, source: Ty) -> bool {
        let prog = self.prog;
        let matches_source = |bound: &str, env: &crate::program::TyEnv| {
            let Some((head, _)) = bound.split_once('<') else { return false };
            let head = head.trim().trim_start_matches("::");
            if !matches!(head, "std::convert::From" | "core::convert::From")
                && !(head == "From" && !prog.user_traits.contains("From"))
            {
                return false;
            }
            crate::ast_summary::bound_args(bound).is_some_and(|(_, args)| {
                matches!(args.as_slice(), [arg] if prog.resolve_env_edition(arg, env, self.edition()).ok() == Some(source))
            })
        };

        let sig = &prog.sigs[self.root as usize];
        for (name, bounds) in sig.generics.iter() {
            if self.env.params.iter().any(|(n, ty)| n == name && *ty == target)
                && bounds.iter().any(|bound| matches_source(bound, &self.env))
            {
                return true;
            }
        }
        if let Some(preds) = prog.fn_preds.get(&self.root) {
            let names: Vec<_> = sig.generics.iter().map(|(name, _)| name.as_str()).collect();
            let args: Option<Vec<_>> = names.iter().map(|&name| {
                self.env.params.iter().find_map(|(n, ty)| (n == name).then_some(*ty))
            }).collect();
            if let Some(args) = args
                && preds.iter().any(|(syn, qualifier, bounds)| {
                    bounds.iter().any(|bound| matches_source(bound, &self.env))
                        && prog.pred_subject(syn, qualifier, sig, &names, &args) == Some(target)
                })
            {
                return true;
            }
        }

        let Ty::Struct(id) = target else { return false };
        let Some((receiver, owner_bound, member)) = prog.assoc_placeholder_of(id) else { return false };
        let Some((owner, args)) = crate::ast_summary::bound_args(&owner_bound) else { return false };
        let Some(bounds) = prog.assoc_bounds_of(&owner, &member) else { return false };
        let params = prog.trait_parameters(&owner).iter().zip(&args).map(|(name, arg)| {
            Some((name.clone(), self.resolve_body_ty(arg).ok()?))
        }).collect::<Option<Vec<_>>>();
        let Some(params) = params else { return false };
        let env = crate::program::TyEnv { root: None, self_sid: None, self_ty: Some(Ty::Struct(receiver)), params };
        bounds.iter().any(|bound| matches_source(bound, &env))
    }

    /// In a placeholder instance, the error type of a `?` (a placeholder or its trait's associated type) as rustc shows
    /// it (`T`, `impl Trait`, `<T as Trait>::Error`), where it goes into target, a struct or enum of the program's that
    /// holds no placeholder and is no Box (std's `From<E: Error> for Box<dyn Error>`): the `From` check found no impl
    #[cold]
    fn placeholder_error_shown(&self, source: Ty, target: Ty) -> Option<String> {
        let prog = self.prog;
        let (Ty::Struct(sid), Ty::Struct(tid)) = (source, target) else { return None };
        if !prog.is_placeholder(sid) || prog.holds_placeholder(target, 0) || !self.insts.lock().unwrap().lenient {
            return None;
        }
        let base = prog.base_of(tid);
        let own = prog.struct_item.get(base as usize).is_some_and(|&it| it < prog.prelude_from);
        if !own || prog.structs[base as usize].name.trim_start_matches("__p_") == "Box" {
            return None;
        }
        Some(match prog.assoc_placeholder_of(sid) {
            Some((receiver, owner, member)) => {
                // (the trait's last segment with its arguments, `Run<u8>`)
                let (path, args) = owner.split_at(owner.find('<').unwrap_or(owner.len()));
                let owner = format!("{}{}", path.trim().rsplit("::").next().unwrap_or(""), args.trim().replace("< ", "<").replace(" >", ">"));
                format!("<{} as {owner}>::{member}", super::p2_call::placeholder_shown(prog, receiver))
            }
            None => super::p2_call::placeholder_shown(prog, sid),
        })
    }

    fn poll_try_match(&mut self, texpr: &Expr, optional: bool) -> R<&'static Expr> {
        let source = if optional {
            "match () {
                ::core::task::Poll::Ready(::core::option::Option::Some(__exr_polled)) =>
                    ::core::task::Poll::Ready(::core::option::Option::Some(__exr_polled?)),
                ::core::task::Poll::Ready(::core::option::Option::None) =>
                    ::core::task::Poll::Ready(::core::option::Option::None),
                ::core::task::Poll::Pending => ::core::task::Poll::Pending,
            }"
        } else {
            "match () {
                ::core::task::Poll::Ready(__exr_polled) => ::core::task::Poll::Ready(__exr_polled?),
                ::core::task::Poll::Pending => ::core::task::Poll::Pending,
            }"
        };
        let Expr::Match(_, arms) = crate::parse::parse_expr_at(source, expr_start(texpr))? else { unreachable!() };
        Ok(self.keep_expr(Expr::Match(Box::new(texpr.clone()), arms)))
    }

    /// `e?`: returns None for an Option, or converts a Result's error to the enclosing return type.
    pub(crate) fn try_(&mut self, t: &Expr, expected: Option<Ty>) -> R<V> {
        let Expr::Try(texpr) = t else { unreachable!() };
        let prog = self.prog;
        if (prog.struct_index.contains_key("Poll") || prog.struct_index.contains_key("__p_Poll"))
            && let Some((_, optional)) = self.peek(texpr).and_then(|ty| prog.poll_try_output(ty))
        {
            let expression = self.poll_try_match(texpr, optional)?;
            return self.expr(expression, expected);
        }
        let operand_hint = match self.try_operand_hint(texpr, expected) {
            None => self.try_fallback_hint(texpr, expected),
            h => h,
        };
        let needs_poll_type = matches!(self.ret, Ty::Struct(id) if self.std_struct_name(id) == "Poll")
            && !is_place_expr(texpr);
        let (place, sources) = if needs_poll_type {
            self.bk_frame();
            let place = self.scrut_place(texpr, operand_hint, &[]);
            (place, self.bk_frame_end_quiet())
        } else {
            (self.scrutinee_as(texpr, operand_hint), vec![])
        };
        self.try_ok_fallback = false;
        let Some(place) = place? else {
            return Ok((None, Ty::Never));
        };
        if needs_poll_type && let Some((_, optional)) = prog.poll_try_output(place.ty()) {
            let expression = self.poll_try_match(texpr, optional)?;
            return self.match_with_scrutinee(expression, expected, Some((place, sources)));
        }
        for source in sources {
            self.bk.src(source);
        }
        // Try::branch takes the operand by value, including on the success path.
        if self.bk_on() && is_place_expr(texpr) {
            let copy = borrowck::is_copy(prog, place.ty(), 0);
            self.bk_acc(texpr, if copy { borrowck::Acc::Read } else { borrowck::Acc::Move });
        }
        // `?` moves the contents out (Ok / Some value or Err value), so the temporary (or variable) is no longer dropped
        let sflag = self.last_scrut;
        // (a capture held by value, or a local's field, is emptied (zeroed) by the release, which assumes what a
        //  pattern binds was read already: the Ok / Err value is read below, so read it from a copy. Without it
        //  `move || { let v = cap?; .. }` saw `None` / `Ok(0)`, tokio's `async { child?.wait_with_output().await }`, #743)
        let place = match place {
            Place::Mem(..) if is_place_expr(texpr) && self.needs_drop(place.ty()) && self.zeroable(place.ty()) => {
                let t = place.ty();
                let copy = self.temp(t);
                let (v, _) = self.read(place);
                self.write(Place::Mem(copy, 0, t), v);
                Place::Mem(copy, 0, t)
            }
            p => p,
        };
        self.release(texpr, sflag)?;
        let (place, _) = self.pat_deref(place, BindMode::Move);
        let Ty::Struct(inst) = place.ty() else {
            return err(SP, format!("the `?` operator cannot be applied to type `{}`", self.prog.tn(place.ty())));
        };
        let family = prog.structs[prog.base_of(inst) as usize].name.as_str();
        let (okn, errn) = match family {
            "Option" => ("Some", "None"),
            "Result" => ("Ok", "Err"),
            _ => {
                return err(SP, format!("the `?` operator cannot be applied to type `{}`", self.prog.tn(place.ty())));
            }
        };
        let vpos = |this: &Self, sid: u32, n: &str| this.prog.structs[sid as usize].variants.iter().position(|v| v.name == n);
        // (an instance with no variants laid out: its argument is the opaque type of a fn still being inferred, the
        //  recursive `self.build(further?)` of a fn returning `Option<impl Iterator>`. An error, not a panic)
        let (Some(ok_vi), Some(err_vi)) = (vpos(self, inst, okn), vpos(self, inst, errn)) else {
            return err(SP, format!("the `?` operator cannot be applied to type `{}` here: its type is not known yet (a recursive `impl Trait` result)", self.prog.tn(place.ty())));
        };
        let fail = self.b.create_block();
        self.test_variant(place, inst, ok_vi, SP, fail)?;
        let (_, oty, ooff) = self.prog.structs[inst as usize].variants[ok_vi].fields[0];
        let fp = self.field_place(place, oty, ooff)?;
        let (okv, _) = self.read(fp);
        let error_captures = if family == "Result" && self.bk_on()
            && matches!(strip_paren(texpr), Expr::MethodCall(_, method, _, _, _) if method == "map_err")
        {
            self.bk.result_error_captures.remove(&(strip_paren(texpr) as *const Expr as usize))
        } else {
            None
        };
        let cont = self.b.create_block();
        let param = clif_ty(oty).map(|ct| self.b.append_block_param(cont, ct));
        match okv {
            Some(v) => self.b.ins().jump(cont, &[v]),
            None => self.b.ins().jump(cont, &[]),
        };
        // Failure side: build the None / Err of the function's return type and return
        self.b.switch_to_block(fail);
        let fn_ret = self.ret;
        let family_of = |t: Ty| match t {
            Ty::Struct(r) => Some((r, prog.structs[prog.base_of(r) as usize].name.as_str())),
            _ => None,
        };
        // (a Result's `?` in a fn that returns `Poll<Result<T, E>>` or `Poll<Option<Result<T, E>>>`: the error goes
        // back as `Poll::Ready(Err(e))` / `Poll::Ready(Some(Err(e)))`, std's FromResidual impls of Poll. `wraps` are
        // the variants around the Result, outermost first)
        let mut wraps: Vec<(u32, usize)> = vec![];
        let mut ret = fn_ret;
        if family == "Result" {
            for outer in ["Poll", "Option"] {
                let Some((w, name)) = family_of(ret) else { break };
                let inner = if outer == "Poll" { "Ready" } else { "Some" };
                if name != outer || wraps.len() != (outer == "Option") as usize {
                    continue;
                }
                let Some(vi) = vpos(self, w, inner) else { break };
                let Some(&(_, fty, _)) = self.prog.structs[w as usize].variants[vi].fields.first() else { break };
                wraps.push((w, vi));
                ret = fty;
            }
        }
        let rinst = match family_of(ret) {
            Some((r, name)) if name == family => r,
            _ => {
                return err(SP, format!("the `?` operator can only be used in a function that returns `{family}` (returns `{}`)", self.prog.tn(fn_ret)));
            }
        };
        let Some(r_err) = vpos(self, rinst, errn) else {
            return err(SP, format!("the `?` operator cannot return from this function here: its result `{}` is not known yet (a recursive `impl Trait` result)", self.prog.tn(ret)));
        };
        let a = self.temp(ret);
        self.store_tag(a, rinst, r_err);
        if family == "Result" {
            let (_, ety, eoff) = self.prog.structs[inst as usize].variants[err_vi].fields[0];
            let (_, rety, reoff) = self.prog.structs[rinst as usize].variants[r_err].fields[0];
            let fp = self.field_place(place, ety, eoff)?;
            let (ev, _) = self.read(fp);
            // A different error type is converted with `From::from` (`impl From<ParseIntError> for AppError`)
            let ev = if ety != rety {
                // (an impl of `From` only: another trait's `fn from(e: E1) -> Self` beside `impl From<E1>` is no
                // conversion of `?`)
                let of_from = |sg: &crate::program::FnSig| {
                    sg.impl_trait.as_deref().is_some_and(|t| t.split('<').next().unwrap_or(t).trim().rsplit("::").next() == Some("From"))
                };
                let conversion = |id: u32| {
                    let sg = &self.prog.sigs[id as usize];
                    let [param] = sg.params.as_slice() else { return None };
                    if !of_from(sg) || sg.has_self {
                        return None;
                    }
                    let mut types = vec![None; sg.generics.len()];
                    if !self.prog.match_ty_exact(*param, ety, &mut types)
                        || !self.prog.match_ty_exact(sg.ret, rety, &mut types)
                    {
                        return None;
                    }
                    let types = types.into_iter().collect::<Option<Vec<Ty>>>()?;
                    Some((self.prog.names[id as usize].clone(), types))
                };
                // The source and destination together determine the From implementation and its type arguments.
                let from = match rety {
                    Ty::Struct(rs) => self.prog.std_method(rs, "from"),
                    Ty::Unit | Ty::Bool | Ty::Char => self.prog.prim_method(rety, "from"),
                    ty if ty.is_int() || ty.is_float() => self.prog.prim_method(ty, "from"),
                    _ => None,
                };
                let conv = from.and_then(|id| {
                    let gname = &self.prog.names[id as usize];
                    let group = self.prog.overloads.get(crate::program::overload_key(gname));
                    std::iter::once(id).chain(group.into_iter().flatten().copied()).find_map(conversion)
                });
                // (into a `Box<dyn Error>`: std's `From<E: Error>` / `From<&str>` of it)
                let dyn_err = match (conv.is_none(), ev) {
                    (true, Some(v)) => self.into_dyn_error(v, ety, rety, false, SP)?,
                    _ => None,
                };
                match conv {
                    Some((name, targs)) => {
                        let v = ev.unwrap_or_else(|| self.b.ins().iconst(types::I8, 0));
                        self.call_named(&name, targs, &[(v, ety)], SP)?.0
                    }
                    None if dyn_err.is_some() => dyn_err,
                    // (std's lossless `From` impls of the integers, bool and char, which the prelude has only where
                    // the program names a conversion: `r?` of a `Result<_, u8>` in a fn of `Result<_, u32>`)
                    None if std_int_from(ety, rety) => ev.map(|v| match (ety, rety.is_float()) {
                        (_, false) => self.convert(v, ety, rety),
                        (Ty::F32, true) => self.b.ins().fpromote(types::F64, v),
                        // (an integer or bool to a float: widened to 32 bits, then converted)
                        (_, true) => {
                            let w = self.convert(v, ety, if ety.signed() { Ty::I32 } else { Ty::U32 });
                            let ft = clif_ty(rety).unwrap();
                            if ety.signed() { self.b.ins().fcvt_from_sint(ft, w) } else { self.b.ins().fcvt_from_uint(ft, w) }
                        }
                    }),
                    // Only the generic check needs a stand-in value. Concrete instances call the impl.
                    None if self.try_from_bound(rety, ety) => self.zero_of(rety).0,
                    // (between two of std's scalar types that no `From` impl converts, `r?` of a `Result<_, u32>` in a
                    // fn of `Result<_, u8>`: rustc's E0277, not a mismatch)
                    None if scalar(ety) && scalar(rety) => {
                        let (from, to) = (self.prog.tn(ety), self.prog.tn(rety));
                        return err(SP, format!("`?` couldn't convert the error to `{to}`: the trait `From<{from}>` is not implemented for `{to}` (E0277)"));
                    }
                    // (a type parameter's error, or its trait's associated type's (`t.run()?` of a `T: Trait` whose
                    // `type Error: Error`), into a type of the program's with no `From` impl that takes it and no
                    // bound that gives one: rustc's E0277 in the generic fn, which no instance decides
                    // (traits/bound/suggest-complex-bound-on-method))
                    None if let Some(from) = self.placeholder_error_shown(ety, rety) => {
                        let to = self.prog.tn(rety);
                        return err(SP, format!("`?` couldn't convert the error to `{to}`: the trait `From<{from}>` is not implemented for `{to}` {}", crate::traits::SOLVED_NO));
                    }
                    None => {
                        self.same(SP, ety, rety)?;
                        ev
                    }
                }
            } else {
                ev
            };
            self.write(Place::Mem(a, reoff as i32, rety), ev);
        }
        // (the Result inside its `Some` / `Poll::Ready`, innermost first)
        let mut a = a;
        let mut inner = ret;
        for &(w, vi) in wraps.iter().rev() {
            let outer = self.temp(Ty::Struct(w));
            self.store_tag(outer, w, vi);
            let (_, fty, foff) = self.prog.structs[w as usize].variants[vi].fields[0];
            debug_assert!(fty == inner);
            self.write(Place::Mem(outer, foff as i32, fty), Some(a));
            a = outer;
            inner = Ty::Struct(w);
        }
        let _ = inner;
        // (the error goes back: what it borrows is returned, E0515 of `Err(&s[..])?` (issue-67765-async-diagnostic).
        // Only when the `Ok` side holds no reference, so that each loan of the operand is the error's)
        if family == "Result" && self.bk_on() {
            let (_, ety, _) = self.prog.structs[inst as usize].variants[err_vi].fields[0];
            if !super::borrowck::has_refs(self.prog, oty, 0) && super::borrowck::has_refs(self.prog, ety, 0) {
                self.bk_ret(texpr);
            }
            if let Some(loans) = &error_captures
                && super::regionck::count(self.prog, ety, 0).is_none_or(|count| count != 0)
            {
                let returned: Vec<_> = loans.iter().filter_map(|&loan| self.bk_unconfined(borrowck::Src::Loan(loan))).collect();
                if !returned.is_empty() {
                    self.bk_ev(borrowck::Ev::Ret(returned, borrowck::pos(texpr), matches!(strip_paren(texpr), Expr::Ref(..))));
                }
            }
        }
        self.bk_cap_escape();
        self.drop_for_exit(0, 0);
        self.emit_return(Some(a));
        self.b.switch_to_block(cont);
        // The callback runs only on Err; the success value keeps the operand's other loans.
        if let Some(loans) = error_captures
            && let Some(frame) = self.bk.frames.last_mut()
        {
            frame.retain(|source| !matches!(source, borrowck::Src::Loan(loan) if loans.contains(loan)));
        }
        Ok((param, oty))
    }

    /// A layout query does not materialize its argument type. Compute array
    /// layouts in the target's word size even when Ty::Array cannot store the length.
    pub(super) fn queried_layout(&self, syntax: &crate::parse::Ty) -> R<(u64, u32)> {
        if let Some(layout) = self.wide_array_layout(syntax)? {
            return Ok(layout);
        }
        let ty = self.parse_ty(syntax)?;
        if self.user_code && self.prog.maybe_unsized(ty) {
            let name = crate::traits::display_ty(self.prog, ty);
            return err(SP, format!("the size for values of type `{name}` cannot be known at compilation time {}", crate::traits::SOLVED_NO));
        }
        self.query_layout_ty(ty)
    }

    /// Inspect lengths before converting a written array to Ty::Array. A
    /// resolved length can otherwise lose its high bits, including for a const
    /// such as `COUNT: usize = 1 << 32`.
    fn wide_array_layout(&self, syntax: &crate::parse::Ty) -> R<Option<(u64, u32)>> {
        let crate::parse::Ty::Array(element, length) = syntax else { return Ok(None) };
        let length = strip_paren(length);
        if self.peek(length).is_some_and(|ty| ty != Ty::Usize)
            || matches!(length, Expr::Path(..) if self.static_of(length).is_some())
        {
            return Ok(None);
        }
        let count = self.const_generic(length).map(u64::try_from).transpose().map_err(|_| "array length exceeds the target size")?.or_else(|| {
            self.prog.eval_const_as(length, Ty::Usize).ok().and_then(|n| u64::try_from(n).ok())
        });
        let Some(count) = count else { return Ok(None) };
        let inner = self.wide_array_layout(element)?;
        if count <= u64::from(u32::MAX) && inner.is_none() {
            return Ok(None);
        }
        let (size, align) = match inner {
            Some(layout) => layout,
            None => self.queried_layout(element)?,
        };
        Self::query_array_layout(size, count, align).map(Some)
    }

    fn query_layout_ty(&self, ty: Ty) -> R<(u64, u32)> {
        match ty {
            Ty::Array(element, count) => {
                let (stride, align) = self.query_layout_ty(*element)?;
                Self::query_array_layout(stride, u64::from(count), align)
            }
            ty => {
                let (size, align) = self.prog.size_align(ty);
                Ok((u64::from(size), align))
            }
        }
    }

    fn query_array_layout(stride: u64, count: u64, align: u32) -> R<(u64, u32)> {
        // Match rustc's 61-bit object size bound for the 64-bit target.
        match stride.checked_mul(count).filter(|&bytes| bytes < 1 << 61) {
            Some(bytes) => Ok((bytes, align)),
            None => err(SP, "values of this array type are too big for the target architecture (E0080)"),
        }
    }

    fn check_type_id_static(&mut self, p: &Path) -> R<()> {
        if self.user_code && self.prog.index.contains_key("__type_id_static")
            && let Some(last) = p.segs.last() && !last.args.is_empty()
        {
            // Check the written type parameter as well. A concrete
            // instantiation can hide a missing bound on its declaration.
            if let [GArg::Ty(crate::parse::Ty::Path(None, path))] = last.args.as_slice()
                && let Some(name) = ident_of(path)
                && let Some(k) = self.prog.sigs[self.root as usize].generics.iter().position(|g| g.0 == name)
                && !self.parameter_static(self.root, k as u32)
            {
                return Err(self.at(p.pos, format!("the parameter type `{name}` may not live long enough (it must outlive `'static`) (E0310)")));
            }
            let mut f = path_of("__type_id_static");
            f.pos = p.pos;
            f.segs[0].args = last.args.clone();
            let call = self.keep_expr(Expr::Call(Box::new(Expr::Path(None, f)), vec![]));
            self.expr(call, None)?;
        }
        Ok(())
    }

    /// Functions the compiler handles itself: `size_of::<T>()` / `align_of::<T>()` / `ptr::null::<T>()` / `null_mut`
    pub(crate) fn intrinsic_call(&mut self, c: &Expr, expected: Option<Ty>) -> R<Option<V>> {
        let Expr::Call(func, cargs) = c else {
            return Ok(None);
        };
        let Expr::Path(_, p) = &**func else {
            return Ok(None);
        };
        let last = p.segs.last().unwrap();
        let name = last.name.clone();
        if matches!(name.as_str(), "unreachable" | "memory_size") && self.prog.target.is_wasm()
            && let [root, arch, target, _] = p.segs.as_slice()
            && matches!(root.name.as_str(), "core" | "std") && arch.name == "arch" && target.name == "wasm32"
            && self.prog.fn_by_p(&PPath::of(p), self.self_sid).is_none()
        {
            if name == "memory_size" {
                if self.const_fn || self.const_initializer {
                    return err(p.pos, "cannot call non-const function `wasm32::memory_size` in a constant (E0015)");
                }
                // Rust also accepts the legacy const-generic spelling memory_size(0).
                let named;
                let index = match (&last.args[..], &cargs[..]) {
                    ([], [e]) | ([GArg::Const(e)], []) => e,
                    ([GArg::Ty(crate::parse::Ty::Path(None, path))], []) => {
                        named = Expr::Path(None, path.clone());
                        &named
                    }
                    _ => return err(p.pos, "`memory_size` takes one constant memory index"),
                };
                let mut inner = strip_paren(index);
                while let Expr::Block(None, false, block) = inner
                    && let [Stmt::Expr(tail, false)] = &block.stmts[..]
                {
                    inner = strip_paren(tail);
                }
                if let Expr::Lit(text, _) = inner
                    && !matches!(lit::lit(text), Some(Lit::Int(i)) if i.suffix().is_empty() || i.suffix() == "u32")
                {
                    return err(p.pos, "`memory_size` expects a u32 memory index");
                }
                let value = self.resolve_const_turbofish_arg(index, Some("u32"))?;
                if !matches!(value, Ty::Array(_, 0) | Ty::ConstArg(&0)) {
                    return err(p.pos, "`memory_size` only supports memory index 0");
                }
                let f = self.b.import_function(crate::ir::WASM_MEMORY_SIZE, vec![PTR]);
                let call = self.b.ins().call(f, &[]);
                return Ok(Some((Some(self.b.inst_results(call)[0]), Ty::Usize)));
            }
            if !cargs.is_empty() || !last.args.is_empty() {
                return err(p.pos, "`unreachable` takes no arguments");
            }
            if self.const_fn {
                return err(p.pos, "cannot call non-const function `wasm32::unreachable` in constant functions (E0015)");
            }
            self.b.ins().trap(TrapCode::unwrap_user(1));
            return Ok(Some((None, Ty::Never)));
        }
        // Interpret the input bytes as integer bits before constructing the primitive result.
        if matches!(name.as_str(), "from_le_bytes" | "from_be_bytes" | "from_ne_bytes")
            && let [owner, method] = p.segs.as_slice()
            && owner.args.is_empty() && method.args.is_empty()
            && let [input] = cargs.as_slice()
            && let Some(t) = self.prog.numeric_associated_owner(&owner.name, Some(self.root))
        {
            let result = clif_ty(t).unwrap();
            let storage = match t {
                Ty::F32 => types::I32,
                Ty::F64 => types::I64,
                _ => self.scalar_storage_type(t, result),
            };
            let n = storage.bytes();
            let (v, _) = self.expr(input, Some(Ty::Array(intern(Ty::U8), n)))?;
            let Some(a) = v else { return Ok(Some((None, Ty::Never))) };
            let mut flags = MemFlagsData::new();
            flags.set_notrap();
            let bits = self.b.ins().load(storage, flags, a, 0);
            let bits = if name == "from_be_bytes" && n > 1 { self.b.ins().bswap(bits) } else { bits };
            let value = if t.is_float() {
                self.b.ins().bitcast(result, MemFlagsData::new(), bits)
            } else {
                self.scalar_from_storage(t, result, storage, bits)
            };
            return Ok(Some((Some(value), t)));
        }
        // `u32::from_be(x)` / `from_le` (x86-64 is little-endian)
        if matches!(name.as_str(), "from_be" | "from_le") && p.segs.len() == 2 && cargs.len() == 1 {
            if let Some(t) = Ty::prim(&p.segs[0].name).filter(|t| t.is_int()) {
                let (v, _) = self.expr(&cargs[0], Some(t))?;
                let Some(a) = v else { return Ok(Some((None, Ty::Never))) };
                let x = if name == "from_be" && t.bits() > 8 { self.b.ins().bswap(a) } else { a };
                return Ok(Some((Some(x), t)));
            }
        }
        // A concrete primitive impl's `Self::from_bits` is the inherent bitcast.
        // In a generic impl or trait default, Self still selects the bound's method.
        if let ([owner, member], [argument]) = (p.segs.as_slice(), cargs.as_slice())
            && name == "from_bits" && owner.args.is_empty() && member.args.is_empty()
        {
            let float = if owner.name == "Self" {
                let signature = &self.prog.sigs[self.root as usize];
                signature.self_ty.filter(|_| signature.trait_of.is_none())
            } else {
                Ty::prim(&owner.name)
            };
            if let Some(float @ (Ty::F32 | Ty::F64)) = float {
                let integer = if float == Ty::F64 { Ty::U64 } else { Ty::U32 };
                let (value, actual) = self.expr(argument, Some(integer))?;
                let Some(value) = value else { return Ok(Some((None, Ty::Never))) };
                self.same(SP, actual, integer)?;
                return Ok(Some((Some(self.b.ins().bitcast(clif_ty(float).unwrap(), MemFlagsData::new(), value)), float)));
            }
        }
        // `core::arch::wasm32`'s SIMD intrinsics (`f32x4_add(a, b)`): one instruction each
        if crate::simd_sig::maybe_simd(&name) {
            if let Some(r) = self.simd_call(p, cargs)? {
                return Ok(Some(r));
            }
        }
        let n = p.segs.len();
        if let Some(boxed_path) = self.prog.boxed_path_base
            && n >= 2 && p.segs[n - 2].name == "Box" && !self.prog.struct_index.contains_key("Box")
            && let [argument] = cargs.as_slice()
        {
            let target = Ty::Struct(boxed_path);
            let helper = match name.as_str() {
                "into_raw" if self.peek(argument) == Some(target) => Some("__exr_boxed_path_into_raw"),
                "leak" if self.peek(argument) == Some(target) => Some("__exr_boxed_path_leak"),
                "from_raw" if self.path_self_ty(p).or(expected) == Some(target) => Some("__exr_boxed_path_from_raw"),
                _ => None,
            };
            if let Some(helper) = helper {
                let call = self.keep_expr(Expr::Call(Box::new(path_expr(helper)), vec![argument.clone()]));
                return self.expr(call, expected).map(Some);
            }
            if name == "from" && self.path_self_ty(p).or(expected) == Some(target) {
                let mut conversion = path_of("__BoxPath");
                conversion.pos = p.pos;
                conversion.segs.push(p.segs[n - 1].clone());
                let call = self.keep_expr(Expr::Call(Box::new(Expr::Path(None, conversion)), vec![argument.clone()]));
                return self.expr(call, expected).map(Some);
            }
        }
        // `Box::leak(b)`: the Box's pointee as it is, as a `&'static mut T` (not freed)
        if name == "leak" && n >= 2 && p.segs[n - 2].name == "Box" && cargs.len() == 1 {
            let (v, t) = self.expr(&cargs[0], None)?;
            let Some(v) = v else { return Ok(Some((None, Ty::Never))) };
            if let Ty::Box(i) = t {
                // (the argument's value is not held as a temporary, so it is not dropped)
                return Ok(Some((Some(v), Ty::Ref(true, i))));
            }
            return err(SP, "`Box::leak` needs a Box");
        }
        // `TypeId::of::<T>()` (a hash of T's name) / `type_name::<T>()` (T's name)
        if (name == "of" && n >= 2 && p.segs[n - 2].name == "TypeId" && self.prog.struct_index.contains_key("TypeId")) || name == "type_name" {
            if let (Some(GArg::Ty(t)), true) = (p.segs[n - 1].args.first(), cargs.is_empty()) {
                // (`TypeId::of` requires `T: 'static` (E0310, and of the lifetimes in T): the prelude's
                // `__type_id_static::<T>()`, called where the program calls it)
                if name == "of" {
                    self.check_type_id_static(p)?;
                }
                let t = self.parse_ty(t)?;
                let e = if name == "type_name" {
                    let tn = match &last.args[0] {
                        GArg::Ty(written @ crate::parse::Ty::Fn(..)) => self.reflected_signature(t, written),
                        _ => self.runtime_type_name(t),
                    };
                    // (a program's type renamed against the prelude's: its own name, crate::prelude::rename_user_collisions)
                    Expr::Lit(format!("{:?}", tn.replace("__u_", "")), Default::default())
                } else {
                    let h = self.prog.type_id_bits(t, &p.segs[n - 1].text);
                    let seg = |n: &str| crate::parse::Seg { name: n.to_string(), args: vec![], fn_args: None, text: n.to_string() };
                    Expr::Struct(crate::parse::Path { call_origin: None, global: false, segs: vec![seg("TypeId")], pos: Default::default() }, vec![("t".into(), Expr::Lit(format!("{h}u64"), Default::default()))], None)
                };
                let e = self.keep_expr(e);
                return self.expr(e, expected).map(Some);
            }
        }
        // `Box::into_raw(b)` / `Box::from_raw(p)`: the same pointer as a raw pointer / as the Box (the Box is not dropped)
        if matches!(name.as_str(), "into_raw" | "from_raw") && n >= 2 && p.segs[n - 2].name == "Box" && cargs.len() == 1 && !self.prog.struct_index.contains_key("Box") {
            // (`Box::from_raw` is unsafe: it takes ownership of any pointer; into_raw is safe)
            if name == "from_raw" {
                self.check_unsafe_op("Box::from_raw", p.pos)?;
            }
            let want = match (name.as_str(), expected) {
                ("into_raw", Some(Ty::Ptr(_, i))) => Some(Ty::Box(i)),
                ("from_raw", Some(Ty::Box(i))) => Some(Ty::Ptr(true, i)),
                _ => None,
            };
            let (v, t) = self.expr(&cargs[0], want)?;
            let Some(v) = v else { return Ok(Some((None, Ty::Never))) };
            return match (name.as_str(), t) {
                ("into_raw", Ty::Box(i)) => Ok(Some((Some(v), Ty::Ptr(true, i)))),
                ("from_raw", Ty::Ptr(true, i) | Ty::Ref(true, i)) => Ok(Some((Some(v), Ty::Box(i)))),
                _ => err(SP, format!("`Box::{name}` needs a {}", if name == "into_raw" { "Box" } else { "mutable raw pointer" })),
            };
        }
        // `Box::from(x)` of a value (an array, a number ..): `Box::new(x)` (`Box::from([!0; 256])`). Of a `&str` / `&[T]` /
        // String / Vec it is not: those stay unsupported here
        if name == "from" && n >= 2 && p.segs[n - 2].name == "Box" && cargs.len() == 1 && !self.prog.struct_index.contains_key("Box") {
            let owned = |t: Ty| !matches!(t, Ty::Ref(..) | Ty::Str | Ty::Slice(_) | Ty::Dyn(_)) && !matches!(t, Ty::Struct(sid) if matches!(self.prog.structs[self.prog.base_of(sid) as usize].name.as_str(), "String" | "Vec"));
            // (into a `Box<dyn Error>`, expected or named (`Box::<dyn Error>::from(e)`): std's `From<E: Error>` /
            // `From<&str>` / `From<String>` of it)
            let named = match p.segs[n - 2].args.as_slice() {
                [GArg::Ty(t)] => Some(Ty::Box(intern(self.parse_ty(t)?))),
                _ => None,
            };
            if let Some(want @ Ty::Box(Ty::Dyn(tr))) = named.or(expected) {
                if crate::types::dyn_autos(tr).0 == "Error" {
                    if let Some(r) = self.expr_into_dyn_error(&cargs[0], want)? {
                        return Ok(Some(r));
                    }
                }
            }
            // (the Box the path names, `Box::<str>::from(s)`, over what is expected of it: an overloaded `S::from(..)`
            // whose parameter was guessed before the argument's type was known (jiff-core, #2137))
            let target = named.filter(|t| !self.prog.has_param(*t) && !has_hole(self.prog, *t)).or(expected);
            let arg = self.peek(&cargs[0]).or(match target { Some(Ty::Box(i)) => Some(*i), _ => None });
            // (`Box::from(b)` of a Box of that type: `From<T> for T`, the Box itself)
            if let (Some(a @ Ty::Box(_)), Some(e)) = (arg, target) {
                if a == e {
                    return self.expr(&cargs[0], target).map(Some);
                }
            }
            // (`Box::<String>::from(s)` of a String: std's `From<T> for Box<T>`, `Box::new(s)`)
            if let (Some(a @ Ty::Struct(_)), Some(Ty::Box(&t))) = (arg, named) {
                if a == t {
                    let seg = |n: &str| crate::parse::Seg { name: n.to_string(), args: vec![], fn_args: None, text: n.to_string() };
                    let bn = crate::parse::Path { call_origin: None, global: false, segs: vec![p.segs[n - 2].clone(), seg("new")], pos: p.pos };
                    let ne: &Expr = self.keep_expr(Expr::Call(Box::new(Expr::Path(None, bn)), cargs.to_vec()));
                    return self.expr(ne, target).map(Some);
                }
            }
            // (not when the program has its own `impl From<S> for Box<T>` (S a struct or a Box): that impl is the conversion)
            let user_from = match (arg, expected) {
                (Some(source), Some(target @ Ty::Box(_))) if !self.prog.has_param(source) && !self.prog.has_param(target) =>
                    self.user_from_for_box(target, source).is_some(),
                _ => self.prog.names.iter().enumerate().any(|(i, n)| n.starts_with("Box::from") && self.prog.sigs[i].impl_trait.as_deref().is_some_and(|t| t.starts_with("From"))),
            };
            // (`Box::from(s)` of a `&str` into a `Box<str>`: a copy, `s.to_string().into_boxed_str()`; of a String, its
            //  bytes, `s.into_boxed_str()` (#315))
            let string_arg = matches!(arg, Some(Ty::Struct(sid)) if self.prog.structs[self.prog.base_of(sid) as usize].name == "String");
            let to_str = matches!(target, Some(Ty::Box(Ty::Str)));
            if !user_from && ((matches!(arg, Some(Ty::Ref(_, Ty::Str))) && (to_str || target.is_none())) || (string_arg && to_str)) {
                let sp = crate::parse::Span { start: p.pos, at: p.pos };
                let owned = if string_arg { cargs[0].clone() } else { Expr::MethodCall(Box::new(cargs[0].clone()), "to_string".into(), vec![], vec![], sp) };
                let ne: &Expr = self.keep_expr(Expr::MethodCall(Box::new(owned), "into_boxed_str".into(), vec![], vec![], sp));
                return self.expr(ne, expected).map(Some);
            }
            // (`Box::from(s)` of a `&[T]` into a `Box<[T]>`: a copy, `s.to_vec().into_boxed_slice()`)
            let to_slice = matches!(target, Some(Ty::Box(Ty::Slice(_))));
            // (of a Vec: its buffer, `v.into_boxed_slice()`, std's `From<Vec<T>> for Box<[T]>`)
            let vec_arg = matches!(arg, Some(Ty::Struct(sid)) if self.prog.structs[self.prog.base_of(sid) as usize].name == "Vec");
            if !user_from && to_slice && vec_arg {
                let sp = crate::parse::Span { start: p.pos, at: p.pos };
                let ne: &Expr = self.keep_expr(Expr::MethodCall(Box::new(cargs[0].clone()), "into_boxed_slice".into(), vec![], vec![], sp));
                return self.expr(ne, target).map(Some);
            }
            // An owned array moves into the allocation. Only a shared
            // slice needs to clone its elements.
            if !user_from && to_slice && matches!(arg, Some(Ty::Array(..))) {
                let mut path = p.clone();
                let last = path.segs.last_mut().unwrap();
                last.name = "new".into();
                last.text = "new".into();
                path.segs[n - 2].args.clear();
                let call = self.keep_expr(Expr::Call(Box::new(Expr::Path(None, path)), cargs.to_vec()));
                return self.expr(call, expected).map(Some);
            }
            if !user_from && (to_slice || matches!(arg, Some(Ty::Ref(_, Ty::Slice(_))))) && !matches!(arg, Some(Ty::Box(_) | Ty::Struct(_))) {
                let sp = crate::parse::Span { start: p.pos, at: p.pos };
                let v = Expr::MethodCall(Box::new(cargs[0].clone()), "to_vec".into(), vec![], vec![], sp);
                let ne: &Expr = self.keep_expr(Expr::MethodCall(Box::new(v), "into_boxed_slice".into(), vec![], vec![], sp));
                return self.expr(ne, expected).map(Some);
            }
            let same_inner = matches!((arg, expected), (Some(source), Some(Ty::Box(inner))) if source == *inner);
            if (same_inner || arg.is_some_and(owned)) && !(user_from && matches!(arg, Some(Ty::Struct(_) | Ty::Box(_)))) {
                // (the `Box` segment as written, with its arguments: `Box::<u64>::from(1)`)
                let seg = |n: &str| crate::parse::Seg { name: n.to_string(), args: vec![], fn_args: None, text: n.to_string() };
                let bn = crate::parse::Path { call_origin: None, global: false, segs: vec![p.segs[n - 2].clone(), seg("new")], pos: p.pos };
                let ne: &Expr = self.keep_expr(Expr::Call(Box::new(Expr::Path(None, bn)), cargs.to_vec()));
                return self.expr(ne, expected).map(Some);
            }
        }
        // `Vec::from(x)`: std's `From` impls for Vec, by x's type
        if name == "from" && n >= 2 && p.segs[n - 2].name == "Vec" && cargs.len() == 1 && self.std_vec_from(self.peek(&cargs[0])) {
            // (the type a `let` writes: inference makes `[foo]`'s elements fn pointers as well)
            let written = if self.ann_init == c as *const Expr as usize { expected } else { None };
            // (`Vec::<u8>::from(x)`: x's elements must be u8s)
            let targ = match p.segs[n - 2].args.first() {
                Some(GArg::Ty(t)) => Some(self.parse_ty(t)?),
                _ => None,
            };
            if let Some(ne) = self.vec_from(p.pos, &cargs[0], written, expected)? {
                let r = self.expr(ne, expected)?;
                if let (Some(want), Ty::Struct(sid)) = (targ, r.1) {
                    let el = self.prog.structs[sid as usize].args.first().copied();
                    if el.is_some_and(|e| e != want) && !self.prog.has_param(want) {
                        let arg = self.peek(&cargs[0]).map(|t| crate::traits::display_ty(self.prog, t)).unwrap_or_default();
                        let vt = crate::traits::display_ty(self.prog, Ty::Struct(self.prog.instantiate(self.prog.base_of(sid), vec![want])?));
                        return err(p.pos, format!("the trait bound `{vt}: From<{arg}>` is not satisfied (E0277)"));
                    }
                }
                return Ok(Some(r));
            }
        }
        // `Box::new(x)`: puts x on the heap and returns an owning pointer.
        if name == "new" && n >= 2 && p.segs[n - 2].name == "Box" && !self.prog.struct_index.contains_key("Box") {
            if cargs.len() != 1 {
                return err(SP, "`Box::new` takes 1 argument");
            }
            let inner = match expected {
                // (not an unsized struct (`Box<Wrap<[u8]>>`): the value is built at its sized type and the box coerced)
                Some(Ty::Box(t)) if !t.is_unsized() => Some(*t),
                // (a closure boxed where a `Box<dyn Fn(..)>` is expected: the trait object is its signature, as for
                // `&|x| ..` where a `&dyn Fn(..)` is (its parameters' types, the bound its body is checked with))
                Some(Ty::Box(t @ Ty::Dyn(_))) if matches!(crate::acg::strip_paren(&cargs[0]), Expr::Closure(..)) => Some(*t),
                _ => None,
            };
            // (`Box::<[bool; 0]>::new([])`: the turbofish names the content)
            let inner = match p.segs[n - 2].args.first() {
                Some(GArg::Ty(t)) if p.segs[n - 2].args.len() == 1 => Some(self.parse_ty(t)?),
                _ => inner,
            };
            // (`Box::new(v)` of a `&mut` place: `T` is no coercion site unless the turbofish or an annotation gave it, so
            // the reference is moved in, not reborrowed (an unannotated `let`'s inferred type does not count))
            let let_hint = std::mem::take(&mut self.bk.exp_hint);
            // (an annotation whose content is a hole, `let b: Box<_> = Box::new(v);`, is as none)
            let let_hint = let_hint && self.bk.hint_ann_next.take().is_none_or(|a| matches!(a, Ty::Box(Ty::Param(crate::program::HOLE))));
            if self.bk_on()
                && (inner.is_none() || let_hint && p.segs[n - 2].args.is_empty())
                && matches!(crate::acg::strip_paren(&cargs[0]), Expr::Path(..) | Expr::Field(..))
            {
                self.bk.move_mut_next = true;
                self.bk.move_mut_hint = inner.is_some();
            }
            // (a call whose value is coerced to an unsized type: what it is coerced to solves its type parameters)
            if let (None, Some(Ty::Box(u)), Expr::Call(..)) = (inner, expected, crate::acg::strip_paren(&cargs[0])) {
                if u.is_unsized() {
                    self.unsize_to = Some(*u);
                }
            }
            let r = self.expr(&cargs[0], inner);
            self.unsize_to = None;
            let (v, t) = r?;
            if t == Ty::Never {
                return Ok(Some((None, Ty::Never)));
            }
            // (a closure boxed where a `Box<dyn Fn()>` is expected: the coercion wants it `Fn`)
            if let (Some(Ty::Box(Ty::Dyn(want))), true) = (expected, self.bk_on()) {
                self.fn_kind_move_check(&cargs[0], want)?;
            }
            let (size, align) = self.prog.size_align(t);
            let n = if self.global_hook("__exr_global_box_alloc").is_some() { size } else { size.max(1) };
            let sz = self.b.ins().iconst(types::I64, n as i64);
            let ptr = self.alloc_box(sz, align).or_else(|e| err(SP, e))?;
            self.write(Place::Mem(ptr, 0, t), v);
            self.rg_box(c, &cargs[0], t);
            return Ok(Some((Some(ptr), Ty::Box(intern(t)))));
        }
        // u32 → char for the prelude's Chars (unchecked)
        if name == "__exr_char_from_u32" {
            let (v, t) = self.expr(&cargs[0], Some(Ty::U32))?;
            self.same(SP, t, Ty::U32)?;
            return Ok(Some((v, Ty::Char)));
        }
        // `__exr_tag_of(&e)` (used by the prelude's mem::discriminant): the enum's tag (0 if not an enum)
        if name == "__exr_tag_of" && cargs.len() == 1 {
            let (v, t) = self.expr(&cargs[0], None)?;
            let v = match (v, t) {
                (Some(a), Ty::Ref(_, Ty::Struct(sid))) if self.prog.structs[*sid as usize].is_enum => {
                    let tag = self.prog.structs[*sid as usize].tag;
                    let ct = clif_ty(tag).unwrap();
                    let x = self.load_tag(a, 0, *sid);
                    if ct == types::I64 {
                        x
                    } else if tag.signed() {
                        self.b.ins().sextend(types::I64, x)
                    } else {
                        self.b.ins().uextend(types::I64, x)
                    }
                }
                _ => self.b.ins().iconst(types::I64, 0),
            };
            return Ok(Some((Some(v), Ty::U64)));
        }
        // `core::slice::from_raw_parts(p, n)` / `_mut` and `core::str::from_utf8_unchecked(b)` / `_mut`
        // (not `Vec::from_raw_parts(ptr, len, cap)` / `String::from_raw_parts`: the prelude's)
        let owner = p.segs.len() >= 2 && matches!(p.segs[p.segs.len() - 2].name.as_str(), "Vec" | "String");
        // (and `ptr::slice_from_raw_parts(p, n)` / `_mut`, safe: the same pair as a `*const [T]` / `*mut [T]`)
        let raw = matches!(name.as_str(), "slice_from_raw_parts" | "slice_from_raw_parts_mut");
        // (not a program's fn of the name: `S::slice_from_raw_parts(..)` of its own type, or a free fn `from_raw_parts`.
        // Looked up only for these names: the path's lookup (PPath::of, fn_by_p) is not free, and this runs for every
        // call of a path; for each one it cost the traits KPI 0.08%)
        let own_fn = || (p.segs.len() == 1 && (self.lookup(&name).is_some() || self.prog.index.contains_key(&name)))
            || (p.segs.len() >= 2 && self.prog.fn_by_p(&PPath::of(p), self.self_sid).is_some());
        if matches!(name.as_str(), "from_raw_parts" | "from_raw_parts_mut" | "from_utf8_unchecked" | "from_utf8_unchecked_mut" | "slice_from_raw_parts" | "slice_from_raw_parts_mut") && !owner && !own_fn() {
            if !raw {
                self.check_unsafe_op(&name, p.pos)?;
            }
            // (`str::from_utf8_unchecked_mut(b)`: the same bytes as a `&mut str`)
            if name.starts_with("from_utf8_unchecked") {
                if cargs.len() != 1 {
                    return err(SP, format!("`{name}` takes 1 argument"));
                }
                let m = name.ends_with("_mut");
                let u8s = Ty::Ref(m, intern(Ty::Slice(intern(Ty::U8))));
                let (v, t) = self.expr(&cargs[0], Some(u8s))?;
                self.same(SP, t, u8s)?;
                let text = Ty::Ref(m, intern(Ty::Str));
                if self.rg_on() && let Some((_, regions)) = self.rt_expr(&cargs[0]) {
                    self.rg.calls.insert(c as *const Expr as usize, (text, regions));
                }
                return Ok(Some((v, text)));
            }
            if cargs.len() != 2 {
                return err(SP, format!("`{name}` takes 2 arguments"));
            }
            // (the pointer's pointee from the slice expected, `from_raw_parts_mut(ptr as *mut _, len)` where a `&mut
            // [MaybeUninit<u8>]` is (bytes' UninitSlice): the cast's `_` is the element, not the source's pointee)
            let want = match expected {
                Some(Ty::Ref(_, Ty::Slice(e)) | Ty::Ptr(_, Ty::Slice(e))) if !self.prog.has_param(**e) && !has_hole(self.prog, **e) => Some(Ty::Ptr(name.ends_with("_mut"), *e)),
                _ => None,
            };
            let hole_ptr = matches!(strip_paren(&cargs[0]), Expr::Cast(_, t) if matches!(&**t, crate::parse::Ty::Ptr(_, i) if matches!(**i, crate::parse::Ty::Infer)));
            let (pv, pt) = self.expr(&cargs[0], want.filter(|_| hole_ptr))?;
            let Ty::Ptr(_, e) = pt else {
                return err(SP, "expected a raw pointer");
            };
            let (n, nt) = self.expr(&cargs[1], Some(Ty::Usize))?;
            self.same(SP, nt, Ty::Usize)?;
            let fat = self.make_fat_v(pv.unwrap(), n.unwrap());
            let m = name.ends_with("_mut");
            if raw {
                return Ok(Some((Some(fat), Ty::Ptr(m, intern(Ty::Slice(e))))));
            }
            return Ok(Some((Some(fat), Ty::Ref(m, intern(Ty::Slice(e))))));
        }
        if matches!(name.as_str(), "size_of_val_raw" | "align_of_val_raw")
            && (n == 1 || p.segs[n - 2].name == "mem") && !own_fn()
        {
            return self.raw_value_layout(p, cargs).map(Some);
        }
        // Pointer construction uses the given address or the pointee's alignment.
        let from_address = matches!(name.as_str(),
            "without_provenance" | "without_provenance_mut" | "with_exposed_provenance" | "with_exposed_provenance_mut");
        let provenance = (from_address || matches!(name.as_str(), "dangling" | "dangling_mut"))
            && (p.segs.len() == 1 || p.segs[p.segs.len() - 2].name == "ptr");
        if !provenance && !matches!(name.as_str(), "size_of" | "align_of" | "null" | "null_mut" | "needs_drop" | "__exr_is_copy" | "__exr_int_kind" | "zeroed") {
            return Ok(None);
        }
        // If the user defined a function of the same name, that one
        if p.segs.len() == 1 && (self.user_code || name != "__exr_is_copy") && self.prog.index.contains_key(&name) {
            return Ok(None);
        }
        // (nor a trait's or a type's fn of the name, `<JsValue as NullableIntoWasmAbi>::null()` / `S::null()`)
        if matches!(&**func, Expr::Path(Some(_), _)) || (p.segs.len() >= 2 && self.prog.fn_by_p(&PPath::of(p), self.self_sid).is_some()) {
            return Ok(None);
        }
        // (nor a trait's default of the name through a type, `Block::zeroed()` of zip's `unsafe trait Pod { fn
        // zeroed() -> Self { .. } }`, which no `Block::zeroed` of the index names: the type's own path, not mem's)
        if p.segs.len() >= 2 && {
            let q = p.segs[p.segs.len() - 2].name.as_str();
            q == "Self" || q != "MaybeUninit" && (self.prog.struct_index.contains_key(q) || self.prog.aliases.contains_key(q))
        } {
            return Ok(None);
        }
        if matches!(name.as_str(), "size_of" | "align_of") {
            let Some(GArg::Ty(ty)) = last.args.first() else {
                return err(SP, format!("`{name}` needs a type: `{name}::<T>()`"));
            };
            let (size, align) = self.queried_layout(ty)?;
            let value = if name == "size_of" { size } else { u64::from(align) };
            return Ok(Some((Some(self.b.ins().iconst(types::I64, value as i64)), Ty::Usize)));
        }
        let targ = match last.args.first() {
            Some(GArg::Ty(t)) => Some(self.parse_ty(t)?),
            _ => None,
        };
        Ok(Some(match name.as_str() {
            // `__exr_int_kind::<T>()`: 0 = not an integer, 1 = unsigned, 2 = signed (used by the prelude's radix sort)
            "__exr_int_kind" => {
                let Some(t) = targ else {
                    return err(SP, "`__exr_int_kind` needs a type");
                };
                let v = if t.is_int() && t.bits() <= 64 { 1 + t.signed() as i64 } else { 0 };
                (Some(self.b.ins().iconst(types::I8, v)), Ty::U8)
            }
            // `core::mem::zeroed::<T>()` (the type from the turbofish or the expected type): a value filled with 0
            "zeroed" => {
                // (`mem::zeroed` is unsafe: a zeroed `&T` or `Box<T>` is a null one, whatever the module is called
                // (`use std::mem as m; m::zeroed()`). Only `MaybeUninit::zeroed` is safe)
                let qual = (p.segs.len() >= 2).then(|| p.segs[p.segs.len() - 2].name.as_str());
                if !matches!(qual, Some("MaybeUninit")) {
                    self.check_unsafe_op("zeroed", p.pos)?;
                }
                let Some(t) = targ.or(expected) else {
                    return err(SP, "cannot infer the type of `zeroed()`; annotate it");
                };
                if t.is_agg() {
                    let a = self.temp(t);
                    let (size, _) = self.prog.size_align(t);
                    // (a large value: one memset, not a store per word)
                    if size > super::BIG_COPY {
                        let c = self.b.ins().iconst(types::I32, 0);
                        let nv = self.b.ins().iconst(types::I64, size as i64);
                        self.libc_call("memset", &[a, c, nv]);
                        return Ok(Some((Some(a), t)));
                    }
                    let mut off = 0;
                    for (n, ty) in [(8u32, types::I64), (4, types::I32), (2, types::I16), (1, types::I8)] {
                        while off + n <= size {
                            let z = self.b.ins().iconst(ty, 0);
                            self.b.ins().store(mf(), z, a, off as i32);
                            off += n;
                        }
                    }
                    (Some(a), t)
                } else {
                    let v = match clif_ty(t) {
                        None => None,
                        Some(ct) if ct == types::F64 => Some(self.b.ins().f64const(0.0)),
                        Some(ct) if ct == types::F32 => Some(self.b.ins().f32const(0.0)),
                        Some(ct) if ct == types::I128 => Some(self.int_const(Ty::I128, 0)),
                        Some(ct) => Some(self.b.ins().iconst(ct, 0)),
                    };
                    (v, t)
                }
            }
            // `core::mem::needs_drop::<T>()`: whether T needs drop glue (a constant; `Vec<u8>`'s truncate skips drops)
            "needs_drop" => {
                let Some(t) = targ else {
                    return err(SP, "`needs_drop` needs a type: `needs_drop::<T>()`");
                };
                let v = self.needs_drop(t) as i64;
                (Some(self.b.ins().iconst(types::I8, v)), Ty::Bool)
            }
            // `__exr_is_copy::<T>()`: whether T is `Copy` (a constant; `Vec::extend_from_slice` copies the bytes of
            // such elements, as std's specialization does, and clones the others)
            "__exr_is_copy" => {
                let Some(t) = targ else {
                    return err(SP, "`__exr_is_copy` needs a type");
                };
                let v = super::borrowck::is_proven_copy(self.prog, t) as i64;
                (Some(self.b.ins().iconst(types::I8, v)), Ty::Bool)
            }
            _ => {
                let elem = match (targ, expected) {
                    (Some(t), _) => t,
                    (None, Some(Ty::Ptr(_, t))) => *t,
                    // (the type inference's, `let p = if .. { ptr::without_provenance_mut(1) } else { q };`)
                    _ => match self.peek(c) {
                        Some(Ty::Ptr(_, t)) if provenance && !self.prog.has_param(*t) => *t,
                        _ => Ty::U8,
                    },
                };
                let v = if from_address {
                    if cargs.len() != 1 {
                        return err(SP, format!("`{name}` takes 1 argument"));
                    }
                    let (a, at) = self.expr(&cargs[0], Some(Ty::Usize))?;
                    self.same(SP, at, Ty::Usize)?;
                    a.unwrap()
                } else if provenance {
                    let (_, al) = self.prog.size_align(elem);
                    self.b.ins().iconst(PTR, al.max(1) as i64)
                } else {
                    self.b.ins().iconst(PTR, 0)
                };
                (Some(v), Ty::Ptr(name.ends_with("_mut"), intern(elem)))
            }
        }))
    }

    #[cold]
    #[inline(never)]
    fn raw_value_layout(&mut self, path: &Path, args: &[Expr]) -> R<V> {
        let last = path.segs.last().unwrap();
        let at = path.pos;
        let [arg] = args else { return err(at, format!("`{}` takes one argument", last.name)) };
        self.check_unsafe_op(&last.name, at)?;
        let wanted = match last.args.as_slice() {
            [] => None,
            [GArg::Ty(ty)] => Some(self.parse_ty(ty)?),
            _ => return err(at, format!("`{}` takes one type argument", last.name)),
        };
        let (ptr, ty) = self.expr(arg, wanted.map(|t| Ty::Ptr(false, intern(t))))?;
        if ty == Ty::Never {
            return Ok(self.dead());
        }
        let (Ty::Ptr(_, actual) | Ty::Ref(_, actual)) = ty else {
            return err(at, format!("expected a raw pointer, found `{}`", self.prog.tn(ty)));
        };
        let pointee = wanted.unwrap_or(*actual);
        let mut ptr = ptr.unwrap();
        if pointee != *actual {
            let meta = match (pointee, *actual) {
                (Ty::Slice(w), Ty::Array(e, len)) if w == e => Some(TailMeta::Len(i64::from(len))),
                (Ty::Dyn(tr), ty) if !ty.is_unsized() => Some(TailMeta::Dyn(ty, tr)),
                (want, got) => self.unsize_tail(want, got),
            };
            if let Some(meta) = meta {
                ptr = self.make_unsized(ptr, meta, at)?;
            } else {
                self.same(at, ty, Ty::Ptr(false, intern(pointee)))?;
            }
        }
        let size = last.name == "size_of_val_raw";
        let value = if pointee.is_unsized() {
            let metadata = self.load_fat_metadata(ptr, 0);
            let (s, a) = self.unsized_size_align(metadata, pointee);
            if size { s } else { a }
        } else {
            let (s, a) = self.prog.size_align(pointee);
            self.b.ins().iconst(types::I64, i64::from(if size { s } else { a }))
        };
        Ok((Some(value), Ty::Usize))
    }

    /// Whether a one-segment path is an enum variant (`None` and so on), not a local variable
    pub(crate) fn is_variant_path(&self, p: &Path) -> bool {
        if let Some(id) = ident_of(p) {
            if self.lookup(id).is_some() {
                return false;
            }
        }
        self.prog.variant_by_p(&PPath::of(p), self.self_sid).is_some()
    }

    /// variant_on for a record pattern's path (`P { .. }`): a struct pattern `Acquire { n }` on a value of `struct
    /// Acquire { n: u8 }` beside a glob's unit variant `Acquire` is the struct's, whose name the variant only takes as
    /// a value. (A bare `Acquire` pattern stays the variant, a mismatch on such a value)
    pub(crate) fn variant_on_record(&self, p: &Path, t: Ty) -> Option<(u32, usize)> {
        let (sid, vi) = self.variant_on(p, t)?;
        if let (Ty::Struct(x), [seg]) = (t, &p.segs[..]) {
            let own = self.prog.struct_index.get(&seg.name).is_some_and(|&id| id == self.prog.base_of(x) && !self.prog.structs[id as usize].is_enum);
            if own && self.prog.structs[sid as usize].variants[vi].fields.is_empty() {
                return None;
            }
        }
        Some((sid, vi))
    }

    /// Looks up the variant of a pattern's path, matched to the scrutinee's type t (an instance)
    pub(crate) fn variant_on(&self, p: &Path, t: Ty) -> Option<(u32, usize)> {
        // (a variant a fn's `use E::*` brings in over a type of that name the module imports, `PatternID { .. }` of
        // regex-automata's DeserializeErrorKind beside its PatternID type: the scrutinee's enum's, where it has one)
        let Some((sid, vi)) = self.prog.variant_by_p(&PPath::of(p), self.self_sid) else {
            let Ty::Struct(x) = t else { return None };
            let [seg] = &p.segs[..] else { return None };
            return self.prog.structs[x as usize].variants.iter().position(|v| crate::program::names_variant(&seg.name, &v.name)).map(|vi| (x, vi));
        };
        // (`A::V(_)` with `type A = E<u8>;`: a variant of that instance only, not of an `E<u16>`)
        let other_alias = || {
            if p.segs.len() == 2 && !self.prog.struct_index.contains_key(&p.segs[0].name) && self.prog.aliases.contains_key(&p.segs[0].name) {
                if let Ok(at @ Ty::Struct(_)) = self.parse_ty(&crate::parse::Ty::Path(None, path_of(&p.segs[0].name))) {
                    return at != t && !self.prog.has_param(at) && !self.prog.has_param(t);
                }
            }
            false
        };
        if let Some(target) = self.prog.specialized_cow_variant(sid, Some(t)) {
            return if other_alias() { None } else { Some((target, vi)) };
        }
        match t {
            Ty::Struct(x) if self.prog.base_of(x) == self.prog.base_of(sid) => {
                if other_alias() {
                    return None;
                }
                Some((x, vi))
            }
            _ => Some((sid, vi)),
        }
    }

    /// Non-variable, non-variant paths: an associated const like `u32::MAX`, a path other than `core::ptr::null()`
    /// If it is the path of a function used as a value (`double` of `apply(double, 3)`, `S::f`), that function
    /// The trait of a placeholder's bound that has the fn `T::m` names, when the fn found (id) is another trait's: the
    /// trait the path is to be read through, `<T as Parse>::parse` (a trait with no arguments of its own)
    fn bound_fn_path(&self, p: &crate::parse::Path, id: u32) -> Option<String> {
        let [ts, ms] = p.segs.as_slice() else { return None };
        if !ts.args.is_empty() || !ms.args.is_empty() {
            return None;
        }
        let Some(Ty::Struct(ph)) = self.path_self_ty(p) else { return None };
        if !self.prog.is_placeholder(ph) {
            return None;
        }
        let d = self.placeholder_method(ph, &ms.name)?;
        // (not a trait with arguments of its own (`T: Build<u16>`): the rewrite would lose them, and pick any impl)
        let dt = self.prog.sigs[d as usize].trait_of.clone().filter(|dt| !dt.contains('<') && self.prog.trait_ngen.get(dt).is_none_or(|&n| n <= 1))?;
        (self.prog.sigs[id as usize].trait_of.as_deref() != Some(dt.as_str())).then_some(dt)
    }

    /// Find an associated function from a type parameter's bound, retaining the trait arguments.
    #[cold]
    pub(crate) fn parameterized_fn_path(&self, p: &Path, call_args: Option<&[Expr]>) -> Option<Expr> {
        let [parameter, method] = p.segs.as_slice() else { return None };
        if p.global || !parameter.args.is_empty() || !method.args.is_empty() {
            return None;
        }
        let signature = self.prog.sigs.get(self.root as usize)?;
        let (_, bounds) = signature.generics.iter().find(|(name, _)| name == &parameter.name)?;
        let mut candidates = bounds.iter().filter_map(|bound| {
            let (name, args) = crate::ast_summary::bound_args(bound)?;
            let matches_call = |signature: &crate::program::FnSig| {
                let Some(actual) = call_args else { return true };
                if signature.params.len() != actual.len() {
                    return false;
                }
                if signature.generics.len() != args.len() + 1 {
                    // A method's own generic arguments are inferred when the qualified call is checked.
                    return args.is_empty() && signature.generics.len() > 1;
                }
                let Some(owner) = self.path_self_ty(p) else { return false };
                let mut types = vec![owner];
                for arg in &args {
                    let Ok(ty) = self.prog.resolve_env(arg, &self.env) else { return false };
                    types.push(ty);
                }
                signature.params.iter().zip(actual).all(|(&param, value)| {
                    self.peek(value) == Some(self.prog.subst(param, &types))
                })
            };
            // A default trait method's Self still uses the existing default-method dispatch.
            let can_qualify = !args.is_empty() || parameter.name != "Self" && self.prog.tdb.user.contains(&name);
            self.prog.traits.get(&name)?.iter().any(|&id| {
                let signature = &self.prog.sigs[id as usize];
                !signature.has_self && self.prog.names[id as usize].rsplit("::").next() == Some(method.name.as_str())
                    && matches_call(signature)
            }).then_some((bound, can_qualify))
        });
        let selected = if let Some((selected, can_qualify)) = candidates.next() {
            if !can_qualify || candidates.next().is_some() {
                return None;
            }
            selected.as_str()
        } else {
            // A supertrait can supply the function without relying on any particular impl of the bound.
            if bounds.is_empty() || parameter.name == "Self" {
                return None;
            }
            fn name_of(bound: &str) -> &str {
                bound.split('<').next().unwrap_or(bound).trim()
            }
            let supers = |name: &str| self.prog.trait_supers.get(name).into_iter().flatten().map(String::as_str);
            let mut pending: Vec<&str> = bounds.iter().flat_map(|bound| supers(name_of(bound))).collect();
            let mut seen = Vec::new();
            let mut selected = None;
            while let Some(bound) = pending.pop() {
                let owner = name_of(bound);
                if seen.contains(&owner) {
                    continue;
                }
                seen.push(owner);
                pending.extend(supers(owner));
                if self.prog.trait_ngen.get(owner) == Some(&1)
                    && self.prog.tdb.user.contains(owner)
                    && self.prog.trait_lt_supers.get(owner).is_none_or(|(parameters, _)| parameters.is_empty())
                    && self.prog.traits.get(owner).is_some_and(|methods| methods.iter().any(|&id| {
                        let signature = &self.prog.sigs[id as usize];
                        !signature.has_self && self.prog.names[id as usize].rsplit("::").next() == Some(method.name.as_str())
                            && call_args.is_none_or(|args| signature.params.len() == args.len())
                    }))
                {
                    if selected.replace(owner).is_some() {
                        return None;
                    }
                }
            }
            selected?
        };
        let Expr::Path(owner, mut path) = crate::parse::parse_expr_at(
            &format!("<{} as {selected}>::{}", parameter.name, method.name), p.pos,
        ).ok()? else { return None };
        let [.., trait_segment, _] = path.segs.as_mut_slice() else { return None };
        trait_segment.args.retain(|arg| !matches!(arg, crate::parse::GArg::Bind(..)));
        Some(Expr::Path(owner, path))
    }

    /// `Tr::f` (a fn a trait declares, by the trait's path) where a fn of the type ft is expected: `<X as Tr>::f`, X
    /// the type Self is when the declaration's parameters and result are ft's. None when the path is not a trait's
    /// fn, or ft leaves Self open
    #[cold]
    #[inline(never)]
    fn trait_fn_for_expected(&mut self, p: &crate::parse::Path, ft: &crate::types::FnTy) -> Option<&'static Expr> {
        if p.segs.len() < 2 || p.segs.iter().any(|s| !s.args.is_empty()) {
            return None;
        }
        let id = self.prog.fn_by_p(&PPath::of(p), self.self_sid)?;
        let sg = &self.prog.sigs[id as usize];
        let tr = sg.trait_of.as_deref()?;
        // (the path's type segment is the trait itself, not a type that implements it; a trait with arguments of its
        // own would lose them in the rewrite)
        let named = &p.segs[p.segs.len() - 2].name;
        if sg.impl_trait.is_some() || tr != named || tr.contains('<') || self.prog.trait_ngen.get(tr).is_some_and(|&n| n > 1) {
            return None;
        }
        if sg.generics.first().is_none_or(|g| g.0 != "Self") || sg.params.len() != ft.params.len() {
            return None;
        }
        let mut sol: Vec<Option<Ty>> = vec![None; sg.generics.len()];
        // (a result not known yet, `cmd.args(flags.iter().map(core::ops::Deref::deref))` (cc) into an unbounded
        // `I`: Self is what the parameters make it, as rustc reads `&Arc<str>` as `<Arc<str> as Deref>`)
        if !self.prog.has_param(ft.ret) && !self.prog.match_ty(sg.ret, ft.ret, &mut sol) {
            return None;
        }
        for (&d, &x) in sg.params.iter().zip(&ft.params) {
            if !self.prog.has_param(x) {
                self.prog.match_ty(d, x, &mut sol);
            }
        }
        let this = sol[0].filter(|&t| !self.prog.has_param(t))?;
        let ne = crate::parse::parse_expr_at(&format!("<{} as {tr}>::{}", self.prog.tn(this), p.segs[p.segs.len() - 1].name), p.pos).ok()?;
        Some(self.keep_expr(ne))
    }

    /// `Tr::f` of a trait's fn whose Self nothing else tells: the one type the fn's where clauses bound by Tr, as rustc
    /// takes the only one that fits: a type parameter (`X: Tr`), or an associated type of one whose trait bounds it
    /// (`D: Deserializer<'de>`, whose `type Error: de::Error`): `<X as Tr>::f` / `<D::Error as Tr>::f`
    fn trait_fn_by_bound(&mut self, p: &crate::parse::Path) -> Option<&'static Expr> {
        if p.segs.len() < 2 || p.segs.iter().any(|s| !s.args.is_empty()) {
            return None;
        }
        let id = self.prog.fn_by_p(&PPath::of(p), self.self_sid)?;
        let sg = &self.prog.sigs[id as usize];
        let tr = sg.trait_of.clone()?;
        if sg.impl_trait.is_some() || sg.has_self || tr.contains('<') || self.prog.trait_ngen.get(&tr).is_some_and(|&n| n > 1) {
            return None;
        }
        let root = self.prog.sigs.get(self.root as usize)?;
        let mut hits: Vec<String> = vec![];
        for (g, bs) in &root.generics {
            if g == "Self" || !self.env.params.iter().any(|(n, _)| n == g) {
                continue;
            }
            if bs.iter().any(|b| self.prog.bound_implies(b, &[&tr], false, 0)) {
                hits.push(g.clone());
            }
            for b in bs {
                let head = b.split('<').next().unwrap_or(b).trim();
                let named = || self.prog.traits.keys().find(|k| crate::lexer::unhoisted(k).rsplit("__").next() == head.rsplit("::").next().map(crate::lexer::unhoisted));
                let key = self.prog.traits.get_key_value(head).map(|(k, _)| k).or_else(named).cloned();
                let Some(key) = key else { continue };
                for ((t, a), abs) in &self.prog.assoc_bounds {
                    if *t == key && abs.iter().any(|ab| self.prog.bound_implies(ab, &[&tr], false, 0)) {
                        hits.push(format!("{g}::{a}"));
                    }
                }
            }
        }
        hits.dedup();
        let [only] = hits.as_slice() else { return None };
        let ne = crate::parse::parse_expr_at(&format!("<{only} as {tr}>::{}", p.segs[p.segs.len() - 1].name), p.pos).ok()?;
        Some(self.keep_expr(ne))
    }

    /// A fn item's path as rustc writes it in its type, `fn() {foo}`, an impl's method as `S::m`: without the module
    /// path zustc flattens it into (`m__foo`), as rustc trims it, but where another fn of the program has that name,
    /// `fn() {m::foo}`
    pub(crate) fn fn_item_shown(&self, item: u32) -> String {
        let name = self.prog.names[item as usize].replace("__u_", "");
        if name.starts_with("__") {
            return name;
        }
        let name = crate::lexer::unhoisted(&name).to_string();
        let tail = |n: &str| {
            let n = crate::lexer::unhoisted(n);
            n.rsplit_once("__").map_or(n, |(_, t)| t).to_string()
        };
        let short = tail(&name);
        let shared = short != name
            && self.prog.names[..(self.prog.prelude_from as usize).min(self.prog.names.len())]
                .iter()
                .enumerate()
                .any(|(i, n)| i != item as usize && tail(&n.replace("__u_", "")) == short);
        if shared { name.replace("__", "::") } else { short }
    }

    pub(crate) fn fn_item(&self, e: &Expr) -> Option<u32> {
        let Expr::Path(qself, p) = e else { return None };
        if qself.is_some() {
            return None;
        }
        if let Some(n) = ident_of(p) {
            if self.lookup(n).is_some() || self.prog.const_index.contains_key(n) {
                return None;
            }
        }
        if let Some(id) = self.prog.box_fn_value(p, Some(self.root)) {
            return Some(id);
        }
        let mut id = match self.prog.fn_by_p(&PPath::of(p), self.self_sid) {
            Some(id) => self.prog.fn_of_path_self(id, p, &self.env),
            None if p.segs.last()?.name == "type_name"
                && (p.segs.len() == 1 || matches!(p.segs.as_slice(), [root, module, _]
                    if matches!(root.name.as_str(), "std" | "core") && module.name == "any")) =>
            {
                *self.prog.index.get("__exr_type_name_item")?
            }
            None if p.segs.last()?.name == "of"
                && (matches!(p.segs.as_slice(), [ty, _] if ty.name == "TypeId")
                    || matches!(p.segs.as_slice(), [root, module, ty, _]
                        if matches!(root.name.as_str(), "std" | "core") && module.name == "any" && ty.name == "TypeId")) =>
            {
                *self.prog.index.get("__exr_type_id_item")?
            }
            // Layout queries are intrinsics at direct calls. Only a use
            // as a function item needs the address of a monomorphized body.
            None if matches!(p.segs.last()?.name.as_str(), "size_of" | "align_of")
                && (p.segs.len() == 1 || matches!(p.segs.as_slice(), [root, module, _]
                    if matches!(root.name.as_str(), "std" | "core") && module.name == "mem")) =>
            {
                let helper = match p.segs.last()?.name.as_str() {
                    "size_of" => "__exr_size_of_item",
                    "align_of" => "__exr_align_of_item",
                    _ => return None,
                };
                *self.prog.index.get(helper)?
            }
            // (`S::f` where f is a default fn of a trait S implements)
            // (of the impls for types of one kind (`impl Mk for (u8, u8)`, `.. for (u16, u8)`), and of those of two traits
            // of one name, the one for this type, of the trait in scope)
            None => {
                let (t, member) = (self.path_owner_ty(p)?, &p.segs.last()?.name);
                let id = match t {
                    // (or of an impl for any type, `impl<T> Tr for T {}`)
                    Ty::Struct(sid) => self.prog.default_method(sid, member)
                        .or_else(|| self.prog.trait_provided(t, None, member, None).filter(|_| !self.prog.has_param(t)))?,
                    t => self.overload_for_exact_self(self.type_fn(t, member)?, t),
                };
                // (`libc::c_int::from(n)`: a std trait's fn of a number, which the lookups of a `c_int::from` choose)
                let of = |id: u32| self.prog.sigs[id as usize].trait_of.as_deref().or(self.prog.sigs[id as usize].impl_trait.as_deref());
                if p.segs.len() > 2 && !of(id).is_some_and(|tr| self.prog.user_traits.contains(tr.split('<').next().unwrap_or(tr).trim())) {
                    return None;
                }
                self.prog.scoped_type_fn(id, t)
            }
        };
        // (`T::parse` of a placeholder T whose bound's trait has the fn, beside another trait's (a blanket impl's): none
        // here, path_value takes it as `<T as Parse>::parse`)
        if self.bound_fn_path(p, id).is_some() {
            return None;
        }
        // (`T::parse` with T = Num: not the default of a trait Num has no impl of, a blanket impl's trait for
        // something else (syn's `impl<F: FnOnce(ParseStream) -> Result<T>> Parser for F` and its `parse`), but Num's
        // own, of the impl of T's bound's trait (Parse))
        if let (Some(tr), [_, m]) = (self.prog.sigs[id as usize].trait_of.clone(), p.segs.as_slice()) {
            if let Some(Ty::Struct(sid)) = self.path_self_ty(p).filter(|&t| !self.prog.has_param(t)) {
                if self.prog.tdb.user.contains(&tr) && self.prog.tdb.holds(self.prog, Ty::Struct(sid), &tr) == crate::traits::Ans::No {
                    if let Some(own) = self.prog.method(sid, &m.name).filter(|&o| o != id) {
                        id = own;
                    }
                }
            }
        }
        let s = &self.prog.sigs[id as usize];
        (s.has_body || s.is_extern).then_some(id)
    }

    /// The fn item whose own type, `fn() {foo}`, a value has: a path to it (fn_item), a local that a `let` with no
    /// type written bound to one (`let p = foo;`, fn_item_locals), or a clone of either (`foo.clone()`), as rustc's
    /// inference keeps the item's type there and coerces it to a fn pointer only where one is expected
    pub(crate) fn fn_item_value(&self, e: &Expr) -> Option<u32> {
        let e = strip_paren(e);
        match e {
            Expr::Path(None, p) => self.fn_item(e).or_else(|| self.fn_item_local(p, true)),
            Expr::MethodCall(recv, m, targs, args, _) if m == "clone" && targs.is_empty() && args.is_empty() => {
                self.fn_item_value(recv).filter(|&f| !self.prog.sigs[f as usize].is_generic())
            }
            _ => None,
        }
    }

    fn fn_item_local(&self, p: &Path, direct: bool) -> Option<u32> {
        if self.rg.fn_item_locals.is_empty() {
            return None;
        }
        let (loc, _) = self.lookup(ident_of(p)?)?;
        self.rg.fn_item_locals.iter().find(|&&(l, _, d)| l == loc && (d || !direct)).map(|&(_, f, _)| f)
    }

    /// The fn item whose own type is in a value's type, which has no Debug, PartialEq and so on where the item has
    /// none: the value's own (fn_item_value), or that of what it refers to, of `Some` / `Ok` / `Err` / `Box::new` of
    /// it, of an array or `vec!` of that item alone (`[foo, foo]`; `[foo, bar]` is of the fn pointer both coerce to),
    /// of a tuple with it, or of a local that a `let` with no type written bound to one of those
    pub(crate) fn fn_item_within(&self, e: &Expr, depth: u32) -> Option<u32> {
        let e = strip_paren(e);
        let item = match e {
            Expr::Path(None, p) => self.fn_item(e).or_else(|| self.fn_item_local(p, false)),
            Expr::MethodCall(..) => self.fn_item_value(e),
            _ if depth > 4 => None,
            Expr::Ref(_, x) => self.fn_item_within(x, depth + 1),
            Expr::Call(f, args) if args.len() == 1 && matches!(strip_paren(f), Expr::Path(None, p) if {
                let names: Vec<&str> = p.segs.iter().map(|s| s.name.as_str()).collect();
                // (not with type arguments written, `Some::<fn()>(foo)`, which coerce the item to them)
                matches!(names.as_slice(), ["Some" | "Ok" | "Err"] | ["Option", "Some"] | ["Result", "Ok" | "Err"] | ["Box", "new"])
                    && p.segs.iter().all(|s| s.args.is_empty())
                    && self.lookup(names[0]).is_none()
            }) => self.fn_item_within(&args[0], depth + 1),
            Expr::Array(es) => self.fn_items_alone(es),
            Expr::Repeat(x, _) => self.fn_item_value(x),
            Expr::Tuple(es) => es.iter().find_map(|x| self.fn_item_within(x, depth + 1)),
            Expr::Macro(p, g, _) if p.segs.len() == 1 && p.segs[0].name == "vec" => {
                let es = crate::ast_closure::macro_args(g)?;
                self.fn_items_alone(&es)
            }
            _ => None,
        };
        item
    }

    /// The fn item each element of an array is, the same one
    fn fn_items_alone(&self, es: &[Expr]) -> Option<u32> {
        let first = self.fn_item_value(es.first()?)?;
        es[1..].iter().all(|x| self.fn_item_value(x) == Some(first)).then_some(first)
    }

    /// Whether a type has a fn pointer in it where a fn item's own type may stand (`fn()`, `Option<fn()>`,
    /// `Vec<fn()>`, `(fn(), u8)`, `[fn(); 2]`)
    pub(crate) fn ty_holds_fn(&self, t: Ty) -> bool {
        self.ty_holds_fn_within(t, 0)
    }

    /// (only a few levels down, as far as fn_item_within looks: a type made by wrapping closures in closures can hold
    /// the same type twice at each level, and walking all of it doubles with each, issue-72408)
    fn ty_holds_fn_within(&self, t: Ty, depth: u32) -> bool {
        match t {
            Ty::Fn(_) => true,
            _ if depth > 6 => false,
            Ty::Ref(_, i) | Ty::Array(i, _) | Ty::Box(i) => self.ty_holds_fn_within(*i, depth + 1),
            Ty::Struct(sid) => self.prog.structs[sid as usize].args.iter().any(|&a| self.ty_holds_fn_within(a, depth + 1)),
            _ => false,
        }
    }

    /// `fn() {foo}`, the type of a fn item as rustc writes it
    pub(crate) fn fn_item_ty_shown(&self, item: u32) -> String {
        let sig = &self.prog.sigs[item as usize];
        let ptr = Ty::Fn(crate::types::intern_fn(crate::types::FnTy { variadic: sig.variadic, static_adt_output: sig.static_adt_output(), foreign_abi: sig.foreign_abi, is_unsafe: sig.pointer_is_unsafe(), params: sig.pointer_params().to_vec(), ret: sig.ret }));
        format!("{} {{{}}}", self.prog.tn(ptr), self.fn_item_shown(item))
    }

    /// `X::from(x)` by `std_conversion`: `Arc::from(cow)`, `U::from(b)` with `U: From<Box<[u8]>>`. written: the type X
    /// is, if it says one (`Arc` alone does not, and is what is expected)
    pub(crate) fn path_from_as_std(&mut self, p: &Path, x: &Expr, source: Ty, written: Option<Ty>, expected: Option<Ty>) -> Option<R<V>> {
        let boxed = matches!(source, Ty::Box(_));
        let path = matches!(source, Ty::Struct(sid) if self.std_struct_name(sid) == "PathBuf");
        if !boxed && !path && !self.may_convert_as_std(source) {
            return None;
        }
        let owner = &p.segs[p.segs.len() - 2];
        let target = match written.filter(|&t| !self.prog.has_param(t) && !has_hole(self.prog, t)) {
            None if matches!(owner.name.as_str(), "Box" | "Rc" | "Arc" | "From") && owner.args.is_empty() => expected?,
            target => target?,
        };
        if source == target {
            return None;
        }
        // (`Arc::from(path)`: an `Arc<Path>`, as `path.into()`)
        if path {
            let shared = matches!(target, Ty::Struct(sid) if matches!(self.std_struct_name(sid), "Rc" | "Arc") && self.prog.structs[sid as usize].args.first() == Some(&Ty::Str));
            let ne = shared.then(|| self.keep_expr(mcall(Expr::Paren(Box::new(x.clone())), "into", vec![])))?;
            if let Expr::MethodCall(receiver, ..) = ne && let Expr::Paren(copy) = &**receiver {
                self.copy_lets(x, copy);
            }
            return Some(self.expr(ne, Some(target)));
        }
        // (`NonZeroU16::from(n)` itself is by the prelude's impl)
        let by_impl = matches!(source, Ty::Struct(sid) if self.std_struct_name(sid) == "NonZero") && owner.name != "From";
        if self.is_rc_str_as_bytes(source, target) {
            return Some(self.expr_with_fixed_type(x, source).map(|(value, _)| (value, target)));
        }
        if !by_impl && self.may_convert_as_std(source) && let Some(ne) = self.std_conversion(x, source, target) {
            return Some(self.expr(ne, Some(target)));
        }
        // (an instance's `U::from(b)` with U an `Rc<u8>` and b a `Box<u8>`: of an Rc's impls, the one for b)
        if boxed && let Ty::Struct(sid) = target && matches!(self.std_struct_name(sid), "Rc" | "Arc")
            && let Some(id) = self.prog.std_method(sid, "from")
        {
            let id = self.from_for_source(sid, id, Some(source));
            return Some(self.call_fn(id, None, &[x], None, Some(target), SP));
        }
        None
    }

    /// An `Rc<str>` or an `Arc<str>` into the `Rc<[u8]>` or `Arc<[u8]>` of its bytes: the same pointer, to the same
    /// allocation with its counts
    pub(crate) fn is_rc_str_as_bytes(&self, source: Ty, target: Ty) -> bool {
        let (Ty::Struct(from), Ty::Struct(to)) = (source, target) else { return false };
        let name = self.std_struct_name(from);
        matches!(name, "Rc" | "Arc") && self.std_struct_name(to) == name
            && self.prog.structs[from as usize].args.first() == Some(&Ty::Str)
            && matches!(self.prog.structs[to as usize].args.first(), Some(Ty::Slice(Ty::U8)))
    }

    /// Whether `x.into()` / `X::from(x)` of an x of this type may be one of `std_conversion`'s
    pub(crate) fn may_convert_as_std(&self, source: Ty) -> bool {
        match source {
            Ty::Box(inner) => *inner == Ty::Str,
            Ty::Array(_, n) => (1..=12).contains(&n),
            Ty::Struct(sid) => self.prog.is_tuple(sid) || matches!(self.std_struct_name(sid), "Cow" | "__CowStr" | "Rc" | "Arc" | "NonZero"),
            _ => false,
        }
    }

    /// `x.into()` / `X::from(x)` between two of std's types whose `From` impl the prelude does not write out, or leaves
    /// out of a program that names no such impl: the same value by the types' own methods, `Arc::<str>::from(cow)` as
    /// `cow.into_owned().into()`, or by their parts, `<[u8; 2]>::from(pair)` as `{ let (a, b) = pair; [a, b] }`
    pub(crate) fn std_conversion(&mut self, x: &Expr, source: Ty, target: Ty) -> Option<&'static Expr> {
        let args = |t: Ty| match t { Ty::Struct(sid) => self.prog.structs[sid as usize].args.as_slice(), _ => &[] };
        let name = |t: Ty| match t { Ty::Struct(sid) => self.std_struct_name(sid), _ => "" };
        // (what a Box, an Rc or an Arc of a str or of a slice holds)
        let held = |t: Ty| match t {
            Ty::Box(inner) => Some(*inner),
            t if matches!(name(t), "Rc" | "Arc") => args(t).first().copied(),
            _ => None,
        }.filter(|t| matches!(t, Ty::Str | Ty::Slice(_)));
        let tuple = |t: Ty| matches!(t, Ty::Struct(sid) if self.prog.is_tuple(sid));
        let parts = |of: Ty, item: Ty, n: i64| tuple(of) && args(of).len() as i64 == n && args(of).iter().all(|&a| a == item);
        // (`__exr_x`: the value converted)
        let block = match (source, target) {
            // (std has them for tuples of up to twelve)
            (Ty::Array(item, n), _) if n <= 12 && parts(target, *item, n as i64) => Some((n as usize, true)),
            (_, Ty::Array(item, n)) if n <= 12 && parts(source, *item, n as i64) => Some((n as usize, false)),
            _ => None,
        }.map(|(n, from_array)| {
            let list = (0..n).map(|i| format!("__exr_x{i},")).collect::<String>();
            if from_array { format!("{{ let [{list}] = __exr_x; ({list}) }}") } else { format!("{{ let ({list}) = __exr_x; [{list}] }}") }
        }).or_else(|| match (name(source), name(target), args(source), args(target)) {
            ("NonZero", "NonZero", [from], [to]) if from != to && crate::program::prim_from(*from, *to) =>
                Some(format!("{{ unsafe {{ NonZero::new_unchecked(__exr_x.get() as {}) }} }}", self.prog.tn(*to))),
            _ => None,
        });
        if let Some(block) = block {
            let Ok(Expr::Block(label, is_unsafe, mut b)) = crate::parse::parse_expr(&block) else { return None };
            b.stmts.insert(0, Stmt::Let(Pat::Ident(false, false, "__exr_x".into(), None), None, Some(Expr::Paren(Box::new(x.clone()))), None, Default::default()));
            let ne = self.keep_expr(Expr::Block(label, is_unsafe, b));
            if let Expr::Block(_, _, b) = ne && let Stmt::Let(_, _, Some(Expr::Paren(copy)), ..) = &b.stmts[0] {
                self.lets.insert(crate::ast_infer::stmt_key(&b.stmts[0]), source);
                self.copy_lets(x, copy);
            }
            return Some(ne);
        }
        let to = held(target)?;
        let bytes = matches!(to, Ty::Slice(Ty::U8));
        let steps: &[&str] = match source {
            Ty::Box(Ty::Str) if matches!(target, Ty::Box(_)) && bytes => &["into_string", "into_bytes", "into_boxed_slice"],
            t if name(t) == "__CowStr" && to == Ty::Str => &["into_owned", "into"],
            t if name(t) == "Cow" && matches!(to, Ty::Slice(item) if args(t).first() == Some(item)) => &["into_owned", "into"],
            _ => return None,
        };
        let ne = steps.iter().fold(Expr::Paren(Box::new(x.clone())), |e, m| mcall(e, m, vec![]));
        let ne = self.keep_expr(ne);
        let mut inner = ne;
        while let Expr::MethodCall(receiver, ..) = inner {
            inner = receiver;
        }
        if let Expr::Paren(copy) = inner {
            self.copy_lets(x, copy);
        }
        Some(ne)
    }

    /// `Vec::from(x)` as what std's `From` impl for x's type does: an array's elements moved in (`vec![..]` of a
    /// literal one), a copy of a `&[T]` / `&[T; N]` (`x.to_vec()`), the bytes of a `&str` or a String, or a Vec itself
    #[cold]
    #[inline(never)]
    pub(crate) fn vec_from(&mut self, pos: crate::parse::Pos, x: &Expr, written: Option<Ty>, want: Option<Ty>) -> R<Option<&'static Expr>> {
        let sp = crate::parse::Span { start: pos, at: pos };
        let m = |r: Expr, name: &str| Expr::MethodCall(Box::new(r), name.into(), vec![], vec![], sp);
        let x0 = crate::acg::strip_paren(x);
        if let Expr::Array(es) = x0 {
            // (E0277: `Vec::from([foo])` with foo a fn is a Vec of foo's fn item type, which no `fn()` is: an element is
            // coerced only where the Vec is built with its type known, `vec![foo]`)
            let fn_ptr = |t: Ty| match t {
                Ty::Fn(_) => true,
                // (a tuple's: `Vec<(&str, fn())>` from `[("foo", foo)]`)
                Ty::Struct(sid) => self.prog.is_tuple(sid) && self.prog.structs[sid as usize].args.iter().any(|a| matches!(a, Ty::Fn(_))),
                _ => false,
            };
            let el = match written {
                Some(Ty::Struct(sid)) if self.prog.structs[self.prog.base_of(sid) as usize].name == "Vec" => self.prog.structs[sid as usize].args.first().copied(),
                _ => None,
            };
            // (the elements' type is a fn item's only when each is that fn, as written: `[foo as fn(), foo]` and
            // `[foo, bar]` are arrays of fn pointers)
            let fn_item = |e: &Expr| match crate::acg::strip_paren(e) {
                Expr::Tuple(xs) => xs.iter().find_map(|x| self.fn_item(x)),
                e => self.fn_item(e),
            };
            let ids: Vec<Option<u32>> = es.iter().map(fn_item).collect();
            if el.is_some_and(fn_ptr) && !ids.is_empty() && ids[0].is_some() && ids.iter().all(|&i| i == ids[0]) {
                let t = crate::traits::display_ty(self.prog, written.unwrap());
                return err(pos, format!("the trait bound `{t}: From<[fn item; {}]>` is not satisfied (E0277): a fn item in the array is not coerced to a fn pointer", es.len()));
            }
            let ne = self.keep_expr(crate::acg::p2_call::vec_of(es));
            // (each element's let, where one element is not simple, of the element type the Vec is wanted with:
            // `("x".to_string(), 1)` into a `Vec<(String, u8)>` has a u8 for its 1, which the let alone makes an i32)
            let want_el = match want.or(written) {
                Some(Ty::Struct(sid)) if self.prog.structs[self.prog.base_of(sid) as usize].name == "Vec" => self.prog.structs[sid as usize].args.first().copied(),
                _ => None,
            };
            if let (Some(el), Expr::Block(_, _, b)) = (want_el.filter(|&t| !self.prog.has_param(t) && !has_hole(self.prog, t)), ne) {
                for st in &b.stmts {
                    if let Stmt::Let(..) = st {
                        self.lets.insert(crate::ast_infer::stmt_key(st), el);
                    }
                }
            }
            return Ok(Some(ne));
        }
        let named = |t: Ty, n: &str| matches!(t, Ty::Struct(sid) if self.prog.structs[self.prog.base_of(sid) as usize].name == n);
        let x = Expr::Paren(Box::new(x.clone()));
        let Some(t) = self.peek(x0) else { return Ok(None) };
        let ne = match t {
            // (an array value's elements moved in, by a `for` loop over it: `{ let a = x; let mut v = ..; for e in a
            // { v.push(e); } v }`. The Vec's let is given its type as inference would: it never saw the block)
            Ty::Array(e, n) => {
                let src = format!("{{ let mut __exr_vfv = Vec::with_capacity({n}); for __exr_vfe in __exr_vfa {{ __exr_vfv.push(__exr_vfe); }} __exr_vfv }}");
                let Ok(Expr::Block(l, u, mut b)) = crate::parse::parse_expr(&src) else { return Ok(None) };
                let Some(&vb) = self.prog.struct_index.get("Vec") else { return Ok(None) };
                let vt = Ty::Struct(self.prog.instantiate(vb, vec![*e])?);
                b.stmts.insert(0, Stmt::Let(Pat::Ident(false, false, "__exr_vfa".into(), None), None, Some(x), None, Default::default()));
                let ne = self.keep_expr(Expr::Block(l, u, b));
                if let Expr::Block(_, _, b) = ne {
                    self.lets.insert(crate::ast_infer::stmt_key(&b.stmts[1]), vt);
                }
                return Ok(Some(ne));
            }
            // (std's clone of the items, by the prelude's helper: not a `to_vec` method, which a trait of the
            // program's for `[T; N]` may have, `Vec::from(&[1, 2])` beside `impl T for [i32; 2] { fn to_vec(..) }`)
            Ty::Ref(_, Ty::Slice(_) | Ty::Array(..)) => Expr::Call(Box::new(path_expr("__exr_slice_to_vec")), vec![x]),
            // (a call, not `.to_vec()`: the method would look up the type inference gave the receiver, which it never saw)
            Ty::Ref(_, Ty::Str) => Expr::Call(Box::new(path_expr("__exr_slice_to_vec")), vec![m(x, "as_bytes")]),
            t if named(t, "String") => m(x, "into_bytes"),
            t if named(t, "Vec") => x,
            t if named(t, "VecDeque") => Expr::Call(Box::new(path_expr("__exr_deque_into_vec")), vec![x]),
            // (std's `From<Box<[T]>> for Vec<T>`: the boxed slice's own items (axum-core's `Vec::from(self)`))
            Ty::Box(Ty::Slice(_)) => m(x, "into_vec"),
            // (std's `From<Cow<'_, [T]>> for Vec<T>`: the owned items, cloned when borrowed (serde's borrow_cow_bytes))
            t if named(t, "Cow") => m(x, "into_owned"),
            // (std's `From<BinaryHeap<T>>`, its items in the heap's order, and `From<CString>`, its bytes without the nul)
            Ty::Struct(sid) if self.std_struct_name(sid) == "BinaryHeap" => m(x, "into_vec"),
            Ty::Struct(sid) if self.std_struct_name(sid) == "CString" => m(x, "into_bytes"),
            _ => return Ok(None),
        };
        Ok(Some(self.keep_expr(ne)))
    }

    /// Fn item to fn pointer value. Generic: type arguments from the turbofish or expected type (`fn(i64) -> i64`)
    /// The Self of `Tr::m` as a value, m a fn of the trait without self whose only type parameter is Self (`fn
    /// broadcast(k: u16) -> Self`): from the expected fn pointer's types, else from the fn type inference gave the path
    /// (the uses of its results, Infer::gen_fn_value), where Tr has an impl for it
    fn static_trait_fn_self(&self, e: &Expr, tr: &str, m: &str, expected: Option<Ty>) -> Option<Ty> {
        let decl = self.prog.traits.get(tr)?.iter().copied().find(|&id| self.prog.names[id as usize].rsplit("::").next() == Some(m))?;
        let sig = &self.prog.sigs[decl as usize];
        if sig.has_self || sig.trait_of.is_none() || sig.generics.len() != 1 {
            return None;
        }
        let self_of = |t: Ty| {
            let Ty::Fn(f) = t else { return None };
            if f.params.len() != sig.params.len() {
                return None;
            }
            let mut sol = vec![None];
            let fits = sig.params.iter().zip(&f.params).all(|(&want, &got)| self.prog.has_param(got) || has_hole(self.prog, got) || self.prog.match_ty(want, got, &mut sol))
                && (self.prog.has_param(f.ret) || has_hole(self.prog, f.ret) || self.prog.match_ty(sig.ret, f.ret, &mut sol));
            sol[0].filter(|&t| fits && !self.prog.has_param(t) && !has_hole(self.prog, t))
        };
        let recorded = || self.lets.get(&(e as *const Expr as usize)).copied().and_then(self_of);
        let st = expected.and_then(self_of).or_else(recorded)?;
        self.trait_candidate(&format!("{}::{}", self.ty_key(st), m), tr).is_some().then_some(st)
    }

    pub(crate) fn fn_value(&mut self, e: &Expr, id: u32, expected: Option<Ty>) -> R<V> {
        if self.prog.names[id as usize] == "__exr_type_id_item" && let Expr::Path(None, p) = e {
            self.check_type_id_static(p)?;
        }
        if let Some(Ty::Struct(sid)) = expected
            && self.prog.sigs[id as usize].ret == Ty::Struct(sid)
            && self.prog.structs[sid as usize].name.strip_prefix("#fn_item:") == Some(self.prog.names[id as usize].as_str())
        {
            let ty = Ty::Struct(sid);
            return Ok((Some(self.temp(ty)), ty));
        }
        let expected = expected.or_else(|| {
            if !self.prog.sigs[id as usize].is_generic() {
                return None;
            }
            self.lets.get(&(e as *const Expr as usize)).copied()
                .filter(|&ty| matches!(ty, Ty::Fn(_)) && !self.prog.has_param(ty))
        });
        self.fn_value_with_owner(e, id, expected, None)
    }

    /// Program::trait_fn_of_path, where a fn pointer of the type expected may be asked for
    fn path_trait_fn(&self, q: Option<&crate::parse::Ty>, p: &Path, expected: Option<Ty>) -> Option<(u32, Vec<Option<Ty>>)> {
        let given = match expected {
            Some(Ty::Fn(f)) => Some(f.params.as_slice()),
            _ => None,
        };
        self.prog.trait_fn_of_path(q, p, &self.env, self.root, given)
    }

    fn fn_value_with_owner(&mut self, e: &Expr, id: u32, expected: Option<Ty>, owner: Option<Ty>) -> R<V> {
        let Expr::Path(q, p) = e else { unreachable!() };
        // (an overloaded fn passed where a closure-trait bound gives its parameters: the one they fit)
        let (bound_params, bound_result) = self.fn_value_bound.take().unzip();
        if let Some(r) = self.reflexive_from_fn(e, bound_params.as_deref(), expected) {
            return r;
        }
        let sig = &self.prog.sigs[id as usize];
        let overloads = if q.is_none() && !self.prog.self_ty_groups.is_empty() && sig.impl_trait.is_some() {
            self.prog.trait_item_overloads(id, p)
        } else {
            None
        };
        let alias_owner = if q.is_none() { self.prog.inferred_alias_self(p, &self.env, self.edition()) } else { None };
        let expected = if overloads.is_some() || alias_owner.is_some() {
            let is_known_pointer = |ty: Ty| matches!(ty, Ty::Fn(_)) && !self.prog.has_param(ty);
            expected.filter(|&ty| is_known_pointer(ty))
                .or_else(|| self.lets.get(&(e as *const Expr as usize)).copied().filter(|&ty| is_known_pointer(ty)))
                .or(expected)
        } else {
            expected
        };
        let id = if let Some((base, _, choices)) = overloads {
            let mut matching = choices.iter().copied().filter(|&candidate| {
                let sig = &self.prog.sigs[candidate as usize];
                let actual = match expected {
                    Some(Ty::Fn(expected)) => {
                        if sig.foreign_abi != expected.foreign_abi || !self.prog.has_param(expected.ret)
                            && !self.prog.match_ty_exact(sig.ret, expected.ret, &mut [])
                        {
                            return false;
                        }
                        Some(expected.params.as_slice())
                    }
                    _ => bound_params.as_deref(),
                };
                actual.is_none_or(|params| sig.params.len() == params.len()
                    && sig.params.iter().zip(params).all(|(&want, &got)| {
                        self.prog.has_param(got) || self.prog.match_ty_exact(want, got, &mut [])
                    }))
            });
            match (matching.next(), matching.next()) {
                (Some(found), None) => found,
                (Some(_), Some(_)) if self.user_code && !crate::acg::infer_fallback() => {
                    let owner = &self.prog.structs[base as usize].name;
                    return err(p.pos, format!("type annotations needed for `{owner}<..>` (E0283)"));
                }
                _ => id,
            }
        } else {
            match &bound_params {
                Some(bp) => self.callback_overload(e, id, bp, bound_result),
                None => id,
            }
        };
        // (`Cow::into_owned` where a `Cow<str>` is given, which the prelude has as a type of its own: that type's method)
        let id = match (expected, &bound_params) {
            (Some(Ty::Fn(f)), _) if self.prog.disambiguate_numeric_from && q.is_none() && p.segs.last().is_some_and(|member| member.name == "from") => {
                self.prog.number_from_fn_value(id, f)
            }
            (Some(Ty::Fn(f)), _) => self.cow_form_method(id, p, f.params.first().copied()),
            (_, Some(bp)) => self.cow_form_method(id, p, bp.first().copied()),
            _ => id,
        };
        // (`mem::transmute` is an intrinsic in std, which has no fn pointer: where the program asks for one, `let f:
        // fn(i64) -> i64 = transmute;`, a parameter or field of a fn pointer type, or an `if` / `else` of it and
        // another fn, E0308. Not the fn item itself, `let f = transmute::<u32, f32>;`: inference gives it no fn
        // pointer type (Solver::intrinsic_vals))
        if matches!(expected, Some(Ty::Fn(_))) && self.prog.names[id as usize] == "__core_transmute" {
            return err(SP, "cannot coerce intrinsics to function pointers");
        }
        let id = match alias_owner {
            Some((pattern, _)) => self.prog.alias_inherent_fn(id, pattern).map_err(|e| self.at(p.pos, e))?.unwrap_or(id),
            None => id,
        };
        // (of a trait with parameters: the impl's for the arguments the path gives the trait, and its parameters)
        let of_trait = if alias_owner.is_none() && p.segs.len() >= 2 { self.path_trait_fn(q.as_deref(), p, expected) } else { None };
        let id = of_trait.as_ref().map_or(id, |found| found.0);
        let sig0 = self.prog.sigs[id as usize].clone();
        let last = p.segs.last().unwrap();
        let tf: Option<&[GArg]> = if last.args.is_empty() { None } else { Some(&last.args[..]) };
        if let Some(tf) = tf {
            self.lifetime_args(&sig0, tf, false)?;
        }
        let mut sol = self.turbofish_sol(&sig0, tf)?;
        if let Some((pattern, _)) = alias_owner {
            self.alias_self_arguments(&sig0, pattern, &mut sol);
        }
        // A trait's default function item takes Self from the qualified type.
        if alias_owner.is_none() && sig0.trait_of.is_some() && sol.first() == Some(&None) {
            let written_owner = || q.as_deref().and_then(|ty| self.parse_ty(ty).ok());
            if let Some(t) = owner.or_else(written_owner).or_else(|| self.path_owner_ty(p)).filter(|&t| !self.prog.has_param(t)) {
                sol[0] = Some(t);
            }
        }
        if let Some((_, arguments)) = of_trait {
            for (slot, argument) in sol.iter_mut().zip(arguments).filter(|(slot, _)| slot.is_none()) {
                *slot = argument;
            }
        }
        // (an impl's method through its self type, `<Box<Num> as Parse>::parse` of `impl<T: Parse> Parse for Box<T>`:
        // the impl's parameters from it)
        if let (Some(st), true) = (sig0.self_ty, sol.iter().any(Option::is_none))
            && alias_owner.is_none()
        {
            let qt = q.as_deref().and_then(|q| self.parse_ty(q).ok()).or_else(|| self.path_owner_ty(p));
            if let Some(qt) = qt.filter(|&t| !self.prog.has_param(t)) {
                self.prog.match_ty(st, qt, &mut sol);
            }
        }
        if let Some(Ty::Fn(f)) = expected {
            for (&a, &b) in sig0.params.iter().zip(&f.params) {
                self.prog.match_ty(a, b, &mut sol);
            }
            if !self.prog.has_param(f.ret) {
                self.prog.match_ty(sig0.ret, f.ret, &mut sol);
            }
        }
        // A qualified method item may fix the receiver without fixing
        // every impl parameter. As for a call, its callable bounds can
        // supply the remaining inputs and output of that receiver.
        if let Some(alias) = alias_owner && sol.contains(&None) {
            self.complete_alias_self(&sig0, alias, &mut sol);
        }
        if q.is_some() && sig0.impl_trait.is_some() && sol.contains(&None) {
            self.solve_from_fn_bounds(&sig0, &mut sol);
            // Selecting a callable by arity alone cannot override the
            // trait arguments of <F as Trait<Args, Marker>>::method.
            if let [.., owner, _] = p.segs.as_slice()
                && !owner.args.is_empty() && !sol.contains(&None)
                && let Some(head) = self.prog.generic_impl_fn_targs.get(&id).or_else(|| self.prog.impl_fn_targs.get(&id))
            {
                for (&pattern, argument) in head.iter().zip(&owner.args) {
                    let GArg::Ty(ty) = argument else { break };
                    let actual = self.parse_ty(ty)?;
                    let selected = self.prog.partial_subst(pattern, &sol);
                    if actual != selected && !self.prog.has_param(actual) && !self.prog.has_param(selected)
                        && !self.prog.names_placeholder(actual, 0)
                    {
                        return err(p.pos, "the callable does not implement the specified trait arguments (E0277)");
                    }
                }
                // (nor where the path's arguments were taken for the impl's parameters first: `F: Fn(A)` of a `fn(u8)`
                // with A = u16)
                let names: Vec<&str> = sig0.generics.iter().map(|g| g.0.as_str()).collect();
                let other = sig0.generics.iter().zip(&sol).any(|((_, bounds), ty)| {
                    let Some(Ty::Fn(f)) = ty else { return false };
                    bounds.iter().filter_map(|b| crate::ast_summary::parse_fn_bound(b)).any(|(_, params, _)| {
                        params.len() == f.params.len() && params.iter().zip(&f.params).any(|(param, &given)| {
                            self.prog.resolve_g(param, &names).is_ok_and(|asked| {
                                let asked = self.prog.partial_subst(asked, &sol);
                                asked != given && ![asked, given].iter().any(|&t| {
                                    self.prog.has_param(t) || self.prog.mentions_assoc(t) || self.prog.names_placeholder(t, 0)
                                })
                            })
                        })
                    })
                });
                if other {
                    return err(p.pos, "the callable does not implement the specified trait arguments (E0277)");
                }
            }
        }
        for (i, g) in sig0.generics.iter().enumerate() {
            if g.0 == "G" && sol[i].is_none() {
                sol[i] = Some(Ty::Unit);
            }
        }
        let (target, sig) = if sig0.is_generic() {
            if let Some(i) = sol.iter().position(|s| s.is_none()) {
                // (a generic fn as a higher-ranked `dyn Fn` (`&id` as `&dyn for<'a> Fn(&'a u8) -> &'a u8`): its type
                // parameter is one type, of one region, which the trait object's parameter is not)
                if let (Some(Ty::Dyn(d)), true) = (expected, self.user_code) {
                    if let Some(k) = self.generic_fn_dyn_hr(id, d) {
                        return err(SP, format!("implementation of `{k}` is not general enough (the fn's type parameter is one type for one lifetime; the trait object's parameter is of every lifetime)"));
                    }
                }
                if !crate::acg::infer_fallback() {
                    return err(SP, format!("cannot infer type parameter `{}`; use turbofish (`f::<T>`) or annotate the fn pointer type", sig0.generics[i].0));
                }
                // (the check again of a fn whose first stopped here: `!` for it, see compile)
                for s in sol.iter_mut().filter(|s| s.is_none()) {
                    *s = Some(Ty::Never);
                }
            }
            let ats: Vec<Ty> = sig0.params.iter().map(|&t| self.prog.partial_subst(t, &sol)).collect();
            self.resolve_call(id, &ats, sol, None, SP)?
        } else {
            (id, sig0)
        };
        if let Some(alias) = alias_owner {
            self.check_alias_self(&sig, alias, p.pos)?;
        }
        // An externally defined C function uses the same aggregate classification for either kind of call.
        // Taking an opaque address (a table index on Wasm) does not
        // lower an indirect call. Keep the ABI check for typed pointers.
        let address = matches!(expected, Some(Ty::Ptr(_, pointee)) if !pointee.is_unsized())
            || matches!(expected, Some(Ty::Usize | Ty::Isize));
        if sig.is_extern != sig.foreign_abi
            && !sig.variadic
            && !address
            && c_scalar_result(self.prog, &sig).is_none()
            && !super::c_entry(self.prog, &sig)
            && (sig.ret.is_agg() || sig.params.iter().any(|p| p.is_agg()))
        {
            return err(SP, "a pointer to an extern fn that takes or returns a struct by value is not supported");
        }
        let f = if sig.variadic { self.b.import_function(&sym_name('f', target), vec![]) } else { self.fref(target, &sig) };
        let v = self.b.ins().func_addr(PTR, f);
        let is_unsafe = if matches!(expected, Some(Ty::Fn(_))) {
            self.prog.pointer_is_unsafe_in(&sig, self.root)
        } else {
            sig.pointer_is_unsafe()
        };
        let pointer = crate::types::intern_fn(crate::types::FnTy { variadic: sig.variadic, static_adt_output: sig.static_adt_output(), foreign_abi: sig.foreign_abi, is_unsafe, params: sig.pointer_params().to_vec(), ret: sig.ret });
        let t = match expected {
            Some(Ty::Fn(want)) if pointer.coerces_to(want) => Ty::Fn(want),
            _ => Ty::Fn(pointer),
        };
        Ok((Some(v), t))
    }

    /// `T::from` passed where a closure-trait bound (`bound`, its parameters) or a fn pointer type gives a `T`
    /// argument, `.map(String::from)` of Strings: std's reflexive `impl<T> From<T> for T`, which the prelude has no
    /// impl item of, as `convert::identity::<T>`
    fn reflexive_from_fn(&mut self, e: &Expr, bound: Option<&[Ty]>, expected: Option<Ty>) -> Option<R<V>> {
        let source = match (bound, expected) {
            (Some([t]), _) => *t,
            (None, Some(Ty::Fn(f))) => match f.params.as_slice() { [t] => *t, _ => return None },
            _ => return None,
        };
        if !self.reflexive_from_value(e, source) {
            return None;
        }
        let &identity = self.prog.index.get("__core_identity")?;
        let signature = Ty::Fn(crate::types::intern_fn(crate::types::FnTy { variadic: false, static_adt_output: false, foreign_abi: false, is_unsafe: false, params: vec![source], ret: source }));
        let expression = self.keep_expr(path_expr("__core_identity"));
        Some(self.fn_value_with_owner(expression, identity, Some(signature), None))
    }

    /// `T::from` as a fn value given a `T` (`.map(String::from)` of Strings), with no `From` impl of the type's own
    /// that takes it: std's reflexive `impl<T> From<T> for T`
    pub(crate) fn reflexive_from_value(&self, e: &Expr, source: Ty) -> bool {
        let Expr::Path(None, p) = e else { return false };
        let [owner @ .., member] = p.segs.as_slice() else { return false };
        if owner.last().is_none_or(|last| last.fn_args.is_some()) || member.name != "from" || !member.args.is_empty()
            || self.prog.user_traits.contains("From") || self.prog.has_param(source)
        {
            return false;
        }
        let owner_ty = crate::parse::Ty::Path(None, Path { segs: owner.to_vec(), call_origin: None, global: p.global, pos: p.pos });
        if self.parse_ty(&owner_ty).ok() != Some(source) {
            return false;
        }
        // (not past a fn of the type's own named `from`, which a path finds first; the prelude's String has its
        // conversions as one such)
        self.callee(e).is_none_or(|(id, sig)| {
            let own = match sig.impl_trait.as_deref() {
                Some(name) => name.split('<').next() != Some("From"),
                None => self.prog.item_of[id as usize].is_none_or(|item| item < self.prog.prelude_from)
                    || !matches!(sig.ret, Ty::Struct(s) if self.prog.structs[s as usize].name == "String"),
            };
            if own {
                return false;
            }
            let id = self.overload_fitting(id, &[source], None);
            let sig = &self.prog.sigs[id as usize];
            !matches!(sig.params.as_slice(), [arg] if self.prog.match_ty_exact(*arg, source, &mut vec![None; sig.generics.len()]))
        })
    }

    /// `Cow::m` as a fn value whose first parameter is given as a `Cow<str>` or a `Cow<T>` of a sized T, which the
    /// prelude has as types of their own (`__CowStr`, `__CowSized`): their method m, not `Cow<[T]>`'s
    #[cold]
    fn cow_form_method(&self, id: u32, p: &Path, first: Option<Ty>) -> u32 {
        let (Some(Ty::Struct(given)), Some(Ty::Struct(own))) = (first, self.prog.sigs[id as usize].self_ty) else { return id };
        let (gb, ob) = (self.prog.base_of(given), self.prog.base_of(own));
        if gb == ob || self.prog.structs[ob as usize].name != "Cow" || !matches!(self.prog.structs[gb as usize].name.as_str(), "__CowStr" | "__CowSized" | "__CowOwned") {
            return id;
        }
        p.segs.last().and_then(|m| self.prog.self_method(given, &m.name)).unwrap_or(id)
    }

    /// A qualified projection's associated type can supply the trait of a function item.
    #[cold]
    fn projected_fn_value(&self, qualifier: &crate::parse::Ty, path: &Path) -> Option<(u32, Ty)> {
        use crate::parse::Ty as PTy;
        let (PTy::Path(Some(base), projection), [method]) = (qualifier, path.segs.as_slice()) else { return None };
        let [trait_segment, assoc] = projection.segs.as_slice() else { return None };
        let signature = self.prog.sigs.get(self.root as usize)?;
        if signature.generics.is_empty() {
            return None;
        }
        let symbolic = TyEnv {
            root: None,
            self_ty: signature.self_ty,
            self_sid: None,
            params: signature.generics.iter().enumerate().map(|(index, (name, _))| (name.clone(), Ty::Param(index as u8))).collect(),
        };
        let written = crate::ast_types::tysyn(qualifier, Some(&crate::types::TySyn::Named("Self".into()))).ok()?;
        let declared = self.prog.resolve_env_edition(&written, &symbolic, self.edition()).ok()?;
        if !self.prog.has_param(declared) {
            return None;
        }
        let bounds = self.prog.assoc_bounds_of(&trait_segment.name, &assoc.name)?;
        let mut declarations = bounds.iter().filter_map(|bound| {
            self.method_in_bounds(std::slice::from_ref(bound), &method.name)
        });
        let id = declarations.next()?;
        if declarations.any(|other| other != id) {
            return None;
        }
        let declaration_trait = self.prog.sigs[id as usize].trait_of.as_ref()?;
        if self.prog.trait_ngen.get(declaration_trait).is_some_and(|&count| count > 1) {
            return None;
        }
        let ty = self.parse_ty(qualifier).ok().or_else(|| {
            if !trait_segment.args.is_empty() || !assoc.args.is_empty() {
                return None;
            }
            let Ty::Struct(sid) = self.parse_ty(base).ok()? else { return None };
            let projection = self.prog.assoc_placeholder(sid, &assoc.name)?;
            let (_, bound, _) = self.prog.assoc_placeholder_of(projection)?;
            (bound.split('<').next()?.trim() == trait_segment.name).then_some(Ty::Struct(projection))
        })?;
        Some((id, ty))
    }

    fn has_self_partial_ord_bound(&self, bounds: &[String]) -> bool {
        bounds.iter().any(|bound| {
            crate::ast_summary::bound_args(bound).is_some_and(|(name, args)| {
                matches!(name.as_str(), "Ord" | "PartialOrd") && args.is_empty()
                    && !self.prog.user_traits.contains(&name)
            })
        })
    }

    /// Built-in ordering methods without a written impl can use comparison glue as a function value.
    /// (Also PartialEq's `eq` / `ne`, PartialOrd's `partial_cmp` and Ord's `max` / `min`, of std's impls and the
    /// derives', which have no fn either: `v.sort_by(<X as Ord>::cmp)`, `let f = <X as PartialEq>::eq;`,
    /// `fold(X(0), <X as Ord>::max)`. The glue of two arguments of the self type, or one for `max` / `min`)
    #[cold]
    fn qualified_ord_value(&mut self, qualifier: &crate::parse::Ty, path: &Path, expected: Option<Ty>) -> Option<R<V>> {
        let [modules @ .., trait_name, member] = path.segs.as_slice() else { return None };
        let partial = trait_name.name == "PartialOrd";
        // (whether the glue takes the self type twice, as the right-hand side too: `__exr_eq_dyn::<X, X>`)
        let (helper, twice) = match (trait_name.name.as_str(), member.name.as_str()) {
            ("Ord", "cmp") => ("__exr_cmp_m", false),
            ("Ord", "max") => ("__exr_max", false),
            ("Ord", "min") => ("__exr_min", false),
            ("PartialEq", "eq") => ("__exr_eq_dyn", true),
            ("PartialEq", "ne") => ("__exr_ne_dyn", true),
            ("PartialOrd", "partial_cmp") => ("__exr_pcmp_dyn", true),
            ("PartialOrd", method) => (crate::prelude::partial_order_fn(method)?, false),
            _ => return None,
        };
        let eq = trait_name.name == "PartialEq";
        if self.prog.user_traits.contains(&trait_name.name)
            || path.segs.iter().any(|segment| !segment.args.is_empty())
        {
            return None;
        }
        match modules {
            [] => {}
            [root, module] if matches!(root.name.as_str(), "std" | "core") && module.name == "cmp" => {}
            _ => return None,
        }
        let &id = self.prog.index.get(helper)?;
        let ty = self.parse_ty(qualifier).ok()?;
        let caller = self.prog.sigs.get(self.root as usize)?;
        let mut partial_bound = false;
        if caller.is_generic() {
            let written = crate::ast_types::tysyn(qualifier, Some(&crate::types::TySyn::Named("Self".into()))).ok()?;
            let names: Vec<_> = caller.generics.iter().map(|(name, _)| name.as_str()).collect();
            let declared = self.prog.resolve_g(&written, &names).ok()?;
            // Look for the declared bound before considering a concrete recheck with a type that happens to implement Ord.
            if let Ty::Param(index) = declared {
                let (_, bounds) = caller.generics.get(index as usize)?;
                if partial {
                    partial_bound = self.has_self_partial_ord_bound(bounds);
                    if !partial_bound { return None; }
                } else if eq {
                    partial_bound = bounds.iter().any(|bound| self.prog.bound_implies(bound, &["PartialEq"], false, 0));
                    if !partial_bound { return None; }
                } else if !bounds.iter().any(|bound| self.prog.bound_implies(bound, &["Ord"], false, 0)) {
                    return None;
                }
            } else if self.prog.has_param(declared) {
                return None;
            }
        }
        // (PartialEq's and PartialOrd's glue for a primitive, or a type of the program's whose impl is the derive's:
        // an impl the program writes has fns of its own, which the readings before this one take)
        let derived = matches!(ty, Ty::Struct(sid) if self.prog.derived.get(&self.prog.base_of(sid))
            .is_some_and(|traits| traits.iter().any(|name| *name == trait_name.name)));
        let plain = matches!(ty, Ty::Bool | Ty::Char | Ty::Str) || ty.is_int() || ty.is_float() || derived;
        if (!partial && !eq && self.prog.maybe_unsized(ty)
            || (partial || eq) && !partial_bound && !plain)
            || self.prog.tdb.holds(self.prog, ty, &trait_name.name) != crate::traits::Ans::Yes
        {
            return None;
        }
        let mut helper = path_of(helper);
        helper.pos = path.pos;
        helper.segs[0].args.push(GArg::Ty(qualifier.clone()));
        if twice {
            helper.segs[0].args.push(GArg::Ty(qualifier.clone()));
        }
        let helper = self.keep_expr(Expr::Path(None, helper));
        Some(self.fn_value(helper, id, expected))
    }

    /// `std::u32::MAX`: the primitive type's own path (out of path_value, which every path expression goes through)
    #[cold]
    #[inline(never)]
    fn prim_module_path(&mut self, p: &crate::parse::Path, expected: Option<Ty>) -> R<V> {
        // (a constant of std::f64::consts written without the `consts`, `std::f64::PI`: the module std::f64 has no value
        // of that name (E0425), at the name)
        let (module, name) = (p.segs[1].name.as_str(), p.segs[2].name.as_str());
        let t = match module { "f32" => Some(Ty::F32), "f64" => Some(Ty::F64), _ => None };
        if self.user_code && !p.global && let Some(t) = t
            && Self::float_inherent_const(t, name).is_none() && Self::float_consts_const(name).is_some()
            && p.segs.iter().all(|s| s.args.is_empty() && s.fn_args.is_none())
        {
            let root = p.segs[0].name.as_str();
            let at = crate::parse::Pos { line: p.pos.line, col: p.pos.col + (root.len() + module.len() + 4) as u32 };
            return Err(self.at(at, format!("cannot find value `{name}` in module `{root}::{module}` (E0425)")));
        }
        let np = crate::parse::Path { call_origin: None, global: false, segs: p.segs[1..].to_vec(), pos: p.pos };
        let ne: &Expr = self.keep_expr(Expr::Path(None, np));
        self.expr(ne, expected)
    }

    fn float_consts_const(name: &str) -> Option<f64> {
        zust_sema::ast_consteval::float_consts_const(name)
    }

    pub(super) fn float_inherent_const(t: Ty, name: &str) -> Option<f64> {
        zust_sema::ast_consteval::float_inherent_const(t, name)
    }

    /// `f64::MANTISSA_DIGITS` (u32) / `f32::MAX_EXP` (i32) ..
    #[cold]
    #[inline(never)]
    fn float_int_const(&mut self, t: Ty, name: &str) -> Option<V> {
        let f32t = t == Ty::F32;
        let (v, it): (i64, Ty) = match name {
            "RADIX" => (2, Ty::U32),
            "MANTISSA_DIGITS" => (if f32t { 24 } else { 53 }, Ty::U32),
            "DIGITS" => (if f32t { 6 } else { 15 }, Ty::U32),
            "MIN_EXP" => (if f32t { -125 } else { -1021 }, Ty::I32),
            "MAX_EXP" => (if f32t { 128 } else { 1024 }, Ty::I32),
            "MIN_10_EXP" => (if f32t { -37 } else { -307 }, Ty::I32),
            "MAX_10_EXP" => (if f32t { 38 } else { 308 }, Ty::I32),
            _ => return None,
        };
        Some((Some(self.int_const(it, v as i128)), it))
    }

    /// `Alias::<A>::V` with `Alias` a generic type alias of an enum and V a unit variant: the variant's path through
    /// the alias's instance, `E::<u8, A>::V` (variant_by_p looks through an alias with arguments only when it renames
    /// the enum, `type Alias<T> = E<T>;`)
    fn alias_variant_path(&self, p: &Path) -> Option<Expr> {
        let [a, v] = p.segs.as_slice() else { return None };
        if a.args.is_empty() || !v.args.is_empty() || v.fn_args.is_some() || self.prog.struct_index.contains_key(&a.name) {
            return None;
        }
        let sid = self.prog.alias_adt(&a.name)?;
        let sd = &self.prog.structs[sid as usize];
        if !sd.is_enum || !sd.variants.iter().any(|x| x.kind == crate::types::VariantKind::Unit && crate::program::names_variant(&v.name, &x.name)) {
            return None;
        }
        let t = self.parse_ty(&crate::parse::Ty::Path(None, Path { call_origin: None, global: false, segs: vec![a.clone()], pos: p.pos })).ok()?;
        let Ty::Struct(x) = t else { return None };
        if self.prog.base_of(x) != self.prog.base_of(sid) {
            return None;
        }
        let tn = self.prog.tn(t);
        let src = match tn.find('<') {
            Some(i) => format!("{}::{}::{}", &tn[..i], &tn[i..], v.name),
            None => format!("{tn}::{}", v.name),
        };
        let Ok(Expr::Path(None, mut np)) = crate::parse::parse_expr(&src) else { return None };
        np.pos = p.pos;
        np.call_origin = p.call_origin;
        Some(Expr::Path(None, np))
    }

    /// E0109 of a value path's type arguments on a module (`m::<i32>::F`: a lowercase name no type, alias, trait, fn
    /// or local has, before the last segment)
    #[cold]
    fn args_not_allowed(&self, p: &Path) -> Option<String> {
        let n = p.segs.len();
        if let Some(m) = p.segs[..n.saturating_sub(1)].iter().find(|s| !s.args.is_empty()) {
            let s = m.name.as_str();
            let module = s.starts_with(|c: char| c.is_ascii_lowercase())
                && !matches!(s, "std" | "core" | "alloc" | "crate" | "self" | "super" | "str" | "char" | "bool")
                && Ty::prim(s).is_none()
                && !self.prog.struct_index.contains_key(s)
                && !self.prog.aliases.contains_key(s)
                && !self.prog.traits.contains_key(s)
                && self.lookup(s).is_none()
                && !self.prog.index.contains_key(s);
            if module {
                return Some(format!("type arguments are not allowed on module `{s}` (E0109)"));
            }
        }
        None
    }

    pub(crate) fn path_value(&mut self, e: &Expr, _expected: Option<Ty>) -> R<V> {
        let _place = if self.prog.body_traits.is_empty() { None } else { self.call_place(super::borrowck::pos(e)) };
        // (`let f = S::mk;` outside the block that declares the trait whose `mk` it is)
        if _place.is_some() && let Expr::Path(None, path) = e && path.segs.len() == 2
            && let Some(id) = self.prog.fn_by_p(&PPath::of(path), self.self_sid)
            && let Some(message) = self.body_trait_out_of_scope(id, None, path.pos)
        {
            return err(path.pos, message);
        }
        let Expr::Path(q, p) = e else { unreachable!() };
        if q.is_none() && matches!(p.segs.as_slice(), [.., _, member] if member.name == "from")
            && self.prog.disambiguate_numeric_from
        {
            self.check_numeric_from_path(p)?;
        }
        // (`Foo::from` of a type with no fn of the name, given a Foo: std's reflexive From)
        let bound = self.fn_value_bound.take();
        if let Some(r) = self.reflexive_from_fn(e, bound.as_ref().map(|(args, _)| args.as_slice()), _expected) {
            return r;
        }
        self.fn_value_bound = bound;
        // (`g(f1)` after `let f1 = f;`: the fn f, its instance from the expected type)
        if q.is_none() && let Some(&(_, target)) = ident_of(p).and_then(|n| self.fn_aliases.iter().rev().find(|a| a.0 == n)) {
            return self.expr(target, _expected);
        }
        if p.segs.iter().skip(1).any(|s| s.name == "crate") {
            return err(SP, "`crate` in paths can only be used in start position (E0433)");
        }
        if p.global && p.segs.first().is_some_and(|s| s.name == "crate") {
            return err(SP, "global paths cannot start with `crate` (E0433)");
        }
        if q.is_none() && let Some(ci) = self.prog.root_const(p) {
            return self.const_value(e, ci, _expected);
        }
        // (`Alias::<u8>::None` of `type Alias<T> = Option<T>;`: the variant of the alias's instance, read as
        // `Option::<u8>::None`)
        if q.is_none() && p.segs.iter().any(|s| !s.args.is_empty()) {
            if let Some(msg) = self.args_not_allowed(p) {
                return err(SP, msg);
            }
            if let Some(ne) = self.alias_variant_path(p) {
                let ne: &Expr = self.keep_expr(ne);
                return self.expr(ne, _expected);
            }
        }
        // Preserve the bound's conversion when `T::Assoc::from` is passed as a callback.
        if q.is_none() && matches!(p.segs.as_slice(), [_, _, member] if member.name == "from")
            && let Some(qualified) = self.bound_path(e, &[])
        {
            let qualified = self.keep_expr(qualified);
            return self.path_value(qualified, _expected);
        }
        if let (Some(owner), [conversion, member]) = (q, p.segs.as_slice())
            && conversion.name == "From" && member.name == "from" && member.args.is_empty()
            && !self.prog.user_traits.contains("From")
            && let [GArg::Ty(source)] = conversion.args.as_slice()
            && let (Ok(source), Ok(target)) = (self.parse_ty(source), self.parse_ty(owner))
            && !self.prog.has_param(source) && !self.prog.has_param(target)
        {
            let function = if source == target {
                self.prog.index.get("__core_identity").copied()
            } else {
                self.trait_candidate_where(&format!("{}::from", self.ty_key(target)), "From", |id| {
                    let signature = &self.prog.sigs[id as usize];
                    let mut types = vec![None; signature.generics.len()];
                    matches!(signature.params.as_slice(), [arg] if self.prog.match_ty_exact(*arg, source, &mut types))
                        && self.prog.match_ty_exact(signature.ret, target, &mut types)
                })
            };
            if let Some(id) = function {
                let signature = Ty::Fn(crate::types::intern_fn(crate::types::FnTy {
                    variadic: false, static_adt_output: false,
                    foreign_abi: false,
                    is_unsafe: false,
                    params: vec![source], ret: target,
                }));
                self.fn_value_bound = None;
                return self.fn_value(e, id, Some(signature));
            }
        }
        // Treat `Self::Assoc::VALUE` and `T::Assoc::VALUE` as constants of the projected type.
        // The qualified path keeps the type arguments needed to instantiate a constant's initializer.
        if q.is_none() && let Some((owner, assoc, member)) = self.projected_const_parts(p) {
            let ty = crate::parse::Ty::Path(None, Path {
                segs: vec![owner.clone(), assoc.clone()],
                ..p.clone()
            });
            let qualified = self.keep_expr(Expr::Path(Some(Box::new(ty)), Path {
                segs: vec![member.clone()],
                global: false,
                ..p.clone()
            }));
            return self.path_value(qualified, _expected);
        }
        // (`<fn(&u8) as Foo>::ASSOC`: the type must implement the trait, with its regions)
        if q.is_some() && !self.prog.tdb.lt_traits.is_empty() {
            self.rg_qpath_obligation(e);
        }
        if let Some(constant) = self.trait_const_at(e) {
            return self.const_value(e, constant.index, _expected);
        }
        self.check_const_path(e)?;
        // `<u64 as Integer>::MAX_STR_LEN`: the impl's associated const `u64::MAX_STR_LEN`
        if let (Some(q), Some(last)) = (q, p.segs.last()) {
            if let Ok(t) = self.parse_ty(q) {
                let mut tn = if t == Ty::Unit { "#tuple0".to_string() } else { self.prog.tn(t) };
                // (a vector type's consts are under the name its impl wrote: `impl Vector for __m128i` has `__m128i::BYTES`)
                // (the trait's own first, among all the names: `<__m128 as B>::C` is B's even if `__m128i` has an A::C)
                let names = crate::program::vector_names(t).iter().filter(|n| !self.prog.struct_index.contains_key(**n));
                let qualified = (p.segs.len() >= 2).then(|| p.segs[p.segs.len() - 2].name.clone());
                let by_trait = qualified.as_ref().and_then(|tr| names.clone().find(|n| self.prog.const_index.contains_key(&format!("{n} as {tr}::{}", last.name))));
                // (a qualified path whose impl has no `C` takes the trait's default: not another trait's bare `C`)
                let trait_default = qualified.as_ref().is_some_and(|tr| self.prog.const_index.contains_key(&format!("{tr}::{}", last.name)));
                let bare = || if qualified.is_some() && trait_default { None } else { names.clone().find(|n| self.prog.const_index.contains_key(&format!("{n}::{}", last.name))) };
                if let Some(n) = by_trait.or_else(bare) {
                    tn = n.to_string();
                }
                // (an impl for a reference, `impl Tr for &S { const C }` (der's `&OctetStringRef`), or for a generic
                // type's instance (`<W<u8>>::C`): under the name of the type, S or W, as the impl's own; pick_const
                // chooses by t among those of more impls)
                if matches!(t, Ty::Ref(..) | Ty::Struct(_)) && !self.prog.const_index.contains_key(&format!("{tn}::{}", last.name)) {
                    let mut b = t;
                    while let Ty::Ref(_, i) = b {
                        b = *i;
                    }
                    let bn = self.ty_key(b);
                    if self.prog.const_index.contains_key(&format!("{bn}::{}", last.name)) {
                        tn = bn;
                    }
                }
                // (`<Foo as Tr>::C` where Foo has an inherent `C` too: the trait impl's, by its qualified name)
                if p.segs.len() >= 2 {
                    let tr = &p.segs[p.segs.len() - 2].name;
                    if let Some(&ci) = self.prog.const_index.get(&format!("{tn} as {tr}::{}", last.name)) {
                        let ci = self.pick_const_qualified(ci, t, p, _expected);
                        return self.const_value(e, ci, _expected);
                    }
                }
                // (`<W<u8>>::C` / `<&S>::C` of a const of more impls: the one of t's)
                if let Some(&ci) = self.prog.const_index.get(&format!("{tn}::{}", last.name))
                    .filter(|ci| self.prog.const_group.contains_key(ci) || self.prog.const_generics.contains_key(ci))
                {
                    let ci = self.pick_const_qualified(ci, t, p, _expected);
                    return self.const_value(e, ci, _expected);
                }
                if self.prog.const_index.contains_key(&format!("{tn}::{}", last.name)) {
                    let seg = |n: &str| crate::parse::Seg { name: n.to_string(), args: vec![], fn_args: None, text: n.to_string() };
                    let np = crate::parse::Path { call_origin: None, global: false, segs: vec![seg(&tn), seg(&last.name)], pos: p.pos };
                    let ne: &Expr = self.keep_expr(Expr::Path(None, np));
                    return self.expr(ne, _expected);
                }
                // A bare qualified type can use an unambiguous default constant of its trait.
                if p.segs.len() == 1
                    && let Some(candidates) = self.prog.const_by_last.get(&last.name)
                {
                    let mut defaults = candidates.iter().copied().filter(|&ci| {
                        self.prog.consts[ci as usize].name.rsplit_once("::").is_some_and(|(tr, _)| {
                            self.prog.trait_decls.contains(tr) && self.prog.implements(t, tr)
                        })
                    });
                    if let Some(ci) = defaults.next()
                        && defaults.next().is_none()
                    {
                        return self.const_value(e, ci, _expected);
                    }
                }
                // (a blanket impl's own, `impl<T> Tr for T { const C: u32 = 22; }`: `<() as Tr>::C`, before the trait's
                // default it replaces)
                if p.segs.len() >= 2 {
                    let tseg = &p.segs[p.segs.len() - 2];
                    let arguments: Option<Vec<_>> = tseg.args.iter().filter_map(|argument| match argument {
                        GArg::Ty(ty) => Some(crate::ast_types::tysyn(ty, None).ok()),
                        GArg::Const(value) => Some(crate::ast_types::const_arg_syn(value).ok()),
                        _ => None,
                    }).collect();
                    match self.blanket_const(t, Some(&tseg.name), arguments.as_deref(), &last.name) {
                        Some(Ok(ci)) => return self.const_value(e, ci, _expected),
                        Some(Err(())) => return unsupported_path(Some(q), p),
                        None => {}
                    }
                }
                // the trait's default (`<i32 as Foo>::ID` with `const ID: i32 = 1;` in Foo, not in the impl)
                if p.segs.len() >= 2 {
                    let tr = &p.segs[p.segs.len() - 2].name;
                    if let Some(&ci) = self.prog.const_index.get(&format!("{tr}::{}", last.name)) {
                        let c = &self.prog.consts[ci as usize];
                        if !c.expr.contains("Self") {
                            return self.const_value(e, ci, _expected);
                        }
                        // (`const B: u8 = Self::A;`: Self is the qualified type; a cycle is cut by a depth limit)
                        thread_local!(static DEPTH: std::cell::Cell<u32> = const { std::cell::Cell::new(0) });
                        if DEPTH.get() < 16 && !self.prog.has_param(c.ty) {
                            let tq = self.prog.tn(t);
                            let src = c.expr.replace("Self ::", "Self::").replace("Self::", &format!("<{tq} as {tr}>::"));
                            let ty = c.ty;
                            if let Ok(ce) = crate::parse::parse_expr(&src) {
                                let ce: &Expr = self.keep_expr(ce);
                                DEPTH.set(DEPTH.get() + 1);
                                // (and `Self` as a type is the qualified type too, `size_of::<Self>()`: not the Self of
                                // the fn reading it)
                                let saved = (self.self_sid, self.env.self_ty);
                                if let Ty::Struct(sid) = t {
                                    self.self_sid = Some(sid);
                                }
                                self.env.self_ty = Some(t);
                                let r = self.expr(ce, Some(ty));
                                self.self_sid = saved.0;
                                self.env.self_ty = saved.1;
                                DEPTH.set(DEPTH.get() - 1);
                                return r;
                            }
                        }
                    }
                }
            }
        }
        if let Some(ci) = self.const_of(e) {
            let ci = self.pick_const_expr(e, ci, _expected);
            return self.const_value(e, ci, _expected);
        }
        // An Ord bound also names PartialOrd's methods. Qualify the function item
        // so a written impl takes precedence over the built-in comparison glue.
        if q.is_none() && let [owner, member] = p.segs.as_slice()
            && owner.args.is_empty() && member.args.is_empty()
            && crate::prelude::partial_order_fn(&member.name).is_some()
            && !self.prog.user_traits.contains("PartialOrd")
            && let Some((_, bounds)) = self.prog.sigs.get(self.root as usize).into_iter().flat_map(|s| &s.generics).find(|(name, _)| name == &owner.name)
            && self.has_self_partial_ord_bound(bounds) && self.method_in_bounds(bounds, &member.name).is_none()
        {
            let source = format!("<{} as PartialOrd>::{}", owner.name, member.name);
            let qualified = crate::parse::parse_expr_at(&source, p.pos)?;
            let qualified = self.keep_expr(qualified);
            return self.expr(qualified, _expected);
        }
        // (`T::parse` of a type parameter `T: Parse` as a value: its bound's trait's fn, `<T as Parse>::parse`, not
        // another trait's of the name (syn's blanket `impl<F: FnOnce(ParseStream) -> Result<T>> Parser for F` with its
        // `parse(self, tokens)`))
        if q.is_none() {
            let found = self.prog.fn_by_p(&PPath::of(p), self.self_sid).map(|id| self.prog.fn_of_path_self(id, p, &self.env));
            if let Some(dt) = found.and_then(|id| self.bound_fn_path(p, id)) {
                if let Ok(ne) = crate::parse::parse_expr(&format!("<{} as {dt}>::{}", p.segs[0].name, p.segs[1].name)) {
                    let ne: &Expr = self.keep_expr(ne);
                    return self.expr(ne, _expected);
                }
            }
        }
        // (`T::m` of a type parameter `T: Tr` as a value, `Parser::parse_str(T::parse, s)` (syn): `<T as Tr>::m`, of
        // the trait of the fn a call `T::m(..)` takes)
        if q.is_none() && p.segs.len() == 2 && p.segs.iter().all(|s| s.args.is_empty()) && self.env.params.iter().any(|(g, _)| *g == p.segs[0].name) {
            let tr = self.callee(e).and_then(|(_, sg)| sg.trait_of.clone().or(sg.impl_trait.clone()));
            if let Some(path) = self.parameterized_fn_path(p, None) {
                let path = self.keep_expr(path);
                return self.expr(path, _expected);
            }
            if let Some(tr) = tr.filter(|tr| !tr.contains('<') && self.prog.trait_ngen.get(tr).is_none_or(|&n| n <= 1)) {
                if let Ok(ne) = crate::parse::parse_expr(&format!("<{} as {tr}>::{}", p.segs[0].name, p.segs[1].name)) {
                    let ne: &Expr = self.keep_expr(ne);
                    return self.expr(ne, _expected);
                }
            }
        }
        // FromIterator::from_iter takes the collection type from the function pointer result.
        if matches!(p.segs.as_slice(), [tr, member] if tr.name == "FromIterator" && member.name == "from_iter")
            && !self.prog.user_traits.contains("FromIterator")
            && let Some(Ty::Fn(ft)) = _expected
            && let Ty::Struct(sid) = ft.ret
            && self.std_struct_name(sid) == "Vec" && ft.params.len() == 1
            && q.as_deref().is_none_or(|ty| self.parse_ty(ty).is_ok_and(|t| matches!(t, Ty::Struct(owner)
                if self.prog.base_of(owner) == self.prog.base_of(sid) && (t == ft.ret || has_hole(self.prog, t)))))
            && let Some(id) = self.prog.std_method(sid, "from_iter")
        {
            let mut path = p.clone();
            path.segs[0].name = "Vec".into();
            path.segs[0].args.clear();
            let value = self.keep_expr(Expr::Path(None, path));
            return self.fn_value_with_owner(value, id, _expected, Some(ft.ret));
        }
        // Primitive trait methods have no ordinary body. Use the same glue
        // for primitive::method, <primitive>::method and qualified UFCS.
        if let Some(method) = p.segs.last()
            && method.args.is_empty() && matches!(method.name.as_str(), "default" | "clone" | "add")
            && let (tr, helper) = match method.name.as_str() {
                "default" => ("Default", "__exr_default"),
                "clone" => ("Clone", "__exr_clone"),
                _ => ("Add", "__exr_primitive_add"),
            }
            && !self.prog.user_traits.contains(tr)
            && let Some(owner) = match (q.as_deref(), p.segs.as_slice()) {
                (Some(ty), [_]) => Some(ty.clone()),
                (Some(ty), [.., trait_seg, _]) if trait_seg.name == tr && self.trait_prefix_known(p) && (trait_seg.args.is_empty()
                    || tr == "Add" && matches!(trait_seg.args.as_slice(), [GArg::Ty(rhs)]
                        if crate::ast_summary::has_infer(rhs) || self.parse_ty(rhs).ok() == self.parse_ty(ty).ok())) => Some(ty.clone()),
                (None, [primitive, _]) if Ty::prim(&primitive.name).is_some() => {
                    Some(crate::parse::Ty::Path(None, Path { segs: vec![primitive.clone()], ..p.clone() }))
                }
                _ => None,
            }
            && self.parse_ty(&owner).is_ok_and(|t| t.is_int() || t.is_float() || tr != "Add" && matches!(t, Ty::Char | Ty::Bool))
            && let Some(&id) = self.prog.index.get(helper)
        {
            let mut path = path_of(helper);
            path.segs[0].args.push(GArg::Ty(owner));
            let value = self.keep_expr(Expr::Path(None, path));
            return self.fn_value(value, id, _expected);
        }
        // Built-in defaults also work as function values when the Default trait declaration is present.
        if q.is_none() && let [owner, method] = p.segs.as_slice()
            && owner.name == "Default" && method.name == "default" && owner.args.is_empty() && method.args.is_empty()
            && self.lookup("Default").is_none()
            && !self.prog.user_traits.contains("Default") && !self.prog.struct_index.contains_key("Default")
            && !self.prog.aliases.contains_key("Default")
            && let Some(Ty::Fn(f)) = _expected.filter(|&t| !self.prog.has_param(t))
                .or_else(|| self.lets.get(&(e as *const Expr as usize)).copied())
            && let Some(&id) = self.prog.index.get("__exr_default")
            && f.params.is_empty() && !self.prog.has_param(f.ret) && self.prog.implements(f.ret, "Default")
            && let Ok(Expr::Path(None, path)) = crate::parse::parse_expr(&format!("__exr_default::<{}>", self.prog.tn(f.ret)))
        {
            let default = self.keep_expr(Expr::Path(None, path));
            return self.fn_value(default, id, Some(Ty::Fn(f)));
        }
        // (`Tr::f` of a trait's fn where a fn of known types is expected, `.map_err(ser::Error::custom)` (serde): Self
        // is what the expected fn's result and parameters make it, `<Fail as Error>::custom`)
        if q.is_none() {
            if let Some(Ty::Fn(ft)) = _expected {
                // Self alone does not disambiguate implementations of a generic
                // trait. Match all concrete input types and the return type.
                if let [owner, member] = p.segs.as_slice()
                    && owner.args.is_empty() && member.args.is_empty()
                    && self.prog.trait_ngen.get(&owner.name).is_some_and(|&n| n > 1)
                    && self.prog.tdb.user.contains(&owner.name)
                {
                    let mut matches = self.prog.impl_fn_targs.keys().copied().filter(|&id| {
                        let sig = &self.prog.sigs[id as usize];
                        sig.has_self && !sig.is_generic() && sig.params == ft.params && sig.ret == ft.ret
                            && sig.impl_trait.as_deref().and_then(|s| s.split('<').next()) == Some(owner.name.as_str())
                            && self.prog.names[id as usize].split('#').next().and_then(|n| n.rsplit("::").next()) == Some(member.name.as_str())
                    });
                    if let (Some(id), None) = (matches.next(), matches.next()) {
                        return self.fn_value(e, id, _expected);
                    }
                }
                // A pointer to a method on a trait object must dispatch at call time.
                // The concrete receiver (and its vtable) is not known here.
                if let Some(&receiver @ Ty::Ref(_, Ty::Dyn(object))) = ft.params.first()
                    && p.segs.len() >= 2 && p.segs[p.segs.len() - 2].name == dyn_base(object)
                    && p.segs.iter().all(|seg| seg.args.is_empty())
                    && let Some(decl) = self.prog.fn_by_p(&PPath::of(p), self.self_sid)
                    && let sig = &self.prog.sigs[decl as usize]
                    && sig.has_self && sig.generics.len() == 1
                    && sig.trait_of.as_deref() == Some(dyn_base(object))
                    && self.prog.dyn_vtable_methods(dyn_base(object)).any(|id| id == decl)
                    && let Ty::Ref(_, inner) = receiver
                    && sig.params.iter().map(|&ty| self.prog.subst(ty, &[*inner])).eq(ft.params.iter().copied())
                    && self.prog.subst(sig.ret, &[*inner]) == ft.ret && !sig.pointer_is_unsafe() && !ft.foreign_abi
                {
                    let (target, signature) = {
                        let mut g = self.insts.lock().unwrap();
                        let id = g.request(self.prog, decl, vec![*inner])?;
                        (id, g.sig(self.prog, id).clone())
                    };
                    self.requested.push(target);
                    let reference = self.fref(target, &signature);
                    return Ok((Some(self.b.ins().func_addr(PTR, reference)), Ty::Fn(ft)));
                }
                if let Some(ne) = self.trait_fn_for_expected(p, ft) {
                    return self.expr(ne, _expected);
                }
            }
            // (else the one type the fn's where clauses bound by the trait: `s.parse().map_err(de::Error::custom)?` in
            // serde's `fn deserialize<D: Deserializer<'de>>` is `<D::Error as de::Error>::custom`)
            if let Some(ne) = self.trait_fn_by_bound(p) {
                return self.expr(ne, _expected);
            }
        }
        let item = self.fn_item(e).or_else(|| if p.segs.len() >= 2 { Some(self.path_trait_fn(q.as_deref(), p, _expected)?.0) } else { None });
        // The standard Default for a sized Box<T> can share its lookup name with an impl for Box<Dst>.
        // Use the expected Box type before trying to solve the unrelated impl's parameters.
        if q.is_none() && let [owner, member] = p.segs.as_slice()
            && owner.name == "Box" && member.name == "default" && owner.args.is_empty() && member.args.is_empty()
            && self.lookup("Box").is_none() && !self.prog.struct_index.contains_key("Box") && !self.prog.aliases.contains_key("Box")
            && let Some(Ty::Fn(signature)) = _expected
            && signature.params.is_empty() && let Ty::Box(inner) = signature.ret
            && (item.is_none() || !self.prog.maybe_unsized(*inner) && self.prog.implements(*inner, "Default"))
            && self.prog.implements(signature.ret, "Default")
            && let Some(&id) = self.prog.index.get("__exr_default")
        {
            let default = self.keep_expr(path_expr("__exr_default"));
            return self.fn_value(default, id, _expected);
        }
        if let Some(id) = item {
            return self.fn_value(e, id, _expected);
        }
        // (the fn of an impl for any type, `u8::mk` / `<Vec<u8>>::mk` of `impl<T> Mk for T`)
        if !self.prog.blanket_traits.is_empty() && let [.., member] = p.segs.as_slice()
            && (p.segs.len() == 1) == q.is_some()
            && let Some(owner) = q.as_deref().and_then(|ty| self.parse_ty(ty).ok()).or_else(|| self.path_owner_ty(p))
            && !self.prog.has_param(owner) && !has_hole(self.prog, owner)
            && let Some(id) = self.prog.wide_impl_fn(owner, None, &member.name, None)
        {
            return self.fn_value_with_owner(e, id, _expected, Some(owner));
        }
        if let Some(Ty::Fn(_)) = _expected
            && let Some(method) = p.segs.last()
            && !self.prog.blanket_traits.is_empty()
            && let Some(owner) = q.as_deref().and_then(|ty| self.parse_ty(ty).ok()).or_else(|| self.path_owner_ty(p))
            && (owner.is_int() || owner.is_float() || matches!(owner, Ty::Char | Ty::Bool))
        {
            let mut matches = self.prog.blanket_traits.iter().filter(|tr| {
                (p.segs.len() == 1 || q.is_none() || p.segs.first().is_some_and(|s| &s.name == *tr))
                    && self.prog.tdb.user.contains(tr.as_str())
            }).filter_map(|tr| self.prog.index.get(&format!("{tr}::{}", method.name)).copied()).filter(|&id| {
                let sig = &self.prog.sigs[id as usize];
                !sig.has_self && sig.has_body && sig.trait_of.as_deref().is_some_and(|tr| {
                    self.prog.blanket_bounds.get(tr).is_some_and(|bs| super::p2_call::blanket_impls_hold(self.prog, owner, bs, &mut vec![], &mut vec![]))
                })
            });
            if let (Some(id), None) = (matches.next(), matches.next()) {
                return self.fn_value_with_owner(e, id, _expected, Some(owner));
            }
        }
        // An inherent integer operation can also be used as a function item.
        if q.is_none() && let [owner, method] = p.segs.as_slice()
            && method.name == "saturating_add" && owner.args.is_empty() && method.args.is_empty()
            && Ty::prim(&owner.name).is_some_and(Ty::is_int)
            && let Some(&id) = self.prog.index.get("__exr_int_saturating_add")
        {
            let integer = crate::parse::Ty::Path(None, Path { segs: vec![owner.clone()], ..p.clone() });
            if self.parse_ty(&integer).is_ok_and(Ty::is_int) {
                let mut shim = path_of("__exr_int_saturating_add");
                shim.segs[0].args.push(GArg::Ty(integer));
                let shim = self.keep_expr(Expr::Path(None, shim));
                return self.fn_value(shim, id, _expected);
            }
        }
        if q.is_none() && let [owner, method] = p.segs.as_slice()
            && owner.name == "Box" && method.name == "from" && method.args.is_empty()
            && !self.prog.struct_index.contains_key("Box") && !self.prog.aliases.contains_key("Box")
            && let Some(Ty::Fn(signature)) = _expected && let [source] = signature.params.as_slice()
        {
            let destination = match owner.args.as_slice() {
                [GArg::Ty(ty)] => Ty::Box(intern(self.parse_ty(ty)?)),
                _ => signature.ret,
            };
            let wrapper = match destination {
                Ty::Box(_) if *source == destination => Some("__core_identity"),
                Ty::Box(inner) if *source == *inner => Some("__exr_box_new"),
                Ty::Box(Ty::Dyn(trait_name)) if trait_name.as_str() == "Error" => Some("__exr_box_from_error"),
                _ => None,
            };
            if let Some(wrapper) = wrapper && let Some(&id) = self.prog.index.get(wrapper) {
                let expression = self.keep_expr(path_expr(wrapper));
                return self.fn_value(expression, id, _expected);
            }
        }
        // A derived Clone has no declared method item, but its glue has the
        // same signature and can be passed as a function value.
        if q.is_none() && let [owner, member] = p.segs.as_slice()
            && member.name == "clone" && member.args.is_empty()
            && !self.prog.user_traits.contains("Clone")
            && self.prog.fn_by_p(&PPath::of(p), self.self_sid).is_none()
            && let Some(&id) = self.prog.index.get("__exr_clone")
        {
            let owner_path = Path { segs: vec![owner.clone()], ..p.clone() };
            let inferred = if owner.args.is_empty() {
                let receiver = match _expected.or_else(|| self.lets.get(&(e as *const Expr as usize)).copied()) {
                    Some(Ty::Fn(signature)) => signature.params.first().copied(),
                    _ => self.fn_value_bound.as_ref().and_then(|(args, _)| args.first().copied()),
                };
                match receiver {
                    Some(Ty::Ref(false, value @ Ty::Struct(sid)))
                        if !self.prog.has_param(*value)
                            && self.prog.struct_by_p(&PPath::of(&owner_path), self.self_sid)
                                .is_some_and(|owner| self.prog.base_of(owner) == self.prog.base_of(*sid)) => Some(*value),
                    _ => None,
                }
            } else { None };
            if let Some(ty @ Ty::Struct(sid)) = inferred.or_else(|| self.path_self_ty(p))
                && self.prog.derived.get(&self.prog.base_of(sid)).is_some_and(|traits| traits.iter().any(|name| name == "Clone"))
                && self.prog.implements(ty, "Clone")
            {
                let mut glue = path_of("__exr_clone");
                glue.pos = p.pos;
                let expected = if inferred.is_some() {
                    Some(Ty::Fn(crate::types::intern_fn(crate::types::FnTy {
                        variadic: false, static_adt_output: false,
                        foreign_abi: false, is_unsafe: false, params: vec![Ty::Ref(false, intern(ty))], ret: ty,
                    })))
                } else {
                    let owner = crate::parse::Ty::Path(None, owner_path);
                    glue.segs[0].args.push(GArg::Ty(owner));
                    _expected
                };
                let glue = self.keep_expr(Expr::Path(None, glue));
                return self.fn_value(glue, id, expected);
            }
        }
        // (and by its qualified path, `v.iter().map(<X as Clone>::clone)`: the same glue for X, and for a primitive,
        // `<u8 as Clone>::clone`, whose clone is a copy)
        if let Some(qt) = q.as_deref() && let [.., tr, member] = p.segs.as_slice()
            && tr.name == "Clone" && member.name == "clone" && tr.args.is_empty() && member.args.is_empty()
            && !self.prog.user_traits.contains("Clone")
            && self.trait_prefix_known(p)
            && let Ok(ty) = self.parse_ty(qt)
            && match ty {
                Ty::Struct(sid) => self.prog.derived.get(&self.prog.base_of(sid)).is_some_and(|traits| traits.iter().any(|name| name == "Clone")),
                t => t.is_int() || t.is_float() || matches!(t, Ty::Bool | Ty::Char),
            }
            && self.prog.implements(ty, "Clone")
            && let Some(&id) = self.prog.index.get("__exr_clone")
        {
            let glue = Path {
                call_origin: None, global: false, pos: p.pos,
                segs: vec![crate::parse::Seg { name: "__exr_clone".to_string(), args: vec![GArg::Ty(qt.clone())], fn_args: None, text: "__exr_clone".to_string() }],
            };
            let glue = self.keep_expr(Expr::Path(None, glue));
            return self.fn_value(glue, id, _expected);
        }
        // (`std::u32::MAX` / `core::f64::MANTISSA_DIGITS`: the deprecated modules of the primitive types, the type's
        // own constant)
        if q.is_none() && p.segs.len() == 3 && matches!(p.segs[0].name.as_str(), "std" | "core") && Ty::prim(&p.segs[1].name).is_some() {
            return self.prim_module_path(p, _expected);
        }
        // (`f32::consts::PI`: `consts` read as an associated type of the primitive, E0223, where no `use std::f32;`
        // brings the module in)
        if q.is_none() && !p.global && self.user_code && p.segs.len() == 3 && p.segs[1].name == "consts"
            && matches!(p.segs[0].name.as_str(), "f32" | "f64") && self.prog.float_mod_uses & (if p.segs[0].name == "f32" { 1 } else { 2 }) == 0
        {
            let (f, c) = (&p.segs[0].name, &p.segs[2].name);
            return Err(self.at(p.pos, format!("ambiguous associated type `consts`: you are looking for the module in `std`, not the primitive type: `std::{f}::consts::{c}` (E0223)")));
        }
        let segs: Vec<String> = p.segs.iter().map(|s| s.name.clone()).collect();
        // `char::UNICODE_VERSION` describes the same tables as the prelude's character operations.
        if q.is_none() && segs.len() >= 2 && segs[segs.len() - 1] == "UNICODE_VERSION" && segs[segs.len() - 2] == "char" {
            let (major, minor, patch) = crate::prelude::UNICODE_VERSION;
            let tuple = format!("({major}u8, {minor}u8, {patch}u8)");
            let ne: &Expr = self.keep_expr(crate::parse::parse_expr(&tuple).map_err(|e| self.at(p.pos, e))?);
            return self.expr(ne, _expected);
        }
        // (`ptr::null` / `ptr::null_mut` as a value, `tag.as_mut().map_or_else(ptr::null, |tag| tag.as_ptr())` (serde_yaml's
        // emitter): the compiler's own fn has no item to name, so the prelude's `__exr_ptr_null`, with the type argument
        // as written. Not a fn of the program's of that path)
        if q.is_none() && !p.global && matches!(segs.last().map(String::as_str), Some("null" | "null_mut"))
            && match segs.as_slice() {
                [m, _] => m == "ptr",
                [r, m, _] => matches!(r.as_str(), "std" | "core") && m == "ptr",
                _ => false,
            }
            && p.segs[..p.segs.len() - 1].iter().all(|s| s.args.is_empty())
            && self.prog.fn_by_p(&PPath::of(p), self.self_sid).is_none()
        {
            let last = p.segs.last().unwrap();
            let helper = if last.name == "null" { "__exr_ptr_null" } else { "__exr_ptr_null_mut" };
            if self.prog.index.contains_key(helper) {
                let mut seg = last.clone();
                seg.name = helper.to_string();
                seg.text = seg.text.replacen(last.name.as_str(), helper, 1);
                let np = Path { call_origin: None, global: false, segs: vec![seg], pos: p.pos };
                let ne: &Expr = self.keep_expr(Expr::Path(None, np));
                return self.expr(ne, _expected);
            }
        }
        // (`Self::MANTISSA_DIGITS` where Self is a primitive (zmij's `impl Float for f64`): the primitive's, by its name)
        if q.is_none() && segs.len() == 2 && segs[0] == "Self" {
            if let Some(t) = self.path_self_ty(p).filter(|t| (t.is_int() || t.is_float() || *t == Ty::Char)
                && (self.prog.prim_assoc_const(*t, &segs[1]).is_some() || Self::float_inherent_const(*t, &segs[1]).is_some())) {
                let mut np = p.clone();
                np.segs[0].name = self.prog.tn(t);
                let ne: &Expr = self.keep_expr(Expr::Path(None, np));
                return self.expr(ne, _expected);
            }
        }
        // A bare type qualification names the same inherent constant as the primitive path.
        if let (Some(owner), [member]) = (q.as_deref(), p.segs.as_slice())
            && let Some(t) = written_float(owner)
        {
            if let Some(x) = Self::float_inherent_const(t, &member.name) {
                let v = if t == Ty::F32 { self.b.ins().f32const(x as f32) } else { self.b.ins().f64const(x) };
                return Ok((Some(v), t));
            }
            if let Some(value) = self.float_int_const(t, &member.name) {
                return Ok(value);
            }
        }
        // `f64::MAX` / `f64::consts::PI` / `std::f64::consts::E` and so on
        let fl = segs.iter().position(|s| s == "f64" || s == "f32");
        if let Some(i) = fl {
            let t = if segs[i] == "f32" { Ty::F32 } else { Ty::F64 };
            let name = segs.last().unwrap().as_str();
            let x = Self::float_inherent_const(t, name).or_else(|| Self::float_consts_const(name));
            // (a constant of std::f64::consts, written without the `consts`: `std::f64::PI` names a value of the module
            // std::f64, which has none of that name (E0425), and `f64::PI` an associated constant of the type (E0599))
            if x.is_some() && self.user_code && q.is_none() && !p.global && i == 0 && segs.len() == 2
                && Self::float_inherent_const(t, name).is_none() && p.segs[0].args.is_empty()
            {
                // (at the constant's name, as rustc)
                let at = crate::parse::Pos { line: p.pos.line, col: p.pos.col + segs[0].len() as u32 + 2 };
                return Err(self.at(at, format!("no associated function or constant named `{name}` found for type `{}` in the current scope (E0599)", segs[0])));
            }
            // (the integer constants of a float type: `f64::MANTISSA_DIGITS` is a u32, `f64::MAX_EXP` an i32)
            if x.is_none() {
                if let Some(r) = self.float_int_const(t, name) {
                    return Ok(r);
                }
            }
            if let Some(x) = x {
                let v = if t == Ty::F32 { self.b.ins().f32const(x as f32) } else { self.b.ins().f64const(x) };
                return Ok((Some(v), t));
            }
        }
        if segs.len() == 2 {
            // (through an alias of a primitive too: `type Mask = u16;` and `Mask::BITS`)
            // (a type alias is not hidden by a value binding of the name: another namespace)
            // (an alias of a primitive, or one of core::ffi's C types: `c_int::MAX` in libc 0.2's types.rs)
            let alias = || {
                let prim = self.prog.prim_of_name(&segs[0]);
                // (the integer ones: `c_float::MAX` / `c_double::MAX` are not integer bounds)
                Ty::from_suffix(&prim).or_else(|| crate::ast_types::ffi_alias(&prim).filter(|t| t.is_int() && !self.prog.struct_index.contains_key(prim.as_str())))
            };
            if let Some(t) = Ty::from_suffix(&segs[0]).or(if segs[0] == "char" { Some(Ty::Char) } else { None }).or_else(alias) {
                if let Some(v) = self.prog.prim_assoc_const(t, &segs[1]) {
                    let t = if segs[1] == "BITS" { Ty::U32 } else { t };
                    let c = self.int_const(t, v);
                    return Ok((Some(c), t));
                }
            }
        }
        // These built-in C aliases can also be named through their standard-library modules.
        let ffi_alias = match segs.as_slice() {
            [root, ffi, alias, _] if matches!(root.as_str(), "std" | "core") && ffi == "ffi" => Some(alias),
            [root, os, raw, alias, _] if root == "std" && os == "os" && raw == "raw" => Some(alias),
            _ => None,
        };
        if let Some(t) = ffi_alias.and_then(|alias| crate::ast_types::ffi_alias(alias)).filter(|t| t.is_int())
            && q.is_none()
            && p.segs.iter().all(|segment| segment.args.is_empty())
            && let Some(item) = segs.last()
            && let Some(value) = self.prog.prim_assoc_const(t, item)
        {
            let ty = if item == "BITS" { Ty::U32 } else { t };
            return Ok((Some(self.int_const(ty, value)), ty));
        }
        // `m::S` / `crate::m::S` (a module's static): the static itself, by its index (a local of the same name must not answer)
        if self.static_of(e).is_some() {
            let p = self.place(e)?;
            return Ok(self.read(p));
        }
        // (a unit struct through a module path, including `crate::facade::fmt::Error` through a re-export)
        // (with its type arguments on the last segment, `_serde::__private::PhantomData::<Point>` of serde's derives)
        if q.is_none() && segs.len() >= 2 && p.segs[..p.segs.len() - 1].iter().all(|s| s.args.is_empty()) {
            let names: Vec<&str> = segs.iter().map(|s| s.as_str()).collect();
            let last = &crate::types::std_unit_name(&names).to_string();
            let unit = self.prog.struct_index.get(last.as_str()).is_some_and(|&sid| {
                let sd = &self.prog.structs[sid as usize];
                !sd.is_enum && sd.fields.is_empty()
            });
            // (only when the modules exist: `::m::crate::S` or a misspelled module is an error)
            let std_path = matches!(segs[0].as_str(), "std" | "core" | "alloc") && !segs.iter().skip(1).any(|s| s == "crate");
            let real = std_path || self.strip_mods_path(p).is_some_and(|q| q.segs.len() == 1);
            if unit && real && self.lookup(last).is_none() {
                let mut one = path_expr(last);
                if let (Expr::Path(_, np), Some(written)) = (&mut one, p.segs.last()) {
                    np.segs[0].args = written.args.clone();
                    np.pos = p.pos;
                }
                let ne: &Expr = self.keep_expr(one);
                // (the instance inference chose for the written path, for a generic one (`PhantomData<T>`))
                if let Some(t) = self.lets.get(&(e as *const Expr as usize)).copied() {
                    self.lets.insert(ne as *const Expr as usize, t);
                }
                return self.expr(ne, _expected);
            }
        }
        // (`Info::default` as a value, of a type whose Default is a derive's or std's, which has no fn of the name
        // (`repeat_with(Info::default)`, `unwrap_or_else(Vec::default)`): the prelude's `__exr_default::<Info>`, whose
        // body the code generator makes for the type, as a call `Info::default()` is)
        if q.is_none() && segs.len() >= 2 && segs.last().is_some_and(|s| s == "default")
            && p.segs.last().unwrap().args.is_empty() && self.lookup(&segs[0]).is_none()
            && (segs.len() == 2 || self.strip_mods_path(p).is_some_and(|q| q.segs.len() == 2))
        {
            let syn = crate::parse::Ty::Path(None, crate::parse::Path { call_origin: None, global: p.global, segs: p.segs[..p.segs.len() - 1].to_vec(), pos: p.pos });
            if let (Some(_), Some(&id)) = (self.parse_ty(&syn).ok().filter(|&t| self.prog.implements(t, "Default")), self.prog.index.get("__exr_default")) {
                let mut np = crate::acg::path_of("__exr_default");
                np.segs[0].args = vec![crate::parse::GArg::Ty(syn)];
                let ne: &Expr = self.keep_expr(Expr::Path(None, np));
                return self.fn_value(ne, id, _expected);
            }
            // (`Vec::default` alone: of the arguments that the inference, or the fn type expected here, gives)
            let told = |t: Option<Ty>| t.and_then(|t| match t {
                Ty::Fn(f) if f.params.is_empty() && !self.prog.has_param(f.ret) && !has_hole(self.prog, f.ret) => Some((f, f.ret)),
                _ => None,
            });
            if let Some((f, ret)) = told(self.lets.get(&(e as *const Expr as usize)).copied()).or_else(|| told(_expected))
                && let Ty::Struct(sid) = ret
                && self.prog.structs[self.prog.base_of(sid) as usize].name == segs[segs.len() - 2]
                && self.prog.implements(ret, "Default")
                && let Some(&id) = self.prog.index.get("__exr_default")
            {
                let ne: &Expr = self.keep_expr(path_expr("__exr_default"));
                return self.fn_value(ne, id, Some(Ty::Fn(f)));
            }
        }
        // `crate::...::NAME` (const / static) by its last segment
        if segs.len() >= 2 && matches!(segs[0].as_str(), "crate" | "self") {
            let e: &Expr = self.keep_expr(path_expr(&p.segs.last().unwrap().name));
            return self.expr(e, _expected);
        }
        // (`super::LOG2_10`, one of std's float consts that the module above imports: bigdecimal's arithmetic/decimal.rs
        // reads the crate root's `use stdlib::f64::consts::LOG2_10` through arithmetic/mod.rs's `use crate::*`. By its
        // name, where the path's modules strip off, as `crate::LOG2_10` is, and a `use` of the program names it: not
        // the E0425 of one that no module imports)
        if q.is_none() && segs.len() >= 2 && segs[0] == "super" && self.prog.use_names.contains(segs[segs.len() - 1].as_str())
            && let Some(one) = self.strip_mods_path(p).filter(|q| q.segs.len() == 1)
        {
            let one: &Expr = self.keep_expr(Expr::Path(None, Path { pos: p.pos, ..one }));
            if self.float_const_name(one).is_some() {
                return self.expr(one, _expected);
            }
        }
        // (`V::Half::BYTES` / `Self::Guard::new` (aho-corasick, parking_lot, #265): the instance's associated type's item,
        // `V16::BYTES`)
        if q.is_none() {
            if let Some(np) = self.assoc_type_path(p) {
                let e: &Expr = self.keep_expr(Expr::Path(None, np));
                return self.expr(e, _expected);
            }
        }
        // (`core::primitive::i32::MAX`, as a module's `pub use core::primitive::{i32 as c_int}` is read through
        // (unsafe-libyaml's `libc::c_int::MAX`): the primitive's, `i32::MAX`)
        if q.is_none() && segs.len() >= 4 && matches!(segs[0].as_str(), "std" | "core") && segs[1] == "primitive"
            && Ty::prim(&segs[2]).is_some() && p.segs[..2].iter().all(|s| s.args.is_empty())
        {
            let np = Path { call_origin: None, global: false, segs: p.segs[2..].to_vec(), pos: p.pos };
            let e: &Expr = self.keep_expr(Expr::Path(None, np));
            return self.expr(e, _expected);
        }
        // `std::time::UNIX_EPOCH` / `std::time::SystemTime::UNIX_EPOCH` / `core::time::Duration::MAX`: the prelude's item
        // by the path past std's modules (the lowercase segments), a type's constant with its type (#265); after the
        // unit structs' reading above, which maps std's own names (`std::fmt::Error`, the prelude's __FmtError)
        if q.is_none() && segs.len() >= 2 && matches!(segs[0].as_str(), "std" | "core" | "alloc") {
            let k = (1..segs.len()).find(|&k| segs[k].starts_with(|c: char| c.is_ascii_uppercase())).unwrap_or(segs.len() - 1);
            let np = Path { call_origin: None, global: false, segs: p.segs[k..].to_vec(), pos: p.pos };
            // (a constant by its own name, `std::time::UNIX_EPOCH`: the prelude's, never a local of that name, which
            // the shorter path alone would read)
            if let [one] = &np.segs[..] {
                if let Some(&ci) = self.prog.const_index.get(one.name.as_str()) {
                    let e: &Expr = self.keep_expr(Expr::Path(None, np));
                    return self.const_value(e, ci, _expected);
                }
                // (nor a local of the name, `let yield_now = ..; std::thread::yield_now`: what the path names is not
                // one, and is reported as written)
                if self.lookup(one.name.as_str()).is_some() {
                    return unsupported_path(q.as_deref(), p);
                }
            }
            let e: &Expr = self.keep_expr(Expr::Path(None, np));
            // (a path the shorter one does not answer either is reported as written)
            return match self.expr(e, _expected) {
                Err(er) if er.ends_with("(unsupported path)") => unsupported_path(q.as_deref(), p),
                r => r,
            };
        }
        // (`<S as Tr>::m` as a value: the impl's method, as for a call; asked only here, past every other reading)
        if let Some(q) = q {
            if let Some((id, owner)) = self.projected_fn_value(q, p) {
                return self.fn_value_with_owner(e, id, _expected, Some(owner));
            }
            if let Some((id, sg)) = self.callee(e) {
                // A concrete overload found by Self may implement the same trait
                // for another input. A function item also retains the written args.
                if let [tr, member] = p.segs.as_slice() && !tr.args.is_empty()
                    && let Some(concrete) = self.prog.impl_fn_targs.get(&id)
                    && let Some(args) = tr.args.iter().map(|arg| match arg {
                        GArg::Ty(t) => self.parse_ty(t).ok(),
                        _ => None,
                    }).collect::<Option<Vec<_>>>()
                    && *concrete != args
                    && let Ok(owner) = self.parse_ty(q)
                {
                    let mut matching = self.prog.generic_impl_fn_targs.iter().filter_map(|(&candidate, patterns)| {
                        let sig = &self.prog.sigs[candidate as usize];
                        let name = self.prog.names[candidate as usize].split('#').next()?.rsplit("::").next()?;
                        (name == member.name && sig.impl_trait.as_deref()?.split('<').next()?.trim() == tr.name
                            && self.prog.generic_impl_targs_match(candidate, owner, patterns, &args)
                            && self.prog.impl_bounds_hold(candidate, owner)).then_some(candidate)
                    });
                    if let (Some(selected), None) = (matching.next(), matching.next()) {
                        return self.fn_value(e, selected, _expected);
                    }
                }
                if sg.has_body || sg.is_extern {
                    return self.fn_value(e, id, _expected);
                }
            }
            if let Some(result) = self.qualified_ord_value(q, p, _expected) {
                return result;
            }
            // (`<String as Default>::default` as a value, of a type whose Default is std's or a derive's, which has
            // no fn of the name (prost's `get_or_insert_with(::core::default::Default::default)`): the prelude's
            // `__exr_default::<String>`, as for `String::default`)
            // The same applies to a qualified formatter function item of
            // a derived or built-in type. Materialize the shim at the
            // concrete owner, including inside a generic associated const.
            let owner: &crate::parse::Ty = q;
            if let [.., tr, member] = p.segs.as_slice()
                && member.args.is_empty() && tr.args.is_empty()
                && let Some(shim) = match (tr.name.as_str(), member.name.as_str()) {
                    ("Default", "default") => Some("__exr_default"),
                    ("Debug", "fmt") => Some("__exr_debug_fmt"),
                    ("Display", "fmt") => Some("__exr_display_fmt"),
                    _ => None,
                }
                && !self.prog.user_traits.contains(&tr.name)
                && let Ok(t) = self.parse_ty(owner)
                && !self.prog.has_param(t) && self.prog.implements(t, &tr.name)
                && let Some(&id) = self.prog.index.get(shim)
            {
                let mut np = crate::acg::path_of(shim);
                np.segs[0].args = vec![crate::parse::GArg::Ty(owner.clone())];
                let ne: &Expr = self.keep_expr(Expr::Path(None, np));
                return self.fn_value(ne, id, _expected);
            }
        }
        // (`Tr::m` as a value of an expected `fn(&S, ..) -> R`: the impl's method of the first parameter's type, as
        // `<S as Tr>::m`)
        if q.is_none() && segs.len() == 2 && p.segs.iter().all(|s| s.args.is_empty()) && self.prog.traits.contains_key(&segs[0]) {
            // (a fn of the trait without self, `Word::broadcast` of `fn broadcast(k: u16) -> Self`: Self is where its
            // result goes, as rustc infers it, not the first parameter's type (aes's `rk.map(Word::broadcast)` into a
            // `[u64; 88]`, #2142)
            if let Some(st) = self.static_trait_fn_self(e, &segs[0], &segs[1], _expected)
                && let Ok(ne) = crate::parse::parse_expr(&format!("<{} as {}>::{}", self.prog.tn(st), segs[0], segs[1]))
            {
                let ne: &Expr = self.keep_expr(ne);
                return self.expr(ne, _expected);
            }
            if let Some(Ty::Fn(f)) = _expected {
                // (past its reference, but not for `Ord::max` / `Ord::min`, which take self by value: the `&i32` of
                // `fn(&'a i32, &'a i32) -> &'a i32` is theirs, for the comparison traits' arm below)
                let by_value = matches!(segs[1].as_str(), "max" | "min") && std_cmp_trait(&segs[1]) == Some(segs[0].as_str());
                let st = match f.params.first() {
                    Some(Ty::Ref(_, i)) if !by_value => Some(**i),
                    Some(&t) => Some(t),
                    None => None,
                };
                // (only when `S::m` is Tr's impl: an inherent `m` of S would answer the qualified path. Or std's
                // impl or a derive's of a comparison trait, which has no fn: `let f: fn(&X, &X) -> Ordering = Ord::cmp`)
                let tr_impl = |t: Ty| self.trait_candidate(&format!("{}::{}", self.ty_key(t), segs[1]), &segs[0]).is_some()
                    || std_cmp_trait(&segs[1]) == Some(segs[0].as_str()) && !self.prog.user_traits.contains(&segs[0])
                        && self.prog.implements(t, &segs[0]);
                if let Some(st) = st.filter(|&t| !self.prog.has_param(t) && (t.is_int() || t.is_float() || matches!(t, Ty::Bool | Ty::Char | Ty::Str) || matches!(t, Ty::Struct(sid) if self.prog.structs[sid as usize].base.is_none())) && tr_impl(t)) {
                    if let Ok(ne) = crate::parse::parse_expr(&format!("<{} as {}>::{}", self.prog.tn(st), segs[0], segs[1])) {
                        let ne: &Expr = self.keep_expr(ne);
                        return self.expr(ne, _expected);
                    }
                }
            }
        }
        // (`X::cmp`, `i32::eq` and `X::max` as values, of a comparison trait of std's whose impl for X is std's or a
        // derive's, which has no fn of the name: the glue of `<X as Ord>::cmp`)
        if q.is_none() && let [owner, member] = p.segs.as_slice() && member.args.is_empty()
            && let Some(tr) = std_cmp_trait(&member.name)
            && !self.prog.user_traits.contains(tr)
        {
            let syn = crate::parse::Ty::Path(None, Path { call_origin: None, global: false, segs: vec![owner.clone()], pos: p.pos });
            if let Ok(t) = self.parse_ty(&syn) && !self.prog.has_param(t) && self.prog.implements(t, tr) {
                let trait_seg = crate::parse::Seg { name: tr.to_string(), args: vec![], fn_args: None, text: tr.to_string() };
                let qualified = Path { call_origin: None, global: false, segs: vec![trait_seg, member.clone()], pos: p.pos };
                if let Some(r) = self.qualified_ord_value(&syn, &qualified, _expected) {
                    return r;
                }
            }
            // (`Ord::cmp` itself, where a fn of known types is expected, `let f: fn(&X, &X) -> Ordering = Ord::cmp`:
            // the self type is the first parameter's, past its reference. Not past it for `max` and `min`, which take
            // self by value: `fn(&'a i32, &'a i32) -> &'a i32` is `<&i32 as Ord>::max`'s)
            if owner.name == tr && owner.args.is_empty() && !self.prog.struct_index.contains_key(tr)
                && let Some(Ty::Fn(f)) = _expected
                && let Some(&first) = f.params.first()
            {
                let st = match first { Ty::Ref(_, inner) if !matches!(member.name.as_str(), "max" | "min") => *inner, t => t };
                if !self.prog.has_param(st) && self.prog.implements(st, tr)
                    && let Ok(Expr::Path(Some(qt), qualified)) = crate::parse::parse_expr(&format!("<{} as {tr}>::{}", self.prog.tn(st), member.name))
                    && let Some(r) = self.qualified_ord_value(&qt, &qualified, _expected)
                {
                    return r;
                }
            }
        }
        // (`V::Mask::first_offset` as a value, V a type parameter: the method of the associated type's trait impl, as
        // `<V::Mask as MoveMask>::first_offset`)
        if q.is_none() && segs.len() == 3 && p.segs.iter().all(|s| s.args.is_empty()) {
            let syn = crate::parse::Ty::Path(None, crate::parse::Path { call_origin: None, global: false, segs: p.segs[..2].to_vec(), pos: p.pos });
            if let Some(t) = self.parse_ty(&syn).ok().filter(|&t| !self.prog.has_param(t)) {
                let key = format!("{}::{}", self.ty_key(t), segs[2]);
                let mut trs: Vec<&String> = self.prog.traits.keys().filter(|tr| self.trait_candidate(&key, tr).is_some()).collect();
                trs.sort();
                if let [tr] = trs[..] {
                    if let Ok(ne) = crate::parse::parse_expr(&format!("<{} as {}>::{}", self.prog.tn(t), tr, segs[2])) {
                        let ne: &Expr = self.keep_expr(ne);
                        return self.expr(ne, _expected);
                    }
                }
            }
        }
        if q.is_none() && let [prim, name] = segs.as_slice() && let Some(msg) = self.no_prim_assoc_const(prim, name, p) {
            return err(SP, msg);
        }
        // (`<&u8 as Tr>::f` of a trait of the program's that declares f, where no impl of Tr is for the type: rustc's
        // E0277 at the type)
        if let (Some(q), [.., tr, m]) = (q.as_deref(), &p.segs[..]) && let Some(msg) = self.unmet_qself_trait(q, &tr.name, &m.name) {
            return err(SP, msg);
        }
        // A conversion trait's associated function can be used as a
        // callback. Its expected return type identifies Self, and the
        // callback inputs distinguish impls for different source types.
        if q.is_none() && let [tr, member] = p.segs.as_slice()
            && tr.args.is_empty() && member.args.is_empty()
            && let Some(Ty::Fn(signature)) = _expected
            && let Ty::Struct(owner) = signature.ret
            && self.prog.traits.get(&tr.name).is_some_and(|items| items.iter().any(|&id| {
                let sig = &self.prog.sigs[id as usize];
                !sig.has_self && sig.ret == Ty::Param(0)
                    && self.prog.names[id as usize].rsplit("::").next() == Some(member.name.as_str())
            }))
        {
            let key = format!("{}::{}", self.prog.structs[self.prog.base_of(owner) as usize].name, member.name);
            if let Some(id) = self.trait_candidate_where(&key, &tr.name, |id| {
                let sig = &self.prog.sigs[id as usize];
                sig.generics.is_empty() && sig.ret == signature.ret && sig.params == signature.params
            }) {
                return self.fn_value(e, id, _expected);
            }
        }
        // A misspelt associated item on a known generic container does
        // not depend on how its type arguments are instantiated. Only
        // diagnose close matches here, since the prelude is incomplete.
        if self.user_code && q.is_none() && let [owner, item] = p.segs.as_slice()
            && !owner.args.is_empty()
            && let Some(&sid) = self.prog.struct_index.get(&owner.name)
            && self.std_struct_name(sid) == owner.name
            && !self.prog.traits.values().flatten().any(|&id| self.prog.names[id as usize].rsplit("::").next() == Some(item.name.as_str()))
            && let Some(candidate) = ["new", "with_capacity", "from_iter", "default"].into_iter().find(|name| {
                name.len() == item.name.len() && name.bytes().zip(item.name.bytes()).filter(|(a, b)| a != b).count() == 1
                    && (self.prog.index.contains_key(&format!("{}::{name}", owner.name))
                        || (*name == "new" && matches!(owner.name.as_str(), "Vec" | "VecDeque" | "HashMap" | "HashSet" | "BTreeMap" | "BTreeSet" | "String")))
            })
        {
            return err(p.pos, format!("no associated function or constant named `{}` found for struct `{}`, did you mean `{candidate}`? {}", item.name, owner.name, super::RIGID_METHOD_BOUND));
        }
        unsupported_path(q.as_deref(), p)
    }

    /// The E0277 of a qualified path `<X as Tr>::m` whose X is a concrete type that does not implement Tr, a trait of
    /// the program's (not one with blanket impls, whose bounds are not decided here) that declares m
    #[cold]
    #[inline(never)]
    fn unmet_qself_trait(&self, q: &crate::parse::Ty, tr: &str, m: &str) -> Option<String> {
        if !self.prog.user_traits.contains(tr) || self.prog.blanket_traits.contains(tr) || self.prog.has_user_blanket_impl(tr) {
            return None;
        }
        let declares = self.prog.traits.get(tr)?.iter().any(|&d| self.prog.names[d as usize].rsplit("::").next().and_then(|n| n.split('#').next()) == Some(m));
        let t = self.parse_ty(q).ok()?;
        let plain = |t: Ty| t.is_int() || t.is_float() || matches!(t, Ty::Bool | Ty::Char | Ty::Str) || matches!(t, Ty::Struct(sid) if self.prog.structs[sid as usize].placeholder.is_none());
        let concrete = match t {
            Ty::Ref(_, i) => plain(*i),
            t => plain(t),
        };
        (declares && concrete && !self.prog.has_param(t) && !self.prog.implements(t, tr))
            .then(|| format!("the trait bound `{}: {tr}` is not satisfied (E0277)", self.prog.tn(t)))
    }

    /// `i32::ID` / `<i32>::ID` (E0599): a constant std's primitive does not have (Program::prim_lacks_const)
    #[cold]
    fn no_prim_assoc_const(&self, prim: &str, name: &str, p: &Path) -> Option<String> {
        (!p.segs.iter().any(|s| !s.args.is_empty()) && self.prog.prim_lacks_const(prim, name))
            .then(|| format!("no associated function or constant named `{name}` found for type `{prim}` in the current scope (E0599)"))
    }

    /// The integer type the first two segments of a three-segment path name as an associated type (`Self::Value`
    /// of `Self::Value::try_from`, `T::A`), in this instance
    #[cold]
    pub(crate) fn assoc_prefix_int(&mut self, p: &crate::parse::Path) -> Option<Ty> {
        if p.global || p.segs[..2].iter().any(|s| !s.args.is_empty() || s.fn_args.is_some()) || !(p.segs[0].name == "Self" || self.env.params.iter().any(|(n, _)| *n == p.segs[0].name)) {
            return None;
        }
        let syn = crate::parse::Ty::Path(None, crate::parse::Path { call_origin: None, global: false, segs: p.segs[..2].to_vec(), pos: p.pos });
        self.parse_ty(&syn).ok().filter(|t| t.is_int())
    }

    /// If `m::S` / `crate::m::S` is a static in a module, the path without the modules
    pub(crate) fn static_path(&self, e: &Expr) -> Option<Expr> {
        let Expr::Path(qself, p) = e else { return None };
        if qself.is_some() || p.segs.len() < 2 {
            return None;
        }
        let q = self.strip_mods_path(p)?;
        let id = ident_of(&q)?.to_string();
        let ci = *self.prog.const_index.get(&id)?;
        self.prog.consts[ci as usize].stat?;
        Some(Expr::Path(None, q))
    }

    /// static_path's static, by its index in consts
    pub(crate) fn static_of(&self, e: &Expr) -> Option<u32> {
        let Expr::Path(None, q) = self.static_path(e)? else { return None };
        self.prog.const_index.get(ident_of(&q)?).copied()
    }

    /// Turns the result of `strip_mods_p` back into a path of our own syntax tree (the trailing segments as they are)
    fn strip_mods_path(&self, p: &Path) -> Option<Path> {
        let q = self.prog.strip_mods_p(&PPath::of(p))?;
        let k = p.segs.len() - q.segs.len();
        Some(Path { call_origin: None, global: false, segs: p.segs[k..].to_vec(), pos: Default::default() })
    }

    /// If a one-segment path is a const (not a local variable), its index
    /// The value of `N` (const generics). A local variable of the same name is the variable
    pub(crate) fn const_generic(&self, e: &Expr) -> Option<u128> {
        let Expr::Path(None, p) = e else { return None };
        let id = ident_of(p)?;
        if self.lookup(id).is_some() {
            return None;
        }
        crate::program::const_generic_value(&self.env, id)
    }

    /// the declared type of the const generic parameter `e` names, when it is not usize (`const B: bool`)
    pub(crate) fn const_generic_ty(&self, e: &Expr) -> Option<Ty> {
        let Expr::Path(None, p) = e else { return None };
        let id = ident_of(p)?;
        self.prog.const_generic_type(self.root, id)
    }

    pub(crate) fn projected_const_parts<'a>(&self, path: &'a Path) -> Option<(&'a crate::parse::Seg, &'a crate::parse::Seg, &'a crate::parse::Seg)> {
        let [owner, assoc, member] = path.segs.as_slice() else { return None };
        ((owner.name == "Self" || self.env.params.iter().any(|(name, _)| name == &owner.name))
            && member.args.is_empty() && member.fn_args.is_none()
            && self.prog.const_by_last.contains_key(&member.name)).then_some((owner, assoc, member))
    }

    /// The fn whose bounds the names in the body have. None in a constant's initializer, where they are its impl's
    pub(crate) fn bounds_root(&self) -> Option<u32> {
        (self.const_depth == 0).then_some(self.root)
    }

    /// The constant of a trait with parameters that the path e names (Program::trait_const)
    #[inline]
    pub(crate) fn trait_const_at(&self, e: &Expr) -> Option<crate::program::TraitConst> {
        let Expr::Path(q, p) = e else { return None };
        self.prog.trait_const_of_path(q.as_deref(), p, &self.env, self.bounds_root())
    }

    /// check_trait_const_path of a path that can name a constant of a type. Not in a constant's initializer, which is
    /// lowered in each fn that uses it: the fn's bounds are not its own
    pub(crate) fn check_const_path(&self, e: &Expr) -> R<()> {
        if self.user_code && self.const_depth == 0 && let Expr::Path(q, p) = e && p.segs.len() + usize::from(q.is_some()) > 1
            && self.prog.const_by_last.contains_key(&p.segs[p.segs.len() - 1].name)
        {
            return self.check_trait_const_path(q.as_deref(), p);
        }
        Ok(())
    }

    /// The path `q::p` of a constant that a trait declares: the type has it by an impl, or in a generic body by a bound
    /// of the fn (E0277 of `<S as Tr<u16>>::C`, E0599 of `T::C`), and by one impl only (E0283 of `S::C`)
    #[cold]
    #[inline(never)]
    fn check_trait_const_path(&self, q: Option<&crate::parse::Ty>, p: &Path) -> R<()> {
        use crate::traits::Ans;
        let prog = self.prog;
        let [.., member] = p.segs.as_slice() else { return Ok(()) };
        let open = |t: Ty| prog.has_param(t) || has_hole(prog, t);
        let ambiguous = |ty: Ty| {
            err(p.pos, format!("type annotations needed: `{}` has more than one constant `{}` of a trait (E0283)", prog.tn(ty), member.name))
        };
        let sig = &prog.sigs[self.root as usize];
        let of_self = |q: &crate::parse::Ty| matches!(q, crate::parse::Ty::Path(None, p) if ident_of(p) == Some("Self"));
        if let (Some(q), [tr, _]) = (q, p.segs.as_slice()) {
            if !prog.tdb.user.contains(&tr.name) || !prog.trait_const_types.contains_key(&format!("{}::{}", tr.name, member.name)) {
                return Ok(());
            }
            let Ok(ty) = self.parse_ty(q) else { return Ok(()) };
            let inferred = |a: &GArg| matches!(a, GArg::Ty(crate::parse::Ty::Infer));
            if !tr.args.is_empty() && tr.args.iter().all(inferred) && !open(ty) && !prog.holds_placeholder(ty, 0)
                && prog.trait_const_is_ambiguous(ty, &tr.name, &member.name) && !self.bounds_give_trait(ty, &tr.name, None)
            {
                return ambiguous(ty);
            }
            let Some(mut args) = prog.segment_args(tr, &self.env) else { return Ok(()) };
            if prog.fill_trait_type_defaults(&tr.name, ty, &mut args).is_err() || args.len() != prog.trait_parameters(&tr.name).len() {
                return Ok(());
            }
            if open(ty) || args.iter().any(|&a| open(a)) {
                return Ok(());
            }
            let generic = prog.holds_placeholder(ty, 0) || args.iter().any(|&a| prog.holds_placeholder(a, 0));
            // (a where clause on other than a parameter, `where S: Tr<X>`, can be what an impl needs)
            if generic && (sig.trait_of.is_some() || of_self(q) || prog.fn_preds.contains_key(&self.root) || self.bounds_give_trait(ty, &tr.name, Some(&args)))
                || self.trait_holds_exactly(ty, &tr.name, args.clone()) != Ans::No
            {
                return Ok(());
            }
            let mut written = crate::parse::path_text(&Path { call_origin: None, global: false, segs: vec![tr.clone()], pos: p.pos });
            for a in &tr.args {
                if let GArg::Const(value) = a && let Some(text) = crate::ast_types::const_expr_text(value) {
                    written = written.replacen("{const}", &text, 1);
                }
            }
            let code = if generic { super::RIGID_CONST_BOUND } else { "(E0277)" };
            return err(p.pos, format!("the trait bound `{}: {written}` is not satisfied {code}", crate::parse::ty_text(q)));
        }
        let owner = match (q, p.segs.as_slice()) {
            (Some(q), [_]) => q.clone(),
            (None, [owner, _]) if owner.fn_args.is_none() && self.lookup(&owner.name).is_none() => {
                crate::parse::Ty::Path(None, Path { segs: vec![owner.clone()], ..p.clone() })
            }
            _ => return Ok(()),
        };
        if of_self(&owner) {
            return Ok(());
        }
        let Ok(ty) = self.parse_ty(&owner) else { return Ok(()) };
        if open(ty) {
            return Ok(());
        }
        // (an alias of a projection: the bound of the associated type tells)
        if let (None, [owner, _]) = (q, p.segs.as_slice()) && self.alias_projection_bounds(owner).is_some() {
            return Ok(());
        }
        let declares = || prog.trait_const_types.keys().filter_map(|name| name.rsplit_once("::").filter(|(_, last)| *last == member.name)).map(|(tr, _)| tr);
        let parameter = matches!(&owner, crate::parse::Ty::Path(None, p)
            if ident_of(p).is_some_and(|name| sig.generics.iter().any(|(n, bounds)| n == name && !bounds.iter().any(|b| b == crate::types::CONST_GENERIC))));
        if parameter {
            let names: Vec<&str> = sig.generics.iter().map(|(name, _)| name.as_str()).collect();
            let (subject, bounds) = matches!(&owner, crate::parse::Ty::Path(None, p) if p.segs.len() == 1).then(|| {
                sig.generics.iter().find(|(name, _)| matches!(&owner, crate::parse::Ty::Path(None, p) if *name == p.segs[0].name))
            }).flatten().map_or((None, &[][..]), |(name, bounds)| (Some(name.as_str()), bounds.as_slice()));
            // (two bounds of one trait with other arguments, `T: Tr<u8> + Tr<bool>`)
            if declares().any(|tr| {
                let mut given = bounds.iter().filter_map(|bound| prog.bound_names_trait(bound, tr, &names, subject));
                given.next().is_some_and(|first| given.any(|other| other != first)) && !prog.trait_const_type_tells(tr, &member.name)
            }) {
                return ambiguous(ty);
            }
            let blanket = |tr: &str| prog.tdb.clauses.get(tr).into_iter().flatten()
                .any(|clause| clause.self_ty.is_none_or(|of| crate::traits::mtch(prog, of, ty, &mut vec![None; clause.n], false, 0)));
            if matches!(ty, Ty::Struct(sid) if prog.is_placeholder(sid)) && sig.trait_of.is_none() && declares().next().is_some()
                && !declares().any(|tr| !prog.tdb.user.contains(tr) || self.bounds_give_trait(ty, tr, None) || blanket(tr))
            {
                return err(p.pos, format!("no associated function or constant named `{}` found for type parameter `{}` in the current scope {}",
                    member.name, crate::parse::ty_text(&owner), super::RIGID_METHOD_BOUND));
            }
            return Ok(());
        }
        if prog.holds_placeholder(ty, 0) {
            return Ok(());
        }
        // (of a trait with parameters, whose arguments the path leaves out: one impl gives them)
        if prog.is_param_trait_const(&member.name) && declares().any(|tr| prog.trait_const_is_ambiguous(ty, tr, &member.name))
            && !declares().any(|tr| self.bounds_give_trait(ty, tr, None))
            && prog.trait_const_of_path(q, p, &self.env, self.bounds_root()).is_none()
        {
            return ambiguous(ty);
        }
        if let Some(constant) = prog.trait_const_of_path(q, p, &self.env, self.bounds_root())
            && self.trait_holds_exactly(ty, &constant.tr, prog.trait_const_args(&constant)) == Ans::No
        {
            return err(p.pos, format!("the associated function or constant `{}` exists for type `{}`, but its trait bounds were not satisfied (E0599)",
                member.name, prog.tn(ty)));
        }
        // (a type that no definition names has the constants of its traits only)
        if prog.is_unnamed_type(ty) {
            let has = |tr: &str| prog.tdb.clauses.get(tr).into_iter().flatten()
                .any(|clause| clause.self_ty.is_none_or(|of| crate::traits::mtch(prog, of, ty, &mut vec![None; clause.n], false, 0)));
            let mut given = declares().filter(|tr| has(tr) || self.bounds_give_trait(ty, tr, None));
            let first = given.next();
            if first.is_none() && declares().next().is_some() {
                return err(p.pos, format!("no associated function or constant named `{}` found for type `{}` in the current scope (E0599)", member.name, prog.tn(ty)));
            }
            let certain = |tr: &str| prog.trait_parameters(tr).is_empty() && !prog.struct_trait_hidden(tr) && self.trait_holds_exactly(ty, tr, vec![]) == Ans::Yes;
            if let (Some(first), Some(second)) = (first, given.next()) && certain(first) && certain(second) {
                return err(p.pos, "multiple applicable items in scope (E0034)");
            }
        }
        Ok(())
    }

    /// Whether ty implements tr<args>, each argument as it is written
    fn trait_holds_exactly(&self, ty: Ty, tr: &str, args: Vec<Ty>) -> crate::traits::Ans {
        crate::traits::EXPLICIT_ARGS.with(|flag| {
            let previous = flag.replace(true);
            let answer = self.prog.tdb.holds_with(self.prog, ty, tr, args);
            flag.set(previous);
            answer
        })
    }

    /// Whether a bound of the fn, of a type parameter or in a where clause, gives ty the trait tr, itself or by a
    /// supertrait, with the arguments given
    fn bounds_give_trait(&self, ty: Ty, tr: &str, args: Option<&[Ty]>) -> bool {
        let prog = self.prog;
        let sig = &prog.sigs[self.root as usize];
        let names: Vec<&str> = sig.generics.iter().map(|(name, _)| name.as_str()).collect();
        let Some(types) = names.iter().map(|name| self.env.params.iter().find(|(n, _)| n == name).map(|&(_, t)| t)).collect::<Option<Vec<_>>>() else {
            return true;
        };
        let gives = |bounds: &[String], subject: Option<&str>| bounds.iter().any(|bound| {
            match (prog.bound_names_trait(bound, tr, &names, subject), args) {
                (Some(given), Some(args)) if given.len() == args.len() => given.iter().zip(args).all(|(&g, &a)| prog.subst(g, &types) == a),
                (Some(_), _) => true,
                (None, _) => prog.bound_implies(bound, &[tr], false, 0),
            }
        });
        sig.generics.iter().zip(&types).any(|((name, bounds), &t)| t == ty && gives(bounds, Some(name)))
            || prog.fn_preds.get(&self.root).into_iter().flatten().any(|(subject, qualifier, bounds)| {
                gives(bounds, None) && prog.pred_subject(subject, qualifier, sig, &names, &types).is_none_or(|subject| subject == ty)
            })
    }

    pub(crate) fn const_of(&self, e: &Expr) -> Option<u32> {
        let Expr::Path(qself, p) = e else { return None };
        if let Some(constant) = self.trait_const_at(e) {
            return Some(constant.index);
        }
        // (fast check: a multi-segment path whose last name has no const is not a const)
        if p.segs.len() >= 2 {
            let last = &p.segs.last()?.name;
            if !self.prog.const_by_last.contains_key(last) && !self.prog.const_index.contains_key(last) {
                return None;
            }
        }
        // (a primitive's own const before a trait impl's of the name: `Self::MANTISSA_DIGITS` in zmij's `impl Float
        // for f64 { const MANTISSA_DIGITS: u32 = Self::MANTISSA_DIGITS; }` is f64's)
        if let (None, [s0, s1]) = (qself, p.segs.as_slice()) {
            if s0.args.is_empty() && (s0.name == "Self" || crate::types::Ty::prim(&s0.name).is_some()) {
                if let Some(t) = self.path_self_ty(p).filter(|t| t.is_int() || t.is_float() || *t == Ty::Char) {
                    if self.prog.prim_assoc_const(t, &s1.name).is_some() || Self::float_inherent_const(t, &s1.name).is_some() {
                        return None;
                    }
                }
            }
        }
        if let (Some(owner), [member]) = (qself.as_deref(), p.segs.as_slice())
            && let Some(t) = written_float(owner)
            && (Self::float_inherent_const(t, &member.name).is_some() || self.prog.prim_assoc_const(t, &member.name).is_some())
        {
            return None;
        }
        // `geometry::UNIT` / `crate::m::N`: look up without the module part
        if qself.is_none() && p.segs.len() >= 2 {
            if let Some(ci) = self.prog.root_const(p).or_else(|| self.prog.std_const(p)) {
                return Some(ci);
            }
            if let Some(q) = self.strip_mods_path(p) {
                let qe = Expr::Path(None, q);
                if let Some(ci) = self.const_of_inner(&qe) {
                    return Some(ci);
                }
            }
        }
        self.const_of_inner(e)
    }

    /// A blanket impl's const n (`impl<T> Tr for T { const N: u32 = 22; }`) of trait tr (of any, None) that t
    /// implements: Some(Ok) when its value is independent of the impl's parameter or can be evaluated in an instance,
    /// None when no blanket impl's is t's. Of more than one (two traits' of one name,
    /// `impl<T> A for T` and `impl<T> B for T`, or one trait's with other arguments, `impl<T> Pick<u8> for T` and `..
    /// Pick<u16> ..`), the one whose trait arguments the path writes (args), else none: Some(Err) for a path that
    /// names the trait, None for one that does not
    fn blanket_const(&self, t: Ty, tr: Option<&str>, want: Option<&[crate::types::TySyn]>, n: &str) -> Option<Result<u32, ()>> {
        if self.prog.blanket_consts.is_empty() {
            return None;
        }
        let mut found: Vec<u32> = vec![];
        for &ci in self.prog.const_by_last.get(n)? {
            let Some((btr, _, _)) = self.prog.blanket_consts.get(&ci) else { continue };
            if tr.is_some_and(|tr| tr != btr) || !self.prog.implements(t, btr) {
                continue;
            }
            found.push(ci);
        }
        // (argument by argument: one of the impl's that names its parameter tells nothing here (`impl<T> Pick<T, u8> for
        // T`), the others are the path's (`<() as Pick<(), u16>>::C` is not that impl's))
        // (the arguments both write, by place: those one of them leaves to the trait's defaults are not compared;
        // others by the types they resolve to (`Byte` for `u8`), when both do)
        let fits = |ci: &u32| {
            let (_, g, bargs) = &self.prog.blanket_consts[ci];
            let names_g = |b: &crate::types::TySyn| format!("{b:?}").contains(&format!("Named({g:?})"));
            let differ = |w: &crate::types::TySyn, b: &crate::types::TySyn| matches!((self.prog.resolve_g(w, &[]), self.prog.resolve_g(b, &[])), (Ok(x), Ok(y)) if x != y);
            want.is_none_or(|w| w.iter().zip(bargs).all(|(w, b)| w == b || names_g(b) || !differ(w, b)))
        };
        if found.len() > 1 {
            if tr.is_none() {
                return None;
            }
            found.retain(|ci| want.is_some() && fits(ci));
            if found.len() != 1 {
                return Some(Err(()));
            }
        }
        let ci = *found.first()?;
        if !fits(&ci) {
            return Some(Err(()));
        }
        if self.prog.const_generics.contains_key(&ci) {
            return Some(Ok(ci));
        }
        // (the value's identifiers, not what its literals hold: `"Self"` names nothing)
        let g = &self.prog.blanket_consts[&ci].1;
        let e = self.prog.consts[ci as usize].expr.as_bytes();
        let toks = crate::lexer::tokenize(e);
        let names = |w: &str| toks.iter().any(|t| t.0 == 0 && &e[t.1..t.2] == w.as_bytes());
        Some(if names(g) || names("Self") { Err(()) } else { Ok(ci) })
    }

    /// Select a constant for an impl indexed under a synthetic type name.
    #[cold]
    fn unnamed_owner_const(&self, ty: Ty, name: &str, qualifier: Option<&crate::parse::Seg>, bounds: Option<(&[String], &TyEnv)>) -> Option<u32> {
        let base = self.strip_refs(ty);
        if !matches!(base, Ty::Unit | Ty::Slice(_) | Ty::Array(..) | Ty::Dyn(_))
            && !matches!(base, Ty::Struct(sid) if self.prog.is_tuple(sid))
        {
            return None;
        }
        let candidates = self.prog.const_by_last.get(name)?;
        let matches = |ci: u32| {
            if let Some(segment) = qualifier {
                let args: Vec<Ty> = segment.args.iter().filter(|arg| !matches!(arg, crate::parse::GArg::Lifetime(_)))
                    .map(|arg| match arg { crate::parse::GArg::Ty(ty) => self.parse_ty(ty).ok(), _ => None })
                    .collect::<Option<_>>()?;
                let args = (!args.is_empty()).then_some(args.as_slice());
                return self.prog.const_impl_matches(ci, Some(ty), Some(&segment.name), args).then_some(());
            }
            if let Some((bounds, environment)) = bounds {
                return bounds.iter().any(|bound| {
                    let Some((trait_name, args)) = crate::ast_summary::bound_args(bound) else { return false };
                    let Some(args) = args.iter().map(|arg| self.prog.resolve_env(arg, environment).ok()).collect::<Option<Vec<_>>>() else { return false };
                    let args = (!args.is_empty()).then_some(args.as_slice());
                    self.prog.const_impl_matches(ci, Some(ty), Some(&trait_name), args)
                }).then_some(());
            }
            self.prog.const_impl_matches(ci, Some(ty), None, None).then_some(())
        };
        let mut matching = candidates.iter().copied().filter(|&ci| matches(ci).is_some());
        if let Some(one) = matching.next() {
            return matching.next().is_none().then_some(one);
        }
        // An impl can inherit a trait constant without defining its own item.
        // Only resolve an unqualified default if exactly one trait provides it.
        if qualifier.is_some() || bounds.is_some() { return None; }
        let mut defaults = candidates.iter().copied().filter(|&ci| {
            self.prog.consts[ci as usize].name.rsplit_once("::").is_some_and(|(tr, _)| {
                self.prog.trait_decls.contains(tr) && self.prog.implements(ty, tr)
            })
        });
        let one = defaults.next()?;
        defaults.next().is_none().then_some(one)
    }

    /// The bounds of the associated type that a qualified type alias names.
    fn alias_projection_bounds(&self, alias: &crate::parse::Seg) -> Option<(&[String], TyEnv)> {
        self.prog.aliases.get(&alias.name)?;
        // A concrete alias uses ordinary associated item lookup, including inherent constants.
        // Consult the projection's bounds only when the original signature leaves it abstract.
        let sig = self.prog.sigs.get(self.root as usize)?;
        let environment = TyEnv {
            root: None,
            self_ty: sig.self_ty,
            self_sid: None,
            params: sig.generics.iter().enumerate().map(|(index, (name, _))| (name.clone(), Ty::Param(index as u8))).collect(),
        };
        let written = crate::parse::Ty::Path(None, Path { call_origin: None, global: false, segs: vec![alias.clone()], pos: Default::default() });
        let syntax = crate::ast_types::tysyn(&written, Some(&crate::types::TySyn::Named("Self".into()))).ok()?;
        let resolved = self.prog.resolve_env(&syntax, &environment).ok()?;
        if !self.prog.has_param(resolved) {
            return None;
        }
        self.prog.alias_projection_bounds(&syntax, &self.env)
    }

    /// Different traits can index the same associated constant under separate qualified keys.
    #[cold]
    fn const_from_bounds(&self, owner: &str, ty: Option<Ty>, name: &str, bounds: &[String]) -> Option<Result<u32, ()>> {
        let mut pending: Vec<&str> = bounds.iter().map(String::as_str).collect();
        let mut seen = Vec::new();
        let mut found = None;
        while let Some(bound) = pending.pop() {
            let tr = bound.split('<').next().unwrap_or(bound).trim();
            let tr = tr.rsplit("::").next().unwrap_or(tr);
            if seen.contains(&tr) {
                continue;
            }
            seen.push(tr);
            let constant = self.prog.const_index.get(&format!("{owner} as {tr}::{name}")).copied().map(Ok)
                .or_else(|| {
                    let ty = ty.filter(|_| !self.prog.blanket_consts.is_empty())?;
                    let (_, arguments) = crate::ast_summary::bound_args(bound)?;
                    self.blanket_const(ty, Some(tr), Some(&arguments), name)
                })
                .or_else(|| self.prog.const_index.get(&format!("{tr}::{name}")).copied().map(Ok));
            if let Some(constant) = constant {
                let Ok(ci) = constant else { return Some(Err(())) };
                if found.is_some_and(|previous| previous != ci) {
                    return Some(Err(()));
                }
                found = Some(ci);
            }
            pending.extend(self.prog.trait_supers.get(tr).into_iter().flatten().map(String::as_str));
        }
        found.map(Ok)
    }

    pub(crate) fn const_of_inner(&self, e: &Expr) -> Option<u32> {
        let Expr::Path(qself, p) = e else { return None };
        // (`<&S>::C` / `<W<u8>>::C` / `<S as Tr>::C` as a place (`&<&S>::C`), of an impl for a reference (der's `impl
        // FixedTag for &OctetStringRef`) or a const of more impls (const_groups): under the name of the type its impls
        // give it, a reference's under its referent's, as path_value reads them; the trait impl's by its qualified
        // name)
        if let Some(q) = qself.as_ref().filter(|_| p.segs.len() <= 2 && p.segs.last().is_some_and(|s| self.prog.const_by_last.contains_key(&s.name))) {
            let n = &p.segs.last()?.name;
            if let Ok(t0) = self.parse_ty(q) {
                let qualifier = p.segs.len().checked_sub(2).map(|i| &p.segs[i]);
                if let Some(ci) = self.unnamed_owner_const(t0, n, qualifier, None) {
                    return Some(ci);
                }
                let mut t = t0;
                while let Ty::Ref(_, i) = t {
                    t = *i;
                }
                let base = self.ty_key(t);
                let key = match p.segs.len() {
                    2 => format!("{base} as {}::{n}", p.segs[0].name),
                    _ => format!("{base}::{n}"),
                };
                let found = self.prog.const_index.get(&key).copied().filter(|&ci| self.prog.consts[ci as usize].stat.is_none());
                // (and of a trait's default, `<S as Tr>::D`)
                if let Some(ci) = found.or_else(|| Some(self.prog.any_trait_const_of_path(Some(q), p, &self.env, self.bounds_root())?.index)) {
                    return Some(ci);
                }
            }
        }
        // Associated constants `S::N` / `Self::N` / `T::N` (T a type parameter) / a trait's default `Tr::N`
        if qself.is_none() && p.segs.len() == 2 {
            let (a, n) = (p.segs[0].name.clone(), p.segs[1].name.clone());
            let parameter = self.env.params.iter().any(|(name, _)| *name == a);
            let ty = if a == "Self" {
                self.env.self_ty.or(self.self_sid.map(Ty::Struct))
            } else if parameter || self.prog.aliases.contains_key(&a) {
                // Resolve the type namespace even when a local has the same name.
                self.prog.path_self(p, &self.env)
            } else if let Some(t) = crate::simd_sig::vector_name(&a).filter(|_| !self.prog.struct_index.contains_key(&a)) {
                // (a vector type by name, `v128::BYTES` of a projection `V::Half::BYTES` with `type Half = __m128i`:
                // its impl's const under the name the impl wrote)
                Some(t)
            } else {
                // (a primitive by name, `f64::EXP_MASK` of a trait's default const with `impl FloatTraits for f64`
                // (zmij): the type, for the defaults of the traits it implements below)
                Ty::prim(&a).filter(|_| !self.prog.struct_index.contains_key(&a))
            };
            let alias_bounds = self.alias_projection_bounds(&p.segs[0]);
            let bounds = if parameter {
                self.prog.sigs.get(self.root as usize)
                    .and_then(|sig| sig.generics.iter().find(|(name, _)| name == &a))
                    .map(|(_, bounds)| (bounds.as_slice(), &self.env))
            } else {
                alias_bounds.as_ref().map(|(bounds, environment)| (*bounds, environment))
            };
            if let Some(t) = ty
                && let Some(ci) = self.unnamed_owner_const(t, &n, None, bounds)
            {
                return Some(ci);
            }
            let base = match ty {
                // (a vector type written by name keeps that name: `__m128i::BYTES` is not a program's `v128::BYTES`;
                // the vector names below still find the impl's const under another of its names)
                Some(_) if crate::simd_sig::vector_name(&a).is_some() && !self.prog.struct_index.contains_key(&a) => Some(a.clone()),
                Some(t) => Some(self.ty_key(t)),
                None => Some(a.clone()),
            }?;
            if let Some((bounds, _)) = bounds
                && self.prog.const_by_last.get(&n).is_some_and(|items| items.len() > 1)
                && let Some(constant) = self.const_from_bounds(&base, ty, &n, bounds)
            {
                return constant.ok();
            }
            if let Some(&ci) = self.prog.const_index.get(&format!("{base}::{n}")) {
                return Some(ci);
            }
            // (`T::C` with T a reference, of `impl Tr for &S { const C }` (der's `impl FixedTag for &OctetStringRef`):
            // under S's name, as the impl's; path_value chooses among more impls by T)
            if let Some(Ty::Ref(..)) = ty {
                let mut b = ty.unwrap();
                while let Ty::Ref(_, i) = b {
                    b = *i;
                }
                if let Some(&ci) = self.prog.const_index.get(&format!("{}::{n}", self.ty_key(b))) {
                    return Some(ci);
                }
            }
            // (`V::BYTES` with V a vector type: its impl's const, under the name the impl wrote (`__m128i::BYTES`))
            if let Some(&ci) = ty.and_then(|t| crate::program::vector_names(t).iter().filter(|v| !self.prog.struct_index.contains_key(**v)).find_map(|v| self.prog.const_index.get(&format!("{v}::{n}")))) {
                return Some(ci);
            }
            // Trait default: `Tr::N` of a trait the type implements (also a struct by its name, `Ident::peek_any` of
            // syn's `IdentExt` for proc_macro2's Ident)
            let ty = ty.or_else(|| self.prog.struct_index.get(&a).map(|&s| Ty::Struct(s)).filter(|_| self.lookup(&a).is_none()));
            if let Some(Ty::Struct(sid)) = ty {
                let b = self.prog.base_of(sid);
                for (s2, tr) in &self.prog.impls {
                    if *s2 == b {
                        if let Some(&ci) = self.prog.const_index.get(&format!("{tr}::{n}")) {
                            return Some(ci);
                        }
                    }
                }
            }
            // (the default of a trait the type implements another way, by a blanket impl or as a primitive:
            // hashbrown's `T::IS_ZERO_SIZED` of `impl<T> SizedTypeProperties for T {}`. Not over a primitive's own
            // constant or an enum's variant of the name, only when one trait has it, and not when an impl of no
            // named type has one of the name: a blanket impl's own `impl<T> Tr for T { const N }`, whose value
            // is not the default's)
            if let Some(t) = ty.filter(|&t| self.prog.prim_assoc_const(t, &n).is_none() && Self::float_inherent_const(t, &n).is_none()) {
                if let Ty::Struct(sid) = t {
                    if self.prog.structs[sid as usize].variants.iter().any(|v| v.name == n) {
                        return None;
                    }
                }
                // Use the blanket impl's constant when it implements the trait for this type.
                if let Some(b) = self.blanket_const(t, None, None, &n) {
                    return b.ok();
                }
                let in_scope = self.traits_in_scope();
                let crate_of = |item: u32| self.prog.item_crate.get(item as usize).copied().filter(|&id| id != u32::MAX);
                let caller_crate = self.prog.item_of.get(self.root as usize).copied().flatten().and_then(crate_of);
                let mut found = None;
                let mut ambiguous = false;
                for &ci in self.prog.const_by_last.get(&n).map(|v| v.as_slice()).unwrap_or(&[]) {
                    let constant = &self.prog.consts[ci as usize];
                    let name = &constant.name;
                    let Some(head) = name.strip_suffix(n.as_str()).and_then(|x| x.strip_suffix("::")) else { continue };
                    if self.prog.trait_decls.contains(head) {
                        if self.prog.implements(t, head) {
                            let priority = if in_scope.is_some_and(|traits| traits.iter().any(|tr| tr == head)) {
                                2
                            } else {
                                u8::from(caller_crate.is_some() && caller_crate == crate_of(constant.item))
                            };
                            match found {
                                Some((previous, _)) if previous == priority => ambiguous = true,
                                Some((previous, _)) if previous > priority => {}
                                _ => {
                                    found = Some((priority, ci));
                                    ambiguous = false;
                                }
                            }
                        }
                        continue;
                    }
                    let base = head.split(" as ").next().unwrap_or(head);
                    let named = |b: &str| self.prog.struct_index.contains_key(b) || Ty::prim(b).is_some() || self.prog.aliases.contains_key(b) || crate::simd_sig::vector_name(b).is_some();
                    if !named(base) {
                        return None;
                    }
                }
                return (!ambiguous).then_some(found).flatten().map(|(_, ci)| ci);
            }
            // (a type named as written, `u8::C` / `S::C`, of a blanket impl's const: as for a type parameter's)
            if ty.is_none() && !self.prog.blanket_consts.is_empty() {
                let t = Ty::prim(&a).or_else(|| self.prog.struct_index.get(&a).map(|&sid| Ty::Struct(sid)));
                if let Some(t) = t.filter(|&t| self.prog.prim_assoc_const(t, &n).is_none()) {
                    return self.blanket_const(t, None, None, &n).and_then(|b| b.ok());
                }
            }
            return None;
        }
        let id = ident_of(p)?;
        if self.lookup(id).is_some() {
            return None;
        }
        let &ci = self.prog.const_index.get(id)?;
        self.prog.consts[ci as usize].stat.is_none().then_some(ci)
    }

    /// Of consts of one name in more impls (Program::const_groups), the one of the impl the path e names (ci as
    /// const_of found it): pick_const_qualified / pick_const_of_path. ci when it has no group
    pub(crate) fn pick_const_expr(&mut self, e: &Expr, ci: u32, expected: Option<Ty>) -> u32 {
        if !self.prog.const_group.contains_key(&ci) {
            return ci;
        }
        match e {
            Expr::Path(Some(q), p) => match self.parse_ty(q) {
                Ok(t) => self.pick_const_qualified(ci, t, p, expected),
                Err(_) => ci,
            },
            Expr::Path(None, p) => self.pick_const_of_path(p, ci, expected),
            _ => ci,
        }
    }

    /// Program::pick_const for the const ci of a group that a path `T::C` / `Self::C` / `S::C` / `Alias::C` names: by the
    /// self type the path names, and for a type parameter by the arguments of its bound on the const's trait in this
    /// instance (time-core's `T::VALUE` with `T: MultipleOf<U, Output>`), else by the type expected
    #[cold]
    #[inline(never)]
    pub(crate) fn pick_const_of_path(&mut self, p: &Path, ci: u32, expected: Option<Ty>) -> u32 {
        let n = p.segs.len();
        let t = match n {
            2 if p.segs[0].name == "Self" => self.env.self_ty.or(self.self_sid.map(Ty::Struct)),
            _ => self.prog.path_self(p, &self.env),
        };
        let (mut tr, mut args) = (None, None);
        if n == 2 {
            // The declared bound selects the trait even when the concrete type implements
            // another trait with a constant of the same name.
            let owner = &p.segs[0].name;
            let bounds = self.prog.sigs.get(self.root as usize)
                .and_then(|sig| sig.generics.iter().find(|(name, _)| name == owner))
                .map(|(_, bounds)| bounds.as_slice()).unwrap_or_default();
            let group = &self.prog.const_groups[self.prog.const_group[&ci] as usize];
            let of_group = |b: &str| {
                let b = b.split('<').next().unwrap_or(b).trim();
                let b = b.rsplit("::").next().unwrap_or(b);
                group.iter().any(|c| self.prog.const_impls.get(c).is_some_and(|im| im.trait_name.as_deref() == Some(b)))
            };
            if let Some(b) = bounds.iter().find(|b| of_group(b)).cloned() {
                let (trn, a) = self.dyn_trait_args(&b);
                tr = Some(trn);
                args = Some(a);
            } else if let Some((bounds, environment)) = self.alias_projection_bounds(&p.segs[0])
                && let Some(bound) = bounds.iter().find(|bound| of_group(bound))
                && let Some((name, types)) = crate::ast_summary::bound_args(bound)
                && let Some(types) = types.iter().map(|ty| self.prog.resolve_env(ty, &environment).ok()).collect()
            {
                tr = Some(name);
                args = Some(types);
            }
        }
        self.prog.pick_const(ci, t, tr.as_deref(), args.as_deref(), expected)
    }

    /// pick_const for the const ci a qualified path `<T as Tr<A>>::C` / `<T>::C` names: by T, and Tr and its arguments
    #[cold]
    #[inline(never)]
    pub(crate) fn pick_const_qualified(&mut self, ci: u32, t: Ty, p: &Path, expected: Option<Ty>) -> u32 {
        if !self.prog.const_group.contains_key(&ci) {
            return ci;
        }
        let trait_seg = p.segs.len().checked_sub(2).map(|k| &p.segs[k]);
        let args = trait_seg.and_then(|s| self.const_qualifier_args(s));
        let tr = trait_seg.map(|s| s.name.clone());
        self.prog.pick_const(ci, Some(t), tr.as_deref(), args.as_deref(), expected)
    }

    pub(crate) fn const_qualifier_args(&self, trait_seg: &crate::parse::Seg) -> Option<Vec<Ty>> {
        if trait_seg.args.is_empty() {
            return None;
        }
        trait_seg.args.iter()
            .filter(|a| !matches!(a, crate::parse::GArg::Lifetime(_) | crate::parse::GArg::Bind(..)))
            .map(|a| match a {
                crate::parse::GArg::Ty(x) => self.parse_ty(x).ok(),
                _ => None,
            })
            .collect()
    }

    /// The address of an anonymous data / static symbol
    pub(crate) fn symbol_addr(&mut self, ns: u32, index: u32) -> Value {
        match ns {
            NS_DATA => self.data_sym(index),
            NS_STATIC => self.static_sym(index),
            NS_VTABLE => self.vtable_sym(index),
            _ => unreachable!("unknown symbol namespace {ns}"),
        }
    }

    /// `T::Assoc::rest` with T a type parameter of this instance or Self, and Assoc an associated type T's impls give
    /// (`V::Half::BYTES`, `Self::Guard::new`): the path from that type, `V16::BYTES`. None for another path
    pub(crate) fn assoc_type_path(&self, p: &Path) -> Option<Path> {
        if p.segs.len() < 3 || p.global || !p.segs[..2].iter().all(|s| s.args.is_empty()) || !p.segs[1].name.starts_with(|c: char| c.is_ascii_uppercase()) {
            return None;
        }
        let head = p.segs[0].name.as_str();
        let base = if head == "Self" { self.env.self_ty? } else { self.env.params.iter().find(|(g, _)| g == head).map(|g| g.1)? };
        if self.prog.has_param(base) {
            return None;
        }
        // (Self's in an impl of a trait that declares it: the impl's own, `<Self as Mul<Complex<usize>>>::Output`, not
        // another impl's of the self type (num-complex's `Self::Output::new(..)` in `impl Mul<Complex<usize>> for
        // usize`, beside std's `impl Mul for usize`))
        let own = (head == "Self").then(|| {
            let sig = self.prog.sigs.get(self.root as usize)?;
            let tr = sig.impl_trait.as_deref()?;
            let args = match self.prog.impl_fn_targs.get(&self.root) {
                Some(args) => args.clone(),
                None => {
                    let pattern = self.prog.generic_impl_fn_targs.get(&self.root)?;
                    let actual = sig.generics.iter().map(|(name, _)| self.env.params.iter().find(|(n, _)| n == name).map(|p| p.1)).collect::<Option<Vec<Ty>>>()?;
                    pattern.iter().map(|&t| self.prog.subst(t, &actual)).collect()
                }
            };
            self.prog.assoc_of_targs(base, tr, &args, &p.segs[1].name).filter(|&a| !self.prog.has_param(a))
        }).flatten();
        let a = match own {
            Some(a) => a,
            None => self.prog.assoc_of(base, &p.segs[1].name).filter(|&a| !self.prog.has_param(a))?,
        };
        let rest: Vec<String> = p.segs[2..].iter().map(|s| s.text.clone()).collect();
        // (a generic struct's instance by its turbofish in an expression's path, `Complex::<usize>::new`)
        let mut owner = self.prog.tn(a);
        if matches!(a, Ty::Struct(_)) && let Some(i) = owner.find('<').filter(|&i| i > 0) {
            owner.insert_str(i, "::");
        }
        let Ok(Expr::Path(None, np)) = crate::parse::parse_expr(&format!("{owner}::{}", rest.join("::"))) else { return None };
        Some(Path { call_origin: None, pos: p.pos, ..np })
    }

    /// Adds anonymous data and returns its address (the same contents give the same data)
    /// `Self::Assoc::V` where the associated type is an enum with the variant V: the path from that type (assoc_type_path)
    pub(crate) fn assoc_variant_path(&self, p: &Path) -> Option<Path> {
        if p.segs.len() != 3 || p.segs[0].name != "Self" {
            return None;
        }
        let np = self.assoc_type_path(p)?;
        self.prog.variant_by_p(&PPath::of(&np), self.self_sid).is_some().then_some(np)
    }

    /// Adds anonymous data and returns its address (the same contents give the same data)
    pub(crate) fn data_addr(&mut self, bytes: Vec<u8>) -> Value {
        let k = self.data_index(bytes);
        self.symbol_addr(NS_DATA, k)
    }

    /// Anonymous data is append-only. Skip the prefix that cannot
    /// match, then check the bytes and the required relocations as usual.
    /// Even a hash collision can only make the search start earlier.
    fn data_start(&mut self, bytes: &[u8]) -> usize {
        fn hash(bytes: &[u8]) -> u64 {
            use std::hash::Hasher;
            let mut h = crate::fxhash::FxHasher::default();
            h.write(bytes);
            h.finish()
        }
        if self.datas.len() < 32 { return 0; }
        let (count, starts) = self.data_starts.get_or_insert_with(Default::default).as_mut();
        for i in *count..self.datas.len() {
            starts.entry(hash(&self.datas[i])).or_insert(i);
        }
        *count = self.datas.len();
        starts.get(&hash(bytes)).copied().unwrap_or(*count)
    }

    /// The index of anonymous data of these bytes, which points to nothing (a new one if there is none)
    fn data_index(&mut self, bytes: Vec<u8>) -> u32 {
        // An optimized format prefix may be updated in place. Do not
        // coalesce a later equal string with its private data slot.
        if self.prog.opt && !self.inl.messages.is_empty()
            && self.inl.messages.values().any(|text| text.as_bytes() == bytes)
        {
            self.datas.push(bytes);
            return self.datas.len() as u32 - 1;
        }
        let start = self.data_start(&bytes);
        let (rels, syms) = (&self.data_relocs, &self.data_syms);
        let plain = |k: usize| (rels.is_empty() || !rels.iter().any(|r| r.0 == k as u32)) && (syms.is_empty() || !syms.iter().any(|r| r.0 == k as u32));
        match (start..self.datas.len()).find(|&k| self.datas[k] == bytes && plain(k)) {
            Some(k) => k as u32,
            None => {
                self.datas.push(bytes);
                self.datas.len() as u32 - 1
            }
        }
    }

    /// Adds a constant's value as anonymous data, with what it points to, and returns its address: the anonymous data
    /// (a promoted `&["a", "b"]`: the array, and the strings' bytes), the fns it names (a table of fn pointers), the
    /// statics (`&SOME_STATIC` in a constant) and the vtables of its trait objects (`&7u8` as a `&dyn Debug`)
    pub(crate) fn data_addr_val(&mut self, dv: crate::ast_consteval::DataVal) -> R<Value> {
        let k = self.data_index_val(dv)?;
        Ok(self.symbol_addr(NS_DATA, k))
    }

    /// data_addr_val's data: what it points to first, so that data points only to data before it
    fn data_index_val(&mut self, dv: crate::ast_consteval::DataVal) -> R<u32> {
        use crate::ast_consteval::DRef;
        if dv.relocs.is_empty() {
            return Ok(self.data_index(dv.bytes));
        }
        let (mut to, mut syms): (Vec<(u32, u32)>, Vec<(u32, DataSym)>) = (vec![], vec![]);
        for (off, r) in dv.relocs {
            match r {
                DRef::Anon(i) => to.push((off, self.data_index_val(i)?)),
                DRef::Func(f) => syms.push((off, DataSym::Func(f))),
                DRef::FuncInst(base, arguments) => {
                    let id = self.insts.lock().unwrap().request(self.prog, base, arguments)?;
                    syms.push((off, DataSym::Func(id)));
                }
                DRef::Static(ci, addend) => syms.push((off, DataSym::Static(ci, addend))),
                // (the vtable is one of this fn's, as a coercion in its body makes: `to_dyn`)
                DRef::Vtable(vt) => {
                    let layout = if vt.function_item { (0, 1) } else { self.prog.size_align(vt.concrete) };
                    let fns = self.vtable_entries(vt.concrete, vt.object, layout, Sp::default())?;
                    let k = match self.vtables.iter().position(|x| *x == fns) {
                        Some(k) => k,
                        None => {
                            self.vtables.push(fns);
                            self.vtables.len() - 1
                        }
                    };
                    syms.push((off, DataSym::Vtable(k as u32)));
                }
            }
        }
        to.sort_unstable();
        syms.sort_unstable();
        fn points<T: Copy>(rels: &[(u32, u32, T)], k: u32) -> Vec<(u32, T)> {
            rels.iter().filter(|r| r.0 == k).map(|r| (r.1, r.2)).collect()
        }
        let start = self.data_start(&dv.bytes) as u32;
        if let Some(k) = (start..self.datas.len() as u32).find(|&k| self.datas[k as usize] == dv.bytes && points(&self.data_relocs, k) == to && points(&self.data_syms, k) == syms) {
            return Ok(k);
        }
        self.datas.push(dv.bytes);
        let k = self.datas.len() as u32 - 1;
        self.data_relocs.extend(to.into_iter().map(|(off, t)| (k, off, t)));
        self.data_syms.extend(syms.into_iter().map(|(off, t)| (k, off, t)));
        Ok(k)
    }
}

fn written_float(owner: &crate::parse::Ty) -> Option<Ty> {
    let crate::parse::Ty::Path(None, path) = owner else { return None };
    Ty::prim(ident_of(path)?).filter(|t| t.is_float())
}
