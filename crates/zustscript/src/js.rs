//! The JS layer's output: readable ES module JS and a `.d.ts`.
//!
//! - records are plain objects, enums without data are string literals, enums with data `{ TAG: "V", _0: .. }`
//!   (the shape TS narrows as a discriminated union);
//! - numbers keep their Rust meaning: i32 wraps (`| 0`, `Math.imul`), u32 wraps (`>>> 0`), i64 is a BigInt
//!   (`BigInt.asIntN(64, ..)`), integer division truncates and fails on zero, `as` from f64 saturates;
//! - effects whose handlers all resume in tail position (`Info::direct`) are plain calls: `perform` is
//!   `$perform("Op", ..)`, which calls the nearest handler's arm, and `handle` is `$handleD`; for the other effects, a
//!   function that performs one is a generator (`function*`), `perform` is `yield`, a call to it is `yield*`, and
//!   `handle` runs the body under `$handle` (one-shot deep handlers);
//! - `match` is an `if` chain; a block, `match` or `if` in a value position becomes statements when it is the
//!   value of a `let` or of the function, and an immediately called function otherwise.

use crate::ast::*;
use crate::check::{Builtin, Callee, Info, Ty, anon_types, bound_types};
use crate::srcmap::Marks;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write;

enum Dest {
    Return,
    Assign(String),
    Discard,
}

pub struct Js<'a> {
    info: &'a Info,
    out: String,
    ind: usize,
    tmp: u32,
    /// inside a generator (an effectful function, a handled body, a handler arm)
    gen_: bool,
    conts: Vec<String>,
    /// `return` here returns from a generator handler's arm itself: `return k(x)` resumes as the arm's last act
    arm_tail: bool,
    /// the continuations of the direct (tail-resumptive) handler being written: `k(x)` is just `x`
    dconts: Vec<String>,
    pub helpers: BTreeSet<&'static str>,
    pub jsx: bool,
    /// module → names imported from it (externs)
    pub imports: BTreeMap<String, BTreeSet<String>>,
    pub jsx_runtime: String,
    /// the instance being written: a numeric-bound parameter → its type
    subst: HashMap<String, Ty>,
    /// instances of numeric-bound functions still to write, and the ones written or queued
    queue: Vec<(String, Vec<Ty>)>,
    queued: HashSet<String>,
    /// `@wasm fn`s that go to wasm (empty with --all-js): not written here, their uses are collected
    pub wasm_fns: HashSet<String>,
    /// import the helpers from the shared `zsc-runtime.js` (the default), or write them into the module
    pub shared_runtime: bool,
    pub wasm_wanted: Vec<(String, Vec<Ty>)>,
    /// for a source map: where each piece of the JS is from
    pub marks: Option<Marks>,
    /// the `push` / `concat` calls of the function being written that append in place ([`crate::own::inplace_changes`])
    inplace: HashSet<Id>,
    /// the arrays copied where they are read or given ([`crate::own::Places`])
    copies: HashSet<Id>,
    /// [`crate::own::only_read_params`] of the module
    only_read: HashMap<String, Vec<bool>>,
    /// the comparators written for `==` by content (one per type, `$eq1` ..), and their definitions
    eqs: HashMap<Ty, String>,
    eq_defs: String,
    /// the JSON converters written (`$dj1` decodes, `$ej1` encodes), by (type, decoding)
    jsons: HashMap<(Ty, bool), String>,
    /// locals in scope: (source name, JS name), innermost last. Every JS name a function uses is unique in it
    /// (`x`, then `x$1` for a second `x`), so flattened blocks, shadowing and match arms never collide
    locals: Vec<(String, String)>,
    declared: HashSet<String>,
    /// the JS names the module itself declares or imports (functions, instances, externs, wasm glue, helpers)
    module_names: HashSet<String>,
    /// what cannot be written as JS (a `break` the emitter would have to move into a function)
    pub errors: Vec<(Pos, String)>,
}

/// The JS name of an instance of a numeric-bound function: `sum$f64`
pub fn inst_name(name: &str, targs: &[Ty]) -> String {
    let mut s = ident(name);
    for t in targs {
        s.push('$');
        s.push_str(&ts_mangle(t));
    }
    s
}

fn ts_mangle(t: &Ty) -> String {
    match t {
        Ty::I32 => "i32".into(),
        Ty::U32 => "u32".into(),
        Ty::I64 => "i64".into(),
        Ty::F32 => "f32".into(),
        Ty::F64 => "f64".into(),
        Ty::Param(p) => p.clone(),
        o => ts(o).replace(|c: char| !c.is_alphanumeric(), "_"),
    }
}

fn subst_ty(t: &Ty, m: &HashMap<String, Ty>) -> Ty {
    match t {
        Ty::Param(p) => m.get(p).cloned().unwrap_or(t.clone()),
        Ty::Array(a) => Ty::Array(Box::new(subst_ty(a, m))),
        Ty::Tuple(ts) => Ty::Tuple(ts.iter().map(|t| subst_ty(t, m)).collect()),
        Ty::Fn(a, r) => Ty::Fn(a.iter().map(|t| subst_ty(t, m)).collect(), Box::new(subst_ty(r, m))),
        Ty::Named(n, a) => Ty::Named(n.clone(), a.iter().map(|t| subst_ty(t, m)).collect()),
        o => o.clone(),
    }
}

/// Every combination of the numeric types the bounds admit (a public numeric-bound function is written for each)
pub fn all_instances(generics: &[String], bounds: &[(String, String)]) -> Vec<Vec<Ty>> {
    let mut out = vec![vec![]];
    for g in generics {
        let choices = match bounds.iter().find(|b| b.0 == *g) {
            Some((_, b)) => bound_types(b),
            None => vec![Ty::Param(g.clone())],
        };
        out = out.into_iter().flat_map(|p| choices.iter().map(move |c| [p.clone(), vec![c.clone()]].concat())).collect();
    }
    out
}

const RESERVED: &[&str] = &[
    "break", "case", "catch", "class", "const", "continue", "debugger", "default", "delete", "do", "else", "export", "extends",
    "finally", "for", "function", "import", "in", "instanceof", "new", "null", "return", "super", "switch", "this", "throw",
    "try", "typeof", "var", "void", "while", "with", "yield", "await", "enum", "implements", "interface", "package",
    "private", "protected", "public", "static", "arguments", "eval", "undefined", "NaN", "Infinity",
    // globals the generated code reads
    "Math", "String", "Number", "BigInt", "Array", "Object", "Float64Array", "Float32Array", "Int32Array", "console", "JSON",
    "Map", "Set", "RangeError", "Promise", "Error", "TypeError", "Symbol",
];

/// Field `f` of the JSON value `v`; a decoder reads only own properties, so an absent `toString` is `undefined`
fn own(dec: bool, f: &str) -> String {
    if dec { format!("(Object.hasOwn(v, {0}) ? v{1} : undefined)", js_str(f), member(f)) } else { format!("v{}", member(f)) }
}

pub fn ident(n: &str) -> String {
    if RESERVED.contains(&n) { format!("{n}$") } else { n.to_string() }
}

/// The text of a template literal: `` ` ``, `\\` and `${` escaped, and the characters a string literal escapes
fn template_text(s: &str) -> String {
    let mut o = String::new();
    let cs: Vec<char> = s.chars().collect();
    for (i, &c) in cs.iter().enumerate() {
        match c {
            '`' => o.push_str("\\`"),
            '\\' => o.push_str("\\\\"),
            '$' if cs.get(i + 1) == Some(&'{') => o.push_str("\\$"),
            // (a line break is escaped too: the output is re-indented in places (`Js::iife`), which would add to
            // a literal one)
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            // (`\0` before a digit would be an octal escape, an error in a template)
            '\0' => o.push_str("\\x00"),
            '\u{2028}' => o.push_str("\\u2028"),
            '\u{2029}' => o.push_str("\\u2029"),
            c => o.push(c),
        }
    }
    o
}

/// Where the name is in `recv.name(..)`
fn method_name(s: &str) -> Option<usize> {
    let mut depth = 0;
    let open = s.ends_with(')').then(|| {
        s.char_indices().rev().find(|(_, c)| {
            match c {
                ')' | ']' | '}' => depth += 1,
                '(' | '[' | '{' => depth -= 1,
                _ => {}
            }
            depth == 0
        })
    });
    let open = open.flatten()?.0;
    let dot = s[..open].rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '$'))?;
    s[dot..].starts_with('.').then_some(dot + 1)
}

fn js_str(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(o, "\\u{:04x}", c as u32);
            }
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

const HELPERS: &[(&str, &str)] = &[
    ("$div_i32", "function $div_i32(a, b) {\n  if (b === 0) throw new RangeError(\"attempt to divide by zero\");\n  return (a / b) | 0;\n}"),
    ("$rem_i32", "function $rem_i32(a, b) {\n  if (b === 0) throw new RangeError(\"attempt to calculate the remainder with a divisor of zero\");\n  return (a % b) | 0;\n}"),
    ("$div_u32", "function $div_u32(a, b) {\n  if (b === 0) throw new RangeError(\"attempt to divide by zero\");\n  return (a / b) >>> 0;\n}"),
    ("$rem_u32", "function $rem_u32(a, b) {\n  if (b === 0) throw new RangeError(\"attempt to calculate the remainder with a divisor of zero\");\n  return (a % b) >>> 0;\n}"),
    ("$f64_to_i32", "function $f64_to_i32(x) {\n  return x !== x ? 0 : x >= 2147483647 ? 2147483647 : x <= -2147483648 ? -2147483648 : x | 0;\n}"),
    ("$f64_to_u32", "function $f64_to_u32(x) {\n  return x !== x || x <= 0 ? 0 : x >= 4294967295 ? 4294967295 : x >>> 0;\n}"),
    ("$f64_to_i64", "function $f64_to_i64(x) {\n  if (x !== x) return 0n;\n  if (x >= 9223372036854775807) return 9223372036854775807n;\n  if (x <= -9223372036854775808) return -9223372036854775808n;\n  return BigInt(Math.trunc(x));\n}"),
    // (`a[i] = v`, evaluated in this order)
    ("$set", "function $set(i, v, a) {\n  if (i >= 0 && i < a.length) a[i] = v;\n  else throw new RangeError(\"index out of bounds: the len is \" + a.length + \" but the index is \" + i);\n}"),
    ("$at", "function $at(a, i) {\n  if (i >= 0 && i < a.length) return a[i];\n  throw new RangeError(\"index out of bounds: the len is \" + a.length + \" but the index is \" + i);\n}"),
    ("$range", "function $range(a, b) {\n  const r = [];\n  for (let i = a; i < b; i++) r.push(i);\n  return r;\n}"),
    // (appends `ys` onto `xs` in place: only onto an array no one else can see, see own::inplace_changes)
    ("$append", "function $append(xs, ys) {\n  for (let i = 0; i < ys.length; i++) xs.push(ys[i]);\n  return xs;\n}"),
    ("$fold", "function $fold(xs, acc, f) {\n  for (let i = 0; i < xs.length; i++) acc = f(acc, xs[i]);\n  return acc;\n}"),
    ("$rangeFold", "function $rangeFold(a, b, acc, f) {\n  for (let i = a; i < b; i++) acc = f(acc, i);\n  return acc;\n}"),
    ("$rangeMap", "function $rangeMap(a, b, f) {\n  const r = new Array(Math.max(b - a, 0));\n  for (let i = a; i < b; i++) r[i - a] = f(i);\n  return r;\n}"),
    ("$rangeMapTo", "function $rangeMapTo(T, a, b, f) {\n  const r = new T(Math.max(b - a, 0));\n  for (let i = a; i < b; i++) r[i - a] = f(i);\n  return r;\n}"),
    ("$arity1", "function $arity1(f) {\n  return (a) => f(a);\n}"),
    ("$arity2", "function $arity2(f) {\n  return (a, b) => f(a, b);\n}"),
    ("$round", "function $round(x) {\n  return x < 0 ? -Math.round(-x) : Math.round(x);\n}"),
    // (an `Option` is the value itself, or `undefined`. What may be `undefined` itself, an `Option` or `()`, and what a
    // type parameter stands for, is put in a box where `None` would be mistaken for it: see `plain`)
    ("$some", "function $some(x) {\n  return x == null || (typeof x === \"object\" && x.$some === true) ? { $some: true, _0: x } : x;\n}"),
    ("$unsome", "function $unsome(o) {\n  return typeof o === \"object\" && o.$some === true ? o._0 : o;\n}"),
    // (the methods of the prelude's `Option`; `$n_..`: of one whose value may be in a box)
    ("$o_map", "function $o_map(o, f) {\n  return o == null ? undefined : f(o);\n}"),
    ("$n_map", "function $n_map(o, f) {\n  return o == null ? undefined : $some(f($unsome(o)));\n}"),
    ("$n_then", "function $n_then(o, f) {\n  return o == null ? undefined : f($unsome(o));\n}"),
    ("$o_filter", "function $o_filter(o, f) {\n  return o == null || !f(o) ? undefined : o;\n}"),
    ("$n_filter", "function $n_filter(o, f) {\n  return o == null || !f($unsome(o)) ? undefined : o;\n}"),
    ("$o_unwrap_or", "function $o_unwrap_or(o, d) {\n  return o == null ? d : o;\n}"),
    ("$n_unwrap_or", "function $n_unwrap_or(o, d) {\n  return o == null ? d : $unsome(o);\n}"),
    ("$o_unwrap_or_else", "function $o_unwrap_or_else(o, f) {\n  return o == null ? f() : o;\n}"),
    ("$n_unwrap_or_else", "function $n_unwrap_or_else(o, f) {\n  return o == null ? f() : $unsome(o);\n}"),
    ("$o_ok_or", "function $o_ok_or(o, e) {\n  return o == null ? { TAG: \"Err\", _0: e } : { TAG: \"Ok\", _0: o };\n}"),
    ("$n_ok_or", "function $n_ok_or(o, e) {\n  return o == null ? { TAG: \"Err\", _0: e } : { TAG: \"Ok\", _0: $unsome(o) };\n}"),
    ("$o_ok_or_else", "function $o_ok_or_else(o, f) {\n  return o == null ? { TAG: \"Err\", _0: f() } : { TAG: \"Ok\", _0: o };\n}"),
    ("$n_ok_or_else", "function $n_ok_or_else(o, f) {\n  return o == null ? { TAG: \"Err\", _0: f() } : { TAG: \"Ok\", _0: $unsome(o) };\n}"),
    // (the methods of `Result`: `Err` passes through as it is)
    ("$r_map", "function $r_map(r, f) {\n  return r.TAG === \"Err\" ? r : { TAG: \"Ok\", _0: f(r._0) };\n}"),
    ("$r_then", "function $r_then(r, f) {\n  return r.TAG === \"Err\" ? r : f(r._0);\n}"),
    ("$r_map_err", "function $r_map_err(r, f) {\n  return r.TAG === \"Err\" ? { TAG: \"Err\", _0: f(r._0) } : r;\n}"),
    ("$r_unwrap_or", "function $r_unwrap_or(r, d) {\n  return r.TAG === \"Err\" ? d : r._0;\n}"),
    ("$r_unwrap_or_else", "function $r_unwrap_or_else(r, f) {\n  return r.TAG === \"Err\" ? f(r._0) : r._0;\n}"),
    ("$r_ok", "function $r_ok(r) {\n  return r.TAG === \"Ok\" ? r._0 : undefined;\n}"),
    ("$n_ok", "function $n_ok(r) {\n  return r.TAG === \"Ok\" ? $some(r._0) : undefined;\n}"),
    // (the standard library: arrays, strings, numbers. Each as the `@wasm` layer's Rust means it: see lower.rs)
    ("$get", "function $get(xs, i) {\n  return i >= 0 && i < xs.length ? xs[i] : undefined;\n}"),
    ("$n_get", "function $n_get(xs, i) {\n  return i >= 0 && i < xs.length ? $some(xs[i]) : undefined;\n}"),
    ("$last", "function $last(xs) {\n  return xs.length > 0 ? xs[xs.length - 1] : undefined;\n}"),
    ("$n_last", "function $n_last(xs) {\n  return xs.length > 0 ? $some(xs[xs.length - 1]) : undefined;\n}"),
    // (by `==`: `eq` compares by content, otherwise `===`, so NaN is never found, as in Rust)
    ("$index_of", "function $index_of(xs, x, eq) {\n  for (let i = 0; i < xs.length; i++) if (eq ? eq(xs[i], x) : xs[i] === x) return i;\n  return undefined;\n}"),
    ("$includes", "function $includes(xs, x, eq) {\n  for (let i = 0; i < xs.length; i++) if (eq ? eq(xs[i], x) : xs[i] === x) return true;\n  return false;\n}"),
    ("$find", "function $find(xs, f) {\n  for (let i = 0; i < xs.length; i++) if (f(xs[i])) return xs[i];\n  return undefined;\n}"),
    ("$n_find", "function $n_find(xs, f) {\n  for (let i = 0; i < xs.length; i++) if (f(xs[i])) return $some(xs[i]);\n  return undefined;\n}"),
    ("$find_index", "function $find_index(xs, f) {\n  for (let i = 0; i < xs.length; i++) if (f(xs[i])) return i;\n  return undefined;\n}"),
    // (JSON, checked by the type: `json_decode`'s converters throw `{ $json }` where the value is not the type's)
    ("$json_fail", "function $json_fail(want, v, p) {\n  const found = v === null ? \"null\" : Array.isArray(v) ? \"an array\" : v === undefined ? \"nothing\" : typeof v === \"object\" ? \"an object\" : String(JSON.stringify(v) ?? typeof v).slice(0, 40);\n  throw { $json: \"expected \" + want + \" at \" + p + \", found \" + found };\n}"),
    ("$json_decode", "function $json_decode(s, dec) {\n  let v;\n  try {\n    v = JSON.parse(s);\n  } catch (e) {\n    return { TAG: \"Err\", _0: String(e.message) };\n  }\n  try {\n    return { TAG: \"Ok\", _0: dec(v, \"$\") };\n  } catch (e) {\n    if (e !== null && typeof e === \"object\" && \"$json\" in e) return { TAG: \"Err\", _0: e.$json };\n    throw e;\n  }\n}"),
    ("$dj_i32", "function $dj_i32(v, p) {\n  if (typeof v !== \"number\" || !Number.isInteger(v) || v < -2147483648 || v > 2147483647) $json_fail(\"an i32\", v, p);\n  return v | 0;\n}"),
    ("$dj_u32", "function $dj_u32(v, p) {\n  if (typeof v !== \"number\" || !Number.isInteger(v) || v < 0 || v > 4294967295) $json_fail(\"a u32\", v, p);\n  return v >>> 0;\n}"),
    ("$dj_f64", "function $dj_f64(v, p) {\n  if (typeof v !== \"number\") $json_fail(\"a number\", v, p);\n  return v;\n}"),
    ("$dj_f32", "function $dj_f32(v, p) {\n  if (typeof v !== \"number\") $json_fail(\"a number\", v, p);\n  return Math.fround(v);\n}"),
    ("$dj_str", "function $dj_str(v, p) {\n  if (typeof v !== \"string\") $json_fail(\"a string\", v, p);\n  return v;\n}"),
    ("$dj_bool", "function $dj_bool(v, p) {\n  if (typeof v !== \"boolean\") $json_fail(\"a bool\", v, p);\n  return v;\n}"),
    ("$n_m_get", "function $n_m_get(m, k) {\n  return m.has(k) ? $some(m.get(k)) : undefined;\n}"),
    ("$m_remove", "function $m_remove(m, k) {\n  const r = new Map(m);\n  r.delete(k);\n  return r;\n}"),
    ("$s_remove", "function $s_remove(s, x) {\n  const r = new Set(s);\n  r.delete(x);\n  return r;\n}"),
    ("$cmp", "function $cmp(a, b) {\n  return a < b ? -1 : a > b ? 1 : 0;\n}"),
    ("$s_index_of", "function $s_index_of(s, t) {\n  const i = s.indexOf(t);\n  return i < 0 ? undefined : i;\n}"),
    // (Rust's `str::replace`: every match; an empty pattern matches at each character's boundary)
    ("$replace", "function $replace(s, a, b) {\n  return a === \"\" ? b + Array.from(s, (c) => c + b).join(\"\") : s.split(a).join(b);\n}"),
    // (Rust's `parse`: a sign and digits only (no white space, no `0x`), in range; for a float also `.5`, `1e3`,
    // `inf`, `NaN`)
    ("$to_i32", "function $to_i32(s) {\n  if (!/^[+-]?[0-9]+$/.test(s)) return undefined;\n  const n = Number(s);\n  return n >= -2147483648 && n <= 2147483647 ? n | 0 : undefined;\n}"),
    ("$to_f64", "function $to_f64(s) {\n  if (!/^[+-]?(?:inf|infinity|nan|(?:[0-9]+\\.?[0-9]*|\\.[0-9]+)(?:[eE][+-]?[0-9]+)?)$/i.test(s)) return undefined;\n  const t = s.replace(/^[+-]/, \"\").toLowerCase();\n  const v = t === \"nan\" ? NaN : t.startsWith(\"inf\") ? Infinity : Number(t);\n  return s.startsWith(\"-\") ? -v : v;\n}"),
    // (Rust's `wrapping_pow`; a negative exponent is an error)
    ("$pow_i32", "function $pow_i32(a, e) {\n  if (e < 0) throw new RangeError(\"a negative exponent\");\n  let r = 1;\n  while (e > 0) {\n    if (e & 1) r = Math.imul(r, a);\n    a = Math.imul(a, a);\n    e >>>= 1;\n  }\n  return r;\n}"),
    ("$pow_i64", "function $pow_i64(a, e) {\n  if (e < 0) throw new RangeError(\"a negative exponent\");\n  let r = 1n;\n  while (e > 0) {\n    if (e & 1) r = BigInt.asIntN(64, r * a);\n    a = BigInt.asIntN(64, a * a);\n    e >>>= 1;\n  }\n  return r;\n}"),
    ("$abs_i64", "function $abs_i64(a) {\n  return a < 0n ? BigInt.asIntN(64, -a) : a;\n}"),
    ("$min_big", "function $min_big(a, b) {\n  return a < b ? a : b;\n}"),
    ("$max_big", "function $max_big(a, b) {\n  return a > b ? a : b;\n}"),
    // (what JS gives an extern: `null` / `undefined` is `None`; a `Result` catches what it throws, as its message or
    // as the value thrown; a `Promise` of one, its rejection too)
    ("$nullable", "function $nullable(x) {\n  return x ?? undefined;\n}"),
    // (the message of a value that cannot be made a string, `Object.create(null)`, is fixed: still an `Err`)
    ("$message", "function $message(e) {\n  try {\n    return e instanceof Error ? String(e.message) : String(e);\n  } catch {\n    return \"(a thrown value that has no string form)\";\n  }\n}"),
    ("$catch", "function $catch(f, message) {\n  try {\n    return { TAG: \"Ok\", _0: f() };\n  } catch (e) {\n    return { TAG: \"Err\", _0: message ? $message(e) : e };\n  }\n}"),
    ("$catchP", "async function $catchP(f, message) {\n  try {\n    return { TAG: \"Ok\", _0: await f() };\n  } catch (e) {\n    return { TAG: \"Err\", _0: message ? $message(e) : e };\n  }\n}"),
    // (`xs.try_map(f)`: one array, built once; the first `Err` / `None` is the result)
    ("$try_map_r", "function $try_map_r(xs, f) {\n  const out = [];\n  for (let i = 0; i < xs.length; i++) {\n    const r = f(xs[i]);\n    if (r.TAG === \"Err\") return r;\n    out.push(r._0);\n  }\n  return { TAG: \"Ok\", _0: out };\n}"),
    ("$try_map_o", "function $try_map_o(xs, f) {\n  const out = [];\n  for (let i = 0; i < xs.length; i++) {\n    const r = f(xs[i]);\n    if (r == null) return undefined;\n    out.push(r);\n  }\n  return out;\n}"),
    ("$n_try_map", "function $n_try_map(xs, f) {\n  const out = [];\n  for (let i = 0; i < xs.length; i++) {\n    const r = f(xs[i]);\n    if (r == null) return undefined;\n    out.push($unsome(r));\n  }\n  return out;\n}"),
    (
        "$handle",
        "// Deep handlers on generators (one-shot continuations), run by one loop that keeps the frames on a heap stack:\n// operations and resumptions do not grow the JS stack. A generator yields an operation (a variant) or an\n// instruction to the loop (`$i`): run a handled body, resume a continuation, or resume it as the arm's last act\nfunction $handle(body, ops, arm) {\n  return { $i: 1, body, ops, arm };\n}\n\nfunction $resume(k, v) {\n  return { $i: 2, k, v };\n}\n\nfunction $tail(k, v) {\n  return { $i: 3, k, v };\n}\n\n// The loop over the frames `st` (a frame: a generator, and for a handled body its operations and arm; a\n// continuation: the frames it cut off). An operation no frame handles is yielded to whoever drives the loop (a TS\n// caller of an exported function, or an outer loop), and its answer is sent back to the frame that performed it\nfunction* $drive(st) {\n  let v, e, thrown = false;\n  for (;;) {\n    const f = st[st.length - 1];\n    let r;\n    try {\n      r = thrown ? f.g.throw(e) : f.g.next(v);\n    } catch (x) {\n      st.pop();\n      if (st.length === 0) throw x;\n      thrown = true;\n      e = x;\n      continue;\n    }\n    thrown = false;\n    v = undefined;\n    if (r.done) {\n      st.pop();\n      if (st.length === 0) return r.value;\n      v = r.value;\n      continue;\n    }\n    const y = r.value;\n    if (y.$i === 1) {\n      st.push({ g: y.body(), ops: y.ops, arm: y.arm });\n    } else if (y.$i !== undefined) {\n      const seg = y.k.seg;\n      if (seg === null) {\n        thrown = true;\n        e = new Error(\"zustscript: a continuation was resumed twice\");\n        continue;\n      }\n      y.k.seg = null;\n      // (as the arm's last act, the arm's value is the continuation's: its frame goes)\n      if (y.$i === 3) st.pop();\n      for (let i = 0; i < seg.length; i++) st.push(seg[i]);\n      v = y.v;\n    } else {\n      // (the nearest handler of the operation: the frames from it up are the continuation, and its arm runs in\n      // their place, under the handlers outside it)\n      let i = st.length - 1;\n      while (i >= 0 && (st[i].ops === undefined || !st[i].ops.includes(y.TAG))) i--;\n      if (i < 0) {\n        try {\n          v = yield y;\n        } catch (x) {\n          thrown = true;\n          e = x;\n        }\n        continue;\n      }\n      const h = st[i];\n      const k = { seg: st.splice(i) };\n      st.push({ g: h.arm(y, k) });\n    }\n  }\n}\n\n// A `handle` outside any generator: nothing outside it can answer an operation it does not handle\nfunction $run(body, ops, arm) {\n  const r = $drive([{ g: body(), ops, arm }]).next();\n  if (!r.done) throw new Error(\"zustscript: unhandled effect \" + r.value.TAG);\n  return r.value;\n}",
    ),
    (
        "$perform",
        "// Direct (tail-resumptive) handlers: a chain of frames; an operation calls the nearest frame's arm, which runs\n// under the handlers outside its own `handle` (deep handler semantics)\nlet $cur = null;\nfunction $perform(op, ...a) {\n  for (let f = $cur; f !== null; f = f.p) {\n    const h = f.h[op];\n    if (h !== undefined) {\n      const s = $cur;\n      $cur = f.p;\n      try {\n        return h(...a);\n      } finally {\n        $cur = s;\n      }\n    }\n  }\n  throw new Error(\"zustscript: unhandled effect \" + op);\n}\n\nfunction $handleD(h, body) {\n  const f = { h, p: $cur };\n  $cur = f;\n  try {\n    return body();\n  } finally {\n    $cur = f.p;\n  }\n}",
    ),
];

impl<'a> Js<'a> {
    pub fn new(info: &'a Info, jsx_runtime: &str) -> Js<'a> {
        Js {
            info,
            out: String::new(),
            ind: 0,
            tmp: 0,
            gen_: false,
            arm_tail: false,
            conts: vec![],
            dconts: vec![],
            helpers: BTreeSet::new(),
            jsx: false,
            imports: BTreeMap::new(),
            jsx_runtime: jsx_runtime.to_string(),
            subst: HashMap::new(),
            queue: vec![],
            queued: HashSet::new(),
            wasm_fns: HashSet::new(),
            shared_runtime: true,
            wasm_wanted: vec![],
            marks: None,
            inplace: HashSet::new(),
            copies: HashSet::new(),
            only_read: HashMap::new(),
            eqs: HashMap::new(),
            eq_defs: String::new(),
            jsons: HashMap::new(),
            locals: vec![],
            declared: HashSet::new(),
            module_names: HashSet::new(),
            errors: vec![],
        }
    }

    fn line(&mut self, s: &str) {
        for _ in 0..self.ind {
            self.out.push_str("  ");
        }
        self.out.push_str(s);
        self.out.push('\n');
    }

    fn fresh(&mut self) -> String {
        self.tmp += 1;
        format!("$t{}", self.tmp)
    }

    fn string_enum(&self, en: &str) -> bool {
        let e = &self.info.enums[en];
        e.unit_only() && !e.is_effect() && e.ts.as_ref().is_none_or(|t| t.key.is_none())
    }

    /// The JS value of variant `v`'s tag: its own name, or the TS union's string for it (`"circle"`)
    fn tag_js(&self, en: &str, v: &str) -> String {
        let e = &self.info.enums[en];
        match &e.ts {
            Some(t) => js_str(&t.tags[e.variants.iter().position(|x| x.0 == v).unwrap()]),
            None => js_str(v),
        }
    }

    /// The property that holds the tag: `TAG`, or the TS union's tag field (`kind`)
    fn tag_key(&self, en: &str) -> String {
        match self.info.enums[en].ts.as_ref().and_then(|t| t.key.clone()) {
            Some(k) => k,
            None => "TAG".into(),
        }
    }

    /// The property that holds field `k` of variant `v`: `_0`, or the TS member's name (`r`)
    fn field_key(&self, en: &str, v: &str, k: usize) -> String {
        let e = &self.info.enums[en];
        match &e.ts {
            Some(t) => t.fields[e.variants.iter().position(|x| x.0 == v).unwrap()][k].clone(),
            None => format!("_{k}"),
        }
    }

    /// The body of the module: the functions of the JS layer
    pub fn items(&mut self, items: &[Item]) -> String {
        for it in items {
            match it {
                Item::Fn { name, .. } | Item::WasmFn { name, .. } => {
                    self.module_names.insert(ident(name));
                }
                Item::Extern { name, js, .. } => {
                    self.module_names.insert(ident(name));
                    self.module_names.insert(js_root(js).to_string());
                }
                _ => {}
            }
        }
        for t in ["Math", "String", "Number", "BigInt", "Array", "Object", "Float64Array", "Float32Array", "Int32Array", "console", "JSON", "Map", "Set", "RangeError"] {
            self.module_names.insert(t.to_string());
        }
        self.only_read = crate::own::only_read_params(items, self.info);
        let mut bodies: HashMap<&String, &Item> = HashMap::new();
        for it in items {
            if let Item::Fn { name, public, generics, bounds, .. } = it {
                if self.wasm_fns.contains(name) {
                    if *public {
                        for targs in all_instances(generics, bounds) {
                            self.want(name, targs);
                        }
                    }
                    continue;
                }
                if bounds.is_empty() {
                    self.function(it, &ident(name), *public);
                } else {
                    bodies.insert(name, it);
                    if *public {
                        for targs in all_instances(generics, bounds) {
                            self.want(name, targs);
                        }
                    }
                }
            }
        }
        // numeric-bound functions: one JS function per instance used (the arithmetic differs per type)
        while let Some((name, targs)) = self.queue.pop() {
            let it = bodies[&name];
            let Item::Fn { generics, public, .. } = it else { unreachable!() };
            self.subst = generics.iter().cloned().zip(targs.iter().cloned()).collect();
            self.function(it, &inst_name(&name, &targs), *public);
            self.subst.clear();
        }
        let eqs = std::mem::take(&mut self.eq_defs);
        self.out.push_str(&eqs);
        std::mem::take(&mut self.out)
    }

    fn want(&mut self, name: &str, targs: Vec<Ty>) -> String {
        let n = inst_name(name, &targs);
        if self.queued.insert(n.clone()) {
            if self.wasm_fns.contains(name) {
                // (its glue, named the same, is written with the wasm layer)
                self.wasm_wanted.push((name.to_string(), targs));
            } else {
                self.queue.push((name.to_string(), targs));
            }
        }
        n
    }

    /// A JS name for a new local `n`, unique in the function (not in scope yet: see `push_local`)
    fn reserve(&mut self, n: &str) -> String {
        let base = ident(n);
        let mut js = base.clone();
        let mut k = 1;
        while self.declared.contains(&js) || self.module_names.contains(&js) {
            js = format!("{base}${k}");
            k += 1;
        }
        self.declared.insert(js.clone());
        js
    }

    fn push_local(&mut self, n: &str, js: &str) {
        self.locals.push((n.to_string(), js.to_string()));
    }

    /// Declares local `n` (in scope from here)
    fn bind(&mut self, n: &str) -> String {
        let js = self.reserve(n);
        self.push_local(n, &js);
        js
    }

    /// The JS name of local `n`
    fn local(&self, n: &str) -> String {
        self.locals.iter().rev().find(|x| x.0 == n).map_or_else(|| ident(n), |x| x.1.clone())
    }

    fn function(&mut self, it: &Item, js_name: &str, public: bool) {
        let Item::Fn { name, args, body, pos, .. } = it else { return };
        let gen_ = self.generator(name);
        self.locals.clear();
        // (the module's own names: a local never takes one, so a call of a top-level function still reaches it)
        self.declared.clear();
        let ps: Vec<String> = args.iter().map(|a| self.bind(&a.0)).collect();
        let params: Vec<String> = args.iter().map(|a| a.0.clone()).collect();
        let places = crate::own::inplace_changes(&params, body, self.info, &self.only_read);
        (self.inplace, self.copies) = (places.inplace, places.copies);
        let saved = std::mem::take(&mut self.out);
        let is_async = matches!(it, Item::Fn { is_async: true, .. });
        let js_name = self.mark_fn(js_name, *pos);
        self.line(&format!("{}{}function{} {js_name}({}) {{", if public { "export " } else { "" }, if is_async { "async " } else { "" }, if gen_ { "*" } else { "" }, ps.join(", ")));
        self.ind += 1;
        self.gen_ = gen_;
        self.tmp = 0;
        // (a TS caller drives an exported generator: its body runs under the handlers' loop, so the caller sees only the
        // operations the function leaves unhandled, never the loop's instructions)
        let drive = gen_ && public;
        if drive {
            self.helpers.insert("$handle");
            self.line("return yield* $drive([{ g: (function* () {");
            self.ind += 1;
        }
        self.stmt_expr(body, &Dest::Return);
        if drive {
            self.ind -= 1;
            self.line("})() }]);");
        }
        self.ind -= 1;
        self.line("}");
        self.out.push('\n');
        let f = std::mem::replace(&mut self.out, saved);
        self.out.push_str(&f);
    }

    /// The name of a use of function `n` (an instance's, for a numeric-bound one)
    fn fn_name(&mut self, id: Id, n: &str) -> String {
        if self.wasm_fns.contains(n) && !self.info.inst.contains_key(&id) {
            return self.want(n, vec![]);
        }
        match self.info.inst.get(&id).cloned() {
            Some(targs) => {
                let targs: Vec<Ty> = targs.iter().map(|t| subst_ty(t, &self.subst)).collect();
                self.want(n, targs)
            }
            None => ident(n),
        }
    }

    /// The module's header: imports, then the runtime helpers used
    pub fn header(&self) -> String {
        let mut h = String::new();
        if self.jsx {
            let _ = writeln!(h, "import {{ jsx as _jsx, jsxs as _jsxs, Fragment as _Fragment }} from {};", js_str(&self.jsx_runtime));
        }
        for (m, names) in &self.imports {
            let _ = writeln!(h, "import {{ {} }} from {};", names.iter().cloned().collect::<Vec<_>>().join(", "), js_str(m));
        }
        if !h.is_empty() {
            h.push('\n');
        }
        let mut need: BTreeSet<&str> = self.helpers.clone();
        // (`$n_..`: an `Option` whose value may be in a box)
        if need.iter().any(|n| n.starts_with("$n_")) {
            need.extend(["$some", "$unsome"]);
        }
        if need.contains("$handle") {
            need.extend(["$resume", "$tail", "$drive", "$run"]);
        }
        if need.contains("$catch") || need.contains("$catchP") {
            need.insert("$message");
        }
        if need.contains("$perform") {
            need.insert("$handleD");
        }
        if self.shared_runtime {
            if !need.is_empty() {
                let _ = writeln!(h, "import {{ {} }} from \"./{RUNTIME}.js\";", need.iter().copied().collect::<Vec<_>>().join(", "));
            }
            return h;
        }
        for (n, code) in HELPERS {
            if need.contains(n) {
                h.push_str(code);
                h.push_str("\n\n");
            }
        }
        h
    }

    // ------------------------------------------------------------ statements

    fn assign(&mut self, d: &Dest, v: String) {
        // (resuming as the arm's last act: the loop drops the arm's frame, so tail-resumptive arms do not pile up)
        let v = if matches!(d, Dest::Return) && self.arm_tail && v.starts_with("(yield $resume(") && v.ends_with(')') && balanced(&v[1..v.len() - 1]) {
            format!("(yield $tail({}", &v["(yield $resume(".len()..])
        } else {
            v
        };
        // (`(yield x)` needs no parentheses as a whole statement)
        let v = if (v.starts_with("(yield ") || v.starts_with("(yield* ")) && v.ends_with(')') && balanced(&v[1..v.len() - 1]) && !matches!(d, Dest::Assign(_)) {
            v[1..v.len() - 1].to_string()
        } else {
            v
        };
        match d {
            Dest::Return => self.line(&format!("return {v};")),
            Dest::Assign(t) => self.line(&format!("{t} = {v};")),
            Dest::Discard => self.line(&format!("{v};")),
        }
    }

    /// Needs statements to be written as JS (otherwise it is an expression)
    fn complex(e: &Expr) -> bool {
        match &e.kind {
            EK::Block(s, t) => !s.is_empty() || t.as_ref().is_some_and(|t| Self::complex(t)),
            EK::Match(..) | EK::Assign(..) | EK::While(..) | EK::For(..) | EK::Loop(_) | EK::Break | EK::Continue | EK::Return(_) => true,
            // (a `?` in a branch runs only on that branch: not a `? :` whose operands were written before it)
            EK::If(_, t, el) => Self::complex(t) || el.as_ref().is_none_or(|x| Self::complex(x)) || has_try(t) || el.as_deref().is_some_and(has_try),
            _ => false,
        }
    }

    /// `s` kept in a temporary first, when a later operand returns early with `?`: the `?` is written as statements
    /// before the expression, so an operand before it is evaluated before them too (left to right, as written)
    fn pin(&mut self, s: String, later: bool) -> String {
        if !later || s.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '$') {
            return s;
        }
        let t = self.fresh();
        self.line(&format!("const {t} = {s};"));
        t
    }

    /// The operands `xs`, in order (each kept in a temporary before a later one's `?`)
    fn seq(&mut self, xs: &[&Expr]) -> Vec<String> {
        let last = xs.iter().rposition(|y| has_try(y));
        let mut out = vec![];
        for (k, x) in xs.iter().enumerate() {
            let s = self.expr(x);
            let later: &[&Expr] = match last {
                Some(l) if k < l => &xs[k + 1..=l],
                _ => &[],
            };
            out.push(self.pin_before(x, s, later));
        }
        out
    }

    /// The JS `s` of the operand `x`, kept in a temporary when one of the operands after it (`later`) has a `?`. A
    /// literal needs none; a local's name needs one only when a later operand assigns a local
    fn pin_before(&mut self, x: &Expr, s: String, later: &[&Expr]) -> String {
        if !later.iter().any(|y| has_try(y)) || matches!(x.kind, EK::Lit(_)) {
            return s;
        }
        // (whatever it is written as: `x as f64` is `x` in JS)
        if later.iter().any(|y| assigns_local(y)) {
            let t = self.fresh();
            self.line(&format!("const {t} = {s};"));
            return t;
        }
        self.pin(s, true)
    }

    /// A loop's body: its statements, the value dropped
    fn loop_body(&mut self, body: &Expr) {
        self.ind += 1;
        self.stmt_expr(body, &Dest::Discard);
        self.ind -= 1;
        self.line("}");
    }

    fn stmt_expr(&mut self, e: &Expr, d: &Dest) {
        // (the statements that have no value: `()` for a destination that wants one)
        let unit = |js: &mut Js| {
            if let Dest::Assign(t) = d {
                js.line(&format!("{t} = undefined;"));
            }
        };
        match &e.kind {
            EK::Assign(n, x) if let EK::SetAt(_, i, v) = &x.kind => {
                self.helpers.insert("$set");
                let v = self.seq(&[i, v]);
                self.line(&format!("$set({}, {}, {});", v[0], v[1], self.local(n)));
                unit(self);
                return;
            }
            EK::Assign(n, x) => {
                let target = self.local(n);
                if Self::complex(x) {
                    self.stmt_expr(x, &Dest::Assign(target));
                } else {
                    let v = self.expr(x);
                    self.line(&format!("{target} = {v};"));
                }
                unit(self);
                return;
            }
            EK::While(c, body) => {
                let c = self.expr(c);
                self.line(&format!("while ({c}) {{"));
                self.loop_body(body);
                unit(self);
                return;
            }
            EK::For(x, it, body) => {
                let range = match &it.kind {
                    EK::Call(f, args) if matches!(self.info.callee.get(&f.id), Some(Callee::Range)) => Some(args),
                    _ => None,
                };
                let mark = self.locals.len();
                match range {
                    Some(args) => {
                        // `for i in range(a, b)`: a counting loop. Both bounds are evaluated once, in order, before
                        // the loop (the body may assign a variable the end was read from)
                        let lit = |e: &Expr| matches!(e.kind, EK::Lit(Lit::Int(_)));
                        let mut a = self.expr(&args[0]);
                        if !lit(&args[0]) {
                            let t = self.fresh();
                            self.line(&format!("const {t} = {a};"));
                            a = t;
                        }
                        let mut b = self.expr(&args[1]);
                        if !lit(&args[1]) {
                            let t = self.fresh();
                            self.line(&format!("const {t} = {b};"));
                            b = t;
                        }
                        let x = self.bind(x);
                        self.line(&format!("for (let {x} = {a}; {x} < {b}; {x}++) {{"));
                    }
                    None => {
                        let v = self.expr(it);
                        let x = self.bind(x);
                        self.line(&format!("for (const {x} of {v}) {{"));
                    }
                }
                self.loop_body(body);
                self.locals.truncate(mark);
                unit(self);
                return;
            }
            EK::Loop(body) => {
                self.line("for (;;) {");
                self.loop_body(body);
                unit(self);
                return;
            }
            // (from the function being written: an expression around it is written as statements before it, as for `?`)
            EK::Return(x) => {
                match x {
                    None => self.line("return;"),
                    Some(x) if Self::complex(x) => {
                        // (assigned first: a statement with no value still gives `()`, which is `undefined`)
                        let t = self.fresh();
                        self.line(&format!("let {t};"));
                        self.stmt_expr(x, &Dest::Assign(t.clone()));
                        self.line(&format!("return {t};"));
                    }
                    Some(x) => {
                        let v = self.expr(x);
                        self.line(&format!("return {v};"));
                    }
                }
                return;
            }
            EK::Break => return self.line("break;"),
            EK::Continue => return self.line("continue;"),
            _ => {}
        }
        match &e.kind {
            EK::Block(stmts, tail) => {
                let mark = self.locals.len();
                for s in stmts {
                    match s {
                        Stmt::Let(p, _, x) => self.let_(p, x),
                        Stmt::LetMut(n, _, x) => {
                            // (the initializer sees the names before this one)
                            if Self::complex(x) {
                                let js = self.reserve(n);
                                self.line(&format!("let {js};"));
                                self.stmt_expr(x, &Dest::Assign(js.clone()));
                                self.push_local(n, &js);
                            } else {
                                let v = self.expr(x);
                                let js = self.bind(n);
                                self.line(&format!("let {js} = {v};"));
                            }
                        }
                        Stmt::Expr(x) => self.stmt_expr(x, &Dest::Discard),
                    }
                }
                match tail {
                    Some(t) => self.stmt_expr(t, d),
                    None => {
                        if let Dest::Assign(t) = d {
                            self.line(&format!("{t} = undefined;"));
                        }
                    }
                }
                self.locals.truncate(mark);
            }
            EK::If(c, t, el) if Self::complex(e) || matches!(d, Dest::Discard) => {
                let c = self.expr(c);
                self.line(&format!("if ({c}) {{"));
                self.ind += 1;
                self.stmt_expr(t, d);
                self.ind -= 1;
                let mut el = el.as_deref();
                while let Some(x) = el {
                    // (a condition with a `?` is written before its `if`: inside the `else`)
                    if let EK::If(c2, t2, el2) = &x.kind
                        && !has_try(c2)
                    {
                        let c2 = self.expr(c2);
                        self.line(&format!("}} else if ({c2}) {{"));
                        self.ind += 1;
                        self.stmt_expr(t2, d);
                        self.ind -= 1;
                        el = el2.as_deref();
                    } else {
                        self.line("} else {");
                        self.ind += 1;
                        self.stmt_expr(x, d);
                        self.ind -= 1;
                        el = None;
                    }
                }
                self.line("}");
            }
            EK::Match(s, arms) => {
                // (an arm's bindings get names of their own, so they never hide the subject)
                // (a guard may assign the local: the arms after it test the value matched, kept first)
                let guarded = arms.iter().any(|a| a.guard.is_some());
                let sty = self.ty(s.id);
                let subj = match &s.kind {
                    EK::Var(n) if matches!(self.info.callee.get(&s.id), Some(Callee::Local)) && !guarded && !self.copies.contains(&s.id) => self.local(n),
                    _ => {
                        let t = self.fresh();
                        let v = self.expr(s);
                        self.line(&format!("const {t} = {v};"));
                        t
                    }
                };
                // (a guard that fails goes on to the next arms: each arm is an `if` of its own in a block the taken
                // one leaves)
                if arms.iter().any(|a| a.guard.is_some()) {
                    let label = format!("$m{}", {
                        self.tmp += 1;
                        self.tmp
                    });
                    self.line(&format!("{label}: {{"));
                    self.ind += 1;
                    for (k, a) in arms.iter().enumerate() {
                        let conds = self.pat_cond(&a.pat, &subj, &sty);
                        // (the last arm without a guard needs no test: the match is exhaustive)
                        let open = !(conds.is_empty() || k + 1 == arms.len() && a.guard.is_none());
                        if open {
                            self.line(&format!("if ({}) {{", conds.join(" && ")));
                            self.ind += 1;
                        }
                        let mark = self.locals.len();
                        let mut binds = vec![];
                        self.pat_binds(&a.pat, &subj, &sty, &mut binds);
                        for (n, v) in binds {
                            let js = self.bind(&n);
                            self.line(&format!("const {js} = {v};"));
                        }
                        let guarded = if let Some(g) = &a.guard {
                            let g = self.expr(g);
                            self.line(&format!("if ({}) {{", unparen(&g)));
                            self.ind += 1;
                            true
                        } else {
                            false
                        };
                        self.stmt_expr(&a.body, d);
                        // (a body written as `return` may still write nothing, `{}`: the block is left either way)
                        let ends = !guarded && !open;
                        if !ends {
                            self.line(&format!("break {label};"));
                        }
                        if guarded {
                            self.ind -= 1;
                            self.line("}");
                        }
                        self.locals.truncate(mark);
                        if open {
                            self.ind -= 1;
                            self.line("}");
                        }
                        if ends {
                            break;
                        }
                    }
                    self.ind -= 1;
                    self.line("}");
                    return;
                }
                let mut opened = false;
                for (k, Arm { pat: p, body, .. }) in arms.iter().enumerate() {
                    let last = k + 1 == arms.len();
                    let conds = self.pat_cond(p, &subj, &sty);
                    if k == 0 && !(conds.is_empty() || last) {
                        opened = true;
                    }
                    let head = if conds.is_empty() || last {
                        if k == 0 { None } else { Some("} else {".to_string()) }
                    } else {
                        Some(format!("{}if ({}) {{", if k == 0 { "" } else { "} else " }, conds.join(" && ")))
                    };
                    let open = head.is_some();
                    if let Some(h) = head {
                        self.line(&h);
                        self.ind += 1;
                    }
                    let mark = self.locals.len();
                    let mut binds = vec![];
                    self.pat_binds(p, &subj, &sty, &mut binds);
                    for (n, v) in binds {
                        let js = self.bind(&n);
                        self.line(&format!("const {js} = {v};"));
                    }
                    self.stmt_expr(body, d);
                    self.locals.truncate(mark);
                    if open {
                        self.ind -= 1;
                    }
                    if conds.is_empty() || last {
                        break;
                    }
                }
                // (closed only if the first arm opened an `if`: a lone or irrefutable first arm opens nothing)
                if opened {
                    self.line("}");
                }
            }
            _ => {
                let v = self.expr(e);
                match d {
                    Dest::Discard if v == "undefined" => {}
                    _ => self.assign(d, v),
                }
            }
        }
    }

    fn let_(&mut self, p: &Pat, x: &Expr) {
        if Self::complex(x) {
            // (the initializer sees the names before this `let`: the new name is in scope after it)
            let t = match p {
                Pat::Bind(n, _) => self.reserve(n),
                _ => self.fresh(),
            };
            self.line(&format!("let {t};"));
            self.stmt_expr(x, &Dest::Assign(t.clone()));
            if let Pat::Bind(n, _) = p {
                self.push_local(n, &t);
            } else {
                self.destructure(p, &t);
            }
            return;
        }
        let v = self.expr(x);
        match p {
            Pat::Wild => self.line(&format!("{v};")),
            _ => self.destructure(p, &v),
        }
    }

    /// `const { a, b } = v;`
    fn destructure(&mut self, p: &Pat, v: &str) {
        let mut nulls = vec![];
        let lhs = self.pat_lhs(p, &mut nulls);
        self.line(&format!("const {lhs} = {v};"));
        for (n, t) in nulls {
            self.line(&format!("const {n} = {t} ?? undefined;"));
        }
    }

    /// `x`, the field `f` of a value of type `t`: a `null` TS may hold there is `undefined`
    fn unnull(&self, x: String, t: &Ty, v: &str, f: &str) -> String {
        let Ty::Named(n, _) = t else { return x };
        if !self.info.nulls.is_empty() && self.info.nulls.contains(&(n.clone(), v.into(), f.into())) { format!("({x} ?? undefined)") } else { x }
    }

    /// An irrefutable pattern as a JS binding target (`[a, b]`). `nulls`: the names of fields TS may hold a `null` in,
    /// and what holds each as it is
    /// Does `p` name a field that TS may hold a `null` in
    fn reads_null(&self, p: &Pat) -> bool {
        match p {
            Pat::Record(r, fs, _, _) => fs.iter().any(|(f, p)| self.info.nulls.contains(&(r.clone(), String::new(), f.clone())) || self.reads_null(p)),
            Pat::Tuple(ps) => ps.iter().any(|p| self.reads_null(p)),
            _ => false,
        }
    }

    fn pat_lhs(&mut self, p: &Pat, nulls: &mut Vec<(String, String)>) -> String {
        match p {
            Pat::Bind(n, _) => self.bind(n),
            Pat::Tuple(ps) => format!("[{}]", ps.iter().map(|p| if matches!(p, Pat::Wild) { String::new() } else { self.pat_lhs(p, nulls) }).collect::<Vec<_>>().join(", ")),
            Pat::Record(rec, fs, _, _) => {
                let plain = |f: &str| !f.is_empty() && f.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$') && !f.starts_with(|c: char| c.is_ascii_digit());
                let parts: Vec<String> = fs
                    .iter()
                    .filter(|f| !matches!(f.1, Pat::Wild))
                    .map(|(f, p)| {
                        let mut lhs = self.pat_lhs(p, nulls);
                        if matches!(p, Pat::Bind(..)) && self.info.nulls.contains(&(rec.clone(), String::new(), f.clone())) {
                            let t = self.fresh();
                            nulls.push((std::mem::replace(&mut lhs, t.clone()), t));
                        }
                        let key = if plain(f) { f.clone() } else { js_str(f) };
                        if lhs == key { lhs } else { format!("{key}: {lhs}") }
                    })
                    .collect();
                format!("{{ {} }}", parts.join(", "))
            }
            _ => self.fresh(),
        }
    }

    /// `en` is the prelude's `Option` (see [`is_option`])
    fn option_enum(&self, en: &str) -> bool {
        en == "Option" && self.info.enums[en].params.len() == 1
    }

    /// The types of the fields of variant `v`, of a value of type `t`
    fn variant_tys(&self, en: &str, v: &str, t: &Ty) -> Vec<Ty> {
        let e = &self.info.enums[en];
        let targs: &[Ty] = if let Ty::Named(_, a) = t { a } else { &[] };
        let m: HashMap<String, Ty> = e.params.iter().cloned().zip(targs.iter().cloned()).collect();
        e.variants.iter().find(|x| x.0 == v).map_or(vec![], |x| x.1.iter().map(|t| crate::check::subst_named(t, &m)).collect())
    }

    /// The type of field `f` of a value of the record type `t`
    fn field_ty(&self, rec: &str, f: &str, t: &Ty) -> Ty {
        let Some(r) = self.info.records.get(rec) else { return Ty::Unit };
        let targs: &[Ty] = if let Ty::Named(_, a) = t { a } else { &[] };
        let m: HashMap<String, Ty> = r.params.iter().cloned().zip(targs.iter().cloned()).collect();
        r.fields.iter().find(|x| x.0 == f).map_or(Ty::Unit, |x| crate::check::subst_named(&x.1, &m))
    }

    /// The tests that say `s`, of type `t`, is `p`'s
    fn pat_cond(&mut self, p: &Pat, s: &str, t: &Ty) -> Vec<String> {
        match p {
            Pat::Wild | Pat::Bind(..) => vec![],
            Pat::Lit(l, id) => vec![format!("{s} === {}", lit(l, self.num(*id)))],
            Pat::Tuple(ps) => ps.iter().enumerate().flat_map(|(k, p)| self.pat_cond(p, &format!("{s}[{k}]"), &tuple_ty(t, k))).collect(),
            Pat::Variant(_, v, subs, _) => {
                let en = &self.info.variant_of[v].clone();
                let ts = self.variant_tys(en, v, t);
                if self.option_enum(&en) {
                    let [sub] = &subs[..] else { return vec![format!("{s} == null")] };
                    let mut c = vec![format!("{s} != null")];
                    if !matches!(sub, Pat::Wild | Pat::Bind(..)) {
                        let x = self.unsome(s.to_string(), &ts[0]);
                        c.extend(self.pat_cond(sub, &x, &ts[0]));
                    }
                    return c;
                }
                if self.string_enum(en) {
                    return vec![format!("{s} === {}", self.tag_js(en, v))];
                }
                let mut c = vec![format!("{s}.{} === {}", self.tag_key(en), self.tag_js(en, v))];
                for (k, sp) in subs.iter().enumerate() {
                    c.extend(self.pat_cond(sp, &format!("{s}.{}", self.field_key(en, v, k)), &ts[k]));
                }
                c
            }
            Pat::Record(n, fs, _, _) => fs.iter().flat_map(|(f, p)| self.pat_cond(p, &format!("{s}{}", member(f)), &self.field_ty(n, f, t))).collect(),
            Pat::Or(alts) => {
                let cs: Vec<Vec<String>> = alts.iter().map(|a| self.pat_cond(a, s, t)).collect();
                if cs.iter().any(|c| c.is_empty()) {
                    return vec![];
                }
                vec![format!("({})", cs.iter().map(|c| if c.len() == 1 { c[0].clone() } else { format!("({})", c.join(" && ")) }).collect::<Vec<_>>().join(" || "))]
            }
        }
    }

    fn pat_binds(&mut self, p: &Pat, s: &str, t: &Ty, out: &mut Vec<(String, String)>) {
        match p {
            Pat::Bind(n, _) => out.push((n.clone(), s.to_string())),
            Pat::Tuple(ps) => {
                for (k, p) in ps.iter().enumerate() {
                    self.pat_binds(p, &format!("{s}[{k}]"), &tuple_ty(t, k), out);
                }
            }
            Pat::Variant(_, v, subs, _) => {
                let en = self.info.variant_of[v].clone();
                let ts = self.variant_tys(&en, v, t);
                if self.option_enum(&en) {
                    if let [sub @ (Pat::Bind(..) | Pat::Tuple(_) | Pat::Variant(..) | Pat::Or(_) | Pat::Record(..))] = &subs[..] {
                        let x = self.unsome(s.to_string(), &ts[0]);
                        self.pat_binds(sub, &x, &ts[0], out);
                    }
                    return;
                }
                for (k, p) in subs.iter().enumerate() {
                    let key = self.field_key(&en, v, k);
                    let x = format!("{s}.{key}");
                    let x = if matches!(p, Pat::Bind(..)) { self.unnull(x, t, v, &key) } else { x };
                    self.pat_binds(p, &x, &ts[k], out);
                }
            }
            Pat::Record(n, fs, _, _) => {
                for (f, p) in fs {
                    let x = format!("{s}{}", member(f));
                    let x = if matches!(p, Pat::Bind(..)) { self.unnull(x, t, "", f) } else { x };
                    self.pat_binds(p, &x, &self.field_ty(n, f, t), out);
                }
            }
            // (a name of an `|` is where the alternative that matched has it: `s._0` for both of `A(x) | B(x)`, or
            // `cond ? s._0 : s._1`)
            Pat::Or(alts) => {
                let per: Vec<Vec<(String, String)>> = alts
                    .iter()
                    .map(|a| {
                        let mut b = vec![];
                        self.pat_binds(a, s, t, &mut b);
                        b
                    })
                    .collect();
                for (n, _) in per[0].clone() {
                    let paths: Vec<String> = per.iter().map(|b| b.iter().find(|x| x.0 == n).map_or("undefined".into(), |x| x.1.clone())).collect();
                    if paths.iter().all(|p| *p == paths[0]) {
                        out.push((n, paths[0].clone()));
                        continue;
                    }
                    let mut v = paths.last().unwrap().clone();
                    for (a, p) in alts.iter().zip(&paths).rev().skip(1) {
                        let c = self.pat_cond(a, s, t);
                        let c = if c.is_empty() { "true".to_string() } else { c.join(" && ") };
                        v = format!("({c}) ? {p} : {v}");
                    }
                    out.push((n, v));
                }
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------ expressions

    /// An expression as an operand of a member access, a call or a unary operator (parenthesized unless atomic)
    fn operand(&mut self, e: &Expr) -> String {
        let s = self.expr(e);
        if self.js_prec(e, &s) >= 17 { s } else { format!("({s})") }
    }

    /// An operand of a binary operator of precedence `p` (`right`: the right side, which needs parentheses at
    /// the same precedence too)
    fn bin_operand(&mut self, e: &Expr, p: u8, right: bool) -> String {
        let s = self.expr(e);
        let q = self.js_prec(e, &s);
        if q > p || (q == p && !right) { s } else { format!("({s})") }
    }

    /// The JS precedence of what `e` was written as (MDN's table: 17 member/call, 14 unary, 13 `*`, 12 `+`,
    /// 11 shifts, 10 relational, 9 equality, 6 `|`, 5 `&&`, 4 `||`, 2 `?:` and arrows)
    fn js_prec(&self, e: &Expr, s: &str) -> u8 {
        let atom = |s: &str| !s.is_empty() && !s.starts_with('-') && s.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '$' || c == '.' || c == '"');
        if atom(s) || (s.starts_with('(') && s.ends_with(')') && balanced(&s[1..s.len() - 1])) {
            return 20;
        }
        match &e.kind {
            // (`Some(x)` is `x`)
            EK::Call(f, a) if matches!(self.info.callee.get(&f.id), Some(Callee::Variant(en)) if self.option_enum(en)) => self.js_prec(&a[0], s),
            EK::Var(_) | EK::Path(..) | EK::Call(..) | EK::Method(..) | EK::Field(..) | EK::Array(_) | EK::Tuple(_) | EK::Record(..) | EK::Jsx(_) | EK::Interp(..) => 17,
            EK::Lit(Lit::Int(n)) if *n < 0 => 14,
            EK::Lit(_) => 20,
            EK::Un(..) if s.ends_with("| 0") => 6,
            EK::Un(..) if s.ends_with(">>> 0") => 11,
            EK::Un(..) => if single_call(s) { 17 } else { 14 },
            EK::Bin(op, ..) => {
                if s.ends_with(") | 0") {
                    6
                } else if s.ends_with(">>> 0") {
                    11
                } else if single_call(s) {
                    17
                } else {
                    bin_prec(op)
                }
            }
            EK::Cast(x, _) => {
                if s.ends_with("| 0") {
                    6
                } else if s.ends_with(">>> 0") {
                    11
                } else if single_call(s) {
                    17
                } else {
                    // (a cast that writes nothing: its operand's own precedence)
                    self.js_prec(x, s)
                }
            }
            _ => 2,
        }
    }

    /// The function is a generator: it performs (and does not handle) an effect that is not direct
    fn generator(&self, name: &str) -> bool {
        self.info.effects.get(name).is_some_and(|es| es.iter().any(|e| !self.info.direct.contains(e)))
    }

    /// A tail-resumptive handler: the arms are plain functions that `$perform` calls, `k(x)` in an arm is `x`, and
    /// the body runs as a plain function under the handler
    fn direct_handle(&mut self, body: &Expr, arms: &[HArm]) -> String {
        self.helpers.insert("$perform");
        let saved = (std::mem::take(&mut self.out), self.ind, std::mem::take(&mut self.conts), std::mem::take(&mut self.dconts), self.gen_, std::mem::replace(&mut self.arm_tail, false));
        self.gen_ = false;
        let pad = "  ".repeat(saved.1);
        let mut parts = vec![];
        for a in arms {
            self.ind = saved.1 + 1;
            let mark = self.locals.len();
            let ps: Vec<String> = (0..a.pats.len()).map(|i| format!("$a{i}")).collect();
            let mut binds = vec![];
            let ots = self.variant_tys(&self.info.variant_of[&a.variant], &a.variant, &Ty::Unit);
            for (i, p) in a.pats.iter().enumerate() {
                self.pat_binds(p, &format!("$a{i}"), ots.get(i).unwrap_or(&Ty::Unit), &mut binds);
            }
            for (n, v) in binds {
                let js = self.bind(&n);
                self.line(&format!("const {js} = {v};"));
            }
            self.dconts.push(a.k.clone());
            self.stmt_expr(&a.body, &Dest::Return);
            self.dconts.pop();
            self.locals.truncate(mark);
            let b = std::mem::take(&mut self.out);
            // (a computed key: an operation named `__proto__` is an own property, not the table's prototype)
            parts.push(format!("[{}]: ({}) => {{\n{b}{pad}}}", js_str(&a.variant), ps.join(", ")));
        }
        self.ind = saved.1 + 1;
        self.dconts.clear();
        self.stmt_expr(body, &Dest::Return);
        let b = std::mem::take(&mut self.out);
        (self.out, self.ind, self.conts, self.dconts, self.gen_, self.arm_tail) = saved;
        // (a null prototype: an operation named like an Object method, `toString`, must not find an inherited one)
        format!("$handleD({{ __proto__: null, {} }}, () => {{\n{b}{pad}}})", parts.join(", "))
    }

    fn iife(&mut self, e: &Expr) -> String {
        // (a `?` inside returns from the function being written: the expression is written as statements before
        // the one it is in, into a temporary, not as a function of its own)
        if has_try(e) {
            let v = self.fresh();
            self.line(&format!("let {v};"));
            self.stmt_expr(e, &Dest::Assign(v.clone()));
            return v;
        }
        if let Some(pos) = loop_exit(e) {
            self.errors.push((pos, "`break` / `continue` here would have to leave a function in the JS output: move this `if` / `match` into a statement of its own (`let v = if ..;`)".into()));
        }
        let save = (std::mem::take(&mut self.out), self.ind, std::mem::replace(&mut self.arm_tail, false));
        self.ind = 1;
        let boxed = !self.gen_ && awaits(e);
        if boxed {
            // (assigned, then returned in a box: see below)
            let v = self.fresh();
            self.line(&format!("let {v};"));
            self.stmt_expr(e, &Dest::Assign(v.clone()));
            self.line(&format!("return [{v}];"));
        } else {
            self.stmt_expr(e, &Dest::Return);
        }
        let body = std::mem::replace(&mut self.out, save.0);
        self.ind = save.1;
        self.arm_tail = save.2;
        let pad = "  ".repeat(self.ind);
        let body: String = body.lines().map(|l| format!("{pad}{l}\n")).collect();
        if self.gen_ {
            format!("(yield* (function* () {{\n{body}{pad}}})())")
        } else if boxed {
            // (an `await` inside: the function is async, and its Promise is awaited where it stands. The value is
            // boxed: a Promise the expression gives would be adopted by the async function and come out awaited)
            format!("(await (async () => {{\n{body}{pad}}})())[0]")
        } else {
            format!("(() => {{\n{body}{pad}}})()")
        }
    }

    /// A method of the standard library (beyond the first ones): `recv` is the receiver's JS, the arguments are
    /// evaluated after it, in order
    fn std_method(&mut self, e: &Expr, on: crate::check::On, m: &str, recv: String, args: &[Expr]) -> String {
        use crate::check::On;
        let h = |js: &mut Js, name: &'static str| {
            js.helpers.insert(name);
            name
        };
        let a: Vec<String> = self.seq(&args.iter().collect::<Vec<_>>());
        let t = self.num(e.id);
        // (what an `Option` this gives holds, an element's or a map's value)
        let el = match self.ty(e.id) {
            Ty::Named(_, a) if is_option(&self.ty(e.id)) => a[0].clone(),
            _ => Ty::Unit,
        };
        let fround = |s: String| if t == Ty::F32 { format!("Math.fround({s})") } else { s };
        match (on, m) {
            (On::Array, "get") => format!("{}({recv}, {})", self.option_helper(&el, "$get", "$n_get"), a[0]),
            (On::Array, "first") => format!("{}({recv}, 0)", self.option_helper(&el, "$get", "$n_get")),
            (On::Array, "last") => format!("{}({recv})", self.option_helper(&el, "$last", "$n_last")),
            (On::Array | On::Str, "is_empty") => format!("({recv}.length === 0)"),
            (On::Array | On::Str, "slice") => format!("{recv}.slice({}, {})", a[0], a[1]),
            (On::Array, "reverse") => format!("[...{recv}].reverse()"),
            (On::Array, "includes" | "index_of") => {
                let name = h(self, if m == "includes" { "$includes" } else { "$index_of" });
                let el = self.info.deep_eq.get(&e.id).cloned().map(|t| subst_ty(&t, &self.subst));
                match el.and_then(|t| self.eq_fn(&t)) {
                    Some(f) => format!("{name}({recv}, {}, {f})", a[0]),
                    None => format!("{name}({recv}, {})", a[0]),
                }
            }
            (On::Array, "find" | "find_index") => {
                let name = if m == "find" { self.option_helper(&el, "$find", "$n_find") } else { h(self, "$find_index") };
                let f = self.adapt(&args[0], a[0].clone(), 1);
                format!("{name}({recv}, {f})")
            }
            (On::Array, "flat_map") => format!("{recv}.flatMap({})", self.adapt(&args[0], a[0].clone(), 1)),
            (On::Array, "sort") => format!("[...{recv}].sort({})", h(self, "$cmp")),
            (On::Array, _) => format!("[...{recv}].sort({})", self.adapt(&args[0], a[0].clone(), 2)),
            (On::Str, "to_lower") => format!("{recv}.toLowerCase()"),
            (On::Str, "starts_with") => format!("{recv}.startsWith({})", a[0]),
            (On::Str, "ends_with") => format!("{recv}.endsWith({})", a[0]),
            (On::Str, "index_of") => format!("{}({recv}, {})", h(self, "$s_index_of"), a[0]),
            (On::Str, "replace") => format!("{}({recv}, {}, {})", h(self, "$replace"), a[0], a[1]),
            (On::Str, "repeat") => format!("{recv}.repeat({})", a[0]),
            (On::Str, "trim_start") => format!("{recv}.trimStart()"),
            (On::Str, "trim_end") => format!("{recv}.trimEnd()"),
            (On::Str, "chars") => format!("Array.from({recv})"),
            (On::Str, "to_i32") => format!("{}({recv})", h(self, "$to_i32")),
            (On::Str, _) => format!("{}({recv})", h(self, "$to_f64")),
            (On::Float, "ceil") => format!("Math.ceil({})", unparen(&recv)),
            (On::Float, "trunc") => format!("Math.trunc({})", unparen(&recv)),
            (On::Float, "is_nan") => format!("Number.isNaN({})", unparen(&recv)),
            (On::Float, "pow") => fround(format!("Math.pow({}, {})", unparen(&recv), a[0])),
            (On::Float, "atan2") => fround(format!("Math.atan2({}, {})", unparen(&recv), a[0])),
            (On::Float, _) => {
                let f = if m == "ln" { "log" } else { m };
                fround(format!("Math.{f}({})", unparen(&recv)))
            }
            (On::Int, "abs") if t == Ty::I64 => format!("{}({recv})", h(self, "$abs_i64")),
            (On::Int, "abs") => format!("(Math.abs({}) | 0)", unparen(&recv)),
            (On::Int, "min" | "max") if t == Ty::I64 => format!("{}({recv}, {})", h(self, if m == "min" { "$min_big" } else { "$max_big" }), a[0]),
            (On::Int, "min") => format!("Math.min({}, {})", unparen(&recv), a[0]),
            (On::Int, "max") => format!("Math.max({}, {})", unparen(&recv), a[0]),
            // (a new collection for each change, unless the local is not seen elsewhere: then in place, as `push`)
            (On::Map | On::Set, "len") => format!("{recv}.size"),
            (On::Map | On::Set, "is_empty") => format!("({recv}.size === 0)"),
            (On::Map, "get") if plain(&el) => format!("{recv}.get({})", a[0]),
            (On::Map, "get") => format!("{}({recv}, {})", h(self, "$n_m_get"), a[0]),
            (On::Map, "contains_key") | (On::Set, "contains") => format!("{recv}.has({})", a[0]),
            (On::Map, "insert") if self.inplace.contains(&e.id) => format!("{recv}.set({}, {})", a[0], a[1]),
            (On::Map, "insert") => format!("new Map({recv}).set({}, {})", a[0], a[1]),
            (On::Set, "insert") if self.inplace.contains(&e.id) => format!("{recv}.add({})", a[0]),
            (On::Set, "insert") => format!("new Set({recv}).add({})", a[0]),
            (On::Map | On::Set, "remove") if self.inplace.contains(&e.id) && !matches!(&e.kind, EK::Method(r, ..) if matches!(r.kind, EK::Method(..))) => format!("({recv}.delete({}), {recv})", a[0]),
            (On::Map, "remove") => format!("{}({recv}, {})", h(self, "$m_remove"), a[0]),
            (On::Set, "remove") => format!("{}({recv}, {})", h(self, "$s_remove"), a[0]),
            (On::Map, "keys") => format!("[...{recv}.keys()]"),
            (On::Map | On::Set, "values") => format!("[...{recv}.values()]"),
            (On::Map, _) => format!("[...{recv}]"),
            (On::Set, _) => unreachable!(),
            (On::Int, _) => match t {
                Ty::I64 => format!("{}({recv}, {})", h(self, "$pow_i64"), a[0]),
                Ty::U32 => format!("({}({recv}, {}) >>> 0)", h(self, "$pow_i32"), a[0]),
                _ => format!("{}({recv}, {})", h(self, "$pow_i32"), a[0]),
            },
        }
    }

    fn num(&self, id: Id) -> Ty {
        subst_ty(&self.info.num.get(&id).cloned().unwrap_or(Ty::F64), &self.subst)
    }

    /// The type of expression `id` (in this instance). One the checker did not say is `Unit`: not [`plain`]
    fn ty(&self, id: Id) -> Ty {
        self.info.ty.get(&id).map_or(Ty::Unit, |t| subst_ty(t, &self.subst))
    }

    /// `Some(x)`, for an `x` of type `t`
    fn some(&mut self, x: String, t: &Ty) -> String {
        if plain(t) { x } else { self.help("$some", &x) }
    }

    /// The value in the `Option<t>` `o`, which is not `None`
    fn unsome(&mut self, o: String, t: &Ty) -> String {
        if plain(t) { o } else { self.help("$unsome", &o) }
    }

    /// The helper that reads or makes an `Option<t>`: `o`, or `n` for one whose value may be in a box
    fn option_helper(&mut self, t: &Ty, o: &'static str, n: &'static str) -> &'static str {
        self.helper_name(if plain(t) { o } else { n })
    }

    /// (`targs`: the types of the values `args`)
    fn variant_value(&mut self, en: &str, v: &str, args: Vec<String>, targs: &[Ty]) -> String {
        if self.option_enum(en) {
            return match args.into_iter().next() {
                Some(x) => self.some(x, targs.first().unwrap_or(&Ty::Unit)),
                None => "undefined".into(),
            };
        }
        if self.string_enum(en) {
            return self.tag_js(en, v);
        }
        // (a union read from TS: TS's own shape, `{ kind: "circle", r: 1 }`)
        let mut s = format!("{{ {}: {}", self.tag_key(en), self.tag_js(en, v));
        for (k, a) in args.iter().enumerate() {
            let _ = write!(s, ", {}: {a}", self.field_key(en, v, k));
        }
        s.push_str(" }");
        s
    }

    /// A function value passed to a builtin that calls it with extra arguments (`map` passes the index): a closure
    /// literal as is, anything else wrapped so it receives exactly its own arguments
    fn callback(&mut self, f: &Expr, arity: usize) -> String {
        let s = self.expr(f);
        self.adapt(f, s, arity)
    }

    /// The JS `s` of the function value `f`, made to take exactly `arity` arguments (see [`Js::callback`])
    fn adapt(&mut self, f: &Expr, s: String, arity: usize) -> String {
        // (a closure, or an extern's converting function, takes the arguments it names and no more)
        if matches!(f.kind, EK::Closure(..)) || matches!(self.info.callee.get(&f.id), Some(Callee::Extern(_))) && s.starts_with("($a") {
            return s;
        }
        if !s.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '$') {
            // (evaluated once, before the iteration: anything but a plain name, a member access too)
            let h = if arity == 1 { "$arity1" } else { "$arity2" };
            self.helpers.insert(h);
            return format!("{h}({s})");
        }
        let ps: Vec<String> = (0..arity).map(|k| format!("$x{k}")).collect();
        format!("({}) => {}({})", ps.join(", "), s, ps.join(", "))
    }

    fn wrap_callee(&self, s: &str) -> String {
        if s.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '$' || c == '.') { s.to_string() } else { format!("({s})") }
    }

    /// (`s`, the JS of `e`, with a mark where the engine says an error or a call in it is. What the emitter looks for at the
    /// start of a piece of JS stays in front, and what cannot fail has none)
    fn mark(&mut self, e: &Expr, s: String) -> String {
        let Some(marks) = &mut self.marks else { return s };
        if matches!(e.kind, EK::Lit(_) | EK::Var(_) | EK::Path(..)) || matches!(&e.kind, EK::Call(f, _) if matches!(self.info.callee.get(&f.id), Some(Callee::Variant(_)))) {
            return s;
        }
        let at = s.find(|c| !matches!(c, '(' | '-' | '!' | '[')).unwrap_or(s.len());
        if s[at..].starts_with(['{', '"', '`']) || s[at..].starts_with("yield") || s[at..].starts_with("new ") {
            return s;
        }
        let method = if matches!(e.kind, EK::Method(..)) { method_name(&s) } else { None };
        marks.before(&s, method.unwrap_or(at), e.pos)
    }

    /// `s`, which the function at `pos` makes
    fn mark_fn(&mut self, s: &str, pos: Pos) -> String {
        self.marks.as_mut().map_or(s.to_string(), |m| m.before(s, 0, pos))
    }

    pub fn expr(&mut self, e: &Expr) -> String {
        if Self::complex(e) {
            return self.iife(e);
        }
        let s = self.plain_expr(e);
        let s = self.mark(e, s);
        if !self.copies.contains(&e.id) {
            s
        } else if self.js_prec(e, &s) >= 17 {
            format!("{s}.slice()")
        } else {
            format!("({s}).slice()")
        }
    }

    /// An expression, not copied
    fn plain_expr(&mut self, e: &Expr) -> String {
        match &e.kind {
            EK::Lit(l) => lit(l, self.num(e.id)),
            EK::Var(n) | EK::Path(_, n) => match self.info.callee.get(&e.id).cloned() {
                Some(Callee::Variant(en)) => {
                    let nf = self.info.enums[&en].variants.iter().find(|v| v.0 == *n).map_or(0, |v| v.1.len());
                    if nf == 0 {
                        self.variant_value(&en, n, vec![], &[])
                    } else {
                        let ps: Vec<String> = (0..nf).map(|k| format!("a{k}")).collect();
                        let ts = if let Ty::Fn(ts, _) = self.ty(e.id) { ts } else { vec![] };
                        let v = self.variant_value(&en, n, ps.clone(), &ts);
                        if v.starts_with('{') { format!("({}) => ({v})", ps.join(", ")) } else { format!("({}) => {v}", ps.join(", ")) }
                    }
                }
                Some(Callee::Extern(js)) => {
                    self.note_extern(n);
                    // (as a value: a function that converts as a call does)
                    let (sig, _, _) = &self.info.externs[n];
                    let (args, ret) = (sig.args.clone(), sig.ret.clone());
                    // (a constructor is called with `new`: a function of its own)
                    let ctor = js.starts_with("new ");
                    let zsc = self.info.zsc_externs.contains_key(n);
                    if !ctor && (zsc || !needs_js_result(&ret)) {
                        return js;
                    }
                    let ps: Vec<String> = (0..args.len()).map(|k| format!("$a{k}")).collect();
                    let call = format!("{js}({})", ps.join(", "));
                    let body = if zsc { call } else { self.js_result(call, &ret) };
                    format!("({}) => {body}", ps.join(", "))
                }
                Some(Callee::Fn) => self.fn_name(e.id, n),
                Some(Callee::Range) => {
                    self.helpers.insert("$range");
                    "$range".into()
                }
                Some(Callee::Local) => self.local(n),
                _ => ident(n),
            },
            EK::Call(f, args) => {
                if let EK::Path(_, c) = &f.kind
                    && (c == "zero" || c == "one")
                    && self.info.num.contains_key(&f.id)
                {
                    let one = c == "one";
                    return match self.num(f.id) {
                        Ty::I64 => (if one { "1n" } else { "0n" }).into(),
                        _ => (if one { "1" } else { "0" }).into(),
                    };
                }
                // (a computed callee is evaluated before the arguments, as JS does)
                // (a local function an argument may assign is read first too, as JS reads it)
                let local_fn = matches!(&f.kind, EK::Var(n) if matches!(self.info.callee.get(&f.id), Some(Callee::Local)) && !self.conts.contains(n) && !self.dconts.contains(n));
                let reassigned = local_fn && args.iter().any(has_try) && args.iter().any(assigns_local);
                let callee = if matches!(f.kind, EK::Var(_) | EK::Path(..)) && !reassigned {
                    None
                } else {
                    let c = self.expr(f);
                    Some(self.pin_before(f, c, &args.iter().collect::<Vec<_>>()))
                };
                let a: Vec<String> = self.seq(&args.iter().collect::<Vec<_>>());
                if let Some(Callee::TypedCtor(el, c)) = self.info.callee.get(&f.id).cloned() {
                    let ctor = typed_js(&el);
                    return if c == "zeros" { format!("new {ctor}({})", a[0]) } else { format!("{ctor}.from({})", a[0]) };
                }
                // (checked and converted by its type: see `json_fn`)
                if let Some(Callee::Json(dec)) = self.info.callee.get(&f.id).cloned() {
                    let t = subst_ty(&self.info.json[&f.id], &self.subst);
                    return if dec {
                        let d = self.json_fn(&t, true).unwrap();
                        format!("{}({}, {d})", self.helper_name("$json_decode"), a[0])
                    } else {
                        match self.json_fn(&t, false) {
                            Some(e) => format!("JSON.stringify({e}({}))", a[0]),
                            None => format!("JSON.stringify({})", a[0]),
                        }
                    };
                }
                // (JS's own Map / Set: a pair is a `[k, v]` array, as a tuple is)
                if let Some(Callee::Coll(set, c)) = self.info.callee.get(&f.id).cloned() {
                    let ctor = if set { "Set" } else { "Map" };
                    return if c == "new" { format!("new {ctor}()") } else { format!("new {ctor}({})", a[0]) };
                }
                if let EK::Var(n) | EK::Path(_, n) = &f.kind {
                    match self.info.callee.get(&f.id).cloned() {
                        Some(Callee::Variant(en)) => {
                            let ts: Vec<Ty> = args.iter().map(|x| self.ty(x.id)).collect();
                            return self.variant_value(&en, n, a, &ts);
                        }
                        Some(Callee::Fn) if self.generator(n) => {
                            let fname = self.fn_name(f.id, n);
                            return format!("(yield* {fname}({}))", a.join(", "));
                        }
                        Some(Callee::Local) if self.dconts.contains(n) => {
                            // (tail-resumptive: the arm's value is the operation's result)
                            return if a.is_empty() { "undefined".into() } else { a[0].clone() };
                        }
                        Some(Callee::Local) if self.conts.contains(n) => {
                            let x = a.first().cloned().unwrap_or_else(|| "undefined".into());
                            return format!("(yield $resume({}, {x}))", self.local(n));
                        }
                        Some(Callee::Extern(js)) => {
                            self.note_extern(n);
                            if self.info.zsc_externs.contains_key(n) {
                                return format!("{js}({})", a.join(", "));
                            }
                            let (sig, _, _) = &self.info.externs[n];
                            let ret = sig.ret.clone();
                            return self.extern_call(a, &ret, |a| format!("{js}({})", a.join(", ")));
                        }
                        _ => {}
                    }
                }
                let f = callee.unwrap_or_else(|| self.expr(f));
                format!("{}({})", self.wrap_callee(&f), a.join(", "))
            }
            EK::Method(r, m, args) => {
                let b = self.info.builtin.get(&e.id).copied();
                // `range(a, b).fold(..)` / `.map(..)`: a counting loop, no array of indices
                if let EK::Call(f, ra) = &r.kind
                    && matches!(self.info.callee.get(&f.id), Some(Callee::Range))
                    && matches!(b, Some(Builtin::Fold | Builtin::Map))
                {
                    // (the bounds, a fold's initial value, then the function, in order)
                    let fold = b == Some(Builtin::Fold);
                    let mut ops = vec![&ra[0], &ra[1]];
                    ops.extend(args.iter());
                    let v = self.seq(&ops);
                    let (lo, hi) = (v[0].clone(), v[1].clone());
                    let fe = &args[if fold { 1 } else { 0 }];
                    let f = self.adapt(fe, v[v.len() - 1].clone(), if fold { 2 } else { 1 });
                    return if fold {
                        self.helpers.insert("$rangeFold");
                        let init = v[2].clone();
                        format!("$rangeFold({lo}, {hi}, {init}, {f})")
                    } else if let Some(el) = self.info.typed_lit.get(&e.id).cloned() {
                        // (into a typed array, as the type says)
                        self.helpers.insert("$rangeMapTo");
                        format!("$rangeMapTo({}, {lo}, {hi}, {f})", typed_js(&el))
                    } else {
                        self.helpers.insert("$rangeMap");
                        format!("$rangeMap({lo}, {hi}, {f})")
                    };
                }
                let recv = self.operand(r);
                let recv = self.pin_before(r, recv, &args.iter().collect::<Vec<_>>());
                // (a method of an extern type: called as JS's, its result converted)
                if let Some((tn, mn)) = self.info.member.get(&e.id).cloned() {
                    let (_, _, ret, js) = self.info.ext_types[&tn].methods.iter().find(|m| m.0 == mn).cloned().unwrap();
                    let a: Vec<String> = self.seq(&args.iter().collect::<Vec<_>>());
                    if let Some(p) = js.strip_suffix('=') {
                        return format!("({}{} = {}, undefined)", recv, member(p), a[0]);
                    }
                    let vals: Vec<String> = [recv].into_iter().chain(a).collect();
                    return self.extern_call(vals, &ret, |v| format!("{}{}({})", v[0], member(&js), v[1..].join(", ")));
                }
                let arg = |js: &mut Js, k: usize| js.expr(&args[k]);
                use Builtin as B;
                match b {
                    Some(B::Len) => format!("{recv}.length"),
                    Some(B::Map) => format!("{recv}.map({})", self.callback(&args[0], 1)),
                    Some(B::Filter) => format!("{recv}.filter({})", self.callback(&args[0], 1)),
                    Some(B::Any) => format!("{recv}.some({})", self.callback(&args[0], 1)),
                    Some(B::All) => format!("{recv}.every({})", self.callback(&args[0], 1)),
                    Some(B::Fold) => {
                        // (a counting loop: Array.prototype.reduce is several times slower in V8)
                        self.helpers.insert("$fold");
                        // (the initial value, then the function, in order)
                        let v = self.seq(&[&args[0], &args[1]]);
                        let f = self.adapt(&args[1], v[1].clone(), 2);
                        format!("$fold({recv}, {}, {f})", v[0])
                    }
                    // (in place onto an array no one else sees, see own::inplace_changes: amortized O(1), not a copy)
                    // (the receiver is written twice, so one that is itself a change is appended to by the helper)
                    Some(B::Push) if self.inplace.contains(&e.id) && matches!(r.kind, EK::Method(..)) => {
                        self.helpers.insert("$append");
                        format!("$append({recv}, [{}])", arg(self, 0))
                    }
                    Some(B::Push) if self.inplace.contains(&e.id) => format!("({recv}.push({}), {recv})", arg(self, 0)),
                    Some(B::Concat) if self.inplace.contains(&e.id) => {
                        self.helpers.insert("$append");
                        format!("$append({recv}, {})", arg(self, 0))
                    }
                    Some(B::Push) => format!("[...{recv}, {}]", arg(self, 0)),
                    Some(B::Concat) => format!("[...{recv}, ...{}]", self.operand(&args[0])),
                    Some(B::Join) => format!("{recv}.join({})", arg(self, 0)),
                    Some(B::ToUpper) => format!("{recv}.toUpperCase()"),
                    Some(B::Trim) => format!("{recv}.trim()"),
                    Some(B::Contains) => format!("{recv}.includes({})", arg(self, 0)),
                    Some(B::Split) => format!("{recv}.split({})", arg(self, 0)),
                    Some(B::ToString) => format!("String({})", unparen(&recv)),
                    Some(B::Floor) => format!("Math.floor({})", unparen(&recv)),
                    Some(B::Sqrt) if self.num(e.id) == Ty::F32 => format!("Math.fround(Math.sqrt({}))", unparen(&recv)),
                    Some(B::Sqrt) => format!("Math.sqrt({})", unparen(&recv)),
                    Some(B::Max) => format!("Math.max({}, {})", unparen(&recv), arg(self, 0)),
                    Some(B::Min) => format!("Math.min({}, {})", unparen(&recv), arg(self, 0)),
                    Some(B::ToArray) => format!("Array.from({recv})"),
                    Some(B::Abs) => format!("Math.abs({})", unparen(&recv)),
                    Some(B::Round) => {
                        self.helpers.insert("$round");
                        format!("$round({})", unparen(&recv))
                    }
                    Some(B::Opt("is_some")) => format!("({recv} != null)"),
                    Some(B::Opt("is_none")) => format!("({recv} == null)"),
                    Some(B::Opt(m @ ("is_ok" | "is_err"))) => format!("({recv}.TAG === {})", js_str(if m == "is_ok" { "Ok" } else { "Err" })),
                    Some(B::Opt(m)) => {
                        let rt = self.ty(r.id);
                        let inner = |t: &Ty| if let Ty::Named(_, a) = t { a[0].clone() } else { Ty::Unit };
                        let t = inner(&rt);
                        let h = match m {
                            // (`map` makes an `Option` of the function's result too)
                            "map" if is_option(&rt) && plain(&inner(&self.ty(e.id))) => self.option_helper(&t, "$o_map", "$n_map"),
                            "map" if is_option(&rt) => self.helper_name("$n_map"),
                            "and_then" if is_option(&rt) => self.option_helper(&t, "$o_map", "$n_then"),
                            "filter" => self.option_helper(&t, "$o_filter", "$n_filter"),
                            "unwrap_or" if is_option(&rt) => self.option_helper(&t, "$o_unwrap_or", "$n_unwrap_or"),
                            "unwrap_or_else" if is_option(&rt) => self.option_helper(&t, "$o_unwrap_or_else", "$n_unwrap_or_else"),
                            "ok_or" => self.option_helper(&t, "$o_ok_or", "$n_ok_or"),
                            "ok_or_else" => self.option_helper(&t, "$o_ok_or_else", "$n_ok_or_else"),
                            "map" => self.helper_name("$r_map"),
                            "and_then" => self.helper_name("$r_then"),
                            "map_err" => self.helper_name("$r_map_err"),
                            "unwrap_or" => self.helper_name("$r_unwrap_or"),
                            "unwrap_or_else" => self.helper_name("$r_unwrap_or_else"),
                            _ => self.option_helper(&t, "$r_ok", "$n_ok"),
                        };
                        let a: Vec<String> = match m {
                            "map" | "and_then" | "filter" | "map_err" => vec![self.callback(&args[0], 1)],
                            _ => args.iter().map(|x| self.expr(x)).collect(),
                        };
                        format!("{h}({})", [recv].into_iter().chain(a).collect::<Vec<_>>().join(", "))
                    }
                    Some(B::TryMap(res)) => {
                        // (`Option<Array<U>>`)
                        let u = match &self.ty(e.id) {
                            Ty::Named(_, a) if let Some(Ty::Array(u)) = a.first() => (**u).clone(),
                            _ => Ty::Unit,
                        };
                        let h = if res { self.helper_name("$try_map_r") } else { self.option_helper(&u, "$try_map_o", "$n_try_map") };
                        format!("{h}({recv}, {})", self.callback(&args[0], 1))
                    }
                    Some(B::Std(on, m)) => self.std_method(e, on, m, recv, args),
                    None => {
                        let a: Vec<String> = self.seq(&args.iter().collect::<Vec<_>>());
                        format!("{recv}.{m}({})", a.join(", "))
                    }
                }
            }
            EK::Index(x, i) => {
                self.helpers.insert("$at");
                let v = self.seq(&[x, i]);
                format!("$at({}, {})", v[0], v[1])
            }
            EK::Field(x, f) if self.info.member.contains_key(&e.id) => {
                let (tn, pn) = self.info.member[&e.id].clone();
                let (_, t, js) = self.info.ext_types[&tn].props.iter().find(|p| p.0 == pn).cloned().unwrap();
                let s = self.operand(x);
                // (a getter that throws: the receiver is evaluated outside the catch, as a call's are)
                self.extern_call(vec![s], &t, |v| format!("{}{}", v[0], member(&js)))
            }
            EK::Field(x, f) => {
                let s = self.operand(x);
                if f.parse::<usize>().is_ok() { format!("{s}[{f}]") } else { self.unnull(format!("{s}.{f}"), &self.ty(x.id), "", f) }
            }
            EK::Bin(op, l, r) => self.binary(e.id, op, l, r),
            EK::Un("!", x) => format!("!{}", self.operand(x)),
            EK::Un(_, x) => {
                if let EK::Lit(Lit::Int(n)) = &x.kind && let Some(negated) = n.checked_neg() {
                    return lit(&Lit::Int(negated), self.num(x.id));
                }
                if let EK::Lit(Lit::Float(f)) = &x.kind {
                    return if self.num(x.id) == Ty::F32 { format!("-{}", f32_lit(f)) } else { format!("-{f}") };
                }
                let v = self.operand(x);
                match self.num(e.id) {
                    Ty::I32 => format!("-{v} | 0"),
                    Ty::U32 => format!("-{v} >>> 0"),
                    Ty::I64 => format!("BigInt.asIntN(64, -{v})"),
                    _ => format!("-{v}"),
                }
            }
            EK::If(c, t, el) => {
                let c = self.bin_operand(c, 3, false);
                let t = self.bin_operand(t, 2, true);
                let el = el.as_ref().map(|x| self.bin_operand(x, 2, true)).unwrap_or("undefined".into());
                format!("{c} ? {t} : {el}")
            }
            EK::Block(_, Some(t)) => self.expr(t),
            EK::Block(_, None) => "undefined".into(),
            EK::Match(..) | EK::Assign(..) | EK::SetAt(..) | EK::While(..) | EK::For(..) | EK::Loop(_) | EK::Break | EK::Continue | EK::Return(_) => unreachable!(),
            EK::Closure(ps, body) => {
                let saved = (self.gen_, std::mem::take(&mut self.conts), std::mem::take(&mut self.dconts), std::mem::replace(&mut self.arm_tail, false));
                self.gen_ = false;
                let mark = self.locals.len();
                // (`({ id }) => id`: the `let`s that start the body and take a parameter apart are in its place)
                let mut pats: Vec<Option<&Pat>> = vec![None; ps.len()];
                let mut lets = 0;
                if let EK::Block(ss, tail) = &body.kind {
                    for (k, s) in ss.iter().enumerate() {
                        let Stmt::Let(p @ (Pat::Record(..) | Pat::Tuple(_)), None, x) = s else { break };
                        let EK::Var(n) = &x.kind else { break };
                        let Some(at) = ps.iter().position(|p| p.0 == *n).filter(|at| pats[*at].is_none() && n.trim_end_matches('_') == format!("arg{at}")) else { break };
                        let again = ss[k + 1..].iter().map(|s| match s { Stmt::Let(_, _, x) | Stmt::LetMut(_, _, x) | Stmt::Expr(x) => x }).chain(tail.as_deref()).any(|x| crate::check::mentions(x, n));
                        if again || self.reads_null(p) {
                            break;
                        }
                        pats[at] = Some(p);
                        lets = k + 1;
                    }
                }
                let mut rest;
                let body: &Expr = match &body.kind {
                    EK::Block(ss, Some(tail)) if lets > 0 && lets == ss.len() => tail,
                    EK::Block(ss, tail) if lets > 0 => {
                        rest = Expr { id: body.id, pos: body.pos, kind: EK::Break };
                        rest.kind = EK::Block(ss[lets..].to_vec(), tail.clone());
                        &rest
                    }
                    _ => body,
                };
                let ps: Vec<String> = ps
                    .iter()
                    .zip(&pats)
                    .map(|(p, pat)| match pat {
                        Some(pat) => self.pat_lhs(pat, &mut vec![]),
                        None => self.bind(&p.0),
                    })
                    .collect();
                let b = if Self::complex(body) || has_try(body) {
                    let save = (std::mem::take(&mut self.out), self.ind);
                    self.ind += 1;
                    self.stmt_expr(body, &Dest::Return);
                    let inner = std::mem::replace(&mut self.out, save.0);
                    self.ind = save.1;
                    format!("{{\n{inner}{}}}", "  ".repeat(self.ind))
                } else {
                    let b = self.expr(body);
                    if b.starts_with('{') { format!("({b})") } else { b }
                };
                (self.gen_, self.conts, self.dconts, self.arm_tail) = saved;
                self.locals.truncate(mark);
                format!("({}) => {b}", ps.join(", "))
            }
            EK::Record(_, fs, base) => {
                let mut parts = vec![];
                if let Some(b) = base {
                    let v = self.operand(b);
                    let v = self.pin_before(b, v, &fs.iter().map(|f| &f.1).collect::<Vec<_>>());
                    parts.push(format!("...{v}"));
                }
                let vs = self.seq(&fs.iter().map(|f| &f.1).collect::<Vec<_>>());
                for ((f, _), v) in fs.iter().zip(vs) {
                    parts.push(if v == *f { f.clone() } else { format!("{f}: {v}") });
                }
                format!("{{ {} }}", parts.join(", "))
            }
            EK::Array(xs) if self.info.typed_lit.contains_key(&e.id) => {
                let ctor = typed_js(&self.info.typed_lit[&e.id].clone());
                format!("new {ctor}([{}])", self.seq(&xs.iter().collect::<Vec<_>>()).join(", "))
            }
            EK::Array(xs) | EK::Tuple(xs) => format!("[{}]", self.seq(&xs.iter().collect::<Vec<_>>()).join(", ")),
            EK::Await(x) => format!("(await {})", self.bin_operand(x, 14, true)),
            // (statements before the one it is in: the value in a temporary, returned as it is when it is the
            // `Err` / `None`, whose shape does not depend on the other type argument)
            EK::Try(x) => {
                let v = self.expr(x);
                let t = self.fresh();
                self.line(&format!("const {t} = {v};"));
                if self.info.tries[&e.id] == "Option" {
                    self.line(&format!("if ({t} == null) return undefined;"));
                    let ty = self.ty(e.id);
                    return self.unsome(t, &ty);
                }
                self.line(&format!("if ({t}.TAG === \"Err\") return {t};"));
                format!("{t}._0")
            }
            EK::Async(c) => format!("async {}", self.expr(c)),
            // (a template literal: a hole writes its value as `String(..)` does, which is `to_string`'s JS)
            EK::Interp(parts, holes) => {
                let hs = self.seq(&holes.iter().collect::<Vec<_>>());
                let mut o = String::from("`");
                for (k, p) in parts.iter().enumerate() {
                    o.push_str(&template_text(p));
                    if let Some(h) = hs.get(k) {
                        let _ = write!(o, "${{{h}}}");
                    }
                }
                o.push('`');
                o
            }
            EK::Jsx(j) => self.jsx_expr(j),
            EK::Cast(x, _) => {
                let (from, to) = self.info.cast[&e.id].clone();
                let (from, to) = (subst_ty(&from, &self.subst), subst_ty(&to, &self.subst));
                let v = self.expr(x);
                let o = || if v.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '.') { v.clone() } else { format!("({v})") };
                match (&from, &to) {
                    (a, b) if a == b => v,
                    (Ty::I32 | Ty::U32 | Ty::F32, Ty::F64) => v,
                    (Ty::I32 | Ty::U32 | Ty::F64, Ty::F32) => format!("Math.fround({v})"),
                    (Ty::I64, Ty::F32) => format!("Math.fround(Number({v}))"),
                    (Ty::F32, Ty::I32) => self.help("$f64_to_i32", &v),
                    (Ty::F32, Ty::U32) => self.help("$f64_to_u32", &v),
                    (Ty::F32, Ty::I64) => self.help("$f64_to_i64", &v),
                    (Ty::I32, Ty::U32) => format!("{} >>> 0", o()),
                    (Ty::U32, Ty::I32) => format!("{} | 0", o()),
                    (Ty::I32 | Ty::U32, Ty::I64) => format!("BigInt({v})"),
                    (Ty::I64, Ty::I32) => format!("Number(BigInt.asIntN(32, {v}))"),
                    (Ty::I64, Ty::U32) => format!("Number(BigInt.asUintN(32, {v}))"),
                    (Ty::I64, Ty::F64) => format!("Number({v})"),
                    (Ty::F64, Ty::I32) => self.help("$f64_to_i32", &v),
                    (Ty::F64, Ty::U32) => self.help("$f64_to_u32", &v),
                    (Ty::F64, Ty::I64) => self.help("$f64_to_i64", &v),
                    _ => v,
                }
            }
            EK::Perform(_, v, args) => {
                let a: Vec<String> = self.seq(&args.iter().collect::<Vec<_>>());
                let en = self.info.variant_of[v].clone();
                if self.info.direct.contains(&en) {
                    self.helpers.insert("$perform");
                    return format!("$perform({})", [js_str(v)].into_iter().chain(a).collect::<Vec<_>>().join(", "));
                }
                format!("(yield {})", self.variant_value(&en, v, a, &[]))
            }
            EK::Handle(body, arms) if arms.iter().all(|a| self.info.variant_of.get(&a.variant).is_some_and(|en| self.info.direct.contains(en))) => {
                self.direct_handle(body, arms)
            }
            EK::Handle(body, arms) => {
                self.helpers.insert("$handle");
                let saved = (self.gen_, self.conts.clone(), std::mem::take(&mut self.out), self.ind, self.arm_tail);
                self.gen_ = true;
                self.arm_tail = false;
                // the body
                self.ind = saved.3 + 1;
                self.stmt_expr(body, &Dest::Return);
                let b = std::mem::take(&mut self.out);
                // the arms
                let mut ops = vec![];
                for (k, a) in arms.iter().enumerate() {
                    ops.push(js_str(&a.variant));
                    self.line(&format!("{}if ($op.TAG === {}) {{", if k == 0 { "" } else { "} else " }, js_str(&a.variant)));
                    self.ind += 1;
                    let mark = self.locals.len();
                    let mut binds = vec![];
                    let ots = self.variant_tys(&self.info.variant_of[&a.variant], &a.variant, &Ty::Unit);
                    for (i, p) in a.pats.iter().enumerate() {
                        self.pat_binds(p, &format!("$op._{i}"), ots.get(i).unwrap_or(&Ty::Unit), &mut binds);
                    }
                    for (n, v) in binds {
                        let js = self.bind(&n);
                        self.line(&format!("const {js} = {v};"));
                    }
                    let k = self.bind(&a.k);
                    self.line(&format!("const {k} = $k;"));
                    self.conts.push(a.k.clone());
                    self.arm_tail = true;
                    self.stmt_expr(&a.body, &Dest::Return);
                    self.arm_tail = false;
                    self.conts.pop();
                    self.locals.truncate(mark);
                    self.ind -= 1;
                }
                self.line("}");
                let arms_js = std::mem::take(&mut self.out);
                let pad = "  ".repeat(saved.3);
                (self.gen_, self.conts, self.out, self.ind, self.arm_tail) = saved;
                self.helpers.insert("$handle");
                let h = format!("(function* () {{\n{b}{pad}}}, [{}], function* ($op, $k) {{\n{arms_js}{pad}}})", ops.join(", "));
                if self.gen_ { format!("(yield $handle{h})") } else { format!("$run{h}") }
            }
        }
    }

    /// The comparator of `==` by content for values of type `t` (None: `===` is it). It compares the declared fields
    /// only, so it is symmetric and ignores properties a value from TS may carry beyond its type, as the wasm layer
    /// (which rebuilds the value from its fields) does; NaN is unequal to itself anywhere, as in Rust. A recursive
    /// type calls its own comparator
    fn eq_fn(&mut self, t: &Ty) -> Option<String> {
        use crate::check::subst_named;
        if let Some(f) = self.eqs.get(t) {
            return Some(f.clone());
        }
        let compound = match t {
            Ty::Array(_) | Ty::Typed(_) | Ty::Tuple(_) => true,
            Ty::Named(n, _) => self.info.records.contains_key(n) || self.info.enums.get(n).is_some_and(|e| !e.is_effect() && !self.string_enum(n)),
            _ => false,
        };
        if !compound {
            return None;
        }
        // (named before its body is written: a recursive type's comparator calls itself)
        let f = format!("$eq{}", self.eqs.len() + 1);
        self.eqs.insert(t.clone(), f.clone());
        let cmp = |js: &mut Js, t: &Ty, a: &str, b: &str| match js.eq_fn(t) {
            Some(g) => format!("{g}({a}, {b})"),
            None => format!("{a} === {b}"),
        };
        let body = match t {
            // (`None` on both sides, or the values)
            t if is_option(t) => {
                let Ty::Named(_, a) = t else { unreachable!() };
                let (x, y) = (self.unsome("a".into(), &a[0]), self.unsome("b".into(), &a[0]));
                let c = cmp(self, &a[0], &x, &y);
                format!("  return a == null || b == null ? a == b : {c};\n")
            }
            Ty::Array(e) | Ty::Typed(e) => {
                let c = cmp(self, e, "a[i]", "b[i]");
                format!("  if (a.length !== b.length) return false;\n  for (let i = 0; i < a.length; i++) if (!({c})) return false;\n  return true;\n")
            }
            Ty::Tuple(ts) => {
                let cs: Vec<String> = ts.iter().enumerate().map(|(k, t)| cmp(self, t, &format!("a[{k}]"), &format!("b[{k}]"))).collect();
                format!("  return {};\n", if cs.is_empty() { "true".into() } else { cs.join(" && ") })
            }
            Ty::Named(n, targs) if self.info.records.contains_key(n) => {
                let r = &self.info.records[n];
                let m: HashMap<String, Ty> = r.params.iter().cloned().zip(targs.iter().cloned()).collect();
                let fields: Vec<(String, Ty)> = r.fields.iter().map(|(f, t)| (f.clone(), subst_named(t, &m))).collect();
                let cs: Vec<String> = fields.iter().map(|(f, t)| cmp(self, t, &format!("a.{f}"), &format!("b.{f}"))).collect();
                format!("  return {};\n", if cs.is_empty() { "true".into() } else { cs.join(" && ") })
            }
            Ty::Named(n, targs) => {
                let e = &self.info.enums[n];
                let m: HashMap<String, Ty> = e.params.iter().cloned().zip(targs.iter().cloned()).collect();
                let vs: Vec<(String, Vec<Ty>)> = e.variants.iter().map(|(v, fs)| (v.clone(), fs.iter().map(|t| subst_named(t, &m)).collect())).collect();
                let key = self.tag_key(n);
                let n = n.clone();
                let mut s = format!("  if (a.{key} !== b.{key}) return false;\n  switch (a.{key}) {{\n");
                for (v, fs) in vs {
                    if fs.is_empty() {
                        continue;
                    }
                    let cs: Vec<String> = fs.iter().enumerate().map(|(k, t)| {
                        let f = self.field_key(&n, &v, k);
                        cmp(self, t, &format!("a.{f}"), &format!("b.{f}"))
                    }).collect();
                    let _ = writeln!(s, "    case {}: return {};", self.tag_js(&n, &v), cs.join(" && "));
                }
                s.push_str("  }\n  return true;\n");
                s
            }
            _ => unreachable!(),
        };
        let _ = write!(self.eq_defs, "function {f}(a, b) {{\n{body}}}\n\n");
        Some(f)
    }

    fn helper_name(&mut self, h: &'static str) -> &'static str {
        self.helpers.insert(h);
        h
    }

    /// The JS value of `t` is JSON's as it is (encoding it needs no conversion): no Option, Map or Set in it
    fn json_plain(&self, t: &Ty, seen: &mut Vec<Ty>) -> bool {
        use crate::check::subst_named;
        match t {
            Ty::Array(e) => self.json_plain(e, seen),
            Ty::Tuple(ts) => ts.iter().all(|t| self.json_plain(t, seen)),
            Ty::Named(n, _) if n == "Option" || n == "Map" || n == "Set" => false,
            Ty::Named(n, targs) => {
                if seen.contains(t) {
                    return true;
                }
                let (params, fields): (Vec<String>, Vec<Ty>) = match self.info.records.get(n) {
                    Some(r) => (r.params.clone(), r.fields.iter().map(|f| f.1.clone()).collect()),
                    None => {
                        let e = &self.info.enums[n];
                        (e.params.clone(), e.variants.iter().flat_map(|v| v.1.iter().cloned()).collect())
                    }
                };
                let m: HashMap<String, Ty> = params.into_iter().zip(targs.iter().cloned()).collect();
                seen.push(t.clone());
                let ok = fields.iter().all(|f| self.json_plain(&subst_named(f, &m), seen));
                seen.pop();
                ok
            }
            _ => true,
        }
    }

    /// The converter of values of `t` from JSON's (`dec`: it checks the value is `t`'s, and throws where it is not,
    /// with the path) or to JSON's (None: the value is JSON's as it is). A record is an object of its fields
    /// (others are ignored), an `Option` is `null` or the value (a field that is not there is `None`), an enum
    /// without data a string, one with data its JS value (`{ TAG, _0, .. }`), a `Map` with String keys an object
    /// (other keys: an array of `[key, value]` pairs), a `Set` an array
    fn json_fn(&mut self, t: &Ty, dec: bool) -> Option<String> {
        use crate::check::subst_named;
        if let Some(f) = self.jsons.get(&(t.clone(), dec)) {
            return Some(f.clone());
        }
        let prim = match t {
            Ty::I32 => Some("$dj_i32"),
            Ty::U32 => Some("$dj_u32"),
            Ty::F32 => Some("$dj_f32"),
            Ty::F64 => Some("$dj_f64"),
            Ty::Str => Some("$dj_str"),
            Ty::Bool => Some("$dj_bool"),
            _ => None,
        };
        if let Some(h) = prim {
            if dec {
                self.helpers.insert("$json_fail");
            }
            return dec.then(|| self.helper_name(h).to_string());
        }
        if !dec && self.json_plain(t, &mut vec![]) {
            return None;
        }
        self.helpers.insert("$json_fail");
        // (named before its body is written: a recursive type's converter calls itself)
        let f = format!("${}j{}", if dec { "d" } else { "e" }, self.jsons.len() + 1);
        self.jsons.insert((t.clone(), dec), f.clone());
        // (`x` converted by `t`, with the path `p`)
        let conv = |js: &mut Js, t: &Ty, x: &str, p: &str| match js.json_fn(t, dec) {
            Some(g) if dec => format!("{g}({x}, {p})"),
            Some(g) => format!("{g}({x})"),
            None => x.to_string(),
        };
        let object = "  if (v === null || typeof v !== \"object\" || Array.isArray(v)) $json_fail(\"an object\", v, p);\n";
        let array = |what: &str| format!("  if (!Array.isArray(v)) $json_fail(\"{what}\", v, p);\n");
        let body = match t {
            Ty::Array(e) if dec => {
                let c = conv(self, e, "x", "p + \"[\" + i + \"]\"");
                format!("{}  return v.map((x, i) => {c});\n", array("an array"))
            }
            Ty::Array(e) => format!("  return v.map((x) => {});\n", conv(self, e, "x", "")),
            Ty::Tuple(ts) => {
                let cs: Vec<String> = ts.iter().enumerate().map(|(k, t)| conv(self, t, &format!("v[{k}]"), &format!("p + \"[{k}]\""))).collect();
                if dec {
                    format!("  if (!Array.isArray(v) || v.length !== {}) $json_fail(\"an array of {}\", v, p);\n  return [{}];\n", ts.len(), ts.len(), cs.join(", "))
                } else {
                    format!("  return [{}];\n", cs.join(", "))
                }
            }
            Ty::Named(n, a) if n == "Option" && a.len() == 1 => {
                let c = conv(self, &a[0], "v", "p");
                if dec {
                    format!("  return v == null ? undefined : {c};\n")
                } else {
                    let c = conv(self, &a[0], "v", "");
                    format!("  return v == null ? null : {c};\n")
                }
            }
            Ty::Named(n, a) if n == "Map" && a.len() == 2 && !self.info.records.contains_key(n) && !self.info.enums.contains_key(n) => {
                let (k, v) = (&a[0], &a[1]);
                if *k == Ty::Str {
                    if dec {
                        let c = conv(self, v, "v[k]", "p + \".\" + k");
                        format!("{object}  const m = new Map();\n  for (const k of Object.keys(v)) m.set(k, {c});\n  return m;\n")
                    } else {
                        format!("  return Object.fromEntries(Array.from(v, ([k, x]) => [k, {}]));\n", conv(self, v, "x", ""))
                    }
                } else if dec {
                    let ck = conv(self, k, "e[0]", "p + \"[\" + i + \"][0]\"");
                    let cv = conv(self, v, "e[1]", "p + \"[\" + i + \"][1]\"");
                    format!(
                        "{}  return new Map(v.map((e, i) => {{\n    if (!Array.isArray(e) || e.length !== 2) $json_fail(\"a [key, value] pair\", e, p + \"[\" + i + \"]\");\n    return [{ck}, {cv}];\n  }}));\n",
                        array("an array of [key, value] pairs")
                    )
                } else {
                    format!("  return Array.from(v, ([k, x]) => [{}, {}]);\n", conv(self, k, "k", ""), conv(self, v, "x", ""))
                }
            }
            Ty::Named(n, a) if n == "Set" && a.len() == 1 && !self.info.records.contains_key(n) && !self.info.enums.contains_key(n) => {
                if dec {
                    let c = conv(self, &a[0], "x", "p + \"[\" + i + \"]\"");
                    format!("{}  return new Set(v.map((x, i) => {c}));\n", array("an array"))
                } else {
                    format!("  return Array.from(v, (x) => {});\n", conv(self, &a[0], "x", ""))
                }
            }
            Ty::Named(n, targs) if self.info.records.contains_key(n) => {
                let r = &self.info.records[n];
                let m: HashMap<String, Ty> = r.params.iter().cloned().zip(targs.iter().cloned()).collect();
                let fields: Vec<(String, Ty)> = r.fields.iter().map(|(f, t)| (f.clone(), subst_named(t, &m))).collect();
                let cs: Vec<String> = fields
                    .iter()
                    .map(|(f, t)| {
                        let c = conv(self, t, &own(dec, f), &format!("p + {}", js_str(&format!(".{f}"))));
                        format!("{}: {c}", json_key(f))
                    })
                    .collect();
                format!("{}  return {{ {} }};\n", if dec { object } else { "" }, cs.join(", "))
            }
            Ty::Named(n, targs) => {
                let n = n.clone();
                let e = &self.info.enums[&n];
                let m: HashMap<String, Ty> = e.params.iter().cloned().zip(targs.iter().cloned()).collect();
                let vs: Vec<(String, Vec<Ty>)> = e.variants.iter().map(|(v, fs)| (v.clone(), fs.iter().map(|t| subst_named(t, &m)).collect())).collect();
                if self.string_enum(&n) {
                    let tags: Vec<String> = vs.iter().map(|(v, _)| self.tag_js(&n, v)).collect();
                    format!("  if (typeof v !== \"string\" || ![{}].includes(v)) $json_fail({}, v, p);\n  return v;\n", tags.join(", "), js_str(&format!("one of {}", tags.join(", "))))
                } else {
                    let key = self.tag_key(&n);
                    let mut s = if dec { object.to_string() } else { String::new() };
                    let _ = writeln!(s, "  switch ({}) {{", own(dec, &key));
                    for (v, fs) in &vs {
                        let tag = self.tag_js(&n, v);
                        let mut parts = vec![format!("{}: {tag}", json_key(&key))];
                        for (k, ft) in fs.iter().enumerate() {
                            let fk = self.field_key(&n, v, k);
                            let c = conv(self, ft, &own(dec, &fk), &format!("p + {}", js_str(&format!(".{fk}"))));
                            parts.push(format!("{}: {c}", json_key(&fk)));
                        }
                        let _ = writeln!(s, "    case {tag}: return {{ {} }};", parts.join(", "));
                    }
                    s.push_str("  }\n");
                    if dec {
                        let _ = writeln!(s, "  $json_fail({}, {}, p + {});", js_str(&format!("a variant of {n}")), own(dec, &key), js_str(&format!(".{key}")));
                    }
                    s
                }
            }
            _ => unreachable!(),
        };
        let ps = if dec { "v, p" } else { "v" };
        let _ = write!(self.eq_defs, "function {f}({ps}) {{\n{body}}}\n\n");
        Some(f)
    }

    fn help(&mut self, h: &'static str, v: &str) -> String {
        self.helpers.insert(h);
        format!("{h}({v})")
    }

    /// A value JS gave (an extern's result, a property of an extern type), as zustscript's: `null` / `undefined`
    /// is `None`, and a `Result` catches what the call throws (`call` is evaluated inside the catch)
    fn js_result(&mut self, call: String, r: &Ty) -> String {
        let message = |e: &Ty| if matches!(e, Ty::Str) { "true" } else { "false" };
        match r {
            t if is_option(t) => format!("({call} ?? undefined)"),
            Ty::Named(n, a) if n == "Result" && a.len() == 2 => {
                let inner = self.js_result(call, &a[0]);
                self.helpers.insert("$catch");
                format!("$catch(() => {inner}, {})", message(&a[1]))
            }
            Ty::Named(n, a) if n == "Promise" && a.len() == 1 => match &a[0] {
                Ty::Named(m, b) if m == "Result" && b.len() == 2 => {
                    let inner = if is_option(&b[0]) {
                        self.helpers.insert("$nullable");
                        format!("{call}.then($nullable)")
                    } else {
                        call
                    };
                    self.helpers.insert("$catchP");
                    format!("$catchP(() => {inner}, {})", message(&b[1]))
                }
                t if is_option(t) => {
                    self.helpers.insert("$nullable");
                    format!("{call}.then($nullable)")
                }
                _ => call,
            },
            _ => call,
        }
    }

    /// A call of JS (`make` writes it from the values of its receiver and arguments), its result converted. When the
    /// result catches what the call throws, the values are evaluated before, where the call stands (an `await` or a
    /// `yield` in one stays in the function being written): `(($v0) => $catch(() => f($v0), true))(await p)`
    fn extern_call(&mut self, vals: Vec<String>, ret: &Ty, make: impl Fn(&[String]) -> String) -> String {
        let catches = match ret {
            Ty::Named(n, a) if n == "Result" && a.len() == 2 => true,
            Ty::Named(n, a) if n == "Promise" && a.len() == 1 => matches!(&a[0], Ty::Named(m, b) if m == "Result" && b.len() == 2),
            _ => false,
        };
        // (a property read may run a getter that throws: it is evaluated outside the catch too)
        let plain = |s: &String| s.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '$') || (s.len() >= 2 && s.starts_with('"') && s.ends_with('"') && !s[1..s.len() - 1].contains('"'));
        if !catches || vals.iter().all(plain) {
            return self.js_result(make(&vals), ret);
        }
        let ps: Vec<String> = (0..vals.len()).map(|k| format!("$v{k}")).collect();
        let inner = self.js_result(make(&ps), ret);
        format!("(({}) => {inner})({})", ps.join(", "), vals.join(", "))
    }

    fn note_extern(&mut self, n: &str) {
        if let Some((_, Some(m), js)) = self.info.externs.get(n) {
            self.imports.entry(m.clone()).or_default().insert(js_root(js).to_string());
        }
    }

    fn binary(&mut self, id: Id, op: &str, l: &Expr, r: &Expr) -> String {
        // (values with parts compare by content, as Rust's derive(PartialEq) does in the wasm layer: a comparator
        // written for the type)
        if let Some(t) = self.info.deep_eq.get(&id).cloned() {
            let t = subst_ty(&t, &self.subst);
            if let Some(f) = self.eq_fn(&t) {
                let a = self.expr(l);
                let a = self.pin_before(l, a, &[r]);
                let b = self.expr(r);
                return if op == "==" { format!("{f}({a}, {b})") } else { format!("!{f}({a}, {b})") };
            }
        }
        let t = self.num(id);
        // (operands of the wrapping forms are inside `(..)` or a call: any precedence above `|` and `,` will do)
        let p = match (&t, op) {
            (Ty::I32 | Ty::U32 | Ty::I64, "+" | "-" | "*" | "/" | "%") => if op == "+" || op == "-" { bin_prec(op) } else { 3 },
            (Ty::F32, "+" | "-" | "*" | "/" | "%") => bin_prec(op),
            _ => bin_prec(op),
        };
        let a = self.bin_operand(l, p, false);
        let a = self.pin_before(l, a, &[r]);
        let b = self.bin_operand(r, p, true);
        match op {
            "==" => return format!("{a} === {b}"),
            "!=" => return format!("{a} !== {b}"),
            "<" | "<=" | ">" | ">=" | "&&" | "||" => return format!("{a} {op} {b}"),
            _ => {}
        }
        match (t, op) {
            (Ty::I32, "+" | "-") => format!("({a} {op} {b}) | 0"),
            (Ty::I32, "*") => format!("Math.imul({a}, {b})"),
            (Ty::I32, "/") => self.help("$div_i32", &format!("{a}, {b}")),
            (Ty::I32, "%") => self.help("$rem_i32", &format!("{a}, {b}")),
            (Ty::U32, "+" | "-") => format!("({a} {op} {b}) >>> 0"),
            (Ty::U32, "*") => format!("Math.imul({a}, {b}) >>> 0"),
            (Ty::U32, "/") => self.help("$div_u32", &format!("{a}, {b}")),
            (Ty::U32, "%") => self.help("$rem_u32", &format!("{a}, {b}")),
            (Ty::I64, _) => format!("BigInt.asIntN(64, {a} {op} {b})"),
            // (f32: the f64 result rounded to f32 is exactly the f32 operation, for + - * / and %)
            (Ty::F32, _) => format!("Math.fround({a} {op} {b})"),
            _ => format!("{a} {op} {b}"),
        }
    }

    fn jsx_expr(&mut self, j: &Jsx) -> String {
        self.jsx = true;
        let tag = if j.tag.is_empty() {
            "_Fragment".to_string()
        } else if j.tag.chars().next().is_some_and(|c| c.is_uppercase()) {
            // (a component imported from another module is imported in the JS)
            self.note_extern(&j.tag);
            match self.info.externs.get(&j.tag) {
                // (an extern's JS may be another name, `UI.Badge`)
                Some((_, _, js)) => js.clone(),
                None => ident(&j.tag),
            }
        } else {
            js_str(&j.tag)
        };
        let mut props = vec![];
        let mut key = None;
        // (the attributes, then the children, in order)
        let mut all: Vec<&Expr> = j.attrs.iter().map(|a| &a.1).collect();
        all.extend(j.children.iter().filter_map(|c| match c {
            JsxChild::Expr(x) => Some(x),
            JsxChild::Text(_) => None,
        }));
        let mut vals = self.seq(&all).into_iter();
        for (a, _) in &j.attrs {
            let v = vals.next().unwrap();
            if a == "key" {
                key = Some(v);
                continue;
            }
            let k = if a.contains('-') { js_str(a) } else { a.clone() };
            props.push(format!("{k}: {v}"));
        }
        let kids: Vec<String> = j
            .children
            .iter()
            .map(|c| match c {
                JsxChild::Text(t) => js_str(t),
                JsxChild::Expr(_) => vals.next().unwrap(),
            })
            .collect();
        let f = if kids.len() > 1 { "_jsxs" } else { "_jsx" };
        match kids.len() {
            0 => {}
            1 => props.push(format!("children: {}", kids[0])),
            _ => props.push(format!("children: [{}]", kids.join(", "))),
        }
        let p = if props.is_empty() { "{}".to_string() } else { format!("{{ {} }}", props.join(", ")) };
        match key {
            Some(k) => format!("{f}({tag}, {p}, {k})"),
            None => format!("{f}({tag}, {p})"),
        }
    }
}

/// The JS typed array of an element type
pub fn typed_js(el: &Ty) -> &'static str {
    match el {
        Ty::F32 => "Float32Array",
        Ty::I32 => "Int32Array",
        _ => "Float64Array",
    }
}

/// An f32 literal: the f32 nearest to it, written as its shortest f64 text (exact in JS)
fn f32_lit(f: &str) -> String {
    // Round the decimal directly to binary32, then spell that exact value as a JS Number.
    let v = f.parse::<f32>().unwrap_or(0.0) as f64;
    if v.is_infinite() {
        // An overflowing JS numeric literal also works in scopes that bind the name Infinity.
        return if v.is_sign_negative() { "-1e400" } else { "1e400" }.into();
    }
    let s = format!("{v}");
    if s.contains('.') || s.contains('e') || s.contains("NaN") { s } else { format!("{s}.0") }
}

/// The expression is one call `f(..)` / `a.b(..)` (its last `)` closes its first `(`)
fn single_call(s: &str) -> bool {
    let Some(i) = s.find('(') else { return false };
    if i == 0 || !s[..i].chars().all(|c| c.is_alphanumeric() || c == '_' || c == '$' || c == '.') || !s.ends_with(')') {
        return false;
    }
    let mut d = 0i32;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (k, c) in s[i..].char_indices() {
        // (parentheses inside a string literal are not structure)
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '"' | '\'' => quote = Some(c),
            // (a template's text and holes nest (`${`(`}`): not scanned here. Not a single call, so the caller
            // keeps its parentheses)
            '`' => return false,
            '(' => d += 1,
            ')' => {
                d -= 1;
                if d == 0 {
                    return i + k == s.len() - 1;
                }
            }
            _ => {}
        }
    }
    false
}

/// The name an extern's JS starts from: `api` of `api.read`, `URL` of `new URL` (what a module's extern imports)
fn js_root(js: &str) -> &str {
    let js = js.strip_prefix("new ").unwrap_or(js);
    js.split('.').next().unwrap_or(js)
}

/// `(x)` → `x` (an operand written inside a call's parentheses needs none of its own)
fn unparen(s: &str) -> &str {
    match s.strip_prefix('(').and_then(|x| x.strip_suffix(')')) {
        Some(x) if balanced(x) => x,
        _ => s,
    }
}

/// A value of `t` is never `undefined`, so `Some` of it is the value itself. (An `Option` and `()` may be, and a type
/// parameter may stand for one: those go through `$some`, which boxes what `None` would be mistaken for)
fn plain(t: &Ty) -> bool {
    !is_option(t) && !matches!(t, Ty::Unit | Ty::Param(_) | Ty::Var(_))
}

/// The prelude's `Option` (a file's own type of the name has no parameter)
pub fn is_option(t: &Ty) -> bool {
    matches!(t, Ty::Named(n, a) if n == "Option" && a.len() == 1)
}

/// Does a value of `t` from JS need converting ([`Js::js_result`])
fn needs_js_result(t: &Ty) -> bool {
    match t {
        Ty::Named(n, a) if (n == "Option" && a.len() == 1) || (n == "Result" && a.len() == 2) => true,
        Ty::Named(n, a) if n == "Promise" && a.len() == 1 => needs_js_result(&a[0]),
        _ => false,
    }
}

/// `.name` (or `["data-x"]` for a JS name that is not an identifier)
fn member(js: &str) -> String {
    if !js.is_empty() && js.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$') && !js.starts_with(|c: char| c.is_ascii_digit()) { format!(".{js}") } else { format!("[{}]", js_str(js)) }
}

/// The type of part `k` of a tuple of type `t`
fn tuple_ty(t: &Ty, k: usize) -> Ty {
    if let Ty::Tuple(ts) = t { ts.get(k).cloned().unwrap_or(Ty::Unit) } else { Ty::Unit }
}

/// An assignment of a local in `e` (not in a closure: one cannot assign a local outside it)
fn assigns_local(e: &Expr) -> bool {
    match &e.kind {
        EK::Assign(..) => true,
        EK::Closure(..) | EK::Async(_) => false,
        _ => crate::check::subexprs(e).into_iter().any(assigns_local),
    }
}

/// A `?` or a `return` in `e` that is not inside a closure of its own (it returns from the function `e` is in)
pub fn has_try(e: &Expr) -> bool {
    match &e.kind {
        EK::Try(_) | EK::Return(_) => true,
        EK::Closure(..) | EK::Async(_) => false,
        _ => crate::check::subexprs(e).into_iter().any(has_try),
    }
}

/// An `await` in `e` that is not inside a closure of its own (it belongs to the function `e` is in)
fn awaits(e: &Expr) -> bool {
    match &e.kind {
        EK::Await(_) => true,
        EK::Closure(..) | EK::Async(_) => false,
        _ => crate::check::subexprs(e).into_iter().any(awaits),
    }
}

/// A `break` / `continue` in `e` that leaves a loop outside `e` (not one of its own loops, not in a closure)
fn loop_exit(e: &Expr) -> Option<Pos> {
    fn walk(e: &Expr) -> Option<Pos> {
        match &e.kind {
            EK::Break | EK::Continue => Some(e.pos),
            EK::While(..) | EK::For(..) | EK::Loop(_) | EK::Closure(..) => None,
            EK::Return(Some(x)) => walk(x),
            EK::Block(stmts, tail) => stmts
                .iter()
                .find_map(|s| match s {
                    Stmt::Let(_, _, x) | Stmt::LetMut(_, _, x) | Stmt::Expr(x) => walk(x),
                })
                .or_else(|| tail.as_deref().and_then(walk)),
            EK::If(c, t, el) => walk(c).or_else(|| walk(t)).or_else(|| el.as_deref().and_then(walk)),
            EK::Match(s, arms) => walk(s).or_else(|| arms.iter().find_map(|a| a.guard.as_ref().and_then(walk).or_else(|| walk(&a.body)))),
            EK::Assign(_, x) | EK::Un(_, x) | EK::Field(x, _) | EK::Cast(x, _) | EK::Try(x) | EK::Await(x) => walk(x),
            EK::Bin(_, a, b) | EK::Index(a, b) | EK::SetAt(_, a, b) => walk(a).or_else(|| walk(b)),
            EK::Call(f, a) => walk(f).or_else(|| a.iter().find_map(walk)),
            EK::Method(r, _, a) => walk(r).or_else(|| a.iter().find_map(walk)),
            EK::Array(xs) | EK::Tuple(xs) | EK::Interp(_, xs) => xs.iter().find_map(walk),
            EK::Record(_, fs, b) => fs.iter().find_map(|f| walk(&f.1)).or_else(|| b.as_deref().and_then(walk)),
            _ => None,
        }
    }
    walk(e)
}

fn bin_prec(op: &str) -> u8 {
    match op {
        "*" | "/" | "%" => 13,
        "+" | "-" => 12,
        "<" | "<=" | ">" | ">=" => 10,
        "==" | "!=" => 9,
        "&&" => 5,
        "||" => 4,
        _ => 2,
    }
}

fn balanced(s: &str) -> bool {
    let mut d = 0i32;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for c in s.chars() {
        // (parentheses inside a string literal are not structure: `(yield k("(")) + h(")")` is not one group)
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '"' | '\'' => quote = Some(c),
            // (a template's text and holes nest (`${`(`}`): not scanned here. Not known to be balanced, so the
            // caller keeps the parentheses and the group as they are)
            '`' => return false,
            '(' => d += 1,
            ')' => {
                d -= 1;
                if d < 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    d == 0
}

fn lit(l: &Lit, ty: Ty) -> String {
    match l {
        Lit::Int(n) if ty == Ty::I64 => format!("{n}n"),
        Lit::Int(n) => n.to_string(),
        Lit::Float(f) if ty == Ty::F32 => f32_lit(f),
        Lit::Float(f) => f.clone(),
        Lit::Str(s) => js_str(s),
        Lit::Bool(b) => b.to_string(),
        Lit::Unit => "undefined".into(),
    }
}

// ---------------------------------------------------------------- .d.ts

thread_local! {
    /// Set when `ts` renders `Ty::Jsx`: the `.d.ts` then imports `ReactElement`
    static USES_JSX: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub fn ts(t: &Ty) -> String {
    ts_as(t, As::default())
}

/// How a type is written in the source: its aliases, and the names of the parameters of its functions, which [`Ty`] does
/// not have
#[derive(Clone, Copy, Default)]
struct As<'a>(Option<(&'a TyS, &'a Info)>);

impl<'a> As<'a> {
    fn new(t: &'a TyS, info: &'a Info) -> As<'a> {
        As(Some((t, info)))
    }

    /// The parts `f` finds
    fn part(self, f: impl FnOnce(&'a TyS) -> Option<&'a TyS>) -> As<'a> {
        As(self.0.and_then(|(t, a)| Some((f(t)?, a))))
    }

    /// Type argument `k` of `n<..>`
    fn arg(self, n: &str, k: usize) -> As<'a> {
        self.part(|t| if let TyS::Name(m, ts, _) = t { ts.get(k).filter(|_| m == n) } else { None })
    }

    /// The alias it is written with, when `t` is what that stands for
    fn alias(self, t: &Ty) -> Option<String> {
        let (TyS::Name(n, args, _), info) = self.0? else { return None };
        let (params, def) = info.aliases.get(n).filter(|a| a.0.len() == args.len())?;
        // (TS's own may be `null`, which a function of ours does not take)
        if null_alias(n, info) {
            return None;
        }
        // (`Handler<number>` of TS's `Handler<E>`)
        let plain = info.ts_generic.contains_key(n).then(|| (ts_number(def), ts_number(t)));
        let (def, t) = plain.as_ref().map_or((def, t), |(d, t)| (d, t));
        let mut of = HashMap::new();
        if !fits(def, t, &mut of) || boxes(def, &of) {
            return None;
        }
        let args: Option<Vec<String>> = params.iter().zip(args).map(|(p, a)| Some(ts_as(of.get(p.as_str())?, As(Some((a, info)))))).collect();
        Some(if params.is_empty() { n.clone() } else { format!("{n}<{}>", args?.join(", ")) })
    }
}

/// `t` with its `f64`s as TS writes them
fn ts_number(t: &Ty) -> Ty {
    match t {
        Ty::F64 => Ty::Named("number".into(), vec![]),
        t => map_ty(t, &ts_number),
    }
}

/// `t` with `f` of its parts
fn map_ty(t: &Ty, f: &dyn Fn(&Ty) -> Ty) -> Ty {
    match t {
        Ty::Array(a) => Ty::Array(Box::new(f(a))),
        Ty::Tuple(ts) => Ty::Tuple(ts.iter().map(f).collect()),
        Ty::Named(n, a) => Ty::Named(n.clone(), a.iter().map(f).collect()),
        Ty::Fn(a, r) => Ty::Fn(a.iter().map(f).collect(), Box::new(f(r))),
        t => t.clone(),
    }
}

/// `t` as the `.d.ts` has it: in the arguments of a TS file's own type an `f64` is a plain `number`. TS code has a
/// `Page<number>`, and no `Page<f64>`
fn dts_ty(t: &Ty, info: &Info) -> Ty {
    match t {
        Ty::Named(n, a) if !a.is_empty() && info.ts_generic.contains_key(n) => map_ty(t, &ts_number),
        t => map_ty(t, &|t| dts_ty(t, info)),
    }
}

/// The types of the declarations, as the `.d.ts` has them ([`dts_ty`])
fn dts_info(info: &Info) -> Info {
    let mut to = info.clone();
    let all = |ts: &mut Vec<Ty>| ts.iter_mut().for_each(|t| *t = dts_ty(t, info));
    to.records.values_mut().flat_map(|r| &mut r.fields).for_each(|f| f.1 = dts_ty(&f.1, info));
    to.enums.values_mut().flat_map(|e| &mut e.variants).for_each(|v| all(&mut v.1));
    to.aliases.values_mut().for_each(|a| a.1 = dts_ty(&a.1, info));
    for f in to.fns.values_mut() {
        all(&mut f.args);
        f.ret = dts_ty(&f.ret, info);
    }
    to
}

/// Is `n` a TS file's name for a type with a `null` in it (`type Nick = string | null | undefined`)
fn null_alias(n: &str, info: &Info) -> bool {
    info.nulls.contains(&(n.into(), String::new(), String::new()))
}

/// Is `t` the type `def` with some types for its parameters (`of`)
fn fits<'a>(def: &'a Ty, t: &'a Ty, of: &mut HashMap<&'a str, &'a Ty>) -> bool {
    let all = |a: &'a [Ty], b: &'a [Ty], of: &mut HashMap<&'a str, &'a Ty>| a.len() == b.len() && a.iter().zip(b).all(|(a, b)| fits(a, b, of));
    match (def, t) {
        (Ty::Param(p), t) => *of.entry(p).or_insert(t) == t,
        (Ty::Array(a), Ty::Array(b)) | (Ty::Typed(a), Ty::Typed(b)) => fits(a, b, of),
        (Ty::Tuple(a), Ty::Tuple(b)) => all(a, b, of),
        (Ty::Named(n, a), Ty::Named(m, b)) => n == m && all(a, b, of),
        (Ty::Fn(a, r), Ty::Fn(b, s)) => all(a, b, of) && fits(r, s, of),
        (a, b) => a == b,
    }
}

/// Has `def` an `Option` of a parameter that stands for what a `Some` of boxes? (`type Maybe<T> = Option<T>` is
/// `T | undefined` in TS: `Maybe<Option<i32>>` is not)
fn boxes(def: &Ty, of: &HashMap<&str, &Ty>) -> bool {
    match def {
        Ty::Named(_, a) => is_option(def) && matches!(&a[0], Ty::Param(p) if of.get(p.as_str()).is_some_and(|t| boxable(t))) || a.iter().any(|t| boxes(t, of)),
        Ty::Array(a) => boxes(a, of),
        Ty::Tuple(ts) => ts.iter().any(|t| boxes(t, of)),
        Ty::Fn(a, r) => a.iter().chain([&**r]).any(|t| boxes(t, of)),
        _ => false,
    }
}

fn ts_as(t: &Ty, w: As) -> String {
    if let Some(s) = w.alias(t) {
        return s;
    }
    match t {
        // (branded: `i32` is `number & { __zsc_num: "i32" }`, so TS keeps integers and floats apart too)
        Ty::I32 => "i32".into(),
        Ty::U32 => "u32".into(),
        Ty::F32 => "f32".into(),
        Ty::F64 => "f64".into(),
        Ty::Typed(e) => typed_js(e).into(),
        Ty::I64 => "bigint".into(),
        Ty::Str => "string".into(),
        Ty::Bool => "boolean".into(),
        Ty::Unit => "void".into(),
        // (imported under an alias, so a user type named ReactElement does not collide)
        Ty::Jsx => {
            USES_JSX.with(|u| u.set(true));
            "$ReactElement".into()
        }
        Ty::Array(a) => format!("readonly {}[]", ts_inner(a, w.arg("Array", 0))),
        Ty::Tuple(ts_) => format!("readonly [{}]", ts_.iter().enumerate().map(|(k, t)| ts_as(t, w.part(|w| if let TyS::Tuple(ts) = w { ts.get(k) } else { None }))).collect::<Vec<_>>().join(", ")),
        Ty::Fn(a, r) => {
            let of = if let Some((TyS::Fn(a, _), _)) = w.0 { &a[..] } else { &[] };
            // (named all, or none)
            let named = of.len() == a.len() && of.iter().all(|a| !a.0.is_empty());
            let ps: Vec<String> = a
                .iter()
                .enumerate()
                .map(|(k, t)| {
                    let n = if named { ident(&of[k].0) } else { format!("a{k}") };
                    format!("{n}: {}", ts_as(t, w.part(|_| of.get(k).map(|a| &a.1))))
                })
                .collect();
            format!("({}) => {}", ps.join(", "), ts_as(r, w.part(|w| if let TyS::Fn(_, r) = w { Some(r) } else { None })))
        }
        t if is_option(t) => ts_undefined(t, &|t| ts_as(t, w.arg("Option", 0))),
        Ty::Named(n, a) if a.is_empty() => n.clone(),
        // (the built-in collections: JS's own, read-only to TS as they are immutable here)
        Ty::Named(n, a) if (n == "Map" && a.len() == 2) || (n == "Set" && a.len() == 1) => format!("Readonly{n}<{}>", a.iter().enumerate().map(|(k, t)| ts_as(t, w.arg(n, k))).collect::<Vec<_>>().join(", ")),
        t if let Some(fs) = anon_types(t) => ts_anon(&fs, &mut |f, t| {
            let of = w.part(|w| if let TyS::Rec(fs) = w { fs.iter().find(|x| x.0 == f).map(|x| &x.1) } else { None });
            // (`note?: T`: written without the `Option` it is)
            if is_option(t) && matches!(w.0, Some((TyS::Rec(fs), _)) if fs.iter().any(|x| x.0 == f && x.2)) { ts_undefined(t, &|t| ts_as(t, of)) } else { ts_as(t, of) }
        }),
        Ty::Named(n, a) => format!("{n}<{}>", a.iter().enumerate().map(|(k, t)| ts_as(t, w.arg(n, k))).collect::<Vec<_>>().join(", ")),
        Ty::Param(p) => p.clone(),
        Ty::Var(_) => "unknown".into(),
    }
}

/// An `Option<T>` in TS: `T | undefined`. Where `Some` boxes, the box too (`Some(None)` and `Some(())` are boxes)
fn ts_undefined(t: &Ty, ts: &dyn Fn(&Ty) -> String) -> String {
    let Ty::Named(_, a) = t else { unreachable!("an Option") };
    match &a[0] {
        t if boxable(t) => {
            let b = format!("{{ readonly $some: true; readonly _0: {} }}", ts_boxed(t));
            if *t == Ty::Unit { format!("{b} | undefined") } else { format!("{b} | {}", ts(t)) }
        }
        // (an alias needs no parentheses)
        t @ Ty::Fn(..) if ts(t).contains("=>") => format!("({}) | undefined", ts(t)),
        t => format!("{} | undefined", ts(t)),
    }
}

/// `Some` of every (`()`) or some (an `Option`) value of `t` is a box
pub fn boxable(t: &Ty) -> bool {
    *t == Ty::Unit || is_option(t)
}

/// What a box holds for a value of `t`: what `None` would be mistaken for
fn ts_boxed(t: &Ty) -> String {
    match t {
        Ty::Named(_, a) if boxable(&a[0]) => format!("{{ readonly $some: true; readonly _0: {} }} | undefined", ts_boxed(&a[0])),
        _ => "undefined".into(),
    }
}

/// Parameter `k` of an exported function. An `Option` can be left out, when what follows it can
fn ts_arg(name: &str, args: &[Ty], k: usize, w: As) -> String {
    format!("{name}{}: {}", if args[k..].iter().all(is_option) { "?" } else { "" }, ts_as(&args[k], w))
}

/// A record type without a name
fn ts_anon(fs: &[(String, Ty, bool)], ts: &mut dyn FnMut(&str, &Ty) -> String) -> String {
    let fs: Vec<String> = fs
        .iter()
        .map(|(f, t, o)| {
            let t = if *o { Ty::Named("Option".into(), vec![t.clone()]) } else { t.clone() };
            let s = ts(f, &t);
            ts_field(f, &t, s)
        })
        .collect();
    format!("{{ {} }}", fs.join("; "))
}

/// A record's field. An `Option` can be left out
fn ts_field(name: &str, t: &Ty, ts: String) -> String {
    format!("readonly {name}{}: {ts}", if is_option(t) { "?" } else { "" })
}

fn ts_inner(t: &Ty, w: As) -> String {
    let s = ts_as(t, w);
    // (an alias needs no parentheses)
    if matches!(t, Ty::Fn(..)) && s.contains("=>") || is_option(t) && s.contains(" | ") { format!("({s})") } else { s }
}

/// The numeric brands: (name, what it holds, the JS check of the constructor)
pub const BRANDS: &[(&str, &str, &str)] = &[
    ("i32", "a 32-bit signed integer", "Number.isInteger(x) && x >= -2147483648 && x <= 2147483647"),
    ("u32", "a 32-bit unsigned integer", "Number.isInteger(x) && x >= 0 && x <= 4294967295"),
    ("f32", "a 32-bit float", "Object.is(Math.fround(x), x)"),
    ("f64", "a 64-bit float", "typeof x === \"number\""),
];

/// `w` as a whole word in `s`
fn uses_word(s: &str, w: &str) -> bool {
    let b = s.as_bytes();
    let word = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'$';
    s.match_indices(w).any(|(k, _)| (k == 0 || !word(b[k - 1])) && b.get(k + w.len()).is_none_or(|c| !word(*c)))
}

// ---------------------------------------------------------------- the extern check (TS declarations vs zustscript)

/// A zustscript type as TS sees the JS value: numbers are `number` (no brands: TS's own declarations use `number`)
fn ts_plain(t: &Ty, named: &mut BTreeSet<String>) -> String {
    match t {
        Ty::I32 | Ty::U32 | Ty::F32 | Ty::F64 => "number".into(),
        Ty::I64 => "bigint".into(),
        Ty::Str => "string".into(),
        Ty::Bool => "boolean".into(),
        Ty::Unit => "void".into(),
        Ty::Typed(e) => typed_js(e).into(),
        Ty::Jsx => {
            named.insert("$ReactElement".into());
            "$ReactElement".into()
        }
        Ty::Array(a) => {
            let s = ts_plain(a, named);
            if matches!(**a, Ty::Fn(..)) || is_option(a) { format!("readonly ({s})[]") } else { format!("readonly {s}[]") }
        }
        Ty::Tuple(ts_) => format!("readonly [{}]", ts_.iter().map(|t| ts_plain(t, named)).collect::<Vec<_>>().join(", ")),
        Ty::Fn(a, r) => {
            let ps: Vec<String> = a.iter().enumerate().map(|(k, t)| format!("a{k}: {}", ts_plain(t, named))).collect();
            format!("({}) => {}", ps.join(", "), ts_plain(r, named))
        }
        t if is_option(t) => {
            let named = std::cell::RefCell::new(named);
            ts_undefined(t, &|t| ts_plain(t, &mut named.borrow_mut()))
        }
        t if let Some(fs) = anon_types(t) => ts_anon(&fs, &mut |_, t| ts_plain(t, named)),
        // (a local copy of the record or enum with its numbers unbranded: TS's values carry no brands)
        Ty::Named(n, a) => {
            named.insert(n.clone());
            if a.is_empty() { format!("$P_{n}") } else { format!("$P_{n}<{}>", a.iter().map(|t| ts_plain(t, named)).collect::<Vec<_>>().join(", ")) }
        }
        Ty::Param(p) => p.clone(),
        Ty::Var(_) => "unknown".into(),
    }
}

/// A type as JS hands it to (or takes it from) an extern: `T | null | undefined` for an `Option` result (`T |
/// undefined` for an argument), `T` for a `Result` (what does not throw), and so in a `Promise`
fn ts_js_side(t: &Ty, named: &mut BTreeSet<String>, ret: bool) -> String {
    match t {
        Ty::Named(n, a) if n == "Option" && a.len() == 1 => {
            let t = ts_plain(&a[0], named);
            let t = if matches!(a[0], Ty::Fn(..)) { format!("({t})") } else { t };
            format!("{t} | {}undefined", if ret { "null | " } else { "" })
        }
        Ty::Named(n, a) if ret && n == "Result" && a.len() == 2 => ts_js_side(&a[0], named, ret),
        Ty::Named(n, a) if ret && n == "Promise" && a.len() == 1 => format!("Promise<{}>", ts_js_side(&a[0], named, ret)),
        t => ts_plain(t, named),
    }
}

/// The unbranded copy of a record or enum, in the `.d.ts`'s shape
fn ts_plain_def(n: &str, items: &[Item], info: &Info, named: &mut BTreeSet<String>) -> Option<String> {
    for it in items {
        match it {
            // (JS's own type, by its TS name)
            Item::ExternType { name, module, params, ts, .. } if name == n => {
                let g = ts_params(params);
                return Some(match module {
                    Some(m) => format!("import type {{ {ts} as $I_{n} }} from {};\ntype $P_{n}{g} = $I_{n}{g};", js_str(m)),
                    None => format!("type $P_{n}{g} = {ts}{g};"),
                });
            }
            Item::Record { name, params, .. } if name == n => {
                let g = ts_params(params);
                let fs: Vec<String> = info.records[n].fields.iter().map(|(f, t)| ts_field(f, t, ts_plain(t, named))).collect();
                return Some(format!("type $P_{n}{g} = {{ {} }};", fs.join("; ")));
            }
            Item::Enum { name, params, .. } if name == n => {
                let e = &info.enums[n];
                let r = e.js();
                let g = ts_params(params);
                let alts: Vec<String> = e
                    .variants
                    .iter()
                    .enumerate()
                    .map(|(n, (_, fs))| {
                        let Some(key) = &r.key else { return js_str(&r.tags[n]) };
                        let fs = r.fields[n].iter().zip(fs).map(|(f, t)| format!("; readonly {f}: {}", ts_plain(t, named)));
                        format!("{{ readonly {key}: {}{} }}", js_str(&r.tags[n]), fs.collect::<String>())
                    })
                    .collect();
                return Some(format!("type $P_{n}{g} = {};", alts.join(" | ")));
            }
            _ => {}
        }
    }
    None
}

/// The TS file that checks every `extern` against the TS declaration it names: the real function must be
/// assignable to the type zustscript gives it (arguments are checked contravariantly, results covariantly).
/// Returns the file and, for each extern, (its line in the file, the extern's name, its position in the source).
pub fn extern_check(items: &[Item], info: &Info) -> Option<(String, Vec<(usize, String, Pos)>)> {
    let mut named = BTreeSet::new();
    let mut imports: Vec<String> = vec![];
    let mut checks: Vec<(String, String, Pos)> = vec![];
    for it in items {
        // (another zustscript module's function: its signature is read from its source, so there is nothing to compare)
        if let Item::Extern { name, module, pos, .. } = it
            && !info.zsc_externs.contains_key(name)
        {
            let (sig, _, js) = &info.externs[name];
            let g = ts_params(&sig.generics);
            let ps: Vec<String> = sig.args.iter().enumerate().map(|(k, t)| format!("a{k}: {}", ts_js_side(t, &mut named, false))).collect();
            let want = format!("{g}({}) => {}", ps.join(", "), ts_js_side(&sig.ret, &mut named, true));
            let k = checks.len();
            let value = match module {
                // (a constructor: called with `new`, its parameters the class's)
                _ if js.starts_with("new ") => {
                    let c = &js[4..];
                    let c = match module {
                        Some(m) => {
                            let root = js_root(js);
                            imports.push(format!("import {{ {root} as $e{k} }} from {};", js_str(m)));
                            format!("$e{k}{}", &c[root.len()..])
                        }
                        None => c.to_string(),
                    };
                    format!("(...a: ConstructorParameters<typeof {c}>) => new {c}(...a)")
                }
                Some(m) => {
                    // (a dotted name `api.read`: import the root, reach the member through it)
                    let root = js.split('.').next().unwrap_or(js);
                    imports.push(format!("import {{ {root} as $e{k} }} from {};", js_str(m)));
                    format!("$e{k}{}", &js[root.len()..])
                }
                None => js.clone(),
            };
            checks.push((format!("const $c{k}: {want} = {value};"), name.clone(), *pos));
        }
        // (each member of an extern type: read or called on a value of the TS type, it fits the declared type)
        if let Item::ExternType { name, params, members, .. } = it {
            let x = &info.ext_types[name];
            let at = |n: &str| members.iter().find_map(|m| match m {
                Member::Prop { name, pos, .. } | Member::Method { name, pos, .. } if name == n => Some(*pos),
                _ => None,
            }).unwrap_or_default();
            let g = ts_params(params);
            let o = format!("o: $P_{name}{g}");
            named.insert(name.clone());
            for (p, t, js) in &x.props {
                let k = checks.len();
                let want = format!("{g}({o}) => {}", ts_js_side(t, &mut named, true));
                checks.push((format!("const $c{k}: {want} = (o) => o{};", member(js)), format!("{name}.{p}"), at(p)));
            }
            for (m, args, ret, js) in &x.methods {
                let k = checks.len();
                let ps: Vec<String> = args.iter().enumerate().map(|(k, t)| format!("a{k}: {}", ts_js_side(t, &mut named, false))).collect();
                let c = match js.strip_suffix('=') {
                    Some(p) => format!("const $c{k}: {g}({o}, {}) => void = (o, v) => {{ o{} = v; }};", ps.join(", "), member(p)),
                    None => format!("const $c{k}: {g}({}) => {} = (o, ...a) => o{}(...a);", [o.clone()].into_iter().chain(ps).collect::<Vec<_>>().join(", "), ts_js_side(ret, &mut named, true), member(js)),
                };
                checks.push((c, format!("{name}.{m}"), at(m)));
            }
        }
    }
    if checks.is_empty() {
        return None;
    }
    let mut o = String::from("// generated by zsc --check-externs: each extern's TS declaration must fit its zustscript signature\n");
    let mut defs = vec![];
    let mut done = BTreeSet::new();
    done.insert("$ReactElement".to_string());
    while let Some(n) = named.iter().find(|n| !done.contains(*n)).cloned() {
        done.insert(n.clone());
        if let Some(d) = ts_plain_def(&n, items, info, &mut named) {
            defs.push(d);
        }
    }
    // (after the expansion: a record's Jsx field needs the import too)
    if named.contains("$ReactElement") {
        o.push_str("import type { ReactElement as $ReactElement } from \"react\";\n");
    }
    for i in imports {
        o.push_str(&i);
        o.push('\n');
    }
    o.push_str("export {};\n");
    for d in defs {
        o.push_str(&d);
        o.push('\n');
    }
    let mut lines = vec![];
    for (c, name, pos) in checks {
        let _ = writeln!(o, "// extern {name}");
        lines.push((o.lines().count() + 1, name, pos));
        o.push_str(&c);
        o.push('\n');
    }
    Some((o, lines))
}

/// The name of the shared runtime module (`zsc-runtime.js` and `.d.ts`, written next to the modules)
/// A property name in an object literal the JSON converters build: `__proto__` as a computed key, so it is an own
/// property, not the object's prototype
fn json_key(f: &str) -> String {
    if f == "__proto__" { format!("[{}]", js_str(f)) } else { js_str(f) }
}

/// The JS of the helper `name` (the wasm glue shares some: `$to_f64`)
pub fn helper_code(name: &str) -> &'static str {
    HELPERS.iter().find(|h| h.0 == name).map_or("", |h| h.1)
}

pub const RUNTIME: &str = "zsc-runtime";
/// The first line of the shared runtime file: how zsc tells it from a module of the same name.
pub const RUNTIME_HEADER: &str = "// generated by zsc: the runtime the modules share (helpers, and the constructors of the numeric brands)\n";

/// The shared runtime: every helper and every brand constructor, exported (a bundler keeps only what the modules
/// import). Its content does not depend on the module, so the modules compiled into one directory share one file.
pub fn runtime_js() -> String {
    let mut o = String::from(RUNTIME_HEADER);
    o.push('\n');
    for (_, code) in HELPERS {
        for line in code.lines() {
            if line.starts_with("function") || line.starts_with("async function") {
                o.push_str("export ");
            }
            o.push_str(line);
            o.push('\n');
        }
        o.push('\n');
    }
    let all: Vec<&str> = BRANDS.iter().map(|b| b.0).collect();
    o + &brand_runtime(&all)
}

/// The types of the shared runtime: the numeric brands and their constructors
pub fn runtime_dts() -> String {
    let mut o = String::from("// generated by zsc: the numeric brands (a brand on top of number; make one with `i32(1)` / `f64(0.5)`)\n\n");
    for (n, what, _) in BRANDS {
        let _ = writeln!(o, "/** {what} */\nexport type {n} = number & {{ readonly __zsc_num: \"{n}\" }};\nexport declare function {n}(x: number): {n};");
    }
    o
}

/// With the shared runtime, the module re-exports the brand constructors its `.d.ts` uses (TS code imports them
/// from the module, as before)
pub fn brand_reexport(used: &[&str]) -> String {
    if used.is_empty() {
        return String::new();
    }
    format!("export {{ {} }} from \"./{RUNTIME}.js\";\n", used.join(", "))
}

/// The constructors of the brands the `.d.ts` uses, for the JS module: TS code makes an `i32` with `i32(x)`,
/// which checks (it does not convert: a TS number that is not an integer is a mistake at the boundary)
pub fn brand_runtime(used: &[&str]) -> String {
    let mut o = String::new();
    if used.is_empty() {
        return o;
    }
    o.push_str("// ---- constructors of the numeric brands of the .d.ts (for TS callers: they check, they do not convert)\n");
    for (n, what, check) in BRANDS {
        if used.contains(n) {
            let _ = writeln!(o, "export function {n}(x) {{\n  if (!({check})) throw new RangeError(\"not {what}: \" + x);\n  return x;\n}}\n");
        }
    }
    o
}

/// `<T, U>`
fn ts_params(params: &[String]) -> String {
    if params.is_empty() { String::new() } else { format!("<{}>", params.join(", ")) }
}

/// An enum's type in the `.d.ts`: a union of string literals, or of `{ TAG, _0, .. }` objects (`shown`: its name there)
fn enum_dts(name: &str, shown: &str, params: &[String], written: &[(String, Vec<TyS>, Option<TyS>)], info: &Info) -> String {
    let e = &info.enums[name];
    let r = e.js();
    let g = ts_params(params);
    // (a file that declares the prelude's type itself)
    if name == "Option" && params.len() == 1 {
        return format!("export type {shown}{g} = {} | undefined;\n\n", params[0]);
    }
    let alts: Vec<String> = e
        .variants
        .iter()
        .enumerate()
        .map(|(n, (_, fs))| {
            let Some(key) = &r.key else { return js_str(&r.tags[n]) };
            let of = |k: usize| written.get(n).and_then(|v| v.1.get(k)).map_or(As::default(), |t| As::new(t, info));
            let fs = r.fields[n].iter().zip(fs).enumerate().map(|(k, (f, t))| format!("; readonly {f}: {}", ts_as(t, of(k))));
            format!("{{ readonly {key}: {}{} }}", js_str(&r.tags[n]), fs.collect::<String>())
        })
        .collect();
    format!("export type {shown}{g} = {};\n\n", alts.join(" | "))
}

/// A name in a `.d.ts`: where it starts, in bytes, its length, and the declaration it is of
pub type Mapped = (usize, usize, Pos);

/// The `.d.ts` with each name's declaration: `\u{1}line,col\u{2}name\u{3}` (no name has these characters)
fn marked(at: Option<&Pos>, name: &str) -> String {
    at.map_or_else(|| name.to_string(), |p| format!("\u{1}{},{}\u{2}{name}\u{3}", p.line, p.col))
}

/// The text without the marks of [`marked`], and what they said
fn unmarked(s: &str) -> (String, Vec<Mapped>) {
    let (mut o, mut found) = (String::with_capacity(s.len()), vec![]);
    let mut rest = s;
    let mark = |r: &str| {
        let (p, r) = r.split_once('\u{2}')?;
        let (l, c) = p.split_once(',')?;
        Some((Pos { line: l.parse().ok()?, col: c.parse().ok()? }, r.len(), r.find('\u{3}')?))
    };
    while let Some(k) = rest.find('\u{1}') {
        o.push_str(&rest[..k]);
        rest = &rest[k + 1..];
        // (a TS file's own text may hold the character)
        let Some((pos, left, len)) = mark(rest) else {
            o.push('\u{1}');
            continue;
        };
        rest = &rest[rest.len() - left..];
        found.push((o.len(), len, pos));
        o.push_str(&rest[..len]);
        rest = &rest[len + 1..];
    }
    o.push_str(rest);
    (o, found)
}

/// The `.d.ts`, and the numeric brands it uses
/// (`spec`: the module specifier of a TS file a record was read from, from the `.d.ts`'s directory)
pub fn dts(items: &[Item], info: &Info, shared_runtime: bool, spec: &dyn Fn(&std::path::Path) -> String) -> (String, Vec<&'static str>) {
    let (text, used, _) = dts_mapped(items, info, shared_runtime, spec, &HashMap::new());
    (text, used)
}

/// [`dts`], and where the names in it are declared, in order: those `names` (the parser's) has. A declaration the
/// checker did not get to, in a file with errors, is left out
pub fn dts_mapped(items: &[Item], info: &Info, shared_runtime: bool, spec: &dyn Fn(&std::path::Path) -> String, names: &HashMap<Pos, ItemNames>) -> (String, Vec<&'static str>, Vec<Mapped>) {
    let plain = (!info.ts_generic.is_empty()).then(|| dts_info(info));
    let info = plain.as_ref().unwrap_or(info);
    let name_at = |pos: &Pos, n: &str| marked(names.get(pos).map(|a| &a.name), n);
    let member_at = |pos: &Pos, k: usize, n: &str| marked(names.get(pos).and_then(|a| a.members.get(k)).filter(|p| p.line > 0), n);
    let mut o = String::new();
    USES_JSX.with(|u| u.set(false));
    // (a record read from a TS file is that file's type: imported, not declared again)
    let mut ts_imports: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for it in items {
        match it {
            Item::Alias { from: Some(_), name, .. } if null_alias(name, info) => {}
            Item::Record { from: Some(f), name, .. } | Item::Enum { from: Some(f), name, .. } | Item::Alias { from: Some(f), name, .. } if f.exported => {
                ts_imports.entry(spec(&f.path)).or_default().insert(name.clone());
            }
            // (a union the file does not export: declared again as the file writes it)
            Item::Enum { from: Some(f), name, params, .. } => {
                let _ = writeln!(o, "export type {name}{} = {};\n", ts_params(params), f.text);
            }
            // (a type the file does not export, read because an imported one uses it: declared again with the TS
            // file's own members, so it is the same type to TS)
            Item::Record { from: Some(f), name, params, .. } => {
                let _ = writeln!(o, "export interface {name}{} {{", ts_params(params));
                for m in &f.members {
                    let _ = writeln!(o, "  {m};");
                }
                o.push_str("}\n\n");
            }
            Item::Alias { name, params, ty, pos, from: None } => {
                let Some((_, t)) = info.aliases.get(name) else { continue };
                let g = ts_params(params);
                let _ = writeln!(o, "export type {}{g} = {};\n", name_at(pos, name), ts_as(t, As::new(ty, info)));
            }
            Item::Record { name, params, fields, pos, .. } => {
                let Some(r) = info.records.get(name) else { continue };
                let g = ts_params(params);
                let _ = writeln!(o, "export interface {}{g} {{", name_at(pos, name));
                for (k, (f, t)) in r.fields.iter().enumerate() {
                    let _ = writeln!(o, "  {};", ts_field(&member_at(pos, k, f), t, ts_as(t, As::new(&fields[k].1, info))));
                }
                o.push_str("}\n\n");
            }
            // (the prelude's: declared below, when the declarations use it)
            Item::Enum { pos, .. } if crate::ast::is_prelude(*pos) => {}
            Item::Enum { name, params, variants, pos, .. } if info.enums.contains_key(name) => o.push_str(&enum_dts(name, &name_at(pos, name), params, variants, info)),
            // (a build that exports one is refused: this is for a reader of the types alone)
            Item::Fn { only: Some(Only::Native), .. } => {}
            Item::Fn { name, public: true, generics, bounds, args, ret, pos, .. } if !bounds.is_empty() => {
                let Some(s) = info.fns.get(name) else { continue };
                for targs in all_instances(generics, bounds) {
                    let m: HashMap<String, Ty> = generics.iter().cloned().zip(targs.iter().cloned()).collect();
                    let ts_: Vec<Ty> = s.args.iter().map(|t| dts_ty(&subst_ty(t, &m), info)).collect();
                    let ps = args.iter().take(ts_.len()).enumerate().map(|(k, (n, t))| ts_arg(&member_at(pos, k, &ident(n)), &ts_, k, As::new(t, info))).collect::<Vec<_>>();
                    let _ = writeln!(o, "export declare function {}({}): {};", name_at(pos, &inst_name(name, &targs)), ps.join(", "), ts_as(&dts_ty(&subst_ty(&s.ret, &m), info), ret.as_ref().map_or(As::default(), |t| As::new(t, info))));
                }
            }
            Item::Fn { name, public: true, generics, args, ret, is_async, pos, .. } => {
                let (Some(s), Some(effects)) = (info.fns.get(name), info.effects.get(name)) else { continue };
                let g = ts_params(generics);
                let ps: Vec<String> = args.iter().take(s.args.len()).enumerate().map(|(k, (n, t))| ts_arg(&member_at(pos, k, &ident(n)), &s.args, k, As::new(t, info))).collect();
                let of = ret.as_ref().map_or(As::default(), |t| As::new(t, info));
                let r = if effects.is_empty() {
                    match crate::check::promised(&s.ret).filter(|_| *is_async) {
                        Some(t) => format!("Promise<{}>", ts_as(&t, of)),
                        None => ts_as(&s.ret, of),
                    }
                } else {
                    // (an effectful function is a generator of the effects' operations)
                    let ops: Vec<&String> = effects.iter().collect();
                    format!("Generator<{}, {}, unknown>", ops.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(" | "), ts_as(&s.ret, of))
                };
                let _ = writeln!(o, "export declare function {}{g}({}): {r};", name_at(pos, &ident(name)), ps.join(", "));
            }
            Item::WasmFn { name, public: true, pos, .. } => {
                let Some((args, ret)) = info.wasm.get(name) else { continue };
                let ps: Vec<String> = args.iter().enumerate().map(|(k, (n, w))| format!("{}: {}", member_at(pos, k, &ident(n)), ts(&crate::check::wty_to_ty(w)))).collect();
                let _ = writeln!(o, "/** compiled to wasm */\nexport declare function {}({}): {};", name_at(pos, &ident(name)), ps.join(", "), ts(&crate::check::wty_to_ty(ret)));
            }
            _ => {}
        }
    }
    // (`Result<T, E>` may hold an `Option`: the prelude's types that are used, the last first)
    for it in items.iter().rev() {
        if let Item::Enum { name, params, variants, pos, .. } = it
            && crate::ast::is_prelude(*pos)
            && uses_word(&o, name)
        {
            o = enum_dts(name, name, params, variants, info) + &o;
        }
    }
    // (an extern type is TS's: imported from its module, or named as TS names it)
    let mut ext_imports = String::new();
    for it in items {
        if let Item::ExternType { name, module, params, ts, .. } = it
            && uses_word(&o, name)
        {
            let g = ts_params(params);
            match module {
                Some(m) if ts == name => {
                    let _ = writeln!(ext_imports, "import type {{ {name} }} from {};", js_str(m));
                }
                Some(m) => {
                    let _ = writeln!(ext_imports, "import type {{ {ts} as {name} }} from {};", js_str(m));
                }
                None if ts != name => o = format!("/** JS's `{ts}` */\ntype {name}{g} = {ts}{g};\n\n") + &o,
                None => {}
            }
        }
    }
    let used: Vec<&'static str> = BRANDS.iter().map(|b| b.0).filter(|n| uses_word(&o, n)).collect();
    let mut h = String::from("// generated by zsc: the types of the module's exports\n");
    h.push_str(&ext_imports);
    if USES_JSX.with(|u| u.replace(false)) {
        h.push_str("import type { ReactElement as $ReactElement } from \"react\";\n");
    }
    for (m, names) in &ts_imports {
        // (only the types the declarations name)
        let names: Vec<String> = names.iter().filter(|n| uses_word(&o, n)).cloned().collect();
        if !names.is_empty() {
            let _ = writeln!(h, "import type {{ {} }} from {};", names.join(", "), js_str(m));
        }
    }
    h.push('\n');
    if !used.is_empty() && shared_runtime {
        let _ = writeln!(h, "// numbers keep their zustscript type: a brand on top of number (make one with `i32(1)` / `f64(0.5)`)\nimport {{ {0} }} from \"./{RUNTIME}.js\";\nexport {{ {0} }};\n", used.join(", "));
    } else if !used.is_empty() {
        h.push_str("// numbers keep their zustscript type: a brand on top of number (make one with `i32(1)` / `f64(0.5)`)\n");
        for (n, what, _) in BRANDS {
            if used.contains(n) {
                let _ = writeln!(h, "/** {what} */\nexport type {n} = number & {{ readonly __zsc_num: \"{n}\" }};\nexport declare function {n}(x: number): {n};");
            }
        }
        h.push('\n');
    }
    let (text, found) = unmarked(&(h + &o));
    (text, used, found)
}
