//! Proc-macro dependencies, until they can run (mizchi/zust#29).
//!
//! A proc-macro crate is built as a stub library of its name, so a crate that only re-exports it (`pub use
//! thiserror_impl::*;`, serde's `derive` feature) still builds. The stub has, for each function-like macro, a
//! `macro_rules!` of that name that expands to a `compile_error!` naming #29. Derives and attribute macros cannot be
//! written that way. zustc would drop an unknown attribute silently, so a crate of the build that uses one of them
//! (or one of the derives) is an error before anything is built. The check reads each crate as zustc does (its module
//! tree, its cfgs evaluated) by zustc's tokens, and follows `use .. as` renames.

use zust_core::pm::Kind;

/// The macros a proc-macro crate defines (read from its root file)
#[derive(Debug, Default, PartialEq)]
pub struct Macros {
    pub derives: Vec<String>,
    pub helpers: Vec<(String, String)>,
    pub attributes: Vec<String>,
    pub functions: Vec<String>,
}

/// Tokens of a source (zustc's lexer: comments skipped, string literals one token), with their text
struct Toks<'a> {
    s: &'a [u8],
    t: Vec<(u8, usize, usize)>,
}

impl<'a> Toks<'a> {
    fn new(src: &'a str) -> Toks<'a> {
        Toks { s: src.as_bytes(), t: zust_core::lexer::tokenize(src.as_bytes()) }
    }
    fn text(&self, k: usize) -> &str {
        match self.t.get(k) {
            Some(&(_, a, b)) => std::str::from_utf8(&self.s[a..b]).unwrap_or(""),
            None => "",
        }
    }
    fn ident(&self, k: usize) -> bool {
        self.t.get(k).is_some_and(|x| x.0 == 0)
    }
    /// An identifier at k, also a raw one (`r#type`): (its text, the token after it)
    fn name(&self, k: usize) -> Option<(String, usize)> {
        if self.text(k) == "r" && self.text(k + 1) == "#" && self.ident(k + 2) {
            return Some((format!("r#{}", self.text(k + 2)), k + 3));
        }
        self.ident(k).then(|| (self.text(k).to_string(), k + 1))
    }
    /// A path at k (`a::b::c`, `::a`)
    fn path(&self, mut k: usize) -> Option<Path> {
        if self.text(k) == ":" && self.text(k + 1) == ":" {
            k += 2;
        }
        let (first, mut j) = self.name(k)?;
        let (mut last, mut segs) = (first.clone(), 1);
        while self.text(j) == ":" && self.text(j + 1) == ":" {
            let (n, jj) = self.name(j + 2)?;
            last = n;
            j = jj;
            segs += 1;
        }
        Some(Path { first, last, after: j, segs })
    }
    /// The bracket that closes the one at k
    fn close_of(&self, k: usize) -> usize {
        let mut depth = 0usize;
        let mut j = k;
        while j < self.t.len() {
            if self.t[j].0 == 1 {
                match self.text(j) {
                    "(" | "[" | "{" => depth += 1,
                    ")" | "]" | "}" => {
                        depth = depth.saturating_sub(1);
                        if depth == 0 {
                            return j;
                        }
                    }
                    _ => {}
                }
            }
            j += 1;
        }
        self.t.len()
    }
    /// Whether the outer attributes just before the token at k have `#[macro_export]`
    fn exported(&self, k: usize) -> bool {
        let mut j = k;
        while j >= 3 && self.text(j - 1) == "]" {
            // (back to its `#[`)
            let mut depth = 0usize;
            let mut o = j - 1;
            loop {
                if self.t[o].0 == 1 {
                    match self.text(o) {
                        ")" | "]" | "}" => depth += 1,
                        "(" | "[" | "{" => depth = depth.saturating_sub(1),
                        _ => {}
                    }
                }
                if depth == 0 || o == 0 {
                    break;
                }
                o -= 1;
            }
            if o == 0 || self.text(o - 1) != "#" {
                return false;
            }
            if self.text(o + 1) == "macro_export" {
                return true;
            }
            j = o - 1;
        }
        false
    }
}

/// A path's first and last names, the token after it, and how many names it has
struct Path {
    first: String,
    last: String,
    after: usize,
    segs: usize,
}

/// A name without `r#` (`r#route` and `route` are one identifier)
fn plain(s: &str) -> &str {
    s.strip_prefix("r#").unwrap_or(s)
}

/// A path into std (`std::fmt::Debug`, `core::prelude::v1::test`): never a proc macro's
fn std_root(s: &str) -> bool {
    matches!(s, "std" | "core" | "alloc")
}

/// A tool's attribute (`#[rustfmt::skip]`, `#[clippy::allow(..)]`, `#[diagnostic::on_unimplemented]`): never a proc
/// macro's
fn tool_root(s: &str) -> bool {
    matches!(s, "rustfmt" | "clippy" | "rustdoc" | "rust_analyzer" | "diagnostic" | "miri")
}

/// `#[proc_macro_derive(Name, ..)]`, `#[proc_macro_attribute] pub fn name`, `#[proc_macro] pub fn name` (src: the root
/// file with its cfgs evaluated, so `#[cfg_attr(p, proc_macro_attribute)]` counts when p holds)
pub fn macros_of(src: &str) -> Macros {
    let tk = Toks::new(src);
    let mut m = Macros::default();
    let mut k = 0;
    while k < tk.t.len() {
        if !(tk.text(k) == "#" && tk.text(k + 1) == "[") {
            k += 1;
            continue;
        }
        let kind = tk.text(k + 2).to_string();
        let list = match kind.as_str() {
            "proc_macro_derive" if tk.text(k + 3) == "(" => {
                if let Some((n, end)) = tk.name(k + 4) {
                    if tk.text(end) == "," && tk.text(end + 1) == "attributes" && tk.text(end + 2) == "(" {
                        let mut j = end + 3;
                        while let Some((helper, next)) = tk.name(j) {
                            m.helpers.push((n.clone(), helper));
                            if tk.text(next) != "," { break; }
                            j = next + 1;
                        }
                    }
                    if !m.derives.contains(&n) {
                        m.derives.push(n);
                    }
                }
                k += 4;
                continue;
            }
            "proc_macro_attribute" => &mut m.attributes,
            "proc_macro" => &mut m.functions,
            _ => {
                k += 2;
                continue;
            }
        };
        // (the name after the next `fn`)
        let mut j = k + 3;
        while j < tk.t.len() && !(tk.ident(j) && tk.text(j) == "fn") {
            j += 1;
        }
        if let Some((n, _)) = tk.name(j + 1) {
            if !list.contains(&n) {
                list.push(n);
            }
        }
        k = j + 1;
    }
    m
}

pub(crate) struct WorkerEntry {
    pub name: String,
    pub function: String,
    pub kind: Kind,
}

fn worker_kind(tk: &Toks<'_>, k: usize) -> Option<Kind> {
    if (tk.text(k), tk.text(k + 1)) != ("#", "[") {
        return None;
    }
    match tk.text(k + 2) {
        "proc_macro_derive" if tk.text(k + 3) == "(" => Some(Kind::Derive),
        "proc_macro_attribute" => Some(Kind::Attr),
        "proc_macro" => Some(Kind::Bang),
        _ => None,
    }
}

/// A macro called where the items of the crate's root are, `synstructure::decl_derive!(..);`: the first name of its
/// path (None for `m!(..)`), its own, and the bytes of the call
struct RootCall {
    owner: Option<String>,
    name: String,
    range: std::ops::Range<usize>,
}

fn root_calls(tk: &Toks<'_>) -> Vec<RootCall> {
    let mut calls = vec![];
    let mut k = 0;
    while k < tk.t.len() {
        if matches!(tk.text(k), "(" | "[" | "{") && tk.t[k].0 == 1 {
            k = tk.close_of(k) + 1;
            continue;
        }
        let Some(path) = tk.path(k).filter(|p| tk.text(p.after) == "!" && matches!(tk.text(p.after + 1), "(" | "[" | "{")) else {
            // (`macro_rules! m {..}` has a name before its bracket; a path's later names are no start of one)
            k = tk.path(k).map_or(k + 1, |p| p.after);
            continue;
        };
        let mut end = tk.close_of(path.after + 1).min(tk.t.len() - 1);
        if tk.text(end + 1) == ";" {
            end += 1;
        }
        calls.push(RootCall { owner: (path.segs > 1).then_some(path.first), name: path.last, range: tk.t[k].1..tk.t[end].2 });
        k = end + 1;
    }
    calls
}

/// Whether the `macro_rules!` of the name among defs writes a proc-macro declaration
fn writes_export(defs: &str, name: &str) -> bool {
    let tk = Toks::new(defs);
    (0..tk.t.len()).any(|k| {
        tk.text(k) == "macro_rules" && tk.text(k + 1) == "!" && tk.text(k + 2) == name
            && (k + 4..tk.close_of(k + 3)).any(|i| worker_kind(&tk, i).is_some())
    })
}

/// Expand the calls at the crate's root of a dependency's macro that declares proc macros, `synstructure::decl_derive!(
/// [Name, attributes(..)] => derive_name)`: the worker's exports are read from the source. The other calls are left to
/// the compiler. dependency: the exported macros of the crate a path starts with, or of each one for `m!(..)`, with
/// their `$crate` that crate
pub(crate) fn expand_dependency_exports(
    src: &str, cfg: &zust_core::cfg::CfgSet, mut dependency: impl FnMut(Option<&str>) -> Vec<String>,
) -> Result<Option<String>, String> {
    let tk = Toks::new(src);
    let local = |name: &str| (0..tk.t.len()).any(|k| tk.text(k) == "macro_rules" && tk.text(k + 1) == "!" && tk.text(k + 2) == name);
    let mut out = String::new();
    let mut last = 0;
    for call in root_calls(&tk) {
        let outside = match call.owner.as_deref() {
            Some(first) => !std_root(first) && !matches!(first, "crate" | "self" | "super"),
            None => !zust_core::lexer::is_std_macro(&call.name) && !local(&call.name),
        };
        if !outside {
            continue;
        }
        let Some(defs) = dependency(call.owner.as_deref()).into_iter().find(|defs| writes_export(defs, &call.name)) else { continue };
        const MARKER: &str = "const __zpm_exports: () = ();";
        // (by its name alone: the definitions are of this text)
        let text = &src[call.range.clone()];
        let bare = &text[text.find('!').unwrap_or(0)..];
        let expanded = zust_core::macros::expand_cfg(&format!("{defs}\n{MARKER}\n{}{bare}", call.name), Some(cfg))?;
        let Some((_, items)) = expanded.as_deref().and_then(|text| text.split_once(MARKER)) else { continue };
        out.push_str(&src[last..call.range.start]);
        out.push_str(items);
        last = call.range.end;
    }
    if last == 0 {
        return Ok(None);
    }
    out.push_str(&src[last..]);
    Ok(Some(out))
}

/// Lower proc-macro declarations to ordinary functions and retain their exports for dispatch.
pub(crate) fn worker_input(src: &str, cfg: &zust_core::cfg::CfgSet) -> Result<(String, Vec<WorkerEntry>), String> {
    let original = Toks::new(src);
    let has_template = (0..original.t.len()).any(|k| {
        original.text(k) == "macro_rules" && original.text(k + 1) == "!"
            && matches!(original.text(k + 3), "{" | "[" | "(")
            && (k + 4..original.close_of(k + 3)).any(|i| worker_kind(&original, i).is_some())
    });
    // Only emitted declarations are exports. Other workers retain their normal expansion order.
    let expanded = if has_template { zust_core::macros::expand_cfg(src, Some(cfg))? } else { None };
    let tk = expanded.as_deref().map_or(original, Toks::new);
    let mut removes = vec![];
    let mut entries: Vec<WorkerEntry> = vec![];
    for k in 0..tk.t.len() {
        let Some(kind) = worker_kind(&tk, k) else { continue };
        let end = tk.close_of(k + 1);
        let mut f = end + 1;
        while tk.text(f) == "#" && tk.text(f + 1) == "[" {
            f = tk.close_of(f + 1) + 1;
        }
        if tk.text(f) == "pub" {
            f += 1;
        }
        if tk.text(f) != "fn" || !tk.ident(f + 1) {
            return Err(format!("`{}` must declare a worker function", tk.text(k + 2)));
        }
        let function = tk.text(f + 1).to_string();
        let name = if kind == Kind::Derive {
            tk.name(k + 4).ok_or("derive is missing its exported name")?.0
        } else {
            plain(&function).to_string()
        };
        if entries.iter().any(|entry| entry.kind == kind && entry.name == name) {
            return Err(format!("duplicate worker export `{}`", kind.worker_export(&name)));
        }
        entries.push(WorkerEntry { name, function, kind });
        removes.push(tk.t[k].1..tk.t[end].2);
    }
    // (a crate whose features turn on none of its macros has none. A macro called at its root that is still not
    // expanded may declare one)
    if entries.is_empty()
        && let Some(call) = root_calls(&tk).iter().find(|call| !zust_core::lexer::is_std_macro(&call.name))
    {
        return Err(format!("no proc-macro export found, and the macro `{}!` called at the crate's root may declare one", call.name));
    }
    let mut lowered = expanded.unwrap_or_else(|| src.to_string());
    for range in removes.into_iter().rev() {
        lowered.replace_range(range, "");
    }
    Ok((lowered, entries))
}

/// The stub library: a `compile_error!` macro for each function-like macro
pub fn stub_text(pkg: &str, m: &Macros) -> String {
    let mut s = format!("// (zago: `{pkg}` is a proc-macro crate, which cannot run yet: mizchi/zust#29)\n");
    for f in &m.functions {
        s.push_str(&format!(
            "#[macro_export]\nmacro_rules! {f} {{\n    ($($t:tt)*) => {{\n        compile_error!(\"`{f}!` is a proc macro of `{pkg}`, which cannot run yet (mizchi/zust#29)\")\n    }};\n}}\n"
        ));
    }
    s
}

/// Attributes of the language and of the tools, never a proc macro's when written without a path
const BUILTIN_ATTRS: &[&str] = &[
    "allow", "automatically_derived", "bench", "cfg", "cfg_attr", "clippy", "cold", "coverage", "crate_name", "crate_type", "deny", "deprecated", "derive",
    "diagnostic", "doc", "expect", "export_name", "feature", "forbid", "global_allocator", "ignore", "inline", "instruction_set", "link", "link_name",
    "link_section", "macro_export", "macro_use", "must_use", "naked", "no_main", "no_mangle", "no_std", "non_exhaustive", "panic_handler", "path",
    "proc_macro", "proc_macro_attribute", "proc_macro_derive", "recursion_limit", "repr", "rustfmt", "should_panic", "target_feature", "test", "test_case",
    "track_caller", "type_length_limit", "unsafe", "used", "warn", "windows_subsystem",
];

/// Derives of the language: a proc macro's only when the crate imports one of that name (`use derive_more::Debug;`)
const BUILTIN_DERIVES: &[&str] = &["Clone", "Copy", "Debug", "Default", "Eq", "Hash", "Ord", "PartialEq", "PartialOrd"];

/// What a crate's source uses: derives (`#[derive(.., Name, ..)]`, also `path::Name`), attributes (`#[name ..]`,
/// `#[path::name ..]`), and renames (`use a::Name as Other;`: (Name, Other)). Paths into std are not counted
#[derive(Debug, Default, PartialEq)]
pub struct Uses {
    pub derives: Vec<String>,
    pub attrs: Vec<String>,
    pub renames: Vec<(String, String)>,
}

impl Uses {
    /// The first of a proc-macro crate's derives or attributes this source uses, also under another name (renames
    /// followed to their end)
    pub fn hit(&self, m: &Macros) -> Option<String> {
        let named = |n: &String, list: &[String]| {
            let mut names = vec![plain(n).to_string()];
            let mut k = 0;
            while k < names.len() {
                for (orig, alias) in &self.renames {
                    if plain(alias) == names[k] && !names.iter().any(|x| x == plain(orig)) {
                        names.push(plain(orig).to_string());
                    }
                }
                k += 1;
            }
            names.iter().any(|x| list.iter().any(|l| plain(l) == x))
        };
        if let Some(d) = self.derives.iter().find(|d| named(d, &m.derives)) {
            return Some(format!("the derive `{d}`"));
        }
        self.attrs.iter().find(|a| named(a, &m.attributes)).map(|a| format!("the attribute `#[{a}]`"))
    }
}

/// The uses in a crate's source as zustc reads it (its module tree, cfgs evaluated: srcmap::load_crate). The body
/// of a `macro_rules!` that is neither called in the source nor exported is not read: it expands to nothing
pub fn uses_in(src: &str) -> Uses {
    let tk = Toks::new(src);
    let n = tk.t.len();
    let mut u = Uses::default();
    // (first: what `use` brings in from outside std (`use a::{B as C, D};`), and the macros called (`name!`))
    let mut imported: Vec<String> = vec![];
    let mut called: Vec<String> = vec![];
    for k in 0..n {
        if tk.ident(k) && tk.text(k + 1) == "!" && tk.text(k) != "macro_rules" {
            let c = plain(tk.text(k)).to_string();
            if !called.contains(&c) {
                called.push(c);
            }
        }
        if !(tk.ident(k) && tk.text(k) == "use") {
            continue;
        }
        let mut j = k + 1;
        if tk.text(j) == ":" && tk.text(j + 1) == ":" {
            j += 2;
        }
        if std_root(tk.text(j)) {
            continue;
        }
        while j < n && tk.text(j) != ";" {
            if let Some((name, after)) = tk.name(j).filter(|_| tk.ident(j)) {
                if tk.text(after) == "as" {
                    if let Some((alias, aa)) = tk.name(after + 1) {
                        // (the alias is a name the crate brings in: `use pm::Error as Debug;`)
                        if !imported.iter().any(|x| x == plain(&alias)) {
                            imported.push(plain(&alias).to_string());
                        }
                        if !u.renames.contains(&(name.clone(), alias.clone())) {
                            u.renames.push((name, alias));
                        }
                        j = aa;
                        continue;
                    }
                }
                if matches!(tk.text(after), "," | ";" | "}") && !imported.iter().any(|x| x == plain(&name)) {
                    imported.push(plain(&name).to_string());
                }
                j = after;
                continue;
            }
            j += 1;
        }
    }
    // (a path that starts in std or a tool, unless that first name is the crate's own: `use pm as core;`)
    let outside = |first: &str| (std_root(first) || tool_root(first)) && !u.renames.iter().any(|(_, a)| plain(a) == first);
    let mut k = 0;
    while k < n {
        // (`macro_rules! name { .. }` neither called nor exported)
        if tk.text(k) == "macro_rules" && tk.text(k + 1) == "!" && matches!(tk.text(k + 3), "{" | "(" | "[") {
            if let Some((name, _)) = tk.name(k + 2) {
                if !called.iter().any(|c| c == plain(&name)) && !tk.exported(k) {
                    k = tk.close_of(k + 3) + 1;
                    continue;
                }
            }
        }
        if !(tk.text(k) == "#" && tk.text(k + 1) == "[") {
            k += 1;
            continue;
        }
        let Some(p) = tk.path(k + 2) else {
            k += 2;
            continue;
        };
        if p.last == "derive" && p.segs == 1 && tk.text(p.after) == "(" {
            let mut j = p.after + 1;
            while j < n && tk.text(j) != ")" {
                match tk.path(j) {
                    Some(d) => {
                        let counts = if d.segs > 1 { !outside(&d.first) } else { !BUILTIN_DERIVES.contains(&plain(&d.last)) || imported.iter().any(|x| x == plain(&d.last)) };
                        if counts && !u.derives.contains(&d.last) {
                            u.derives.push(d.last);
                        }
                        j = d.after;
                    }
                    None => j += 1,
                }
            }
            k = j;
            continue;
        }
        let counts = if p.segs > 1 { !outside(&p.first) } else { !BUILTIN_ATTRS.contains(&p.last.as_str()) };
        if counts && !u.attrs.contains(&p.last) {
            u.attrs.push(p.last);
        }
        k = p.after;
    }
    u
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_macros_and_their_uses() {
        let src = "/// #[proc_macro_attribute] in a doc comment\n#[proc_macro_derive(Error, attributes(error, from))]\npub fn derive_error(i: TokenStream) -> TokenStream { i }\n#[proc_macro_attribute]\npub fn route(a: TokenStream, i: TokenStream) -> TokenStream { i }\n#[proc_macro]\npub fn\n    html(i: TokenStream) -> TokenStream { i }\n# [proc_macro]\npub fn r#type(i: TokenStream) -> TokenStream { i }\n";
        let m = macros_of(src);
        assert_eq!(m, Macros { derives: vec!["Error".into()], helpers: vec![("Error".into(), "error".into()), ("Error".into(), "from".into())], attributes: vec!["route".into()], functions: vec!["html".into(), "r#type".into()] });
        assert!(stub_text("web", &m).contains("macro_rules! html"));
        let u = uses_in(
            "#[derive(Debug, thiserror::Error)]\nstruct E;\n// #[derive(Fake)]\nconst S: &str = r#\"#[web::route] \"quoted\"\"#;\n#[test]\nfn t() {}\n# [ web :: route ( \"/\" ) ]\nfn r() {}\n#[inline]\nfn i() {}\nuse web::route as get;\n#[get]\nfn g() {}\n#[derive (Clone)]\nstruct C;\n",
        );
        // (`Debug` and `Clone` are the language's: no crate imports one of those names)
        assert_eq!(u.derives, ["Error"]);
        assert_eq!(u.attrs, ["route", "get"]);
        assert_eq!(u.renames, [("route".to_string(), "get".to_string())]);
        assert_eq!(u.hit(&m).as_deref(), Some("the derive `Error`"));
        let only_alias = uses_in("use web::route as get;\n#[get]\nfn g() {}\n");
        assert_eq!(only_alias.hit(&m).as_deref(), Some("the attribute `#[get]`"));
        assert_eq!(uses_in("#[derive(Debug)]\nstruct P;\n").hit(&m), None);
        // (a quote inside a raw string before `#[`: the string goes on to its `"##`)
        assert_eq!(uses_in("const EX: &str = r##\"example \"#[pm::traced]\"##;\nfn f() {}\n"), Uses::default());
        // (a derive under another name too: `use web::Error as WebError;`)
        let derive_alias = uses_in("use web::Error as WebError;\n#[derive(Debug, WebError)]\nstruct E;\n");
        assert_eq!(derive_alias.hit(&m).as_deref(), Some("the derive `WebError`"));
        // (`r#route` is `route`; renames are followed to their end)
        assert_eq!(uses_in("#[web::r#route]\nfn f() {}\n").hit(&m).as_deref(), Some("the attribute `#[r#route]`"));
        let chained = uses_in("use web::route as first;\nuse crate::first as second;\n#[second]\nfn f() {}\n");
        assert_eq!(chained.hit(&m).as_deref(), Some("the attribute `#[second]`"));
        assert_eq!(uses_in("use a::b as c;\nuse a::c as b;\n#[b]\nfn f() {}\n").hit(&m), None);
        // (a derive of the language's name: a proc macro's only when imported from outside std)
        let dm = Macros { derives: vec!["Debug".into()], ..Default::default() };
        assert_eq!(uses_in("use derive_more::Debug;\n#[derive(Debug)]\nstruct P;\n").hit(&dm).as_deref(), Some("the derive `Debug`"));
        assert_eq!(uses_in("use derive_more::{Display, Debug};\n#[derive(Debug)]\nstruct P;\n").hit(&dm).as_deref(), Some("the derive `Debug`"));
        assert_eq!(uses_in("use std::fmt::Debug;\n#[derive(Debug, std::fmt::Debug)]\nstruct P;\n").hit(&dm), None);
        assert_eq!(uses_in("#[derive(derive_more::Debug)]\nstruct P;\n").hit(&dm).as_deref(), Some("the derive `Debug`"));
        assert_eq!(uses_in("#[core::prelude::v1::test]\nfn t() {}\n"), Uses::default());
        // (a tool's attribute is not a proc macro's; a dependency renamed `core` is not std; a derive renamed to a
        // name of the language's)
        let sm = Macros { attributes: vec!["skip".into(), "route".into()], derives: vec!["Error".into()], ..Default::default() };
        assert_eq!(uses_in("#[rustfmt::skip]\nfn t() {}\n").hit(&sm), None);
        assert_eq!(uses_in("#[pm::skip]\nfn t() {}\n").hit(&sm).as_deref(), Some("the attribute `#[skip]`"));
        assert_eq!(uses_in("use pm as core;\n#[core::route]\nfn f() {}\n").hit(&sm).as_deref(), Some("the attribute `#[route]`"));
        assert_eq!(uses_in("use pm::Error as Debug;\n#[derive(Debug)]\nstruct E;\n").hit(&sm).as_deref(), Some("the derive `Debug`"));
        assert_eq!(uses_in("#[derive(Debug)]\nstruct E;\n").hit(&sm), None);
        // (a macro_rules! body: read when the macro is called or exported)
        let tmpl = "macro_rules! m {\n    () => {\n        #[web::route]\n        fn f() {}\n    };\n}\n";
        assert_eq!(uses_in(&format!("{tmpl}fn main() {{}}\n")).hit(&m), None);
        assert_eq!(uses_in(&format!("{tmpl}m!();\n")).hit(&m).as_deref(), Some("the attribute `#[route]`"));
        assert_eq!(uses_in(&format!("#[macro_export]\n#[doc(hidden)]\n{tmpl}")).hit(&m).as_deref(), Some("the attribute `#[route]`"));
        // (a declaration under `cfg_attr`: macros_of reads the root with its cfgs evaluated)
        let gated = "#[cfg_attr(feature = \"on\", proc_macro_attribute)]\npub fn gated(a: TokenStream, i: TokenStream) -> TokenStream { i }\n#[cfg_attr(feature = \"off\", proc_macro_attribute)]\npub fn hidden(a: TokenStream, i: TokenStream) -> TokenStream { i }\n";
        let c = zust_core::cfg::CfgSet { features: vec!["on".into()], ..Default::default() };
        assert_eq!(macros_of(&zust_core::cfg::strip(gated, &c).unwrap()).attributes, ["gated"]);
    }
}
