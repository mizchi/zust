//! `macro_rules!` の展開 (ソースのテキストの段階で行う)。
//!
//! 1 ファイルの中の `macro_rules! name { (pattern) => { body }; .. }` を集め、`name!(..)` の呼び出しを
//! 展開したテキストで置き換えてから字句解析に渡す。定義は空白で消す。
//! - 展開は 1 行に収める (後ろの行番号を変えないため。エラーの列は展開の中ではずれる)
//! - 式の展開をグループ化し、場所式と既存のブロックは括弧だけで包む。トップレベルではそのまま。
//! - `$x:expr` などの断片は `( .. )` で包んで埋め込む (Rust の断片は不透明なので `$x * $x` の優先順位が変わらない)
//! - 断片の種類: expr / ident / ty / pat / path / literal / tt / block / stmt / lifetime / item。
//!   expr などはパターンの次の区切り (`,` / `;` / `=>` など) が出るまでのトークン列を取る
//! - 繰り返し `$( .. ) sep op` (op は `*` / `+` / `?`)。展開の中の呼び出しも (深さ 64 まで) 展開する

use proc_macro2::{Delimiter, Ident, Spacing, TokenStream, TokenTree};
use crate::macro_spans::{Context, MacroSpans, TokenOrigin};
type HashMap<K, V> = crate::fxhash::FxMap<K, V>;
use std::str::FromStr;

mod alternatives;
mod arms;
pub use arms::ArmCache;
mod captures;
mod splice;
mod unused;
pub use splice::{Splice, splice_expansion};

/// パターン / 本体のトークン (区切りの付いた繰り返しは Rep)
/// (a group keeps its span, and a variable its `$`'s: where a body's delimiters and `$x` are in its definition)
#[derive(Clone, Debug)]
enum Pt {
    Tok(TokenTree),
    Group(Delimiter, Vec<Pt>, proc_macro2::Span),
    Var(String, String, proc_macro2::Span),
    Rep(Vec<Pt>, Option<TokenTree>, char, proc_macro2::Span),
}

#[derive(Clone, Debug)]
enum Bind {
    /// a fragment's tokens, whether they go in parentheses (an expression's, to keep its precedence), and whether it is
    /// a `ty` fragment (parenthesized before `<`) or a raw `tt` fragment.
    One(Vec<TokenTree>, bool, bool, FragmentOrigin),
    Many(Vec<Bind>),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum FragmentOrigin {
    Raw,
    PathOrIdent,
    LetStatement,
    Item,
    Parsed,
}

/// Only a selected arm needs its transcriber. Keep the original tokens
/// (including their spans) until expansion or a lint first reads it.
/// Matcher validation still runs eagerly for every arm.
struct RuleBody {
    tokens: std::cell::Cell<Option<TokenStream>>,
    parsed: std::cell::OnceCell<Vec<Pt>>,
}

impl RuleBody {
    fn new(tokens: TokenStream, eager: bool) -> Self {
        let body = Self { tokens: std::cell::Cell::new(Some(tokens)), parsed: Default::default() };
        if eager { let _ = body.as_slice(); }
        body
    }
}

impl std::ops::Deref for RuleBody {
    type Target = Vec<Pt>;

    fn deref(&self) -> &Self::Target {
        self.parsed.get_or_init(|| parse_pt(self.tokens.take().unwrap(), false))
    }
}

impl std::ops::DerefMut for RuleBody {
    fn deref_mut(&mut self) -> &mut Self::Target {
        std::ops::Deref::deref(self);
        self.parsed.get_mut().unwrap()
    }
}

struct Rule {
    /// Byte range of the matcher through the transcriber in a large definition.
    source: Option<(u32, u32)>,
    pat: Vec<Pt>,
    body: RuleBody,
    lets: std::cell::OnceCell<TemplateLocals>,
    path_checks: std::cell::OnceCell<Vec<PathCheck>>,
    module_scope: bool,
    edition: u16,
    external: bool,
    /// Where the definition's tokens are in the source, when the expansion records it (MacroSpans::with_locations)
    site: Option<std::rc::Rc<DefinitionSite>>,
}

#[derive(Default)]
struct LocalNames {
    lets: Vec<String>,
    arms: Vec<String>,
    kept: Vec<String>,
    /// The names a let's initializer reads as values where no earlier let binds them, `let sy = sy + y;` of a macro
    /// beside the fn's `sy`: the outer local, the let's binding not being in scope there (kept_names)
    inits: Vec<String>,
}

#[derive(Default)]
struct TemplateLocals {
    root: LocalNames,
    /// The brace offset within the template identifies a function's separate local scope.
    functions: HashMap<usize, LocalNames>,
}

/// Where a `macro_rules!` definition's tokens are in the source: from the offset (in the text the expansion started
/// from) of its rules, when they are written there, and those an earlier expansion put there, at the places it
/// recorded (by offset in the rules' text)
struct DefinitionSite {
    source: Option<usize>,
    expanded: Vec<(usize, u32, u32)>,
}

/// The line and zero-based character column of a byte offset of a text. Not by counting a line's characters again for
/// each offset (the tokens of a long one-line macro call): in bytes when the text is ASCII, else from the last offset
/// asked for on the line, when this one is past it
struct LineIndex<'a> {
    text: &'a str,
    starts: Vec<usize>,
    ascii: bool,
    /// (offset, its column) of the last one asked for
    last: std::cell::Cell<(usize, u32)>,
}

impl<'a> LineIndex<'a> {
    fn new(text: &'a str) -> Self {
        let starts = std::iter::once(0).chain(text.match_indices('\n').map(|(at, _)| at + 1)).collect();
        Self { text, starts, ascii: text.is_ascii(), last: std::cell::Cell::new((0, 0)) }
    }

    fn at(&self, offset: usize) -> Option<(u32, u32)> {
        let line = self.starts.partition_point(|&start| start <= offset);
        let start = self.starts[line - 1];
        let prefix = self.text.get(start..offset)?;
        let column = if self.ascii {
            prefix.len() as u32
        } else {
            let (at, col) = self.last.get();
            let column = match self.text.get(at..offset) {
                Some(between) if at >= start && at <= offset => col + between.chars().count() as u32,
                _ => prefix.chars().count() as u32,
            };
            self.last.set((offset, column));
            column
        };
        Some((line as u32, column))
    }
}

impl DefinitionSite {
    fn locate(&self, local: usize, lines: &LineIndex<'_>) -> Option<(u32, u32)> {
        match self.expanded.binary_search_by_key(&local, |&(at, _, _)| at) {
            Ok(i) => Some((self.expanded[i].1, self.expanded[i].2)),
            Err(_) => lines.at(self.source? + local),
        }
    }
}

/// The macros by name (and dependency_macro_key), their rules read when first asked for where they are a
/// dependency's (after DEP_MACROS_MARKER, checked by the dependency's own build): a call reads the macros it uses,
/// not every exported one of every dependency
#[derive(Default)]
struct MacroRules(HashMap<String, Rules>);

impl MacroRules {
    fn get(&self, key: &str) -> Option<&std::rc::Rc<[Rule]>> {
        self.0.get(key).map(Rules::get)
    }

    fn insert(&mut self, key: String, rules: Rules) {
        self.0.insert(key, rules);
    }

    fn contains_key(&self, key: &str) -> bool {
        self.0.contains_key(key)
    }

    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn keys(&self) -> impl Iterator<Item = &String> {
        self.0.keys()
    }
}

/// A macro's rules, or the definition's text to read them from when first asked for
#[derive(Clone)]
struct Rules(std::rc::Rc<RulesCell>);

struct RulesCell {
    rules: std::cell::OnceCell<std::rc::Rc<[Rule]>>,
    digest: std::cell::OnceCell<crate::key::Key>,
    later: Option<(Box<str>, u16, bool, Option<std::rc::Rc<DefinitionSite>>)>,
}

impl Rules {
    fn now(rules: std::rc::Rc<[Rule]>) -> Self {
        Rules(std::rc::Rc::new(RulesCell { digest: Default::default(), rules: rules.into(), later: None }))
    }

    fn later(inner: &str, edition: u16, external: bool, site: Option<std::rc::Rc<DefinitionSite>>) -> Self {
        Rules(std::rc::Rc::new(RulesCell { digest: Default::default(), rules: std::cell::OnceCell::new(), later: Some((inner.into(), edition, external, site)) }))
    }

    fn get(&self) -> &std::rc::Rc<[Rule]> {
        self.0.rules.get_or_init(|| {
            let (inner, edition, external, site) = self.0.later.as_ref().expect("a macro's rules or its text");
            match parse_rules(inner, *edition, *external, None) {
                Ok(mut rules) => {
                    for rule in &mut rules {
                        rule.site = site.clone();
                    }
                    rules.into()
                }
                // (a text that is no token stream: no rules, rustc's error at the definition then)
                Err(_) => {
                    BAD_DEF.with(|c| c.set(true));
                    Vec::new().into()
                }
            }
        })
    }
}

/// Public aliases of an exported macro in a directly depended-on crate.
#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub struct DependencyMacroReexports {
    pub roots: Vec<String>,
    pub definitions: std::ops::Range<usize>,
    pub aliases: Vec<(Vec<String>, String)>,
}

fn dependency_macro_key(start: usize, name: &str) -> String {
    format!("{start}::{name}")
}

/// rustc's fragment specifiers
const FRAGS: &[&str] = &["block", "expr", "expr_2021", "ident", "item", "lifetime", "literal", "meta", "pat", "pat_param", "path", "stmt", "tt", "ty", "vis"];

thread_local! {
    /// The first fragment specifier of a `macro_rules!` matcher that is none of rustc's (`$x:id`), met while the
    /// definitions are read: the driver reports it, "invalid fragment specifier"
    pub static BAD_FRAGMENT: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

thread_local! {
    /// A matcher's fragment that a token rustc does not allow after it follows (`$e:expr +`): the fragment as
    /// written, `$e:expr`, and rustc's message; the driver finds its place in the source
    pub static BAD_FOLLOW: std::cell::RefCell<Option<(String, String, String)>> = const { std::cell::RefCell::new(None) };
}

thread_local! {
    /// Whether a `macro_rules!` definition was read that rustc rejects (no rule, a matcher outside delimiters, a rule
    /// cut short): macro_def_err finds it in the source then
    pub static BAD_DEF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// rustc's error for the first `macro_rules!` definition of src it rejects when it reads the definitions, used or not:
/// one delimited by parentheses or brackets with no `;` after it, one with no rule, a matcher that is no delimited
/// group, a rule without its `=>` or its body
#[cold]
pub fn macro_def_err(src: &str) -> Option<String> {
    macro_def_err_with_lints(src, |_| false)
}

/// Check even unused arms when the definition's lint level requires it.
pub fn macro_def_err_with_lints(src: &str, misuse_denied: impl Fn(usize) -> bool) -> Option<String> {
    let b = src.as_bytes();
    let toks = crate::lexer::tokenize(b);
    let (close, _) = bracket_tables::<false>(b, &toks);
    let sym = |k: usize, c: u8| k < toks.len() && toks[k].0 == 1 && b[toks[k].1] == c;
    let open = |k: usize| (sym(k, b'(') || sym(k, b'[') || sym(k, b'{')) && close[k] != usize::MAX;
    let err = |k: usize, m: &str| {
        let off = toks[k].1;
        let line = 1 + b[..off].iter().filter(|&&c| c == b'\n').count();
        let col = src[..off].chars().rev().take_while(|&c| c != '\n').count() + 1;
        Some(format!("{line}:{col}: {m}"))
    };
    let mut i = 0;
    while i + 3 < toks.len() {
        if !(toks[i].0 == 0 && &b[toks[i].1..toks[i].2] == b"macro_rules" && sym(i + 1, b'!') && toks[i + 2].0 == 0 && open(i + 3)) {
            i += 1;
            continue;
        }
        let (o, c) = (i + 3, close[i + 3]);
        if !sym(o, b'{') && !sym(c + 1, b';') {
            return err(o, "macros that expand to items must be delimited with braces or followed by a semicolon");
        }
        if o + 1 == c {
            return err(i, "macros must contain at least one rule");
        }
        let mut j = o + 1;
        while j < c {
            // (a rule's attribute, `#[doc = ".."]`)
            if sym(j, b'#') && sym(j + 1, b'[') && open(j + 1) {
                j = close[j + 1] + 1;
                continue;
            }
            // (an attribute's or a derive's rule, `attr(args) (input) => ..`: E0658 without its feature, at the
            // definition; with it, its matcher follows the arguments)
            let w = &b[toks[j].1..toks[j].2];
            if toks[j].0 == 0 && (w == b"attr" || w == b"derive") && open(j + 1) {
                let (feat, what) = if w == b"attr" { ("macro_attr", "attributes") } else { ("macro_derive", "derives") };
                if !src.contains(feat) {
                    return err(i, &format!("`macro_rules!` {what} are unstable (E0658)"));
                }
                j = close[j + 1] + 1;
            }
            if !open(j) {
                return err(j, "invalid macro matcher; matchers must be contained in balanced delimiters");
            }
            let matcher = j;
            let m = close[j];
            // (the matcher's `$name:kind` / `$( .. ) sep op`, as bad_matcher reads them)
            let kleene = |k: usize| sym(k, b'*') || sym(k, b'+') || sym(k, b'?');
            let tx = |k: usize| if k < toks.len() { &b[toks[k].1..toks[k].2] } else { &b[0..0] };
            let kind_at = |k: usize| k + 1 < toks.len() && sym(k, b':') && toks[k + 1].0 == 0;
            // (the operator of the repetition whose group closes at e: right after it, after a one-token separator, or
            // after `::`. A delimiter is no separator: in `($($b:tt))*` the `)` closes the outer group, and the `*` is
            // not the repetition's)
            let delim = |k: usize| [b'(', b')', b'[', b']', b'{', b'}'].iter().any(|&c| sym(k, c));
            let op_at = |e: usize| {
                if kleene(e + 1) {
                    Some(e + 1)
                } else if kleene(e + 2) && !delim(e + 1) {
                    Some(e + 2)
                } else if sym(e + 1, b':') && sym(e + 2, b':') && kleene(e + 3) {
                    Some(e + 3)
                } else {
                    None
                }
            };
            let empty_inner = |mut k: usize, to: usize| {
                while k < to {
                    if sym(k, b'$') && k + 1 < toks.len() && toks[k + 1].0 == 0 && kind_at(k + 2) && tx(k + 3) == b"vis" {
                        k += 4;
                        continue;
                    }
                    if !(sym(k, b'$') && open(k + 1)) {
                        return false;
                    }
                    let Some(o) = op_at(close[k + 1]) else { return false };
                    if !(sym(o, b'*') || sym(o, b'?')) {
                        return false;
                    }
                    k = o + 1;
                }
                true
            };
            let mut seen: Vec<&[u8]> = vec![];
            for q in j + 1..m {
                if !sym(q, b'$') || q + 1 >= toks.len() {
                    continue;
                }
                if toks[q + 1].0 == 0 {
                    let n = tx(q + 1);
                    if kind_at(q + 2) {
                        if seen.contains(&n) {
                            return err(q, "duplicate matcher binding");
                        }
                        seen.push(n);
                    } else if n != b"crate" {
                        return err(q, "missing fragment specifier");
                    }
                } else if sym(q + 1, b'(') && open(q + 1) {
                    let e = close[q + 1];
                    // (at the `(` of `$(`, as rustc)
                    let Some(o) = op_at(e) else { return err(q + 1, "expected one of: `*`, `+`, or `?`") };
                    if o == e + 1 && empty_inner(q + 2, e) {
                        return err(q + 1, "repetition matches empty token tree");
                    }
                }
            }
            j = m + 1;
            if j >= c {
                return err(m, "expected `=>`, found end of macro arguments");
            }
            if !(sym(j, b'=') && sym(j + 1, b'>') && toks[j].2 == toks[j + 1].1) {
                return None;
            }
            j += 2;
            if j >= c {
                return err(j - 1, "macro definition ended unexpectedly");
            }
            if !open(j) {
                return err(j, "macro rhs must be delimited");
            }
            // (the body: `$[..]` is no meta-variable expression (those are `${..}`), rustc's "expected `(` or `{`,
            // found `[`" at the `[`)
            if let Some(q) = (j + 1..close[j]).find(|&q| sym(q, b'$') && tx(q + 1) == b"[" && toks[q].2 == toks[q + 1].1) {
                return err(q + 1, "expected `(` or `{`, found `[`");
            }
            for q in j + 1..close[j] {
                if sym(q, b'$') && sym(q + 1, b'{') && matches!(tx(q + 2), b"concat" | b"concat_str") && sym(q + 3, b'(') {
                    let name = String::from_utf8_lossy(tx(q + 2));
                    return err(q, &format!("the `{name}` meta-variable expression is unstable (E0658)"));
                }
            }
            let deny = misuse_denied(toks[i].1);
            let mut arms = vec![(matcher, j, false)];
            while let Some((lhs, rhs, nested)) = arms.pop() {
                // A reference inherits the repetitions enclosing its binding.
                // Additional repetitions may be driven by a different binding.
                let mut bindings = HashMap::default();
                let mut enclosing = Vec::new();
                for side in [lhs, rhs] {
                    let mut q = side + 1;
                    enclosing.clear();
                    while q < close[side] {
                        enclosing.retain(|&(end, _)| q < end);
                        if side == rhs && tx(q) == b"macro_rules" && sym(q + 1, b'!') {
                            let open_at = q + if sym(q + 2, b'$') { 4 } else { 3 };
                            if open(open_at) && close[open_at] <= close[side] {
                                let mut arm = open_at + 1;
                                while open(arm) && close[arm] < close[open_at] {
                                    let body = close[arm] + 3;
                                    if !open(body) || close[body] >= close[open_at] { break; }
                                    arms.push((arm, body, true));
                                    arm = close[body] + 1;
                                    if sym(arm, b';') { arm += 1; }
                                }
                                q = close[open_at] + 1;
                                continue;
                            }
                        }
                        if !sym(q, b'$') {
                            q += 1;
                            continue;
                        }
                        if side == rhs && (sym(q + 1, b'$') || sym(q + 1, b'{') && matches!(tx(q + 2), b"count" | b"ignore" | b"index" | b"len"))
                            && !src.contains("macro_metavar_expr")
                        {
                            return err(q, "meta-variable expressions are unstable (E0658)");
                        }
                        if deny {
                            if sym(q + 1, b'(') && open(q + 1) && let Some(op) = op_at(close[q + 1]) {
                                enclosing.push((close[q + 1], tx(op)));
                            } else if toks[q + 1].0 == 0 && tx(q + 1) != b"crate" {
                                let name = tx(q + 1);
                                if side == lhs && kind_at(q + 2) {
                                    let ops: Vec<_> = enclosing.iter().map(|&(_, op)| op).collect();
                                    if bindings.insert(name, ops).is_some() {
                                        return err(q, "duplicate matcher binding");
                                    }
                                } else if side == rhs {
                                    if let Some(ops) = bindings.get(name) {
                                        if ops.len() > enclosing.len() {
                                            return err(q, &format!("variable `{}` is still repeating at this depth", String::from_utf8_lossy(name)));
                                        }
                                        if ops.iter().zip(&enclosing).any(|(expected, (_, actual))| expected != actual) {
                                            return err(q, "meta-variable repeats with different Kleene operator");
                                        }
                                    } else if !nested {
                                        return err(q, &format!("unknown macro variable `{}`", String::from_utf8_lossy(name)));
                                    }
                                }
                            }
                        }
                        q += 1;
                    }
                }
            }
            j = close[j] + 1;
            if sym(j, b';') {
                j += 1;
            } else if j < c {
                return err(j, "expected `;` between macro rules");
            }
        }
        i = c + 1;
    }
    None
}

thread_local! {
    /// A `$name` of a rule's body that its matcher does not bind, kept in the expansion (an inner `macro_rules!`'s, else
    /// rustc's "cannot find macro parameter"): its name, and whether it is in a repetition of no variable bound there
    pub static UNBOUND: std::cell::RefCell<Option<(String, bool)>> = const { std::cell::RefCell::new(None) };
}

#[cold]
fn unbound(n: &str, rep: bool) {
    UNBOUND.with(|c| {
        if c.borrow().is_none() {
            *c.borrow_mut() = Some((n.to_string(), rep));
        }
    });
}

/// rustc's error for a rule's `$name` its matcher does not bind, when it is left in the expansion (`expanded`): at its
/// first use in a rule's body in src (not a matcher's `$name:frag`), "cannot find macro parameter `$name` in this
/// scope"; or, in a repetition (`rep`), "attempted to repeat an expression containing no syntax variables matched as
/// repeating at this depth" at the repetition's `$`
#[cold]
pub fn unbound_err(expanded: &str, src: &str, name: &str, rep: bool) -> Option<String> {
    let has = |s: &str| -> Option<(Vec<(u8, usize, usize)>, Vec<usize>)> {
        let b = s.as_bytes();
        let toks = crate::lexer::tokenize(b);
        let at: Vec<usize> = (1..toks.len())
            .filter(|&k| toks[k - 1].0 == 1 && b[toks[k - 1].1] == b'$' && toks[k].0 == 0 && &b[toks[k].1..toks[k].2] == name.as_bytes())
            .filter(|&k| !(k + 1 < toks.len() && toks[k + 1].0 == 1 && b[toks[k + 1].1] == b':'))
            .collect();
        (!at.is_empty()).then_some((toks, at))
    };
    // (most expansions keep no `$`: one byte search first)
    if !expanded.contains('$') {
        return None;
    }
    has(expanded)?;
    let (toks, at) = has(src)?;
    let b = src.as_bytes();
    let mut k = at[0] - 1;
    if rep {
        // (the `$(` around it)
        let (close, _) = bracket_tables::<false>(b, &toks);
        let o = (1..k).rev().find(|&j| toks[j - 1].0 == 1 && b[toks[j - 1].1] == b'$' && toks[j].0 == 1 && b[toks[j].1] == b'(' && close[j] > k)?;
        k = o - 1;
    }
    let off = toks[k].1;
    let line = 1 + b[..off].iter().filter(|&&c| c == b'\n').count();
    let col = src[..off].chars().rev().take_while(|&c| c != '\n').count() + 1;
    Some(if rep {
        format!("{line}:{col}: attempted to repeat an expression containing no syntax variables matched as repeating at this depth")
    } else {
        format!("{line}:{col}: cannot find macro parameter `${name}` in this scope")
    })
}

thread_local! {
    /// The name of a `#[macro_export]` macro defined twice (E0428), met while the definitions are read
    pub static DUP_EXPORT: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
    /// The names of the `#[macro_export]` macros the definitions read had (the driver resets it before an expansion)
    pub static EXPORTED: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[cold]
fn dup_export(n: &str) {
    DUP_EXPORT.with(|c| {
        if c.borrow().is_none() {
            *c.borrow_mut() = Some(n.to_string());
        }
    });
}

#[cold]
fn bad_fragment(k: &str) {
    BAD_FRAGMENT.with(|c| {
        if c.borrow().is_none() {
            *c.borrow_mut() = Some(k.to_string());
        }
    });
}

fn parse_pt(ts: TokenStream, is_pat: bool) -> Vec<Pt> {
    let toks: Vec<TokenTree> = ts.into_iter().collect();
    let mut out = vec![];
    let mut i = 0;
    while i < toks.len() {
        match &toks[i] {
            // (a doc comment in a matcher is ignored, as rustc does; not `#[doc = $s:literal]`, which matches the
            //  call's doc comments: syn's `define_punctuation_structs!`)
            TokenTree::Punct(p)
                if is_pat
                    && p.as_char() == '#'
                    && matches!(toks.get(i + 1), Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Bracket && {
                        let mut it = g.stream().into_iter();
                        matches!(it.next(), Some(TokenTree::Ident(d)) if d == "doc")
                            && matches!(it.next(), Some(TokenTree::Punct(e)) if e.as_char() == '=')
                            && matches!(it.next(), Some(TokenTree::Literal(_)))
                            && it.next().is_none()
                    }) =>
            {
                i += 2;
            }
            TokenTree::Punct(p) if p.as_char() == '$' && i + 1 < toks.len() => match &toks[i + 1] {
                TokenTree::Ident(id) => {
                    // `$x:expr` (パターン) / `$x` (本体)
                    if is_pat
                        && i + 3 < toks.len()
                        && matches!(&toks[i + 2], TokenTree::Punct(c) if c.as_char() == ':')
                    {
                        if let TokenTree::Ident(k) = &toks[i + 3] {
                            let k = k.to_string();
                            if !FRAGS.contains(&k.as_str()) {
                                bad_fragment(&k);
                            }
                            out.push(Pt::Var(id.to_string(), k, p.span()));
                            i += 4;
                            continue;
                        }
                    }
                    out.push(Pt::Var(id.to_string(), String::new(), p.span()));
                    i += 2;
                }
                TokenTree::Group(g) if g.delimiter() == Delimiter::Parenthesis => {
                    let inner = parse_pt(g.stream(), is_pat);
                    // `$( .. ) sep op` / `$( .. ) op`
                    let mut j = i + 2;
                    let mut sep = None;
                    let mut op = '\0';
                    if let Some(TokenTree::Punct(p)) = toks.get(j) {
                        if matches!(p.as_char(), '*' | '+' | '?') {
                            op = p.as_char();
                            j += 1;
                        } else {
                            sep = Some(toks[j].clone());
                            j += 1;
                            // (`::` as the separator (`$($s:ident)::+`): the joint first `:` stands for the pair)
                            if p.spacing() == Spacing::Joint && matches!(toks.get(j), Some(TokenTree::Punct(q)) if q.as_char() == p.as_char()) {
                                j += 1;
                            } else if let TokenTree::Punct(p) = &toks[j - 1] {
                                // (a lone punct separator is never joint, so a joint one always means the pair)
                                sep = Some(TokenTree::Punct(proc_macro2::Punct::new(p.as_char(), Spacing::Alone)));
                            }
                            if let Some(TokenTree::Punct(q)) = toks.get(j) {
                                if matches!(q.as_char(), '*' | '+' | '?') {
                                    op = q.as_char();
                                    j += 1;
                                }
                            }
                        }
                    } else if let Some(t) = toks.get(j) {
                        sep = Some(t.clone());
                        j += 1;
                        if let Some(TokenTree::Punct(q)) = toks.get(j) {
                            op = q.as_char();
                            j += 1;
                        }
                    }
                    // (`$($b:tt)` with no `*` / `+` / `?` after it: rustc's error in a matcher, as `*` here)
                    if !matches!(op, '*' | '+' | '?') {
                        if is_pat {
                            BAD_DEF.with(|c| c.set(true));
                        }
                        op = '*';
                    }
                    out.push(Pt::Rep(inner, sep, op, toks[i].span()));
                    i = j;
                }
                _ => {
                    // This is already a recursive walk of the transcriber.
                    // Flag a misplaced `$[...]` or gated `${...}` / `$$` here,
                    // without reparsing the stream or scanning literal contents.
                    if !is_pat && (matches!(&toks[i + 1], TokenTree::Group(g)
                        if matches!(g.delimiter(), Delimiter::Bracket | Delimiter::Brace))
                        || matches!(&toks[i + 1], TokenTree::Punct(p) if p.as_char() == '$'))
                    {
                        BAD_DEF.with(|c| c.set(true));
                    }
                    out.push(Pt::Tok(toks[i].clone()));
                    i += 1;
                }
            },
            TokenTree::Group(g) => {
                out.push(Pt::Group(g.delimiter(), parse_pt(g.stream(), is_pat), g.span()));
                i += 1;
            }
            t => {
                out.push(Pt::Tok(t.clone()));
                i += 1;
            }
        }
    }
    out
}

fn same_tok(a: &TokenTree, b: &TokenTree) -> bool {
    match (a, b) {
        // (a rule's literal name matches the name renamed for hygiene, `closure__mh`, as rustc matches names)
        (TokenTree::Ident(x), TokenTree::Ident(y)) => {
            x == y || {
                let (x, y) = (x.to_string(), y.to_string());
                let base = |s: &str| -> String {
                    let mut s = s;
                    while let Some(t) = s.strip_suffix("__mh") {
                        s = t;
                    }
                    s.to_string()
                };
                (x.ends_with("__mh") || y.ends_with("__mh")) && base(&x) == base(&y)
            }
        }
        (TokenTree::Punct(x), TokenTree::Punct(y)) => x.as_char() == y.as_char(),
        (TokenTree::Literal(x), TokenTree::Literal(y)) => x.to_string() == y.to_string(),
        // (目印としてのグループ: 括弧の種類が同じなら)
        (TokenTree::Group(x), TokenTree::Group(y)) => x.delimiter() == y.delimiter(),
        _ => false,
    }
}

/// rustc's operators of two characters, which its lexer glues from joint ones (`=>`, `::`, `..`; `..=` / `...` /
/// `<<=` / `>>=` of three)
fn glues(a: char, b: char) -> bool {
    matches!(
        (a, b),
        ('=', '=' | '>') | ('<', '=' | '<') | ('>', '=' | '>') | ('!', '=') | ('&', '&' | '=') | ('|', '|' | '=') | ('+' | '*' | '/' | '%' | '^', '=') | ('-', '=' | '>') | ('.', '.') | (':', ':')
    )
}

/// How many punct characters rustc's token at t[n] takes: 0 when t[n] is inside one (the `=` of `..=`)
fn op_len(t: &[TokenTree], n: usize) -> usize {
    let ch = |k: usize| match t.get(k) {
        Some(TokenTree::Punct(p)) => Some((p.as_char(), p.spacing() == Spacing::Joint)),
        _ => None,
    };
    // (from the start of the run of joint puncts t[n] is in, greedily, as rustc glues them)
    let mut k = n;
    while k > 0 && matches!(ch(k - 1), Some((_, true))) {
        k -= 1;
    }
    loop {
        let Some((a, joint)) = ch(k) else { return 0 };
        let mut len = 1;
        if let (true, Some((b, joint2))) = (joint, ch(k + 1)) {
            if glues(a, b) {
                len = 2;
                if joint2 && matches!((a, b, ch(k + 2).map(|c| c.0)), ('.', '.', Some('.' | '=')) | ('<', '<', Some('=')) | ('>', '>', Some('='))) {
                    len = 3;
                }
            }
        }
        if k >= n {
            return if k == n { len } else { 0 };
        }
        k += len;
    }
}

/// What a fragment or a repetition ends before: the matcher's next token and, for a punct, the whole operator rustc's
/// lexer glues from it there (`=>` for its joint `=`), its characters in `op[..len]` (len 0: not a punct)
#[derive(Clone)]
struct Stop {
    t: TokenTree,
    op: [char; 3],
    len: u8,
}

impl Stop {
    /// A repetition's separator: a joint punct stands for the pair (`::`), as parse_pt reads it
    fn of_sep(t: &TokenTree) -> Stop {
        match t {
            TokenTree::Punct(p) if p.spacing() == Spacing::Joint => Stop { t: t.clone(), op: [p.as_char(), p.as_char(), ' '], len: 2 },
            TokenTree::Punct(p) => Stop { t: t.clone(), op: [p.as_char(), ' ', ' '], len: 1 },
            _ => Stop { t: t.clone(), op: [' '; 3], len: 0 },
        }
    }
}

/// Whether t[n] is the matcher's next token s. A punct is rustc's whole token, compared by its spelling: the `=>` of
/// the matcher is neither the `=` in `..=` (`$p:pat => ..` of `b'0'..=b'9' => ..`) nor `==` (`$e:expr => ..` of
/// `1 == 1 => ..`), a lone `|` not the first of `||`
fn at_stop(t: &[TokenTree], n: usize, s: &Stop) -> bool {
    if s.len == 0 {
        return same_tok(&t[n], &s.t);
    }
    let len = s.len as usize;
    (0..len).all(|k| matches!(t.get(n + k), Some(TokenTree::Punct(p)) if p.as_char() == s.op[k])) && op_len(t, n) == len
}

/// パターンの位置 k から後ろで最初に現れる具体的なトークン (断片の終わりの目印)。A punct with the whole operator it
/// starts in the matcher, glued as rustc's lexer glues it
fn next_lit(pat: &[Pt], k: usize, follow: Option<&Stop>) -> Option<Stop> {
    let punct = |j: usize| match pat.get(j) {
        Some(Pt::Tok(TokenTree::Punct(p))) => Some((p.as_char(), p.spacing() == Spacing::Joint)),
        _ => None,
    };
    match pat.get(k) {
        Some(Pt::Tok(t @ TokenTree::Punct(p))) => {
            let mut op = [p.as_char(), ' ', ' '];
            let mut len = 1;
            if let (true, Some((b, joint2))) = (p.spacing() == Spacing::Joint, punct(k + 1)) {
                if glues(op[0], b) {
                    op[1] = b;
                    len = 2;
                    if let (true, Some((c, _))) = (joint2, punct(k + 2)) {
                        if matches!((op[0], b, c), ('.', '.', '.' | '=') | ('<', '<', '=') | ('>', '>', '=')) {
                            op[2] = c;
                            len = 3;
                        }
                    }
                }
            }
            Some(Stop { t: t.clone(), op, len })
        }
        Some(Pt::Tok(t)) => Some(Stop { t: t.clone(), op: [' '; 3], len: 0 }),
        // (`$t:ty { .. }`: 次が括弧のグループなら、同じ種類の括弧で断片が終わる)
        Some(Pt::Group(d, _, _)) if *d != Delimiter::None => {
            Some(Stop { t: TokenTree::Group(proc_macro2::Group::new(*d, TokenStream::new())), op: [' '; 3], len: 0 })
        }
        Some(Pt::Rep(_, Some(s), _, _)) => Some(Stop::of_sep(s)),
        Some(_) => None,
        None => follow.cloned(),
    }
}

/// 式の中でオペランドにならない (後ろに続きがある) キーワード
fn is_expr_keyword(s: &str) -> bool {
    matches!(
        s,
        "as" | "async" | "box" | "break" | "const" | "continue" | "crate" | "dyn" | "else" | "for" | "if" | "impl" | "in" | "let" | "loop" | "match" | "move" | "mut" | "ref" | "return" | "static" | "unsafe" | "while" | "where" | "yield"
    )
}

/// rustc's `Token::can_begin_expr`: whether an expression can start at t[0]. A rule whose `$e:expr` would start at a
/// token no expression starts with does not match, and the next rule is tried: writeable's `(@internal, $a:expr, ..)`
/// after `($a:expr, $b:expr, $c:expr, $($arg:tt)+)`, which would take `@internal` as `$a` and call itself without end
fn expr_may_begin(t: &[TokenTree]) -> bool {
    match t.first() {
        // (a punctuation joint with the next is one of rustc's tokens when they glue: `!=`, `*=`, `|=`, `&=`, `-=`, `->`,
        // `<=`, `<-`, `<<=` start no expression; `!!x`, `&&x`, `||`, `<<T as Tr>::f` do)
        Some(TokenTree::Punct(p)) => match p.as_char() {
            // (unary operators, closures, references)
            c @ ('!' | '*' | '|' | '&') => !pair_at(t, 0, c, '='),
            '-' => !pair_at(t, 0, '-', '>') && !pair_at(t, 0, '-', '='),
            // (a qualified path)
            '<' => !pair_at(t, 0, '<', '=') && !pair_at(t, 0, '<', '-') && !(pair_at(t, 0, '<', '<') && pair_at(t, 1, '<', '=')),
            // (an attribute, a label)
            '#' | '\'' => true,
            // (a range `..x`, a path `::a`; not `.5` or `:x`)
            '.' => pair_at(t, 0, '.', '.'),
            ':' => pair_at(t, 0, ':', ':'),
            _ => false,
        },
        // (the reserved words that start no expression in any edition: `pub`, `struct`, `mut` ..)
        Some(TokenTree::Ident(i)) => !NO_EXPR_WORDS.iter().any(|w| i == w),
        _ => true,
    }
}

const NO_EXPR_WORDS: &[&str] = &[
    "as", "else", "enum", "extern", "fn", "impl", "in", "mod", "mut", "pub", "ref", "struct", "trait", "type", "use", "where", "abstract", "become",
    "final", "macro", "override", "priv", "typeof", "unsized", "virtual",
];

fn punct_at(t: &[TokenTree], i: usize, c: char) -> bool {
    matches!(t.get(i), Some(TokenTree::Punct(p)) if p.as_char() == c)
}

/// `::` at t[i] (a joint `:` and another), `->` likewise
fn pair_at(t: &[TokenTree], i: usize, a: char, b: char) -> bool {
    matches!(t.get(i), Some(TokenTree::Punct(p)) if p.as_char() == a && p.spacing() == Spacing::Joint) && punct_at(t, i + 1, b)
}

fn word_at(t: &[TokenTree], i: usize, w: &str) -> bool {
    matches!(t.get(i), Some(TokenTree::Ident(x)) if x == w)
}

/// rustc's reserved words that start no path segment (`self` / `Self` / `super` / `crate` do)
fn reserved_word(s: &str, edition: u16) -> bool {
    crate::parse::reserved_kw(s, false) || crate::parse::unused_kw(s) || matches!(s, "true" | "false" | "mut" | "ref" | "_")
        || edition >= 2018 && matches!(s, "async" | "await" | "dyn" | "try") || edition >= 2024 && s == "gen"
}

/// Where the `<..>` that opens at t[i] closes (the `>` of a `->` in it closes nothing: `Box<dyn Fn() -> u8>`)
fn angle_end(t: &[TokenTree], i: usize) -> Option<usize> {
    if !punct_at(t, i, '<') {
        return None;
    }
    let mut d = 0u32;
    for k in i..t.len() {
        if let TokenTree::Punct(p) = &t[k] {
            match p.as_char() {
                '<' => d += 1,
                '>' if !pair_at(t, k.wrapping_sub(1), '-', '>') => {
                    d -= 1;
                    if d == 0 {
                        return Some(k + 1);
                    }
                }
                ';' => return None,
                _ => {}
            }
        }
    }
    None
}

/// A generic argument is a lifetime, a type or a const argument. An associated
/// type may have arguments itself before its equality or bound.
fn generic_end(args: &[TokenTree], open: usize, edition: u16) -> Option<usize> {
    let mut i = open + 1;
    loop {
        if punct_at(args, i, '>') { return Some(i + 1); }
        if i >= args.len() { return None; }
        if punct_at(args, i, '\'') && matches!(args.get(i + 1), Some(TokenTree::Ident(_))) {
            i += 2;
        } else if matches!(args.get(i), Some(TokenTree::Literal(_)))
            || matches!(args.get(i), Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Brace)
            || word_at(args, i, "true") || word_at(args, i, "false")
        {
            i += 1;
        } else if punct_at(args, i, '-') && matches!(args.get(i + 1), Some(TokenTree::Literal(_))) {
            i += 2;
        } else {
            let start = i;
            i = ty_end(args, i, true, edition)?;
            if matches!(args.get(start), Some(TokenTree::Ident(_))) {
                if punct_at(args, i, '=') {
                    i = ty_end(args, i + 1, true, edition)?;
                } else if punct_at(args, i, ':') && !pair_at(args, i, ':', ':') {
                    i += 1;
                    if !punct_at(args, i, '>') && !punct_at(args, i, ',') { i = bounds_end(args, i, true, edition)?; }
                }
            }
        }
        if punct_at(args, i, '>') { return Some(i + 1); }
        if !punct_at(args, i, ',') { return None; }
        i += 1;
    }
}

/// Where the path at t[i..] ends, read as rustc reads a `path` fragment (a type's path): `a::B<T>::C`, `B::<T>`,
/// `Fn(u8) -> u8`, `<T as Tr>::Out`, `::std::X`. None when no path starts there
fn path_end(t: &[TokenTree], i: usize, edition: u16) -> Option<usize> {
    // (a type or path another macro passed on: one path, as rustc reads it)
    if t.get(i).is_some_and(is_opaque) {
        return Some(i + 1);
    }
    let mut j = i;
    if punct_at(t, j, '<') {
        j = angle_end(t, j)?;
        if !pair_at(t, j, ':', ':') {
            return None;
        }
        j += 2;
    } else if pair_at(t, j, ':', ':') {
        j += 2;
    }
    loop {
        match t.get(j) {
            Some(TokenTree::Ident(id)) => {
                let w = id.to_string();
                if reserved_word(&w, edition) {
                    return None;
                }
            }
            _ => return None,
        }
        j += 1;
        // (generic arguments `B<T>` / `B::<T>`, or parenthesized ones `Fn(A) -> R` / `Fn::(A) -> R`)
        let paren = |k: usize| matches!(t.get(k), Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis);
        if pair_at(t, j, ':', ':') && punct_at(t, j + 2, '<') {
            j = generic_end(t, j + 2, edition)?;
        } else if punct_at(t, j, '<') {
            j = generic_end(t, j, edition)?;
        } else if paren(j) || (pair_at(t, j, ':', ':') && paren(j + 2)) {
            j += if paren(j) { 1 } else { 3 };
            if pair_at(t, j, '-', '>') {
                j = ty_end(t, j + 2, false, edition)?;
            }
        }
        if pair_at(t, j, ':', ':') {
            // A glob or a brace starts a use tree. The captured path ends before it.
            if punct_at(t, j + 2, '*') || matches!(t.get(j + 2), Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Brace) {
                return Some(j);
            }
            j += 2;
            continue;
        }
        return Some(j);
    }
}

fn bound_modifier(t: &[TokenTree], i: usize, edition: u16) -> bool {
    punct_at(t, i, '?') || punct_at(t, i, '~') || punct_at(t, i, '!')
        || word_at(t, i, "const") || edition >= 2018 && word_at(t, i, "async")
}

fn bound_started(t: &[TokenTree], i: usize, edition: u16) -> bool {
    bound_modifier(t, i, edition) || word_at(t, i, "use") || word_at(t, i, "for")
        || matches!(t.get(i), Some(TokenTree::Ident(id)) if !reserved_word(&id.to_string(), edition))
        || pair_at(t, i, ':', ':') || punct_at(t, i, '<') || punct_at(t, i, '+')
}

/// Where one bound at t[i..] ends: `'a`, `?Sized`, `for<'a> Fn(&'a u8)`, `(Tr)`, `use<'a>`, `~const Tr`
fn bound_end(t: &[TokenTree], i: usize, edition: u16) -> Option<usize> {
    if punct_at(t, i, '\'') && matches!(t.get(i + 1), Some(TokenTree::Ident(_))) {
        return Some(i + 2);
    }
    if matches!(t.get(i), Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis) {
        return Some(i + 1);
    }
    let mut j = i;
    while bound_modifier(t, j, edition) {
        j += 1;
    }
    if word_at(t, j, "use") {
        return angle_end(t, j + 1);
    }
    if word_at(t, j, "for") {
        if j != i { return None; }
        j = angle_end(t, j + 1)?;
    }
    // In 2015 a modifier or a binder has already selected a trait path, where
    // `dyn` can be an identifier. At the start of a bound it has special syntax.
    if word_at(t, j, "dyn") && !(punct_at(t, i, '?') || word_at(t, i, "for")) { return None; }
    // (a type another macro passed on begins no bound, as rustc's can_begin_bound: `impl $ty` is no type there)
    if t.get(j).is_some_and(is_opaque_ty) { return None; }
    path_end(t, j, edition)
}

/// Bounds from t[i]: `Tr + Send + 'a`, and a `+` after the last (`dyn Debug +`, as rustc's parse_generic_bounds eats
/// it); only the first bound when not `plus`
fn bounds_end(t: &[TokenTree], i: usize, plus: bool, edition: u16) -> Option<usize> {
    let j = bound_end(t, i, edition)?;
    if plus { more_bounds(t, j, edition) } else { Some(j) }
}

/// Where the `+ Bound`s from t[j] end (j itself when there is no `+`)
fn more_bounds(t: &[TokenTree], mut j: usize, edition: u16) -> Option<usize> {
    while punct_at(t, j, '+') {
        match bound_end(t, j + 1, edition) {
            Some(e) => j = e,
            None if bound_started(t, j + 1, edition) => return None,
            None => return Some(j + 1),
        }
    }
    Some(j)
}

/// `fn(u8) -> u8`, `unsafe extern "C" fn()` from t[i]
fn fn_ptr_end(t: &[TokenTree], i: usize, edition: u16) -> Option<usize> {
    let mut j = i;
    if word_at(t, j, "unsafe") {
        j += 1;
    }
    if word_at(t, j, "extern") {
        j += 1;
        if matches!(t.get(j), Some(TokenTree::Literal(_))) {
            j += 1;
        }
    }
    if !word_at(t, j, "fn") || !matches!(t.get(j + 1), Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis) {
        return None;
    }
    j += 2;
    if pair_at(t, j, '-', '>') {
        return ty_end(t, j + 2, false, edition);
    }
    Some(j)
}

/// Where the type at t[i..] ends, as rustc's parser reads a `ty` fragment: a type ends where its grammar does, not at
/// the token the matcher has next (`$($t:ty)|+ = $e:expr` of `u16|u32 = 1`, `|$p:ident: $t:ty| $e:expr` of
/// `|x: F| f(x)`). None when no type starts there. `plus`: a path's bounds go on (`Tr + Send`), not after `&` / `*` /
/// `->`
fn ty_end(t: &[TokenTree], i: usize, plus: bool, edition: u16) -> Option<usize> {
    let path = |t: &[TokenTree], i: usize| -> Option<usize> {
        let j = path_end(t, i, edition)?;
        // (a type macro, `m!(u8)`)
        if punct_at(t, j, '!') && matches!(t.get(j + 1), Some(TokenTree::Group(_))) {
            return Some(j + 2);
        }
        if plus && punct_at(t, j, '+') {
            return more_bounds(t, j, edition);
        }
        Some(j)
    };
    match t.get(i)? {
        TokenTree::Group(g) => match g.delimiter() {
            // (a parenthesized bound goes on with more: `(Debug) + Send`; a tuple, `(u8, char)`, ends at its group)
            Delimiter::Parenthesis if plus && punct_at(t, i + 1, '+') => {
                let inner: Vec<TokenTree> = g.stream().into_iter().collect();
                if !inner.is_empty() && bound_end(&inner, 0, edition) == Some(inner.len()) { more_bounds(t, i + 1, edition) } else { Some(i + 1) }
            }
            Delimiter::Parenthesis => Some(i + 1),
            // (a type or path another macro passed on: one type, as rustc reads it)
            Delimiter::None => Some(i + 1),
            Delimiter::Bracket => {
                let inner: Vec<TokenTree> = g.stream().into_iter().collect();
                let e = ty_end(&inner, 0, true, edition)?;
                if e == inner.len() { return Some(i + 1); }
                if !punct_at(&inner, e, ';') { return None; }
                let len = &inner[e + 1..];
                if len.is_empty() || !expr_may_begin(len) { return None; }
                // Single literals and identifiers are the usual lengths. For a compound
                // expression, check that the parser consumes it, including its last operand.
                if len.len() != 1 || !matches!(len[0], TokenTree::Literal(_) | TokenTree::Ident(_)) {
                    let ts: TokenStream = len.iter().cloned().collect();
                    if !crate::parse::valid_expr_fragment(&ts.to_string()) { return None; }
                }
                Some(i + 1)
            }
            _ => None,
        },
        TokenTree::Literal(_) => None,
        TokenTree::Punct(p) => match p.as_char() {
            '!' => Some(i + 1),
            '*' if word_at(t, i + 1, "const") || word_at(t, i + 1, "mut") => ty_end(t, i + 2, false, edition),
            '&' => {
                let mut j = i + 1;
                if punct_at(t, j, '&') {
                    j += 1;
                }
                if punct_at(t, j, '\'') && matches!(t.get(j + 1), Some(TokenTree::Ident(_))) {
                    j += 2;
                }
                if word_at(t, j, "mut") {
                    j += 1;
                }
                ty_end(t, j, false, edition)
            }
            '<' | ':' => path(t, i),
            // (a bare trait object: `?Sized`, `'a + Tr`)
            '?' | '\'' => bounds_end(t, i, plus, edition),
            _ => None,
        },
        TokenTree::Ident(id) => {
            let w = id.to_string();
            match w.as_str() {
                "_" => Some(i + 1),
                "dyn" if edition < 2018 && (t.get(i + 1).is_none() || punct_at(t, i + 1, '<') || punct_at(t, i + 1, '+') || pair_at(t, i + 1, ':', ':')) => path(t, i),
                "dyn" | "impl" => {
                    if let Some(end) = bound_end(t, i + 1, edition) {
                        return if plus { more_bounds(t, end, edition) } else { Some(end) };
                    }
                    // A captured type may have an empty bound list. Once a bound
                    // modifier or an associated path has started, a failed parse commits.
                    if bound_started(t, i + 1, edition) {
                        None
                    } else { Some(i + 1) }
                }
                "fn" | "unsafe" | "extern" => fn_ptr_end(t, i, edition),
                // (`for<'a> fn(&'a u8)`, or a bound: `for<'a> Fn(&'a u8)`)
                "for" => {
                    let j = angle_end(t, i + 1)?;
                    if word_at(t, j, "fn") || word_at(t, j, "unsafe") || word_at(t, j, "extern") {
                        fn_ptr_end(t, j, edition)
                    } else {
                        bounds_end(t, i, plus, edition)
                    }
                }
                _ => path(t, i),
            }
        }
    }
}

/// Whether a type can begin at t[0], as rustc's `can_begin_type` reads it
fn ty_may_begin(t: &[TokenTree], edition: u16) -> bool {
    match t.first() {
        Some(TokenTree::Ident(id)) => {
            let w = id.to_string();
            !reserved_word(&w, edition) || matches!(w.as_str(), "dyn" | "impl" | "fn" | "unsafe" | "extern" | "for" | "typeof")
        }
        Some(TokenTree::Group(g)) => matches!(g.delimiter(), Delimiter::Parenthesis | Delimiter::Bracket | Delimiter::None),
        // (by the whole operator rustc's lexer glues there: `<` and `<<` begin a type (`<T as Tr>::X`), `<=` and
        //  `<-` do not, `&&` does and `&=` does not)
        Some(TokenTree::Punct(p)) => match op_len(t, 0) {
            1 => matches!(p.as_char(), '!' | '*' | '&' | '?' | '\'' | '<') && !pair_at(t, 0, '<', '-'),
            2 => pair_at(t, 0, '&', '&') || pair_at(t, 0, '<', '<') || pair_at(t, 0, ':', ':'),
            _ => false,
        },
        _ => false,
    }
}

thread_local! {
    /// Once a type or path has begun parsing, a syntax error commits the whole rule,
    /// including a fragment inside a repetition. No later arm can consume it as text.
    static FRAG_FATAL: std::cell::Cell<Option<&'static str>> = const { std::cell::Cell::new(None) };
    /// A fragment other than `tt`, `ty` and `path` began at an opaque fragment: the call is matched again with its
    /// opaque fragments read as their tokens (opaque_fragments)
    static OPAQUE_ABORT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Whether a transcription in this expansion has written an opaque fragment's marker (OpaqueScope)
    static OPAQUE_WRITTEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Whether the source being expanded writes the name OPAQUE_FRAGMENT itself: then no transcription marks a
    /// fragment, and no group of that name is read as one (a `id!((__zust_fragment + 2))` keeps its tokens)
    static OPAQUE_OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// OPAQUE_OFF and OPAQUE_WRITTEN for one expansion of a source: off where the source has an identifier of the name (not
/// a comment's or a string's), and no marker written yet (a proc macro's output keeps its groups where no fragment was
/// marked). The outer expansion's again at its end, written if either wrote one
struct OpaqueScope(bool, bool);

impl OpaqueScope {
    fn new(src: &str) -> Self {
        let off = (src.contains(OPAQUE_FRAGMENT) || src.contains(CALLBACK_CRATE))
            && crate::lexer::tokenize_shared(src.as_bytes()).iter().any(|&(kind, start, end)| {
                kind == 0 && matches!(&src[start..end], OPAQUE_FRAGMENT | CALLBACK_CRATE)
            });
        OpaqueScope(OPAQUE_OFF.with(|c| c.replace(off)), OPAQUE_WRITTEN.with(|c| c.replace(false)))
    }
}

impl Drop for OpaqueScope {
    fn drop(&mut self) {
        OPAQUE_OFF.with(|c| c.set(self.0));
        OPAQUE_WRITTEN.with(|c| c.set(self.1 || c.get()));
    }
}

fn opaque_read() -> bool {
    !opaque_off() && OPAQUE_WRITTEN.with(|c| c.get())
}

fn opaque_off() -> bool {
    OPAQUE_OFF.with(|c| c.get())
}

/// The marker of a `ty` or `path` fragment of several tokens that a transcription passes on to another `macro_rules!`
/// call: a group of `(`, the name OPAQUE_FRAGMENT, the fragment's tokens and `)`. rustc passes it as one token tree (an invisible group): a `$x:tt` there takes
/// the whole type, and an `$i:ident` does not take its first token (konst's `__choose!(false $Rev $Self)`, with
/// `$Rev: path` and `$Self: ty`). The arguments are read with the marker as a group without delimiters, whose tokens a
/// transcription writes without them; when no rule matches that way, as the tokens alone, as before
const OPAQUE_FRAGMENT: &str = "__zust_fragment";

// A callback may forward $crate as a single token through ty, path, or tt
// fragments before generating an exported macro. At that point the referring
// crate is still the defining one, even if the caller also defines this type.
const CALLBACK_CRATE: &str = "__zust_callback_crate";

fn resolve_callback_crate(text: &mut String, replacement: &str) {
    if opaque_off() || !text.contains(CALLBACK_CRATE) { return; }
    let padded = format!("{replacement:<width$}", width = CALLBACK_CRATE.len());
    for (kind, start, end) in crate::lexer::tokenize(text.as_bytes()) {
        if kind == 0 && &text[start..end] == CALLBACK_CRATE {
            text.replace_range(start..end, &padded);
        }
    }
}
// Mark only the invisible groups written into generated exports. This
// spelling occupies as many bytes as OPAQUE_FRAGMENT. Restoring it leaves
// the consumer's source map and edition offsets unchanged.
const EXPORTED_FRAGMENT: &str = "/*zust*/__zu_fg";

fn transport_fragments(text: &mut String, exporting: bool) -> bool {
    let (from, to) = if exporting { (OPAQUE_FRAGMENT, EXPORTED_FRAGMENT) } else { (EXPORTED_FRAGMENT, OPAQUE_FRAGMENT) };
    if !text.contains(from) { return false; }
    let mut changed = false;
    let tokens = crate::lexer::tokenize(text.as_bytes());
    for pair in tokens.windows(2) {
        let (_, open, end_open) = pair[0];
        let (kind, start, end) = pair[1];
        if kind != 0 || &text[open..end_open] != "(" || end < from.len() { continue; }
        let at = end - from.len();
        if at >= end_open && at <= start && text.get(at..end) == Some(from) {
            text.replace_range(at..end, to);
            changed = true;
        }
    }
    changed
}

fn is_opaque_marker(g: &proc_macro2::Group) -> bool {
    g.delimiter() == Delimiter::Parenthesis && matches!(g.stream().into_iter().next(), Some(TokenTree::Ident(i)) if i == OPAQUE_FRAGMENT)
}

fn is_opaque(t: &TokenTree) -> bool {
    matches!(t, TokenTree::Group(g) if g.delimiter() == Delimiter::None)
}

/// Whether an opaque fragment is a type's: its marker is written twice, one inside the other, so that it is read as a
/// group without delimiters around one such group (a path's or a type's that `$x:tt` passed on keeps its kind)
fn is_opaque_ty(t: &TokenTree) -> bool {
    matches!(t, TokenTree::Group(g) if g.delimiter() == Delimiter::None && {
        let mut inner = g.stream().into_iter();
        matches!((inner.next(), inner.next()), (Some(u), None) if is_opaque(&u))
    })
}

/// A call's arguments with each marked fragment as a group without delimiters (`keep`), or as its tokens
fn opaque_fragments(toks: &[TokenTree], keep: bool) -> Vec<TokenTree> {
    let mut out = Vec::with_capacity(toks.len());
    for t in toks {
        match t {
            TokenTree::Group(g) if is_opaque_marker(g) => {
                let inner: Vec<TokenTree> = g.stream().into_iter().skip(1).collect();
                let inner = opaque_fragments(&inner, keep);
                if keep {
                    let mut group = proc_macro2::Group::new(Delimiter::None, inner.into_iter().collect());
                    group.set_span(g.span());
                    out.push(TokenTree::Group(group));
                } else {
                    out.extend(inner);
                }
            }
            TokenTree::Group(g) => {
                let inner: Vec<TokenTree> = g.stream().into_iter().collect();
                let mut group = proc_macro2::Group::new(g.delimiter(), opaque_fragments(&inner, keep).into_iter().collect());
                group.set_span(g.span());
                out.push(TokenTree::Group(group));
            }
            _ => out.push(t.clone()),
        }
    }
    out
}

/// Whether a type another macro passed on (is_opaque_ty), written out as its tokens, goes in parentheses: before a
/// `<`, which would read as its arguments (`1 as $t << 1`, as a `$t:ty`'s own parentheses before `<`)
fn opaque_ty_before_lt(t: &TokenTree, next: Option<&TokenTree>) -> bool {
    matches!(next, Some(TokenTree::Punct(p)) if p.as_char() == '<') && is_opaque_ty(t)
}

fn has_opaque_marker(toks: &[TokenTree]) -> bool {
    toks.iter().any(|t| match t {
        TokenTree::Group(g) => is_opaque_marker(g) || has_opaque_marker(&g.stream().into_iter().collect::<Vec<_>>()),
        _ => false,
    })
}

/// The rule that matches a call's arguments read with their opaque fragments (opaque_fragments), when one does
/// before a fragment other than `tt`, `ty` or `path` meets one of them
fn opaque_match(rules: &[Rule], args: &[TokenTree], edition: impl Fn(&Rule) -> u16) -> Option<usize> {
    let fatal = FRAG_FATAL.with(|c| c.get());
    OPAQUE_ABORT.with(|c| c.set(false));
    let mut found = None;
    for (index, rule) in rules.iter().enumerate() {
        let mut binds = HashMap::default();
        let matched = match_pat(&rule.pat, args, &mut binds, edition(rule));
        // (a committed fragment error (FRAG_FATAL) ends the search too: the tokens' match reports it, as before, where a
        // later rule here would take the call)
        if OPAQUE_ABORT.with(|c| c.get()) || FRAG_FATAL.with(|c| c.get()).is_some_and(|_| fatal.is_none()) {
            break;
        }
        if matched {
            found = Some(index);
            break;
        }
    }
    OPAQUE_ABORT.with(|c| c.set(false));
    FRAG_FATAL.with(|c| c.set(fatal));
    found
}

/// The markers of opaque fragments (OPAQUE_FRAGMENT) left in the text, those passed to a call no `macro_rules!` read,
/// made blank: the `(`, the name and the `)` of each, read as tokens (not in a string or a comment). The text keeps its
/// length, so that the places recorded in it stay where they are
pub(crate) fn blank_opaque_markers(text: &mut String) {
    resolve_callback_crate(text, "crate");
    if !opaque_read() || !text.contains(OPAQUE_FRAGMENT) {
        return;
    }
    blank_fragment_groups(text);
}

fn blank_fragment_groups(text: &mut String) {
    let toks = crate::lexer::tokenize(text.as_bytes());
    let (close, _) = bracket_tables::<false>(text.as_bytes(), &toks);
    let mut blank = vec![];
    for k in 1..toks.len() {
        let (kind, start, end) = toks[k];
        if kind == 0 && &text[start..end] == OPAQUE_FRAGMENT && toks[k - 1].0 == 1 && text.as_bytes()[toks[k - 1].1] == b'(' && close[k - 1] != usize::MAX {
            blank.push(toks[k - 1].1..end);
            let c = toks[close[k - 1]].1;
            blank.push(c..c + 1);
        }
    }
    if blank.is_empty() {
        return;
    }
    let mut b = std::mem::take(text).into_bytes();
    for range in blank {
        b[range].fill(b' ');
    }
    // (only ASCII bytes were replaced, by spaces)
    *text = String::from_utf8(b).unwrap_or_default();
}

/// A proc macro takes the fragments' tokens, as rustc's invisible groups print.
pub(crate) fn without_opaque_markers(text: &str) -> std::borrow::Cow<'_, str> {
    let mut text = std::borrow::Cow::Borrowed(text);
    if text.contains(OPAQUE_FRAGMENT) || text.contains(CALLBACK_CRATE) {
        blank_opaque_markers(text.to_mut());
    }
    text
}

enum PathCheck {
    Item(String),
    Reserved(proc_macro2::Span, &'static str),
    Statement(String, proc_macro2::Span),
    LabeledBlock(String, proc_macro2::Span),
    Pattern(String),
    PatternOutput(String),
    Generic(String),
    Type(String, proc_macro2::Span),
    Template(String, proc_macro2::Span, &'static str),
}

fn fragment<'a>(pat: &'a [Pt], name: &str) -> Option<&'a str> {
    pat.iter().find_map(|part| match part {
        Pt::Var(n, kind, _) if n == name => Some(kind.as_str()),
        Pt::Group(_, ps, _) | Pt::Rep(ps, _, _, _) => fragment(ps, name),
        _ => None,
    })
}

fn expanded_extern_error(body: &str, cfg: &crate::cfg::CfgSet, src: &str) -> Option<String> {
    let tokens = crate::lexer::tokenize(body.as_bytes());
    let word = |i: usize| tokens.get(i).map_or("", |&(_, a, b)| &body[a..b]);
    if word(0) != "extern" || word(1) != "crate" { return None; }
    let (original, alias, _) = crate::cfg::extern_crate_names(body.as_bytes(), &tokens, 0)?;
    let name = word(alias.unwrap_or(original));
    if name == "_" { return None; }
    if cfg.extern_bindings.iter().any(|n| n == name) {
        return Some(format!("the name `{name}` is defined multiple times (E0259)"));
    }
    if name != word(original)
        && (name == "core" || name == "std" && !src.contains("#![no_std]")) && !src.contains("#![no_core]")
    {
        return Some("macro-expanded `extern crate` items cannot shadow names passed with `--extern`".into());
    }
    None
}

/// Inspect the selected rule only. Attributes on macro definitions produced
/// by it disappear before the ordinary item gate can see them.
fn nested_macro_gate(body: &[Pt], src: &str) -> Option<(proc_macro2::Span, &'static str)> {
    for parts in body.windows(4) {
        let [Pt::Tok(TokenTree::Punct(hash)), Pt::Group(Delimiter::Bracket, attr, span),
             Pt::Tok(TokenTree::Ident(kind)), Pt::Tok(TokenTree::Punct(bang))] = parts else { continue };
        if hash.as_char() != '#' || kind != "macro_rules" || bang.as_char() != '!' { continue; }
        let Some(Pt::Tok(TokenTree::Ident(name))) = attr.first() else { continue };
        let (feature, message) = if name == "allow_internal_unsafe" {
            ("allow_internal_unsafe", "the `allow_internal_unsafe` attribute side-steps the `unsafe_code` lint")
        } else if name == "allow_internal_unstable" {
            ("allow_internal_unstable", "the `allow_internal_unstable` attribute side-steps feature gating and stability checks")
        } else { continue };
        if !crate::cfg::leading_inner_attrs(src).iter().any(|(_, attr)| {
            attr.trim().strip_prefix("feature").and_then(|s| s.trim().strip_prefix('('))
                .and_then(|s| s.strip_suffix(')')).is_some_and(|s| s.split(',').any(|s| s.trim() == feature))
        }) {
            return Some((*span, message));
        }
    }
    None
}

/// A path fragment keeps its parsed generic arguments. In a use tree, a visibility
/// restriction or an attribute name, those arguments are invalid even if expanding
/// the macro to text would leave a usable prefix of the path.
fn restricted_path(rule: &Rule, binds: &HashMap<String, Bind>, src: &str, in_pattern: impl Fn() -> bool) -> Option<(proc_macro2::Span, bool, &'static str)> {
    // An unselected optional arm has no occurrence in the expansion.
    // Nested repetitions can contain several empty captures.
    fn present(bind: &Bind) -> bool {
        match bind {
            Bind::One(..) => true,
            Bind::Many(children) => children.iter().any(present),
        }
    }
    // An opaque expression in a pattern retains its expression grammar.
    // Rust lowers literal expressions (including negative ones) directly.
    fn invalid_pattern(bind: &Bind) -> Option<proc_macro2::Span> {
        let tokens = match bind {
            Bind::One(ts, ..) => ts.as_slice(),
            Bind::Many(children) => return children.iter().find_map(invalid_pattern),
        };
        match tokens {
            [TokenTree::Literal(_)] => None,
            [TokenTree::Ident(id)] if id == "true" || id == "false" => None,
            [TokenTree::Punct(p), TokenTree::Literal(_)] if p.as_char() == '-' => None,
            _ => Some(tokens.first()?.span()),
        }
    }
    // A type fragment can stand for a path (`#[default]` from
    // `$attr:ty`), but never and reference types cannot name one.
    fn non_path_type(bind: &Bind) -> bool {
        match bind {
            Bind::One(ts, ..) => matches!(ts.first(), Some(TokenTree::Punct(p)) if matches!(p.as_char(), '!' | '&' | '*')),
            Bind::Many(children) => children.iter().any(non_path_type),
        }
    }
    fn generic(bind: &Bind) -> Option<proc_macro2::Span> {
        match bind {
            Bind::One(ts, ..) => ts.iter().find_map(|t| match t {
                TokenTree::Punct(p) if p.as_char() == '<' => Some(p.span()),
                _ => None,
            }),
            Bind::Many(children) => children.iter().find_map(generic),
        }
    }
    fn walk(body: &[Pt], attr: bool, cfg_attrs: bool, variants: bool, pat: &[Pt], checks: &mut Vec<PathCheck>, edition: u16) {
        let word = |i, w: &str| matches!(body.get(i), Some(Pt::Tok(TokenTree::Ident(id))) if id == w);
        let punct = |i, c| matches!(body.get(i), Some(Pt::Tok(TokenTree::Punct(p))) if p.as_char() == c);
        for (i, part) in body.iter().enumerate() {
            match part {
                Pt::Group(d, ps, _) => {
                    // Input to another macro has no prescribed grammar.
                    if i > 0 && punct(i - 1, '!') { continue; }
                    let is_attr = *d == Delimiter::Bracket && i > 0 && punct(i - 1, '#');
                    // A type fragment remains opaque when substituted
                    // for a whole array length or repeat count.
                    if *d == Delimiter::Bracket && !is_attr
                        && let [.., Pt::Tok(TokenTree::Punct(semi)), Pt::Var(name, _, span)] = ps.as_slice()
                        && semi.as_char() == ';' && fragment(pat, name) == Some("ty")
                    {
                        checks.push(PathCheck::Template(name.clone(), *span, "expected expression, found `ty` metavariable"));
                    }
                    let cfg_attr = attr && i == 1 && word(0, "cfg_attr");
                    let enum_body = *d == Delimiter::Brace && i >= 2 && word(i - 2, "enum");
                    walk(ps, is_attr, cfg_attr, enum_body, pat, checks, edition);
                }
                Pt::Rep(ps, ..) => {
                    let variant = variants && (i == 0 || punct(i - 1, ',') || matches!(body.get(i - 1), Some(Pt::Var(..))));
                    walk(ps, attr, cfg_attrs, variant, pat, checks, edition);
                }
                // Literal identifiers belong to the macro definition's
                // edition. An interpolated ident retains the caller's edition.
                Pt::Tok(TokenTree::Ident(id)) if i > 0 && edition >= 2018 && word(i - 1, "fn") => {
                    let message = if id == "async" { "expected identifier, found keyword `async`" }
                        else if id == "await" { "expected identifier, found keyword `await`" }
                        else if id == "try" { "expected identifier, found keyword `try`" }
                        else if id == "dyn" { "expected identifier, found keyword `dyn`" }
                        else if edition >= 2024 && id == "gen" { "expected identifier, found keyword `gen`" }
                        else { continue };
                    checks.push(PathCheck::Reserved(id.span(), message));
                }
                Pt::Var(n, _, span) => {
                    // A self import directly after a module declaration binds
                    // the very same name a second time. Retain the template
                    // span even if the out-of-line module has not been loaded.
                    if i > 0 && word(i - 1, "mod") && punct(i + 1, ';') && fragment(pat, n) == Some("ident") {
                        let u = i + 2 + usize::from(word(i + 2, "pub"));
                        if word(u, "use") && word(u + 1, "self") && punct(u + 2, ':') && punct(u + 3, ':')
                            && let Some(Pt::Var(imported, _, site)) = body.get(u + 4)
                            && imported == n && punct(u + 5, ';')
                            && !body[..i].iter().any(|part| matches!(part,
                                Pt::Group(Delimiter::Bracket, attrs, _) if matches!(attrs.first(),
                                    Some(Pt::Tok(TokenTree::Ident(id))) if id == "cfg" || id == "cfg_attr")))
                        {
                            checks.push(PathCheck::Template(n.clone(), *site,
                                "the module is defined multiple times by its declaration and self import (E0255)"));
                        }
                    }
                    if n == "crate" && fragment(pat, n).is_none() {
                        if i > 0 && word(i - 1, "use") && punct(i + 1, ';') {
                            checks.push(PathCheck::Reserved(*span, "imports need to be explicitly named"));
                        } else if i >= 2 && punct(i - 2, ':') && punct(i - 1, ':') {
                            checks.push(PathCheck::Reserved(*span, "`$crate` in paths can only be used in start position"));
                        } else if i > 0 && ["fn", "struct", "enum", "type", "mod", "trait", "union"].iter().any(|s| word(i - 1, s)) || (i > 0 && word(i - 1, "as") && !punct(i + 1, ':')) {
                            checks.push(PathCheck::Reserved(*span, "expected identifier, found reserved identifier `$crate`"));
                        }
                    }
                    // Tokens in a transcriber cannot be concatenated to
                    // make a field or method name.
                    if i >= 2 && punct(i-2, '.') && (i == 2 || !punct(i-3, '.'))
                        && matches!(body[i-1], Pt::Tok(TokenTree::Ident(_))) && fragment(pat, n) == Some("ident")
                    {
                        checks.push(PathCheck::Reserved(*span, "expected operator after field, found identifier"));
                    }
                    if punct(i + 1, '#') && fragment(pat, n) == Some("stmt") {
                        checks.push(PathCheck::Statement(n.clone(), *span));
                    }
                    if i >= 3 && word(i - 3, "break") && punct(i - 2, '\'') && fragment(pat, n) == Some("block")
                        && let Pt::Tok(jump) = &body[i - 3]
                    {
                        checks.push(PathCheck::LabeledBlock(n.clone(), jump.span()));
                    }
                    // These positions require a token, not an opaque parsed
                    // fragment whose printed text happens to look like one.
                    let field = i > 0 && punct(i - 1, '.') && (i == 1 || !punct(i - 2, '.'));
                    let block = i > 0 && word(i - 1, "unsafe")
                        || i >= 3 && punct(i - 3, '\'') && matches!(body[i - 2], Pt::Tok(TokenTree::Ident(_))) && punct(i - 1, ':');
                    let variant = variants && (i == 0 || punct(i - 1, ','));
                    let declared = i > 0 && matches!(&body[i - 1], Pt::Tok(TokenTree::Ident(id))
                        if matches!(id.to_string().as_str(), "struct" | "enum" | "fn" | "mod" | "trait" | "type"));
                    if field || block || variant || declared {
                        let issue = match fragment(pat, n) {
                            Some("expr" | "expr_2021" | "literal") if field => Some("unexpected token: metavariable after `.`"),
                            Some("block") if block => Some("cannot use a `block` macro fragment here"),
                            Some("ty" | "expr" | "expr_2021" | "path" | "literal") if variant || declared => Some("expected identifier, found metavariable"),
                            _ => None,
                        };
                        if let Some(msg) = issue {
                            checks.push(PathCheck::Template(n.clone(), *span, msg));
                        }
                    }
                    let binding = i > 0 && word(i - 1, "let") && punct(i + 1, '=');
                    let arm = (i == 0 || punct(i - 1, ',') || matches!(body.get(i - 1), Some(Pt::Group(Delimiter::Brace, ..))))
                        && punct(i + 1, '=') && punct(i + 2, '>');
                    if (binding || arm) && matches!(fragment(pat, n), Some("expr" | "expr_2021")) {
                        checks.push(PathCheck::Pattern(n.clone()));
                    }
                    let use_path = i > 0 && word(i - 1, "use");
                    let visibility = i == 1 && word(0, "in");
                    let attribute = attr && i == 0 || cfg_attrs && i > 0 && punct(i - 1, ',');
                    let trait_path = i >= 3 && word(i - 1, "as") && punct(i - 3, '<') && punct(i + 1, '>') && punct(i + 2, ':');
                    let prefix = i >= 3 && word(i - 3, "use") && punct(i - 2, ':') && punct(i - 1, ':');
                    if !(use_path || visibility || attribute || prefix || trait_path) { continue; }
                    match fragment(pat, n) {
                        Some("path") if !trait_path => {
                            if prefix {
                                checks.push(PathCheck::Template(n.clone(), *span, "expected identifier, found metavariable"));
                            }
                            checks.push(PathCheck::Generic(n.clone()));
                            if use_path && matches!(body.get(i + 1), Some(Pt::Group(Delimiter::Brace, ..))) {
                                checks.push(PathCheck::Template(n.clone(), *span, "expected one of `::`, `;`, or `as`, found `{`"));
                            }
                        }
                        Some("ty") => {
                            checks.push(PathCheck::Type(n.clone(), *span));
                            if !trait_path { checks.push(PathCheck::Generic(n.clone())); }
                        }
                        Some("expr" | "expr_2021") if attribute || use_path || trait_path =>
                            checks.push(PathCheck::Template(n.clone(), *span, "expected identifier, found metavariable")),
                        _ => {}
                    }
                }
                _ => {}
            }
        }
    }
    // Classify each occurrence once per rule. Only the path arguments vary between calls.
    let checks = rule.path_checks.get_or_init(|| {
        let mut out = Vec::new();
        for part in &rule.pat {
            if let Pt::Var(name, kind, _) = part && kind == "item" {
                out.push(PathCheck::Item(name.clone()));
            }
        }
        if let [Pt::Var(n, ..)] = rule.body.as_slice()
            && matches!(fragment(&rule.pat, n), Some("expr" | "expr_2021"))
        {
            out.push(PathCheck::PatternOutput(n.clone()));
        }
        walk(&rule.body, false, false, false, &rule.pat, &mut out, rule.edition);
        out
    });
    checks.iter().find_map(|check| match check {
        PathCheck::Reserved(span, msg) => Some((*span, false, *msg)),
        PathCheck::Item(name) => {
            // Capturing an item parses its signature even if the
            // template discards it. Only inspect method parameter lists.
            let Bind::One(tokens, _, _, FragmentOrigin::Item) = binds.get(name)? else { return None };
            if !tokens.iter().any(|t| matches!(t, TokenTree::Ident(i) if i=="trait" || i=="impl")) { return None; }
            let TokenTree::Group(body) = tokens.last()? else { return None };
            let members: Vec<_> = body.stream().into_iter().collect();
            for method in members.windows(3) {
                if let [TokenTree::Ident(kw), TokenTree::Ident(_), TokenTree::Group(params)] = method
                    && kw == "fn" && params.delimiter() == Delimiter::Parenthesis
                {
                    let mut args = params.stream().into_iter();
                    if let (Some(TokenTree::Ident(first)), Some(TokenTree::Ident(second))) = (args.next(), args.next())
                        && first != "mut" && second == "self"
                    {
                        return Some((second.span(), true, "expected identifier, found keyword `self`"));
                    }
                }
            }
            None
        }
        PathCheck::Statement(name, span) => {
            let Bind::One(ts, ..) = binds.get(name)? else { return None };
            let needs_semi = !matches!(ts.last(), Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Brace)
                && !matches!(ts.last(), Some(TokenTree::Punct(p)) if p.as_char() == ';');
            needs_semi.then_some((*span, false, "expected `;`, found `#`"))
        }
        PathCheck::LabeledBlock(name, span) => {
            let deny = crate::cfg::leading_inner_attrs(src).iter().any(|(_, a)| {
                (a.starts_with("deny") || a.starts_with("forbid")) && a.contains("break_with_label_and_loop")
            });
            (deny && present(binds.get(name)?)).then_some((*span, false, "this labeled break expression is easy to confuse with an unlabeled break with a labeled value expression"))
        }
        PathCheck::Pattern(n) | PathCheck::PatternOutput(n) => {
            let span = invalid_pattern(binds.get(n)?)?;
            (matches!(check, PathCheck::Pattern(_)) || in_pattern())
                .then_some((span, true, "arbitrary expressions aren't allowed in patterns"))
        }
        PathCheck::Generic(n) => generic(binds.get(n)?).map(|span| (span, true, "unexpected generic arguments in path")),
        PathCheck::Type(name, span) => non_path_type(binds.get(name)?).then_some((*span, false, "expected identifier, found metavariable")),
        PathCheck::Template(name, span, msg) => present(binds.get(name)?).then_some((*span, false, *msg)),
    })
}

/// A committed fragment parse error, at the call (col counted from 0)
#[cold]
fn bad_fragment_error(line: usize, col: usize, name: &[u8], kind: &str) -> String {
    if kind == "local ambiguity" {
        return format!("{line}:{}: local ambiguity when calling macro `{}`: multiple parsing options", col + 1, String::from_utf8_lossy(name));
    }
    if kind == "multiple parses" {
        return format!("{line}:{}: ambiguity: multiple successful parses", col + 1);
    }
    if kind == "test attribute" {
        return format!("{line}:{}: macro attributes on expressions are unstable (E0658)", col + 1);
    }
    if kind == "box" {
        return format!("{line}:{}: expected expression, found reserved keyword `box`", col + 1);
    }
    format!("{line}:{}: the tokens of `{}!`'s `{kind}` fragment do not parse as a {kind_name}", col + 1, String::from_utf8_lossy(name), kind_name = if kind == "ty" { "type" } else { "path" })
}

/// 1 つの断片を取る。取った数 (と、式として包むか)
fn take_frag(toks: &[TokenTree], kind: &str, stop: Option<&Stop>, edition: u16) -> Option<(usize, bool)> {
    match kind {
        "ty" => return ty_end(toks, 0, true, edition).map(|n| (n, false)),
        "path" => return path_end(toks, 0, edition).map(|n| (n, false)),
        _ => {}
    }
    match kind {
        "ident" | "lifetime" | "literal" | "tt" => {
            let first = toks.first()?;
            // (the kind decides which rule matches: `($i:ident)` does not take `1`, `($l:literal)` not `x`)
            match (kind, first) {
                ("ident", TokenTree::Ident(i)) if i != "_" => {}
                ("literal", TokenTree::Literal(_)) | ("literal", TokenTree::Punct(_)) => {}
                ("literal", TokenTree::Ident(i)) if i == "true" || i == "false" => return Some((1, false)),
                ("lifetime", TokenTree::Punct(p)) if p.as_char() == '\'' => {}
                ("tt", _) => {}
                _ => return None,
            }
            // (負のリテラル `-1` は 2 トークン)
            if kind == "literal" {
                if let (TokenTree::Punct(p), Some(TokenTree::Literal(_))) = (&toks[0], toks.get(1)) {
                    if p.as_char() == '-' {
                        return Some((2, false));
                    }
                }
                if !matches!(first, TokenTree::Literal(_)) {
                    return None;
                }
            }
            if kind == "lifetime" {
                return Some((2.min(toks.len()), false));
            }
            // (a lifetime is one token tree (`$(<$l:tt>)*` of `<'de>`), though lexed as `'` and its name)
            if kind == "tt" && matches!((first, toks.get(1)), (TokenTree::Punct(p), Some(TokenTree::Ident(_))) if p.as_char() == '\'' && p.spacing() == Spacing::Joint) {
                return Some((2, false));
            }
            // (and an operator rustc's lexer glues, `->` / `=>` / `::` / `..=`, one token too: quote's
            // `quote_token!` matches `($tokens:ident ->)` for `push_rarrow`, not `-` then `>`)
            if kind == "tt" && matches!(first, TokenTree::Punct(_)) {
                return Some((op_len(toks, 0).max(1), false));
            }
            Some((1, false))
        }
        // (`pub` / `pub(crate)` / `pub(in path)` or nothing)
        "vis" => match toks.first() {
            Some(TokenTree::Ident(i)) if i == "pub" => match toks.get(1) {
                Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis => {
                    let restr = matches!(g.stream().into_iter().next(), Some(TokenTree::Ident(k)) if k == "crate" || k == "self" || k == "super" || k == "in");
                    Some((if restr { 2 } else { 1 }, false))
                }
                _ => Some((1, false)),
            },
            _ => Some((0, false)),
        },
        "block" => match toks.first() {
            Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Brace => Some((1, false)),
            _ => None,
        },
        // (one item: to its `;`, or to its `{ .. }` (fn, struct, enum, impl, trait, mod, a macro call); `const` /
        //  `static` / `use` / `type` / `extern crate` to their `;` only (`const X: S = S { .. };`). A group is one token,
        //  so `[u8; 3]` does not end it. `$($it:item)*` takes one item each: libc 0.2's cfg_if puts its cfg on each)
        "item" => {
            let mut n = 0;
            while matches!(toks.get(n), Some(TokenTree::Punct(p)) if p.as_char() == '#')
                && matches!(toks.get(n + 1), Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Bracket)
            {
                n += 2;
            }
            let mut k = n;
            let mut semi = false;
            while let Some(t) = toks.get(k) {
                match t {
                    TokenTree::Ident(i) => match i.to_string().as_str() {
                        "pub" => {
                            k += 1;
                            if matches!(toks.get(k), Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis) {
                                k += 1;
                            }
                        }
                        "unsafe" | "async" | "extern" | "default" | "safe" => k += 1,
                        "const" => {
                            semi = !matches!(toks.get(k + 1), Some(TokenTree::Ident(j)) if matches!(j.to_string().as_str(), "fn" | "unsafe" | "async" | "extern"));
                            break;
                        }
                        "static" | "use" | "type" => {
                            semi = true;
                            break;
                        }
                        "crate" => {
                            semi = k > n;
                            break;
                        }
                        _ => break,
                    },
                    // (`extern "C"`)
                    TokenTree::Literal(_) => k += 1,
                    _ => break,
                }
            }
            let mut m = n;
            // (inside generic arguments a brace is a const argument, not the body: `struct S<const N: usize = { 1 }>;`.
            //  The `>` of `->` closes nothing)
            let mut angle = 0u32;
            while m < toks.len() {
                match &toks[m] {
                    TokenTree::Punct(p) if p.as_char() == '<' => angle += 1,
                    TokenTree::Punct(p) if p.as_char() == '>' && angle > 0
                        && !(m > 0 && matches!(&toks[m - 1], TokenTree::Punct(q) if q.as_char() == '-' && q.spacing() == Spacing::Joint)) =>
                    {
                        angle -= 1
                    }
                    // A top-level semicolon always ends a const or static, even
                    // after a shift or comparison in its initializer.
                    TokenTree::Punct(p) if p.as_char() == ';' && (semi || angle == 0) => return Some((m + 1, false)),
                    TokenTree::Group(g) if !semi && angle == 0 && g.delimiter() == Delimiter::Brace => return Some((m + 1, false)),
                    _ => {}
                }
                m += 1;
            }
            if m == 0 { None } else { Some((m, false)) }
        }
        _ => {
            if matches!(kind, "expr" | "expr_2021") {
                // Leading inline consts are expression fragments in edition 2024.
                let legacy_expr = kind == "expr_2021" || edition < 2024;
                if word_at(toks, 0, "let") || !expr_may_begin(toks) || (legacy_expr && word_at(toks, 0, "const")) {
                    return None;
                }
            }
            // Once the leading token passes its edition gate, expr_2021
            // has the same boundaries and grouping rules as expr.
            let kind = if kind == "expr_2021" { "expr" } else { kind };
            // expr / pat / stmt / meta: 次の区切りまで (グループの中は見ない)
            let mut n = 0;
            // (式: オペランドの後にオペランドが続いたら式は終わっている: `$($len:expr)+` の `1 2 3`)
            let mut after_operand = false;
            let mut angle: u32 = 0;
            while n < toks.len() {
                if angle > 0 {
                    if let TokenTree::Punct(p) = &toks[n] {
                        match p.as_char() {
                            '<' => angle += 1,
                            // (`->` in `Fn() -> T` is not a closing angle)
                            '>' if !pair_at(toks, n.wrapping_sub(1), '-', '>') => angle -= 1,
                            ';' => break,
                            _ => {}
                        }
                    }
                    n += 1;
                    continue;
                }
                // (a closure's parameters where an operand starts, `|s, d| s * d` (tiny-skia's `blend_fn!`): their
                // commas end neither the fragment nor the parameters' list. `||` has none, and both of its tokens are
                // passed: its second `|` is no list's start (libm's `init: || { .. }, call: |p: F| ..`)
                if kind == "expr" && !after_operand && pair_at(toks, n, '|', '|') {
                    n += 2;
                    continue;
                }
                if kind == "expr" && !after_operand && punct_at(toks, n, '|') {
                    if let Some(close) = (n + 1..toks.len()).find(|&k| punct_at(toks, k, '|')) {
                        n = close + 1;
                        continue;
                    }
                }
                if let Some(s) = stop {
                    if at_stop(toks, n, s) {
                        break;
                    }
                }
                // (an expression's turbofish `f::<A, B>` / qualified path `<T as Tr>::f`)
                if kind == "expr" && punct_at(toks, n, '<') && (n == 0 || punct_at(toks, n - 1, ':')) {
                    angle = 1;
                    n += 1;
                    continue;
                }
                if kind == "expr" {
                    // (an attribute on the expression, `#[allow(x)] 0`: not an operand)
                    if matches!(&toks[n], TokenTree::Punct(p) if p.as_char() == '#')
                        && matches!(toks.get(n + 1), Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Bracket)
                    {
                        n += 2;
                        continue;
                    }
                    let operand_start = match &toks[n] {
                        TokenTree::Literal(_) => true,
                        TokenTree::Ident(i) => !is_expr_keyword(&i.to_string()),
                        _ => false,
                    };
                    if after_operand && operand_start {
                        break;
                    }
                    after_operand = match &toks[n] {
                        TokenTree::Literal(_) | TokenTree::Group(_) => true,
                        TokenTree::Ident(i) => !is_expr_keyword(&i.to_string()),
                        _ => false,
                    };
                }
                // 式は `;` で、パターンは `,` で必ず終わる
                if let TokenTree::Punct(p) = &toks[n] {
                    if p.as_char() == ';' && kind != "item" {
                        break;
                    }
                    if p.as_char() == ',' && stop.is_none() && matches!(kind, "expr" | "pat") {
                        break;
                    }
                    if p.as_char() == '|' && (kind == "pat_param" || kind == "pat" && edition < 2021) {
                        break;
                    }
                    // `=>` は式の中に現れない
                    if p.as_char() == '=' && p.spacing() == Spacing::Joint {
                        if let Some(TokenTree::Punct(q)) = toks.get(n + 1) {
                            if q.as_char() == '>' {
                                break;
                            }
                        }
                    }
                }
                n += 1;
            }
            if n == 0 {
                return None;
            }
            // (1 つのトークン (リテラル・名前・括弧) なら包まない: `[u8; $len]` の長さ)
            Some((n, kind == "expr" && n > 1))
        }
    }
}

/// Whether text may name a lifetime by a keyword, `'ref` (a cheap filter: a string or a comment passes it too)
fn may_name_keyword_lifetime(text: &str) -> bool {
    let b = text.as_bytes();
    text.match_indices('\'').any(|(at, _)| {
        let n = b[at + 1..].iter().take_while(|c| c.is_ascii_alphanumeric() || **c == b'_').count();
        n > 1 && crate::parse::keyword_lifetime(&text[at + 1..at + 1 + n])
    })
}

/// rustc's parser reads the fragments a rule matches (not `tt` / `lifetime` / `meta` ones), and a lifetime named by a
/// keyword in one is its error even when the transcriber drops it (parser/cfg-keyword-lifetime, `($i:item) => {}`): its
/// position, and whether it is a label's
#[cold]
#[inline(never)]
fn keyword_lifetime_fragment(pat: &[Pt], binds: &HashMap<String, Bind>) -> Option<(proc_macro2::LineColumn, bool)> {
    fn of_bind(b: &Bind) -> Option<(proc_macro2::LineColumn, bool)> {
        match b {
            Bind::One(toks, ..) => keyword_lifetime_in(toks),
            Bind::Many(v) => v.iter().find_map(of_bind),
        }
    }
    pat.iter().find_map(|p| match p {
        Pt::Var(name, kind, _) if matches!(kind.as_str(), "item" | "ty" | "path" | "expr" | "expr_2021" | "stmt" | "pat" | "pat_param" | "block") => {
            binds.get(name).and_then(of_bind)
        }
        Pt::Group(_, inner, _) | Pt::Rep(inner, ..) => keyword_lifetime_fragment(inner, binds),
        _ => None,
    })
}

/// Bounds in captured items are parsed even when transcription discards them.
fn async_bound_fragment(pat: &[Pt], binds: &HashMap<String, Bind>) -> Option<proc_macro2::LineColumn> {
    fn check(binding: &Bind) -> Option<proc_macro2::LineColumn> {
        match binding {
            Bind::Many(items) => items.iter().find_map(check),
            Bind::One(ts, ..) => ts.windows(3).find_map(|w| {
                (word_at(w, 0, "impl") && word_at(w, 1, "async") && matches!(w[2], TokenTree::Ident(_)))
                    .then(|| w[1].span().start())
            }),
        }
    }
    pat.iter().find_map(|p| match p {
        Pt::Var(n, kind, _) if matches!(kind.as_str(), "item" | "ty") => binds.get(n).and_then(check),
        Pt::Group(_, inner, _) | Pt::Rep(inner, ..) => async_bound_fragment(inner, binds),
        _ => None,
    })
}

/// The first lifetime named by a keyword in toks, outside a macro call's and an attribute's tokens (`m!('ref)`,
/// `#[a('ref)]`, which the parser does not read), and whether it is a label's (`'ref: loop`, `break 'ref`)
fn keyword_lifetime_in(toks: &[TokenTree]) -> Option<(proc_macro2::LineColumn, bool)> {
    let mut k = 0;
    while k < toks.len() {
        match &toks[k] {
            TokenTree::Punct(p) if p.as_char() == '\'' && p.spacing() == Spacing::Joint => {
                if let Some(TokenTree::Ident(n)) = toks.get(k + 1) {
                    if crate::parse::keyword_lifetime(&n.to_string()) {
                        let label = matches!(k.checked_sub(1).map(|j| &toks[j]), Some(TokenTree::Ident(b)) if b == "break" || b == "continue")
                            || punct_at(toks, k + 2, ':') && match toks.get(k + 3) {
                                Some(TokenTree::Ident(w)) => w == "loop" || w == "while" || w == "for",
                                Some(TokenTree::Group(g)) => g.delimiter() == Delimiter::Brace,
                                _ => false,
                            };
                        return Some((p.span().start(), label));
                    }
                }
            }
            TokenTree::Punct(p) if p.as_char() == '!' && k > 0 && matches!(toks[k - 1], TokenTree::Ident(_)) => {
                // (`m!(..)`, `macro_rules! m { .. }`)
                k += 1 + usize::from(matches!(toks.get(k + 1), Some(TokenTree::Ident(_))));
            }
            TokenTree::Punct(p) if p.as_char() == '#' => {
                k += 1 + usize::from(punct_at(toks, k + 1, '!'));
                if !matches!(toks.get(k), Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Bracket) {
                    continue;
                }
            }
            TokenTree::Group(g) => {
                let inner: Vec<TokenTree> = g.stream().into_iter().collect();
                if let Some(found) = keyword_lifetime_in(&inner) {
                    return Some(found);
                }
            }
            _ => {}
        }
        k += 1;
    }
    None
}

/// パターン pat を toks 全体に合わせる
/// How far a rule's leading literal tokens reach into a call's tokens: its tokens and delimited groups (not looked
/// into), `$x:tt`; it stops at a fragment of another kind or a repetition, whose length it does not know
fn literal_reach(pat: &[Pt], toks: &[TokenTree], edition: u16) -> usize {
    let mut i = 0;
    for p in pat {
        match (p, toks.get(i)) {
            (Pt::Tok(t), Some(x)) if same_tok(t, x) => i += 1,
            (Pt::Group(d, _, _), Some(TokenTree::Group(g))) if g.delimiter() == *d => i += 1,
            (Pt::Var(_, k, _), Some(_)) if k == "tt" => i += take_frag(&toks[i..], "tt", None, edition).map_or(1, |x| x.0),
            _ => break,
        }
    }
    i
}

/// "no rules expected `X`" at the token of a call's arguments (text[a..b]) past the furthest any rule's literal
/// tokens reach. None when the arguments do not tokenize or a fragment fails at the start.
#[cold]
#[inline(never)]
fn no_rules_expected(text: &str, a: usize, b: usize, rules: Option<&[Rule]>, spans: Option<&MacroSpans>) -> Option<String> {
    let arguments = text.get(a..b)?;
    // proc_macro2 can accept tokens rejected by Rust's lexer. In
    // particular, a non-decimal float is invalid even in a tt matcher.
    if let Some(error) = macro_token_error(text, a, arguments) {
        return Some(error);
    }
    let mut args: Vec<TokenTree> = macro_arguments(arguments).ok()?.into_iter().collect();
    if arguments.contains(OPAQUE_FRAGMENT) && opaque_read() {
        args = opaque_fragments(&args, false);
    }
    let (best, rule) = rules?.iter().map(|r| (literal_reach(&r.pat, &args, r.edition), r)).max_by_key(|&(n, _)| n)?;
    // Even a mismatch at the first literal belongs to the argument.
    // Preserve the fragment parser's own errors for non-literal matchers.
    let t = args.get(best).filter(|_| best > 0 || !matches!(rule.pat.first(), Some(Pt::Var(..) | Pt::Rep(..))))?;
    let what = match t {
        TokenTree::Group(g) => match g.delimiter() {
            Delimiter::Parenthesis => "(".to_string(),
            Delimiter::Bracket => "[".to_string(),
            Delimiter::Brace => "{".to_string(),
            Delimiter::None => return None,
        },
        x => x.to_string(),
    };
    // A path keyword followed by parentheses looks like an item with
    // a missing introducer. The item parser rejects the name itself.
    let msg = if matches!(rule.pat.get(best), Some(Pt::Var(_, k, _)) if k == "item")
        && matches!(what.as_str(), "Self" | "self" | "super" | "crate")
        && matches!(args.get(best + 1), Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis)
    {
        format!("expected identifier, found keyword `{what}`")
    } else {
        format!("no rules expected `{what}`")
    };
    if let Some((line, col)) = spans.and_then(|spans| spans.proc_location(a + span_start(t.span())?)) {
        return Some(format!("{line}:{}: {msg}", col + 1));
    }
    let lc = t.span().start();
    let base_line = text[..a].matches('\n').count() + 1;
    let base_col = a - text[..a].rfind('\n').map_or(0, |k| k + 1);
    let line = base_line + lc.line - 1;
    let col = if lc.line == 1 { base_col + lc.column } else { lc.column };
    Some(format!("{line}:{}: {msg}", col + 1))
}

/// The rule expansion selects, used to locate a parse error in the selected transcriber.
pub fn matching_rule(definition: &str, arguments: &str) -> Option<usize> {
    matching_rule_in_edition(definition, arguments, 2021)
}

pub fn matching_rule_in_edition(definition: &str, arguments: &str, edition: u16) -> Option<usize> {
    let args: Vec<_> = edition_tokens(macro_arguments(arguments).ok()?, arguments, edition).into_iter().collect();
    let rules = parse_rules(definition, edition, false, None).ok()?;
    FRAG_FATAL.with(|fatal| {
        let previous = fatal.take();
        let selected = rules.iter().position(|r| fatal.get().is_none() && match_pat(&r.pat, &args, &mut HashMap::default(), edition));
        fatal.set(previous);
        selected
    })
}
/// Skipping the contents of a group is safe only if the matcher cannot
/// observe a fragment diagnostic or commit to a parse inside it. A common
/// token muncher carries several groups of raw tokens before the literal
/// that selects the arm. The full matcher still validates the selected arm.
fn token_group(pat: &[Pt]) -> bool {
    pat.iter().all(|p| match p {
        Pt::Tok(_) => true,
        Pt::Var(_, kind, _) => kind == "tt",
        Pt::Group(_, inner, _) => token_group(inner),
        Pt::Rep(rep, None, _, _) => matches!(rep.as_slice(), [Pt::Var(_, kind, _)] if kind == "tt"),
        Pt::Rep(..) => false,
    })
}

/// Reject a fixed prefix before copying captures for a losing arm.
/// Stop at any fragment whose parsing could commit a diagnostic, even
/// inside a group.
fn possible_prefix(pat: &[Pt], mut toks: &[TokenTree], edition: u16) -> bool {
    for part in pat {
        match part {
            Pt::Tok(t) => {
                if !toks.first().is_some_and(|x| same_tok(t, x)) { return false; }
            }
            Pt::Var(_, kind, _) if kind == "tt" => {
                let Some((n, _)) = take_frag(toks, "tt", None, edition) else { return false };
                toks = &toks[n..];
                continue;
            }
            Pt::Group(d, inner, _) => {
                if !matches!(toks.first(), Some(TokenTree::Group(g)) if g.delimiter() == *d) { return false; }
                if !token_group(inner) {
                    return true;
                }
            }
            _ => return true,
        }
        toks = &toks[1..];
    }
    toks.is_empty()
}

fn match_pat(pat: &[Pt], toks: &[TokenTree], binds: &mut HashMap<String, Bind>, edition: u16) -> bool {
    if pat.len() >= 4 && !possible_prefix(pat, toks, edition) { return false; }
    if alternatives::overlaps(pat) && let Some(result) = alternatives::matches(pat, toks, binds, edition) {
        return result;
    }
    let mut statements = StatementMatcher { tokens: toks, source: None };
    match match_prefix(pat, toks, binds, None, true, edition, &mut statements) {
        Some(n) => n == toks.len(),
        None => false,
    }
}

// proc_macro2 lexes raw lifetimes and C strings as in Rust 2021.
// Earlier editions allow matchers to consume their prefixes separately.
fn edition_tokens(tokens: TokenStream, source: &str, edition: u16) -> TokenStream {
    if edition >= 2021 || !(source.contains("'r#") || source.contains("c\"") || source.contains("cr#") || source.contains("cr\"")) {
        return tokens;
    }
    fn split(tokens: TokenStream) -> TokenStream {
        use proc_macro2::{Group, Punct};
        let mut out = TokenStream::new();
        let mut quote = false;
        for token in tokens {
            let prev_quote = quote;
            quote = matches!(&token, TokenTree::Punct(p) if p.as_char() == '\'' && p.spacing() == Spacing::Joint);
            let span = token.span();
            match &token {
                TokenTree::Group(g) => {
                    let mut group = Group::new(g.delimiter(), split(g.stream()));
                    group.set_span(span);
                    out.extend([TokenTree::Group(group)]);
                    continue;
                }
                TokenTree::Ident(id) if prev_quote => {
                    if let Some(name) = id.to_string().strip_prefix("r#") {
                        let mut hash = Punct::new('#', Spacing::Alone);
                        hash.set_span(span);
                        out.extend([TokenTree::Ident(Ident::new("r", span)), TokenTree::Punct(hash), TokenTree::Ident(Ident::new(name, span))]);
                        continue;
                    }
                }
                TokenTree::Literal(lit) => {
                    let text = lit.to_string();
                    if let Some(rest) = text.strip_prefix('c')
                        && let Ok(mut string) = rest.parse::<proc_macro2::Literal>()
                    {
                        string.set_span(span);
                        out.extend([TokenTree::Ident(Ident::new("c", span)), TokenTree::Literal(string)]);
                        continue;
                    }
                }
                _ => {}
            }
            out.extend([token]);
        }
        out
    }
    split(tokens)
}

fn macro_arguments(source: &str) -> Result<TokenStream, proc_macro2::LexError> {
    let tokens = TokenStream::from_str(source)?;
    Ok(raw_doc_arguments(tokens, source, source))
}

/// Report a tokenization error at its position in a macro definition or invocation.
#[cold]
fn macro_lex_error(text: &str, start: usize, args: &str, error: proc_macro2::LexError) -> String {
    if let Some(detail) = macro_token_error(text, start, args) {
        return detail;
    }
    let base = crate::parse::pos_at(text, start, crate::parse::Pos { line: 1, col: 0 });
    let at = error.span().start();
    let line = base.line + (at.line as u32).saturating_sub(1);
    let col = at.column as u32 + 1 + if at.line == 1 { base.col } else { 0 };
    format!("{line}:{col}: {error}")
}

#[cold]
fn macro_token_error(text: &str, start: usize, args: &str) -> Option<String> {
    let detail = crate::parse::tokenize(args).err()?;
    let mut parts = detail.splitn(3, ':');
    let line = parts.next()?.parse::<u32>().ok()?;
    let col = parts.next()?.parse::<u32>().ok()?;
    let base = crate::parse::pos_at(text, start, crate::parse::Pos { line: 1, col: 0 });
    let col = col + if line == 1 { base.col } else { 0 };
    let line = base.line + line.saturating_sub(1);
    Some(format!("{line}:{col}: {}", parts.next()?.trim_start()))
}

fn may_have_doc_comments(arguments: &str) -> bool {
    // Most groups have no doc comments. Search for the common first
    // byte once, including when a comment immediately follows a slash.
    let b = arguments.as_bytes();
    memchr::memchr_iter(b'/', b).any(|at| matches!(b.get(at + 1..at + 3), Some(b"//" | b"/!" | b"**" | b"*!")))
}

fn raw_doc_arguments(tokens: TokenStream, source: &str, arguments: &str) -> TokenStream {
    if may_have_doc_comments(arguments) { raw_doc_tokens(tokens, source) } else { tokens }
}

/// proc_macro2 desugars doc comments to cooked literals. rustc exposes raw literals to macro matchers and stringify.
#[cold]
fn raw_doc_tokens(tokens: TokenStream, source: &str) -> TokenStream {
    tokens.into_iter().map(|token| {
        // A desugared [doc = "..."] group spans the comment itself.
        // Reuse that range for its literal instead of looking up every
        // literal's byte offsets in proc_macro2's source map.
        let TokenTree::Group(group) = &token else { return token };
        let span = group.span();
        let Some(original) = source.get(span.byte_range()) else { return token };
        let comment = match original.as_bytes().get(..3) {
            Some(b"///" | b"//!") => Some(&original[3..]),
            Some(b"/**" | b"/*!") => original[3..].strip_suffix("*/"),
            _ => None,
        };
        let stream = if let Some(text) = comment {
            let text = text.strip_suffix('\r').unwrap_or(text);
            // Transcription currently keeps each expansion on one line.
            if text.contains('\n') {
                return token;
            }
            let hashes = text.match_indices('"').map(|(at, _)| {
                1 + text.as_bytes()[at + 1..].iter().take_while(|&&b| b == b'#').count()
            }).max().unwrap_or(0);
            let hashes = "#".repeat(hashes);
            let Ok(mut literal) = format!("r{hashes}\"{text}\"{hashes}").parse::<proc_macro2::Literal>() else { return token };
            literal.set_span(span);
            let mut raw = Some(TokenTree::Literal(literal));
            group.stream().into_iter().map(|t| {
                if matches!(t, TokenTree::Literal(_)) { raw.take().unwrap_or(t) } else { t }
            }).collect()
        } else if may_have_doc_comments(original) {
            raw_doc_tokens(group.stream(), source)
        } else {
            return token;
        };
        let mut replacement = proc_macro2::Group::new(group.delimiter(), stream);
        replacement.set_span(span);
        TokenTree::Group(replacement)
    }).collect()
}

/// Statement parsing uses one tokenized source for the matcher at this delimiter level.
struct StatementMatcher<'a> {
    tokens: &'a [TokenTree],
    source: Option<(Vec<usize>, crate::parse::MacroStatements)>,
}

impl StatementMatcher<'_> {
    fn take(&mut self, remaining: &[TokenTree]) -> Option<usize> {
        if punct_at(remaining, 0, ';') {
            return Some(1);
        }
        let index = self.tokens.len() - remaining.len();
        if self.source.is_none() {
            let mut src = String::new();
            let mut starts = Vec::with_capacity(self.tokens.len());
            let mut joint = false;
            for tok in self.tokens {
                if !joint && !src.is_empty() {
                    src.push(' ');
                }
                starts.push(src.len());
                src.push_str(&tok.to_string());
                joint = matches!(tok, TokenTree::Punct(p) if p.spacing() == Spacing::Joint);
            }
            self.source = Some((starts, crate::parse::MacroStatements::new(&src)?));
        }
        let (starts, source) = self.source.as_mut()?;
        let end = source.statement_end(*starts.get(index)?)?;
        Some(starts[index..].partition_point(|&start| start < end))
    }
}

#[cfg(test)]
#[test]
fn statement_capture_reuses_the_argument_source() {
    let source = "value += 1;".repeat(1024);
    let tokens: Vec<_> = macro_arguments(&source).unwrap().into_iter().collect();
    let mut matcher = StatementMatcher { tokens: &tokens, source: None };
    let mut offset = 0;
    for _ in 0..1024 {
        let mut remaining = &tokens[offset..];
        let count = matcher.take(remaining).unwrap();
        assert_eq!(count, 4);
        offset += count;
        remaining = &tokens[offset..];
        offset += matcher.take(remaining).unwrap();
    }
    assert_eq!(offset, tokens.len());
}

/// pat を toks の前から合わせ、使ったトークン数を返す。full: the caller needs all of toks matched (a rule, a group)
fn match_prefix(pat: &[Pt], toks: &[TokenTree], binds: &mut HashMap<String, Bind>, follow: Option<&Stop>, full: bool, edition: u16, statements: &mut StatementMatcher<'_>) -> Option<usize> {
    let mut i = 0;
    for (k, p) in pat.iter().enumerate() {
        match p {
            Pt::Tok(t) => {
                if i < toks.len() && same_tok(t, &toks[i]) {
                    i += 1;
                } else {
                    return None;
                }
            }
            Pt::Group(d, inner, _) => match toks.get(i) {
                Some(TokenTree::Group(g)) if g.delimiter() == *d => {
                    let sub: Vec<TokenTree> = g.stream().into_iter().collect();
                    if !match_pat(inner, &sub, binds, edition) {
                        return None;
                    }
                    i += 1;
                }
                _ => return None,
            },
            Pt::Var(name, kind, _) => {
                // (an opaque fragment is one token tree, a type and a path; no identifier, lifetime, literal, block
                // nor visibility. The other fragments are read with its tokens: the call is matched again so)
                if toks.get(i).is_some_and(is_opaque)
                    && !matches!(kind.as_str(), "tt" | "ty" | "path" | "ident" | "lifetime" | "literal" | "block" | "vis")
                {
                    OPAQUE_ABORT.with(|c| c.set(true));
                    return None;
                }
                let stop = next_lit(pat, k + 1, follow);
                // Once the parser has started an expression on a reserved keyword,
                // another matcher cannot reinterpret that keyword as a literal token.
                if matches!(kind.as_str(), "expr" | "expr_2021") && word_at(toks, i, "box") {
                    FRAG_FATAL.with(|c| c.set(Some("box")));
                    return None;
                }
                if matches!(kind.as_str(), "expr" | "expr_2021")
                    && matches!(toks.get(i), Some(TokenTree::Punct(p)) if p.as_char() == '#')
                    && let Some(TokenTree::Group(g)) = toks.get(i + 1)
                    && g.delimiter() == Delimiter::Bracket
                    && matches!(g.stream().into_iter().next(), Some(TokenTree::Ident(name)) if name == "test" || name == "bench")
                {
                    FRAG_FATAL.with(|c| c.set(Some("test attribute")));
                    return None;
                }
                let fragment = if kind == "stmt" {
                    statements.take(&toks[i..]).map(|n| (n, false))
                } else {
                    take_frag(&toks[i..], kind, stop.as_ref(), edition)
                };
                let Some((n, wrap)) = fragment else {
                    if kind == "ty" && ty_may_begin(&toks[i..], edition) {
                        FRAG_FATAL.with(|c| c.set(Some("ty")));
                    } else if kind == "path" && (matches!(toks.get(i), Some(TokenTree::Ident(_))) || pair_at(toks, i, ':', ':')) {
                        FRAG_FATAL.with(|c| c.set(Some("path")));
                    }
                    return None;
                };
                let origin = match kind.as_str() {
                    "tt" => FragmentOrigin::Raw,
                    "item" => FragmentOrigin::Item,
                    "stmt" if toks[i..i+n].iter().find(|t| matches!(t, TokenTree::Ident(_)))
                        .is_some_and(|t| matches!(t, TokenTree::Ident(id) if id == "let")) => FragmentOrigin::LetStatement,
                    "ident" | "path" => FragmentOrigin::PathOrIdent,
                    _ => FragmentOrigin::Parsed,
                };
                binds.insert(name.clone(), Bind::One(toks[i..i + n].to_vec(), wrap, kind == "ty", origin));
                i += n;
            }
            Pt::Rep(inner, sep, op, _) => {
                let stop = next_lit(pat, k + 1, follow);
                let sep_stop = sep.as_ref().map(Stop::of_sep);
                let start = i;
                let mut items: Vec<HashMap<String, Bind>> = vec![];
                // (where each item ends, before the separator after it)
                let mut ends: Vec<usize> = vec![];
                // (where the last separator was: `$($x:ident),* ,` gives the trailing `,` back when no item follows it)
                let mut sep_at: Option<usize> = None;
                // (an item was tried at the token the matcher has after the repetition, which it starts with too)
                let mut both = false;
                let fatal = FRAG_FATAL.with(|c| c.get());
                loop {
                    // After a separator the next group can itself be empty,
                    // even at end of input. A '+' also needs its first group.
                    let required = sep_at.is_some() || (*op == '+' && items.is_empty() && sep.is_some());
                    if i >= toks.len() && !required {
                        break;
                    }
                    // (not when the repetition starts with that token itself: `$(,)? $($g:ident),*` of `, T`, where the
                    //  `,` that the second repetition's separator stands for is the first's; or with a group of that
                    //  delimiter, `$([a])? [a]`)
                    if let Some(s) = &stop && i < toks.len() {
                        if sep.as_ref().is_none_or(|x| !same_tok(x, &s.t)) && at_stop(toks, i, s) {
                            let starts = match (inner.first(), &s.t) {
                                (Some(Pt::Tok(t)), _) => same_tok(t, &s.t),
                                (Some(Pt::Group(d, _, _)), TokenTree::Group(g)) => g.delimiter() == *d,
                                _ => false,
                            };
                            if !starts && !required {
                                break;
                            }
                            both = true;
                        }
                    }
                    let mut b = HashMap::default();
                    let Some(n) = match_prefix(inner, &toks[i..], &mut b, sep_stop.as_ref().or(stop.as_ref()), false, edition, statements) else {
                        // A token that cannot begin the fragment ends the repetition.
                        // A type/path whose parse has already started commits this rule.
                        if FRAG_FATAL.with(|c| c.get()) != fatal { return None; }
                        break;
                    };
                    // A separator guarantees progress between iterations.
                    // Without one, accepting zero tokens would loop forever.
                    if n == 0 && sep.is_none() {
                        break;
                    }
                    i += n;
                    items.push(b);
                    ends.push(i);
                    sep_at = None;
                    if *op == '?' {
                        break;
                    }
                    match sep {
                        Some(s) => {
                            let pair = matches!(s, TokenTree::Punct(p) if p.spacing() == Spacing::Joint);
                            if i < toks.len() && same_tok(s, &toks[i]) && (!pair || toks.get(i + 1).is_some_and(|t| same_tok(s, t))) {
                                sep_at = Some(i);
                                i += if pair { 2 } else { 1 };
                            } else {
                                break;
                            }
                        }
                        None => {}
                    }
                }
                if let Some(j) = sep_at {
                    i = j;
                }
                let min = usize::from(*op == '+');
                if items.len() < min {
                    return None;
                }
                let mut names = vec![];
                collect_vars(inner, &mut names);
                // 変数ごとに Many にまとめる
                let bind = |binds: &mut HashMap<String, Bind>, items: &[HashMap<String, Bind>]| {
                    for n in &names {
                        let v = items.iter().map(|b| b.get(n).cloned().unwrap_or(Bind::Many(vec![]))).collect();
                        binds.insert(n.clone(), Bind::Many(v));
                    }
                };
                if both {
                    // (the items took a token the rest of the matcher may need: the most items with which the rest
                    //  matches, all of toks when `full`, as rustc's matcher keeps both ways open. `($(, a)? , a)` of
                    //  `, a` takes no item, of `, a, a` one)
                    let mut first: Option<(HashMap<String, Bind>, usize)> = None;
                    for c in (min..=items.len()).rev() {
                        let at = if c == 0 { start } else { ends[c - 1] };
                        let mut b = binds.clone();
                        bind(&mut b, &items[..c]);
                        if let Some(m) = match_prefix(&pat[k + 1..], &toks[at..], &mut b, follow, full, edition, statements) {
                            if !full || at + m == toks.len() {
                                *binds = b;
                                return Some(at + m);
                            }
                            first.get_or_insert((b, at + m));
                        }
                    }
                    let (b, e) = first?;
                    *binds = b;
                    return Some(e);
                }
                bind(binds, &items);
            }
        }
    }
    Some(i)
}

fn collect_vars(p: &[Pt], out: &mut Vec<String>) {
    for x in p {
        match x {
            Pt::Var(n, _, _) => out.push(n.clone()),
            Pt::Group(_, i, _) | Pt::Rep(i, _, _, _) => collect_vars(i, out),
            Pt::Tok(_) => {}
        }
    }
}

/// A repetition's separator: a joint punct stands for the pair of it (`::`)
fn sep_text(t: &TokenTree, out: &mut String) {
    tt_text(t, out);
    if let TokenTree::Punct(p) = t {
        if p.spacing() == Spacing::Joint {
            out.push(p.as_char());
            out.push(' ');
        }
    }
}

fn tt_text(t: &TokenTree, out: &mut String) {
    tt_text_with_editions(t, out, None, None, None, false, false);
}

#[derive(Clone, Copy)]
enum OriginMark {
    Definition(u16),
    Token(TokenOrigin),
    ProcInput(usize),
    /// Where the token is in the source (line, zero-based column): in a local macro's definition, or a call's argument
    Located(u32, u32),
    /// The `$x` a span beginning at the token is put at (MacroSpans::occurrence)
    Occurrence(u32, u32),
}

type OriginMarks = Vec<(usize, OriginMark)>;

/// A transcribed fragment retains its source context and can also contribute
/// the enclosing template's context when the parser combines spans.
struct SpanTranscription<'a> {
    template: Context,
    input: &'a dyn Fn(usize) -> TokenOrigin,
    uniform: Option<TokenOrigin>,
    proc_input: Option<&'a dyn Fn(usize) -> Option<usize>>,
}

/// Where the tokens a transcription emits are in the source: a template token by its offset in the definition's
/// rules, an argument's by its offset in the call's arguments
struct LocationTranscription<'a> {
    template: &'a dyn Fn(usize) -> Option<(u32, u32)>,
    input: &'a dyn Fn(usize) -> Option<(u32, u32)>,
}

struct DefinitionEditions<'a> {
    template: u16,
    input: &'a dyn Fn(usize) -> u16,
    spans: Option<SpanTranscription<'a>>,
    marks: OriginMarks,
    locations: Option<LocationTranscription<'a>>,
    /// The `$x` occurrence for the next argument token, the first of a fragment (OriginMark::Occurrence)
    occurrence: Option<(u32, u32)>,
    // A substituted expression reused within one transcription has the
    // same input span. A standalone substitution can supply the start
    // of a later joined span. Two separate postfix chains have their
    // own starts (e.g. `$a.as_ptr()` and `$a.len()`).
    fragment_starts: HashMap<usize, usize>,
    /// Whether the template tokens being transcribed are a struct literal's fields, `S { $x }`
    struct_fields: bool,
}

/// A span's start in its own text, None for a token made without one (call_site)
fn span_start(span: proc_macro2::Span) -> Option<usize> {
    let range = span.byte_range();
    (!range.is_empty()).then_some(range.start)
}

impl DefinitionEditions<'_> {
    /// A template token at offset of the output, local the offset of its span in the rules (when it has one)
    fn template_token(&mut self, offset: usize, local: impl FnOnce() -> Option<usize>) {
        if let Some(spans) = &self.spans {
            self.marks.push((offset, OriginMark::Token(spans.template.into())));
        }
        if let Some(locations) = &self.locations
            && let Some((line, col)) = local().and_then(locations.template)
        {
            self.marks.push((offset, OriginMark::Located(line, col)));
        }
    }

    /// Where the template's `$x` at local is, for the fragment substituted next
    fn occurrence_at(&mut self, local: Option<usize>) {
        if let Some(locations) = &self.locations {
            self.occurrence = local.and_then(locations.template);
        }
    }

    /// The place of an argument's token (by its span in the arguments) for the output at offset
    fn located(&mut self, offset: usize, range: std::ops::Range<usize>) {
        if let Some(locations) = &self.locations
            && let Some((line, col)) = (!range.is_empty()).then_some(range.start).and_then(locations.input)
        {
            self.marks.push((offset, OriginMark::Located(line, col)));
        }
    }

    fn input_token(&mut self, offset: usize, range: Option<std::ops::Range<usize>>, metavariable: Option<FragmentOrigin>) {
        if let Some(range) = &range && self.locations.is_some() {
            self.located(offset, range.clone());
            if let Some((line, col)) = self.occurrence.take() {
                self.marks.push((offset, OriginMark::Occurrence(line, col)));
            }
        }
        if let Some(spans) = &self.spans {
            let mut origin = match range.as_ref() {
                Some(r) => (spans.input)(r.start),
                None => spans.uniform.expect("input offset or uniform context"),
            };
            match metavariable {
                // A substituted path or identifier is parsed at its template occurrence.
                Some(FragmentOrigin::PathOrIdent) => {
                    origin.metavariable = Some(origin.context);
                    origin.context = spans.template;
                }
                Some(_) => origin.metavariable = Some(spans.template),
                None => {}
            }
            self.marks.push((offset, OriginMark::Token(origin)));
            if let Some(input) = spans.proc_input.and_then(|locate| locate(range?.start)) {
                self.marks.push((offset, OriginMark::ProcInput(input)));
            }
        }
    }
}

/// Whether a fragment followed by these tokens of a body is the start of a longer expression (or pattern) there: a
/// method call, a field, `?`, an index, a cast, a binary operator, a range or an assignment. Not `=>`, nor a separator,
/// nor a call: rustc reports a callee's errors (`expected function`, a count of arguments) at the callee itself
fn continues_expression(next: Option<&Pt>, after: Option<&Pt>) -> bool {
    let punct = |p: Option<&Pt>, c: char| matches!(p, Some(Pt::Tok(TokenTree::Punct(q))) if q.as_char() == c);
    match next {
        Some(Pt::Tok(TokenTree::Punct(p))) => match p.as_char() {
            '.' | '?' | '+' | '-' | '*' | '/' | '%' | '^' | '&' | '|' | '<' | '>' => true,
            '=' => !(p.spacing() == Spacing::Joint && punct(after, '>')),
            '!' => p.spacing() == Spacing::Joint && punct(after, '='),
            _ => false,
        },
        Some(Pt::Tok(TokenTree::Ident(i))) => i == "as",
        Some(Pt::Group(Delimiter::Bracket, ..)) => true,
        _ => false,
    }
}

// stringify! preserves adjacency inside a captured type or path, even for
// punctuation proc_macro2 reports as Alone (e.g. Vec<u8>). Keep actual
// gaps, including the space between two closing angle brackets in "> >".
fn preserve_fragment_spacing(out: &mut String, previous_end: &mut Option<usize>, token: &TokenTree) {
    let range = token.span().byte_range();
    if !range.is_empty() && *previous_end == Some(range.start) && out.ends_with(' ') {
        out.pop();
    }
    *previous_end = (!range.is_empty()).then_some(range.end);
}

fn tt_text_with_editions(
    t: &TokenTree, out: &mut String, mut editions: Option<&mut DefinitionEditions<'_>>, metavariable: Option<FragmentOrigin>,
    macros: Option<&dyn Fn(&str) -> bool>, in_rules: bool, preserve_spacing: bool,
) {
    // An edition-only transcription reads the location of macro_rules
    // definitions, but does not need an origin for every input token.
    // Both delimiters of a group come from the same span.
    let input = editions.as_deref_mut()
        .filter(|ed| ed.spans.is_some() || ed.locations.is_some())
        .and_then(|ed| {
            // A uniform input with no source locations needs only its
            // context. Preserve separate marks for every token and both
            // delimiters, including changes made by metavariable hygiene.
            let range = if ed.spans.as_ref().is_some_and(|s| s.uniform.is_some()) {
                None
            } else {
                Some(t.span().byte_range())
            };
            let bounds = range.as_ref().map(|r| (r.start, r.end));
            ed.input_token(out.len(), range, metavariable);
            bounds
        });
    match t {
        TokenTree::Group(g) => {
            let (o, c) = match g.delimiter() {
                Delimiter::Parenthesis => ("(", ")"),
                Delimiter::Brace => ("{", "}"),
                Delimiter::Bracket => ("[", "]"),
                Delimiter::None if in_rules => ("( __zust_fragment ", ")"),
                Delimiter::None => ("", ""),
            };
            out.push_str(o);
            let mut xs = g.stream().into_iter().peekable();
            let mut callee = None;
            let mut bang = None;
            let mut previous_end = None;
            while let Some(x) = xs.next() {
                if preserve_spacing {
                    preserve_fragment_spacing(out, &mut previous_end, &x);
                }
                // A captured expression can contain a still unexpanded macro call.
                // Preserve invisible groups in that call, even before a '<'.
                let nested = bang.take().unwrap_or(in_rules);
                if let Some(macros) = macros {
                    if let TokenTree::Ident(id) = &x && matches!(xs.peek(), Some(TokenTree::Punct(p)) if p.as_char() == '!') {
                        callee = Some(is_rules_macro(&id.to_string(), macros));
                    } else if matches!(&x, TokenTree::Punct(p) if p.as_char() == '!') {
                        bang = callee.take();
                    }
                }
                let paren = !nested && opaque_ty_before_lt(&x, xs.peek());
                if paren {
                    out.push('(');
                }
                tt_text_with_editions(&x, out, editions.as_deref_mut(), None, macros, nested, preserve_spacing);
                if paren {
                    out.push_str(") ");
                }
            }
            if !c.is_empty() && let Some(editions) = editions {
                // The delimiter is one ASCII byte at the end of the group's span.
                let close = input.map(|(_, end)| end.saturating_sub(1)..end);
                editions.input_token(out.len(), close, metavariable);
            }
            out.push_str(c);
            out.push(' ');
        }
        TokenTree::Punct(p) => {
            out.push(p.as_char());
            if p.spacing() == Spacing::Alone {
                out.push(' ');
            }
        }
        TokenTree::Ident(i) => {
            if let Some(editions) = editions && i == "macro_rules" {
                let start = input.map_or_else(|| i.span().byte_range().start, |(start, _)| start);
                editions.marks.push((out.len(), OriginMark::Definition((editions.input)(start))));
            }
            out.push_str(&i.to_string());
            out.push(' ');
        }
        TokenTree::Literal(literal) => {
            let text = literal.to_string();
            if text.contains('\n') {
                // A macro expansion occupies one line. Decode continuations before
                // re-escaping the literal so an escaped line break emits no byte.
                if let Some(encoded) = crate::lit::single_line_literal(&text) {
                    out.push_str(&encoded);
                } else {
                    out.push_str(&text.replace('\n', "\\n"));
                }
            } else {
                out.push_str(&text);
            }
            out.push(' ');
        }
    }
}

/// Whether every attribute in an expansion is `#[cfg(..)]` / `#[cfg_attr(..)]` (cfg-if's): evaluated with what they are
/// on, they leave nothing behind, so the expansion may be spliced into a block as statements. A lint's, `#[allow(..)]`
/// and the like, likewise: quote's `#[allow(unused_mut)] let (mut x, i) = x.quote_into_iter();`, whose `let`s shadow
/// the caller's names, as they do in the block
fn only_cfg_attrs(body: &str) -> bool {
    body.match_indices('#').all(|(k, _)| {
        let r = body[k + 1..].trim_start();
        r.strip_prefix('[').is_some_and(|r| {
            let r = r.trim_start();
            r.starts_with("cfg_attr")
                || ["cfg", "allow", "warn", "deny", "expect", "forbid"].iter().any(|a| r.strip_prefix(a).is_some_and(|x| x.trim_start().starts_with('(')))
        })
    })
}

/// A spliced braced macro is already a statement. Keep an attributed
/// block expression a statement when its fragment was wrapped in parentheses.
fn attributed_block_statement(mut body: String) -> String {
    // An invocation forwarded by a braced statement is still in statement
    // position on the next expansion round. In particular, an empty
    // expansion must leave no unit expression before the block's tail.
    if body.trim_end().ends_with([')', ']']) && body.contains('!') && calls_only(&body) {
        let tokens = crate::lexer::tokenize(body.as_bytes());
        let (close, _) = bracket_tables::<false>(body.as_bytes(), &tokens);
        if let Some(open) = close.iter().position(|&end| end == tokens.len() - 1) {
            let end = tokens.last().unwrap().1;
            body.replace_range(end..end + 1, "}");
            body.replace_range(tokens[open].1..tokens[open].2, "{");
        }
        return body;
    }
    if !body.trim_start().starts_with('#') || !body.trim_end().ends_with(')') {
        return body;
    }
    let Ok(tokens) = body.parse::<TokenStream>() else { return body };
    let mut tokens = tokens.into_iter();
    let mut first = tokens.next();
    while matches!(&first, Some(TokenTree::Punct(p)) if p.as_char() == '#') {
        if !matches!(tokens.next(), Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Bracket) {
            return body;
        }
        first = tokens.next();
    }
    let Some(TokenTree::Group(fragment)) = first else { return body };
    if fragment.delimiter() != Delimiter::Parenthesis || tokens.next().is_some() {
        return body;
    }
    let span = fragment.span().byte_range();
    let Some(code) = body.get(span.start + 1..span.end.saturating_sub(1)) else { return body };
    use crate::parse::Expr;
    if matches!(crate::parse::parse_expr(code), Ok(Expr::Block(..) | Expr::If(..) | Expr::Match(..) | Expr::Loop(..) | Expr::While(..) | Expr::For(..) | Expr::Const(..))) {
        body.replace_range(span.end - 1..span.end, "}");
        body.replace_range(span.start..span.start + 1, "{");
    }
    body
}

/// The names a macro body binds with `let` (not from its variables): hygiene keeps them apart from the caller's names
/// (`macro_rules! m { ($e:expr) => {{ let x = 9; $e }} }` with `m!(x)` uses the caller's x)
fn body_lets(body: &[Pt], out: &mut Vec<String>, arms: &mut Vec<String>, kept: &mut Vec<String>, inits: &mut Vec<String>, functions: &mut HashMap<usize, LocalNames>, in_match: bool) {
    let arrow_at = |i| matches!((body.get(i), body.get(i + 1)), (Some(Pt::Tok(TokenTree::Punct(a))), Some(Pt::Tok(TokenTree::Punct(b)))) if a.as_char() == '=' && b.as_char() == '>');
    let mut i = 0;
    while i < body.len() {
        match &body[i] {
            Pt::Tok(TokenTree::Ident(k)) if k == "fn" => {
                if let Some((_, end)) = named_function_parts(body, i)
                    && let Pt::Group(Delimiter::Brace, inner, span) = &body[end]
                    && let Some(start) = span_start(*span)
                {
                    let mut local = LocalNames::default();
                    body_lets(inner, &mut local.lets, &mut local.arms, &mut local.kept, &mut local.inits, functions, false);
                    // (a fn's parameters are renamed with its lets of their names, and so are an initializer's reads
                    // of them: `fn pow(self, expon: $exp)` before `let expon = expon.wrapping_abs() as $unsigned;`
                    // (num-rational))
                    local.inits.clear();
                    local.arms.retain(|name| !local.lets.contains(name));
                    functions.insert(start, local);
                    i = end + 1;
                    continue;
                }
            }
            Pt::Tok(TokenTree::Ident(k)) if k == "let" => {
                let mut j = i + 1;
                if matches!(body.get(j), Some(Pt::Tok(TokenTree::Ident(m))) if m == "mut") {
                    j += 1;
                }
                // (a plain binding only: `let x = ..` / `let x: T` / `let x;`, not `if let Some(..) =`, nor a path's `::`,
                // `if let DecoderResult::InputEmpty = r` (encoding_rs). `::` is a `:` joint with the next `:`: the
                // annotation's `:` of `let x: ::std::primitive::u8` stands alone, and x is a binding)
                let path = matches!((body.get(j + 1), body.get(j + 2)), (Some(Pt::Tok(TokenTree::Punct(a))), Some(Pt::Tok(TokenTree::Punct(b)))) if a.as_char() == ':' && a.spacing() == Spacing::Joint && b.as_char() == ':');
                let plain = !path && matches!(body.get(j + 1), Some(Pt::Tok(TokenTree::Punct(p))) if matches!(p.as_char(), '=' | ':' | ';'));
                // (a name its own initializer calls, `let (i, sign) = sign(input)?;` (nom's `ints!`), is an item's there,
                // not the body's local, which is not yet in scope: that call keeps its name (kept), the binding is renamed)
                let mut bind = |n: String| {
                    if init_calls(&body[i + 1..], &n) && !kept.contains(&n) {
                        kept.push(n.clone());
                    }
                    // (and one it reads as a value, `let sy = sy + y;`, when no let before binds the name: the outer
                    // local's, kept where the binding is renamed (image's `copy_within_impl_!`). After one that does, the
                    // value is that binding's, renamed with it)
                    if !out.contains(&n) && !arms.contains(&n) && !inits.contains(&n) && init_reads(&body[i + 1..], &n) {
                        inits.push(n.clone());
                    }
                    if !out.contains(&n) {
                        out.push(n);
                    }
                };
                if let (Some(Pt::Tok(TokenTree::Ident(n))), true) = (body.get(j), plain) {
                    let n = n.to_string();
                    if n != "_" {
                        bind(n);
                    }
                }
                // (a tuple pattern of plain names, `let (i, o) = $self.$it;` (nom's `tuple_trait_inner!`), binds each)
                if let (Some(Pt::Group(Delimiter::Parenthesis, inner, _)), Some(Pt::Tok(TokenTree::Punct(p)))) = (body.get(i + 1), body.get(i + 2))
                    && matches!(p.as_char(), '=' | ':')
                    && let Some(names) = tuple_pattern_names(inner)
                {
                    for n in names {
                        bind(n);
                    }
                }
            }
            // A closure parameter introduced by the template must not
            // capture a same-named value supplied as a macro argument.
            Pt::Tok(TokenTree::Punct(bar)) if bar.as_char() == '|' && i == 0
                && let [Pt::Tok(TokenTree::Ident(param)), Pt::Tok(TokenTree::Punct(end)), ..] = &body[i + 1..]
                && end.as_char() == '|' && param != "_" => {
                arms.push(param.to_string());
            }
            // (a match arm binding just a name, `_x => ..` or `y if $e > 100 => ..`: in a match's body, not a macro
            // call's arguments, enumflags2's `implement! { u8 => }` in the body of the `for_each_uint!` it calls,
            // which binds no `u8`; and not the end of a guard, `v if v == $variant as u16 => ..` (zip's
            // `extra_field_match!`), `Some(_) if ready => ..`, whose name is an expression's)
            Pt::Tok(TokenTree::Ident(n))
                if in_match
                    && (arrow_at(i + 1) || matches!(body.get(i + 1), Some(Pt::Tok(TokenTree::Ident(k))) if k == "if")
                        && (i + 2..body.len()).take_while(|&j| !matches!(&body[j], Pt::Tok(TokenTree::Punct(p)) if matches!(p.as_char(), ',' | ';'))).any(arrow_at))
                    // (the arm's first token, or after `&`, `ref` or `mut`: not a path's last segment, nor a guard's
                    // `flag` in `y if flag =>`)
                    && (i == 0
                        || matches!(&body[i - 1], Pt::Group(Delimiter::Brace, ..) | Pt::Rep(..))
                        || matches!(&body[i - 1], Pt::Tok(TokenTree::Punct(c)) if matches!(c.as_char(), ',' | '&'))
                        || matches!(&body[i - 1], Pt::Tok(TokenTree::Ident(k)) if k == "ref" || k == "mut")) =>
            {
                let n = n.to_string();
                // (nor a keyword: num-traits' `float_to_int_unchecked!(*self => $i)` in a body passes `self`, which no
                // pattern binds (#254))
                if !matches!(n.as_str(), "_" | "true" | "false" | "self" | "super" | "crate") && n.starts_with(|c: char| c.is_ascii_lowercase() || c == '_') && !out.contains(&n) {
                    out.push(n);
                }
            }
            // Only expressions can introduce labels. A lifetime bound in an
            // item such as `impl<'a: 'b>` remains visible inside its methods.
            Pt::Tok(TokenTree::Punct(q)) if q.as_char() == '\'' => {
                if let (Some(Pt::Tok(TokenTree::Ident(n))), Some(Pt::Tok(TokenTree::Punct(c)))) = (body.get(i + 1), body.get(i + 2)) {
                    let label_target = match body.get(i + 3) {
                        Some(Pt::Tok(TokenTree::Ident(keyword))) => keyword == "loop" || keyword == "for" || keyword == "while",
                        Some(Pt::Group(Delimiter::Brace, ..) | Pt::Var(..)) => true,
                        _ => false,
                    };
                    if c.as_char() == ':' && label_target {
                        let name = format!("'{n}");
                        if !out.contains(&name) {
                            out.push(name);
                        }
                    }
                }
            }
            // (not in a module's body: its lets are in its fns', which see no caller's locals)
            Pt::Group(Delimiter::Brace, _, _) if is_mod_body(body, i) => {}
            // (a match arm's tuple pattern binding one name, `ReadTextResult::Markup(buf) => { $buf = buf; }`
            // (quick-xml): its name is the body's own, not the caller's `$buf`)
            Pt::Group(Delimiter::Parenthesis, inner, _)
                if i > 0
                    && matches!(&body[i - 1], Pt::Tok(TokenTree::Ident(_)))
                    && (arrow_at(i + 1) || matches!(body.get(i + 1), Some(Pt::Tok(TokenTree::Ident(k))) if k == "if")
                        && (i + 2..body.len()).take_while(|&j| !matches!(&body[j], Pt::Tok(TokenTree::Punct(p)) if matches!(p.as_char(), ',' | ';'))).any(arrow_at)) =>
            {
                let names: Vec<&Pt> = inner.iter().filter(|t| !matches!(t, Pt::Tok(TokenTree::Ident(k)) if k == "ref" || k == "mut")).collect();
                if let [Pt::Tok(TokenTree::Ident(n))] = names[..] {
                    let n = n.to_string();
                    if !matches!(n.as_str(), "_" | "true" | "false" | "self" | "super" | "crate") && n.starts_with(|c: char| c.is_ascii_lowercase() || c == '_') && !arms.contains(&n) {
                        arms.push(n);
                    }
                } else {
                    // (and one nested in it, `Err(Err::Error(e)) => { let err = $err.or(e); .. }` (nom's
                    // `alt_trait_inner!`, whose caller passes its own arm's `e` for `$err`))
                    nested_arm_names(inner, arms);
                    body_lets(inner, out, arms, kept, inits, functions, false);
                }
            }
            Pt::Group(delimiter, inner, _) => body_lets(inner, out, arms, kept, inits, functions, *delimiter == Delimiter::Brace && is_match_body(body, i)),
            // (a repetition of arms, `$($p => $e,)*`, in the match's body)
            Pt::Rep(inner, _, _, _) => body_lets(inner, out, arms, kept, inits, functions, in_match),
            _ => {}
        }
        i += 1;
    }
}

/// The names an arm's pattern binds alone in a tuple struct's parentheses below its top, `Err::Error(e)` of
/// `Err(Err::Error(e))`: the arm's own, as a top one
fn nested_arm_names(pattern: &[Pt], arms: &mut Vec<String>) {
    for (k, t) in pattern.iter().enumerate() {
        let Pt::Group(Delimiter::Parenthesis, inner, _) = t else { continue };
        let names: Vec<&Pt> = inner.iter().filter(|t| !matches!(t, Pt::Tok(TokenTree::Ident(k)) if k == "ref" || k == "mut")).collect();
        match names[..] {
            [Pt::Tok(TokenTree::Ident(n))] if k > 0 && matches!(&pattern[k - 1], Pt::Tok(TokenTree::Ident(_))) => {
                let n = n.to_string();
                if !matches!(n.as_str(), "_" | "true" | "false" | "self" | "super" | "crate") && n.starts_with(|c: char| c.is_ascii_lowercase() || c == '_') && !arms.contains(&n) {
                    arms.push(n);
                }
            }
            _ => nested_arm_names(inner, arms),
        }
    }
}

/// Whether a `let` statement (its tokens from after `let` to its `;`) calls `name(..)`: not as a method, `x.name()`,
/// nor a path's segment, `module::name()`, which is another item's name and renamed by no hygiene
fn init_calls(stmt: &[Pt], name: &str) -> bool {
    fn calls(tokens: &[Pt], name: &str) -> bool {
        tokens.iter().enumerate().any(|(k, t)| match t {
            Pt::Tok(TokenTree::Ident(n)) => {
                *n == name
                    && matches!(tokens.get(k + 1), Some(Pt::Group(Delimiter::Parenthesis, _, _)))
                    && !(k > 0 && matches!(&tokens[k - 1], Pt::Tok(TokenTree::Punct(q)) if q.as_char() == '.'))
                    && !path_segment(tokens, k)
            }
            Pt::Group(_, inner, _) | Pt::Rep(inner, _, _, _) => calls(inner, name),
            _ => false,
        })
    }
    let end = stmt.iter().position(|t| matches!(t, Pt::Tok(TokenTree::Punct(q)) if q.as_char() == ';')).unwrap_or(stmt.len());
    calls(&stmt[..end], name)
}

/// Whether a `let` statement (its tokens from after `let` to its `;`) reads `name` as a value after its `=`: not as a
/// call, a method or a field, `x.name`, a path's segment, a macro's name or a label, nor in a block of the initializer,
/// whose own lets may bind it
fn init_reads(stmt: &[Pt], name: &str) -> bool {
    let end = stmt.iter().position(|t| matches!(t, Pt::Tok(TokenTree::Punct(q)) if q.as_char() == ';')).unwrap_or(stmt.len());
    let Some(eq) = stmt[..end].iter().position(|t| matches!(t, Pt::Tok(TokenTree::Punct(q)) if q.as_char() == '=')) else { return false };
    let mut found = vec![];
    value_reads(&stmt[eq + 1..end], name, &mut found);
    !found.is_empty()
}

/// Whether the first token of `name` in a template, in the order of its text, is the binding of a plain `let`, `let
/// name` or `let mut name`: None where the name is not in it
fn first_is_let(body: &[Pt], name: &str) -> Option<bool> {
    let word = |k: usize, w: &str| matches!(body.get(k), Some(Pt::Tok(TokenTree::Ident(i))) if *i == w);
    for (k, t) in body.iter().enumerate() {
        match t {
            Pt::Tok(TokenTree::Ident(n)) if *n == name => {
                return Some(k > 0 && (word(k - 1, "let") || k > 1 && word(k - 1, "mut") && word(k - 2, "let")));
            }
            Pt::Group(_, inner, _) | Pt::Rep(inner, _, _, _) => {
                if let Some(found) = first_is_let(inner, name) {
                    return Some(found);
                }
            }
            _ => {}
        }
    }
    None
}

/// The tokens (by address) that read `name` as a value (init_reads)
fn value_reads(tokens: &[Pt], name: &str, out: &mut Vec<usize>) {
    let punct = |k: usize, c: char| matches!(tokens.get(k), Some(Pt::Tok(TokenTree::Punct(q))) if q.as_char() == c);
    for (k, t) in tokens.iter().enumerate() {
        match t {
            Pt::Tok(TokenTree::Ident(n))
                if *n == name
                    && !matches!(tokens.get(k + 1), Some(Pt::Group(Delimiter::Parenthesis, _, _)))
                    // (a range's `..sy` reads it)
                    && !(k > 0 && (punct(k - 1, '.') && !(k > 1 && punct(k - 2, '.')) || punct(k - 1, '\'')))
                    && !path_segment(tokens, k)
                    && !(punct(k + 1, ':') && punct(k + 2, ':'))
                    && !(punct(k + 1, '!') && matches!(tokens.get(k + 2), Some(Pt::Group(..)))) =>
            {
                out.push(t as *const Pt as usize);
            }
            Pt::Group(Delimiter::Parenthesis | Delimiter::Bracket | Delimiter::None, inner, _) => value_reads(inner, name, out),
            _ => {}
        }
    }
}

/// tokens[k] follows a path's `::` (a `:` joint with the next `:`), not a field's or an annotation's `:` (`S { f: g() }`)
fn path_segment(tokens: &[Pt], k: usize) -> bool {
    k >= 2
        && matches!(&tokens[k - 1], Pt::Tok(TokenTree::Punct(q)) if q.as_char() == ':')
        && matches!(&tokens[k - 2], Pt::Tok(TokenTree::Punct(q)) if q.as_char() == ':' && q.spacing() == Spacing::Joint)
}

/// The tokens (by address) of the calls of `kept` names in the initializers of the lets that bind them: they name an
/// outer item, the let's binding not being in scope there, and keep their names where the binding is renamed. None
/// where a fn of the name is in the let's scope (its block's or an enclosing block's, not an inner block's): the fn is
/// renamed with the binding, and so is the call. Also the values the initializers read of `inits` names, an outer local's
fn kept_calls(body: &[Pt], template: &TemplateLocals, out: &mut Vec<usize>) {
    // (a fn of the name among the block's own items: a repetition's are the block's, an inner group's are not)
    fn defines_fn(body: &[Pt], name: &str) -> bool {
        body.iter().enumerate().any(|(k, t)| match t {
            Pt::Tok(TokenTree::Ident(f)) if f == "fn" => matches!(body.get(k + 1), Some(Pt::Tok(TokenTree::Ident(n))) if *n == name),
            Pt::Rep(inner, _, _, _) => defines_fn(inner, name),
            _ => false,
        })
    }
    fn binds(pattern: &[Pt], name: &str) -> bool {
        pattern.iter().any(|t| match t {
            Pt::Tok(TokenTree::Ident(n)) => *n == name,
            Pt::Group(Delimiter::Parenthesis, inner, _) => binds(inner, name),
            _ => false,
        })
    }
    fn calls(tokens: &[Pt], name: &str, out: &mut Vec<usize>) {
        for (k, t) in tokens.iter().enumerate() {
            match t {
                Pt::Tok(TokenTree::Ident(n))
                    if *n == name
                        && matches!(tokens.get(k + 1), Some(Pt::Group(Delimiter::Parenthesis, _, _)))
                        && !(k > 0 && matches!(&tokens[k - 1], Pt::Tok(TokenTree::Punct(q)) if q.as_char() == '.'))
                        && !path_segment(tokens, k) =>
                {
                    out.push(t as *const Pt as usize);
                }
                Pt::Group(_, inner, _) | Pt::Rep(inner, _, _, _) => calls(inner, name, out),
                _ => {}
            }
        }
    }
    // An initializer can reference an item from an enclosing block. Only an
    // item whose own scope renames it needs the suffix at that call.
    // (`bound`: the `inits` names an earlier let in scope binds, whose binding a later initializer reads, renamed)
    fn walk<'a>(
        body: &'a [Pt], scopes: &mut Vec<(&'a [Pt], &'a LocalNames)>, locals: &'a LocalNames,
        functions: &'a HashMap<usize, LocalNames>, out: &mut Vec<usize>, repeated: bool, bound: &mut Vec<&'a str>,
    ) {
        for (i, t) in body.iter().enumerate() {
            match t {
                Pt::Tok(TokenTree::Ident(k)) if k == "let" => {
                    let stmt = &body[i + 1..];
                    let end = stmt.iter().position(|t| matches!(t, Pt::Tok(TokenTree::Punct(q)) if q.as_char() == ';')).unwrap_or(stmt.len());
                    let Some(eq) = stmt[..end].iter().position(|t| matches!(t, Pt::Tok(TokenTree::Punct(q)) if q.as_char() == '=')) else { continue };
                    for n in &locals.kept {
                        let renamed = scopes.iter().rev().find(|(tokens, _)| defines_fn(tokens, n))
                            .is_some_and(|(_, names)| names.lets.contains(n));
                        if binds(&stmt[..eq], n) && !renamed {
                            calls(&stmt[eq + 1..end], n, out);
                        }
                    }
                    // (the values an initializer reads of its let's name: not in a repetition, whose second
                    // expansion reads the first's binding, `$(let x = x + $e;)*`)
                    for n in &locals.inits {
                        if binds(&stmt[..eq], n) {
                            if !repeated && !bound.contains(&n.as_str()) {
                                value_reads(&stmt[eq + 1..end], n, out);
                            }
                            bound.push(n.as_str());
                        }
                    }
                }
                Pt::Group(_, inner, span) if !is_mod_body(body, i) => {
                    let function = span_start(*span).and_then(|start| functions.get(&start));
                    let names = function.unwrap_or(locals);
                    scopes.push((inner, names));
                    // (a block's lets are out of scope after it, and a fn's body sees none of the template's)
                    let mark = bound.len();
                    let mut own = vec![];
                    walk(inner, scopes, names, functions, out, repeated, if function.is_some() { &mut own } else { &mut *bound });
                    bound.truncate(mark);
                    scopes.pop();
                }
                Pt::Rep(inner, _, _, _) => walk(inner, scopes, locals, functions, out, true, bound),
                _ => {}
            }
        }
    }
    walk(body, &mut vec![(body, &template.root)], &template.root, &template.functions, out, false, &mut vec![]);
}

/// The names a tuple pattern binds, where each of its elements is a plain name (`ref`/`mut` allowed), `_` or such a
/// tuple again: none for any other pattern (a path, a struct, a literal, a metavariable), which hygiene leaves alone
fn tuple_pattern_names(inner: &[Pt]) -> Option<Vec<String>> {
    let mut names = Vec::new();
    for element in inner.split(|t| matches!(t, Pt::Tok(TokenTree::Punct(c)) if c.as_char() == ',')) {
        let element: Vec<&Pt> = element.iter().filter(|t| !matches!(t, Pt::Tok(TokenTree::Ident(k)) if k == "ref" || k == "mut")).collect();
        match element[..] {
            [] => {}
            [Pt::Tok(TokenTree::Ident(n))] => {
                let n = n.to_string();
                if n == "_" {
                    continue;
                }
                if matches!(n.as_str(), "true" | "false" | "self" | "super" | "crate") || !n.starts_with(|c: char| c.is_ascii_lowercase() || c == '_') {
                    return None;
                }
                names.push(n);
            }
            [Pt::Group(Delimiter::Parenthesis, nested, _)] => names.extend(tuple_pattern_names(nested)?),
            _ => return None,
        }
    }
    Some(names)
}

/// body[k], a braced group, is a `match`'s body: `match` before it in its statement, past the scrutinee's tokens and
/// groups but no block, `,` or `;`
fn is_match_body(body: &[Pt], k: usize) -> bool {
    body[..k]
        .iter()
        .rev()
        .take_while(|t| !matches!(t, Pt::Group(Delimiter::Brace, _, _)) && !matches!(t, Pt::Tok(TokenTree::Punct(p)) if matches!(p.as_char(), ',' | ';')))
        .any(|t| matches!(t, Pt::Tok(TokenTree::Ident(m)) if m == "match"))
}

/// body[k] is the body of a module `mod m { .. }` (a module file put in a macro's body, serde_core's `crate_root!`):
/// hygiene stays out of it, as its lets are in its fns' bodies, which see no caller's locals, and the renaming, by
/// name alone, would reach other uses of the name (`seq` of `forward_to_deserialize_any! { seq }`)
fn is_mod_body(body: &[Pt], k: usize) -> bool {
    k >= 2 && matches!(&body[k], Pt::Group(Delimiter::Brace, _, _)) && matches!(&body[k - 1], Pt::Tok(TokenTree::Ident(_))) && matches!(&body[k - 2], Pt::Tok(TokenTree::Ident(m)) if m == "mod")
}

/// A macro call's arguments in a body, with the format strings among them naming the body's own `let`s as those are
/// renamed: `{n}` / `{n:>3}` / `{:n$}` / `{:.n$}` of `write!(f, "{n}")` beside `let n` capture `n__mh`. The string
/// literals written in the body, not a variable's: those are the caller's, and capture its names. None when no
/// literal changes. Not the literals a macro of std's takes as text (`concat!`, `stringify!`), nor the values an
/// assertion compares
fn fmt_captures(mac: &str, args: &[Pt], lets: &[String], suffix: &str) -> Option<Vec<Pt>> {
    let skip = match mac {
        "concat" | "stringify" | "include_str" | "include_bytes" | "include" | "env" | "option_env" | "matches" | "vec" | "cfg" | "compile_error" => return None,
        "assert_eq" | "assert_ne" | "debug_assert_eq" | "debug_assert_ne" => 2,
        "assert" | "debug_assert" => 1,
        _ => 0,
    };
    let mut commas = 0;
    let mut out: Option<Vec<Pt>> = None;
    for (j, p) in args.iter().enumerate() {
        match p {
            Pt::Tok(TokenTree::Punct(q)) if q.as_char() == ',' => commas += 1,
            Pt::Tok(TokenTree::Literal(l)) if commas >= skip => {
                let text = l.to_string();
                if !text.contains('{') || !(text.starts_with('"') || text.starts_with("r\"") || text.starts_with("r#")) {
                    continue;
                }
                let Some(renamed) = rename_captures(&text, lets, suffix) else { continue };
                if let Ok(mut lit) = proc_macro2::Literal::from_str(&renamed) {
                    lit.set_span(l.span());
                    out.get_or_insert_with(|| args.to_vec())[j] = Pt::Tok(TokenTree::Literal(lit));
                }
            }
            _ => {}
        }
    }
    out
}

/// A format string's text with the names of `lets` it captures given the hygiene suffix: the argument's name before
/// `:` or `}`, and a width's or a precision's before `$`. `{{` is a brace. None when it captures none
fn rename_captures(text: &str, lets: &[String], suffix: &str) -> Option<String> {
    let b = text.as_bytes();
    let is_id = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let own = |w: &str| !w.is_empty() && !w.as_bytes()[0].is_ascii_digit() && lets.iter().any(|l| l == w);
    let mut out = String::with_capacity(text.len() + 8);
    let mut changed = false;
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'{' {
            // (the text between arguments, whole chars: only ASCII is looked at)
            let e = (i + 1..b.len()).find(|&e| b[e] == b'{').unwrap_or(b.len());
            out.push_str(&text[i..e]);
            i = e;
            continue;
        }
        // (`{{` is a brace, and `\u{61}` a char)
        if b.get(i + 1) == Some(&b'{') || (i >= 2 && b[i - 1] == b'u' && b[i - 2] == b'\\' && !text.starts_with('r')) {
            let e = if b.get(i + 1) == Some(&b'{') { i + 2 } else { i + 1 };
            out.push_str(&text[i..e]);
            i = e;
            continue;
        }
        let end = (i + 1..b.len()).find(|&e| b[e] == b'}').unwrap_or(b.len());
        // (the argument: a name, a position or nothing, up to `:` or the closing brace)
        let colon = (i + 1..end).find(|&e| b[e] == b':').unwrap_or(end);
        let name = text[i + 1..colon].trim();
        out.push('{');
        out.push_str(&text[i + 1..colon]);
        if own(name) && name.bytes().all(is_id) {
            out.push_str(suffix);
            changed = true;
        }
        // (the spec: a name before `$` is a width or a precision)
        let mut k = colon;
        while k < end {
            if is_id(b[k]) && !(k > colon && is_id(b[k - 1])) {
                let e = (k..end).find(|&e| !is_id(b[e])).unwrap_or(end);
                out.push_str(&text[k..e]);
                if b.get(e) == Some(&b'$') && own(&text[k..e]) {
                    out.push_str(suffix);
                    changed = true;
                }
                k = e;
            } else {
                let e = (k + 1..=end).find(|&e| text.is_char_boundary(e)).unwrap_or(end);
                out.push_str(&text[k..e]);
                k = e;
            }
        }
        i = end;
    }
    changed.then_some(out)
}

/// transcribe with hygiene for the body's own `let` names
fn captured_hygiene_depth(token: &TokenTree, names: &[String]) -> usize {
    match token {
        TokenTree::Group(g) => g.stream().into_iter().map(|t| captured_hygiene_depth(&t, names)).max().unwrap_or(0),
        TokenTree::Ident(ident) => {
            let written = ident.to_string();
            let mut name = written.as_str();
            let mut depth = 0;
            while let Some(base) = name.strip_suffix("__mh") {
                name = base;
                depth += 1;
            }
            if names.iter().any(|n| n.strip_prefix('\'').unwrap_or(n) == name) { depth } else { 0 }
        }
        _ => 0,
    }
}

/// Whether a binding's tokens hold the identifier `name` (also with hygiene suffixes)
fn bind_names(binding: &Bind, name: &str) -> bool {
    fn tok(t: &TokenTree, name: &str) -> bool {
        match t {
            TokenTree::Group(g) => g.stream().into_iter().any(|t| tok(&t, name)),
            TokenTree::Ident(i) => {
                let w = i.to_string();
                let mut b = w.as_str();
                while let Some(x) = b.strip_suffix("__mh") {
                    b = x;
                }
                b == name
            }
            _ => false,
        }
    }
    match binding {
        Bind::One(tokens, ..) => tokens.iter().any(|t| tok(t, name)),
        Bind::Many(inner) => inner.iter().any(|b| bind_names(b, name)),
    }
}

fn binding_hygiene_depth(binding: &Bind, names: &[String]) -> usize {
    match binding {
        Bind::One(tokens, ..) => tokens.iter().map(|t| captured_hygiene_depth(t, names)).max().unwrap_or(0),
        Bind::Many(inner) => inner.iter().map(|b| binding_hygiene_depth(b, names)).max().unwrap_or(0),
    }
}

impl LocalNames {
    fn active(&self, binds: &Binds<'_>) -> std::borrow::Cow<'_, [String]> {
        let mut active = std::borrow::Cow::Borrowed(self.lets.as_slice());
        for name in self.arms.iter().filter(|name| binds.mentions(name)) {
            active.to_mut().push(name.clone());
        }
        active
    }
}

#[derive(Clone, Copy)]
struct Hygiene<'a> {
    locals: &'a [String],
    items: &'a [String],
    suffix: &'a str,
    keep: &'a [usize],
    functions: &'a HashMap<usize, LocalNames>,
    /// Whether a name is a `macro_rules!` macro's (its calls take opaque fragments: OPAQUE_FRAGMENT)
    rules_macro: &'a dyn Fn(&str) -> bool,
    /// Whether the tokens being transcribed are the arguments of a call of a `macro_rules!` macro
    in_rules_call: bool,
    in_stringify: bool,
}

fn transcribe_h(rule: &Rule, binds: &HashMap<String, Bind>, out: &mut String, editions: Option<&mut DefinitionEditions<'_>>, input_has_hygiene: bool, rules_macro: &dyn Fn(&str) -> bool) -> Result<(), String> {
    let template = rule.lets.get_or_init(|| {
        let mut template = TemplateLocals::default();
        let LocalNames { lets, arms, kept, inits } = &mut template.root;
        body_lets(&rule.body, lets, arms, kept, inits, &mut template.functions, false);
        // (an outer local only where the let is the name's first appearance in the template: else a closure's
        // parameter, a pattern's binding or an earlier use of the name may be the template's own, renamed with the let)
        inits.retain(|name| first_is_let(&rule.body, name) == Some(true));
        // Recursive rules can grow a tuple pattern one binding at a
        // time. Keep new bindings distinct from the forwarded pattern,
        // including their occurrences in the other macro arguments.
        fn forwarded_tuple(body: &[Pt], pat: &[Pt], names: &mut Vec<String>, nested: bool) {
            for token in body {
                let Pt::Group(delimiter, inner, _) = token else { continue };
                if nested && *delimiter == Delimiter::Parenthesis
                    && inner.iter().any(|t| matches!(t, Pt::Var(n, ..) if matches!(fragment(pat, n), Some("pat" | "pat_param"))))
                {
                    for part in inner.split(|t| matches!(t, Pt::Tok(TokenTree::Punct(c)) if c.as_char() == ',')) {
                        if let [Pt::Tok(TokenTree::Ident(id))] = part && id != "_" {
                            names.push(id.to_string());
                        }
                    }
                }
                forwarded_tuple(inner, pat, names, true);
            }
        }
        if rule.pat.iter().any(|t| matches!(t, Pt::Var(_, kind, _) if matches!(kind.as_str(), "pat" | "pat_param"))) {
            forwarded_tuple(&rule.body, &rule.pat, &mut template.root.arms, false);
        }
        template.root.arms.retain(|name| !template.root.lets.contains(name));
        template
    });
    // (the calls that keep their names: found again at each expansion, by the tokens' addresses in this rule's body)
    let mut keep = vec![];
    if !template.root.kept.is_empty() || !template.root.inits.is_empty()
        || template.functions.values().any(|scope| !scope.kept.is_empty() || !scope.inits.is_empty())
    {
        kept_calls(&rule.body, template, &mut keep);
    }
    // (a match arm's binding is renamed only where an argument names it (`read!(buf)` with `Markup(buf) => $buf = buf`):
    // elsewhere renaming it changes nothing, and most macros' arms (`Ok(val) => val`) are expanded often)
    let bindings = Binds::Root(binds);
    let lets = template.root.active(&bindings);
    // Recursive macros can forward a local bound by an earlier expansion of the same rule.
    let captured = if input_has_hygiene {
        let depth = |names: &[String]| {
            if names.is_empty() { return 0; }
            binds.values().map(|b| binding_hygiene_depth(b, names)).max().unwrap_or(0)
        };
        template.functions.values().map(|scope| depth(&scope.lets).max(depth(&scope.arms)))
            .chain(std::iter::once(depth(&lets))).max().unwrap_or(0)
    } else {
        0
    };
    let longer;
    let suffix = if captured == 0 { "__mh" } else {
        longer = "__mh".repeat(captured + 1);
        &longer
    };
    let hygiene = Hygiene { locals: &lets, items: &[], suffix, keep: &keep, functions: &template.functions, rules_macro, in_rules_call: false, in_stringify: false };
    transcribe(&rule.body, &bindings, out, hygiene, editions, true, "crate")
}

/// Whether the group at body[k] is the arguments of a `macro_rules!` macro's call, `m!(..)` / `$crate::m!(..)`:
/// None when it is no call's. Not a builtin's (`stringify!`, `concat!`, ..), a call through `std` / `core` /
/// `alloc`, nor one through a `$m` (which may be a proc macro's): those read the tokens, not the fragments
fn rules_callee(body: &[Pt], k: usize, rules_macro: &dyn Fn(&str) -> bool) -> Option<bool> {
    let punct = |j: usize, c: char| matches!(body.get(j), Some(Pt::Tok(TokenTree::Punct(q))) if q.as_char() == c);
    if k < 2 || !punct(k - 1, '!') {
        return None;
    }
    let Pt::Tok(TokenTree::Ident(name)) = &body[k - 2] else {
        return Some(false);
    };
    let name = name.to_string();
    if name == "macro_rules" {
        return None;
    }
    let mut first = k - 2;
    while first >= 3 && punct(first - 1, ':') && punct(first - 2, ':') && matches!(&body[first - 3], Pt::Tok(TokenTree::Ident(_)) | Pt::Var(..)) {
        first -= 3;
    }
    if matches!(&body[first], Pt::Tok(TokenTree::Ident(seg)) if first < k - 2 && matches!(seg.to_string().as_str(), "std" | "core" | "alloc")) {
        return Some(false);
    }
    Some(is_rules_macro(&name, rules_macro))
}

fn is_rules_macro(name: &str, rules_macro: &dyn Fn(&str) -> bool) -> bool {
    const BUILTINS: &[&str] = &[
        "stringify", "concat", "concat_idents", "concat_bytes", "format_args", "format_args_nl", "const_format_args",
        "include", "include_str", "include_bytes", "env", "option_env", "cfg", "line", "column", "file", "module_path",
        "compile_error", "asm", "global_asm", "naked_asm", "trace_macros", "log_syntax", "offset_of",
    ];
    !BUILTINS.contains(&name) && rules_macro(name)
}

/// The bindings a transcription reads: the match's, and over them, for each repetition being transcribed, its
/// variables' bindings at that step (a layer of references: copying the whole map at each step was quadratic)
enum Binds<'a> {
    Root(&'a HashMap<String, Bind>),
    Layer(HashMap<&'a str, &'a Bind>, &'a Binds<'a>),
}

impl<'a> Binds<'a> {
    fn get(&self, name: &str) -> Option<&'a Bind> {
        match self {
            Binds::Root(m) => m.get(name),
            Binds::Layer(m, up) => m.get(name).copied().or_else(|| up.get(name)),
        }
    }

    fn mentions(&self, name: &str) -> bool {
        match self {
            Binds::Root(m) => m.values().any(|b| bind_names(b, name)),
            Binds::Layer(m, up) => m.values().any(|b| bind_names(b, name)) || up.mentions(name),
        }
    }
}

struct HygienicParams {
    name: usize,
    params: usize,
    body: usize,
    has_self: bool,
    names: Vec<String>,
}

/// The parameter list and body of a named item, including a metavariable name.
fn named_function_parts(body: &[Pt], keyword: usize) -> Option<(usize, usize)> {
    if !matches!(body.get(keyword + 1), Some(Pt::Tok(TokenTree::Ident(_)) | Pt::Var(..))) {
        return None;
    }
    let mut angles = 0usize;
    let mut params = None;
    for (slot, token) in body.iter().enumerate().skip(keyword + 2) {
        match token {
            Pt::Tok(TokenTree::Punct(p)) if p.as_char() == '<' => angles += 1,
            Pt::Tok(TokenTree::Punct(p)) if p.as_char() == '>' && angles > 0
                && !matches!(&body[slot - 1], Pt::Tok(TokenTree::Punct(q))
                    if q.as_char() == '-' && q.spacing() == Spacing::Joint) =>
            {
                angles -= 1;
            }
            Pt::Group(Delimiter::Parenthesis, _, _) if angles == 0 && params.is_none() => params = Some(slot),
            Pt::Group(Delimiter::Brace, _, _) if angles == 0 => return params.map(|params| (params, slot)),
            Pt::Tok(TokenTree::Punct(p)) if angles == 0 && p.as_char() == ';' => break,
            _ => {}
        }
    }
    None
}

/// Keep template parameters distinct from same-spelled locals supplied as macro arguments.
fn hygienic_fn_params(body: &[Pt], binds: &Binds<'_>) -> Vec<HygienicParams> {
    fn binds_name(body: &[Pt], binds: &Binds<'_>, name: &Ident) -> bool {
        body.iter().enumerate().any(|(i, token)| match token {
            Pt::Tok(TokenTree::Ident(word)) if word == "let" => {
                let next = i + 1;
                let binding = if matches!(body.get(next), Some(Pt::Tok(TokenTree::Ident(word))) if word == "mut") {
                    body.get(next + 1)
                } else {
                    body.get(next)
                };
                let Some(Pt::Var(variable, _, _)) = binding else { return false };
                matches!(binds.get(variable), Some(Bind::One(tokens, ..))
                    if matches!(tokens.as_slice(), [TokenTree::Ident(bound)] if bound == name))
            }
            Pt::Group(_, inner, _) | Pt::Rep(inner, ..) => binds_name(inner, binds, name),
            _ => false,
        })
    }

    let mut result = Vec::new();
    for (index, token) in body.iter().enumerate() {
        if !matches!(token, Pt::Tok(TokenTree::Ident(word)) if word == "fn") {
            continue;
        }
        let Some((params, slot)) = named_function_parts(body, index) else { continue };
        let (Pt::Group(Delimiter::Parenthesis, tokens, _), Pt::Group(Delimiter::Brace, block, _)) =
            (&body[params], &body[slot]) else { continue };
        let has_self = tokens.iter().find(|token| {
            !matches!(token, Pt::Tok(TokenTree::Punct(p)) if p.as_char() == '&')
                && !matches!(token, Pt::Tok(TokenTree::Ident(word)) if word == "mut")
        }).is_some_and(|token| matches!(token, Pt::Tok(TokenTree::Ident(word)) if word == "self"));
        let names = tokens.split(|token| matches!(token, Pt::Tok(TokenTree::Punct(p)) if p.as_char() == ','))
            .filter_map(|param| {
                let param = match param {
                    [Pt::Tok(TokenTree::Ident(word)), rest @ ..] if word == "mut" => rest,
                    _ => param,
                };
                match param {
                    [Pt::Tok(TokenTree::Ident(name)), Pt::Tok(TokenTree::Punct(colon)), ty @ ..]
                        if colon.as_char() == ':'
                            && !(colon.spacing() == Spacing::Joint
                                && matches!(ty.first(), Some(Pt::Tok(TokenTree::Punct(p))) if p.as_char() == ':'))
                            && binds_name(block, binds, name) =>
                    {
                        Some(name.to_string())
                    }
                    _ => None,
                }
            }).collect();
        result.push(HygienicParams { name: index + 1, params, body: slot, has_self, names });
    }
    result
}

fn transcribe(body: &[Pt], binds: &Binds, out: &mut String, hygiene: Hygiene<'_>, mut editions: Option<&mut DefinitionEditions<'_>>, mark_metavariable: bool, crate_token: &'static str) -> Result<(), String> {
    let Hygiene { locals, suffix, keep, .. } = hygiene;
    let functions = hygienic_fn_params(body, binds);
    // Free items can be used inside another item's body. Locals and labels
    // cannot cross that boundary. An unrenamed item shadows an outer renamed one.
    let mut items = std::borrow::Cow::Borrowed(hygiene.items);
    if !locals.is_empty() || !items.is_empty() {
        for function in &functions {
            if function.has_self { continue; }
            let Pt::Tok(TokenTree::Ident(ident)) = &body[function.name] else { continue };
            let renamed = locals.iter().any(|name| *ident == name.as_str());
            match (items.iter().position(|name| *ident == name.as_str()), renamed) {
                (None, true) => items.to_mut().push(ident.to_string()),
                (Some(index), false) => { items.to_mut().remove(index); }
                _ => {}
            }
        }
    }
    let hygiene = Hygiene { items: &items, ..hygiene };
    let combined;
    let lets: &[String] = if items.is_empty() {
        locals
    } else if locals.is_empty() {
        &items
    } else {
        combined = locals.iter().chain(items.iter()).cloned().collect::<Vec<_>>();
        &combined
    };
    let punct = |k: usize, c: char| matches!(body.get(k), Some(Pt::Tok(TokenTree::Punct(q))) if q.as_char() == c);
    for (k, p) in body.iter().enumerate() {
        if let Some(editions) = editions.as_deref_mut() {
            editions.template_token(out.len(), || match p {
                Pt::Tok(t) => span_start(t.span()),
                Pt::Group(d, _, span) if *d != Delimiter::None => span_start(*span),
                _ => None,
            });
        }
        match p {
            // (a field or method of a let's name is not renamed: `r.core`, `x.seed()` (not the range `..core`). Field names
            //  in struct literals, patterns and definitions drop the hygiene suffix where they are parsed)
            Pt::Tok(TokenTree::Ident(i)) if lets.iter().any(|l| *i == l.as_str()) && k > 0 && punct(k - 1, '.') && !(k > 1 && punct(k - 2, '.')) => {
                tt_text(&TokenTree::Ident(i.clone()), out);
            }
            // (a label of the body's own: `'x` -> `'x__mh`)
            Pt::Tok(TokenTree::Ident(i))
                if k > 0
                    && matches!(&body[k - 1], Pt::Tok(TokenTree::Punct(q)) if q.as_char() == '\'')
                    && lets.iter().any(|l| l.strip_prefix('\'') == Some(i.to_string().as_str())) =>
            {
                out.push_str(&i.to_string());
                out.push_str(suffix);
                out.push(' ');
            }
            // (not a tt-muncher's marker, `closures!(@closure ..)` in a body with `let closure`: the marker is matched
            // against a rule's `@closure`, as rustc matches it by name. A binding's `@`, `whole @ x`, has a name
            // before it: its `x` is the body's own)
            // (nor a field or method of the name, `vector.len()` / `js.len` beside `let len`. A field's name in a struct
            // literal, `WasmSlice { len: n }`, is renamed as well: the parser drops the suffix of field names)
            Pt::Tok(TokenTree::Ident(i))
                if lets.iter().any(|l| *i == l.as_str())
                    // Lifetimes and labels use different bindings from local values of the same name.
                    && !(k > 0 && punct(k - 1, '\''))
                    // (nor a call an initializer makes of its let's name, nor a value it reads of it: kept_calls)
                    && !keep.contains(&(p as *const Pt as usize))
                    && !(k > 0
                        && matches!(&body[k - 1], Pt::Tok(TokenTree::Punct(q)) if q.as_char() == '@')
                        && !(k > 1 && matches!(&body[k - 2], Pt::Tok(TokenTree::Ident(_)) | Pt::Var(..))))
                    && !(k > 0
                        && matches!(&body[k - 1], Pt::Tok(TokenTree::Punct(q)) if q.as_char() == '.')
                        && !(k > 1 && matches!(&body[k - 2], Pt::Tok(TokenTree::Punct(q)) if q.as_char() == '.')))
                    // (nor a macro's name, `vec![..]` beside `let mut vec` (smallvec's `smallvec!`): `!` and a group
                    // after it, which `vec != x` has not)
                    && !(matches!(body.get(k + 1), Some(Pt::Tok(TokenTree::Punct(q))) if q.as_char() == '!' && q.spacing() == Spacing::Alone)
                        && matches!(body.get(k + 2), Some(Pt::Group(..))))
                    // (nor a path's segment, `ptr::read(ptr)` beside `let ptr` (yoke): a module's or a type's name)
                    && !(matches!(body.get(k + 1), Some(Pt::Tok(TokenTree::Punct(q))) if q.as_char() == ':' && q.spacing() == Spacing::Joint)
                        && punct(k + 2, ':'))
                    // A qualified value such as `log::logger()` also keeps its last segment.
                    && !(k >= 2 && punct(k - 1, ':')
                        && matches!(&body[k - 2], Pt::Tok(TokenTree::Punct(q)) if q.as_char() == ':' && q.spacing() == Spacing::Joint))
                    // (nor a method's name, `fn hash(&self)` of an impl beside `let mut hash` (simd-adler32): a method is
                    // no hygienic name, and its calls, `.hash()`, keep the name too. A free fn's name and its calls are
                    // renamed alike)
                    && !(k > 0
                        && matches!(&body[k - 1], Pt::Tok(TokenTree::Ident(kw)) if kw.to_string() == "fn")
                        && matches!(body.get(k + 1), Some(Pt::Group(Delimiter::Parenthesis, ps, _)) if {
                            let first = ps.iter().find(|p| !matches!(p, Pt::Tok(TokenTree::Punct(q)) if q.as_char() == '&') && !matches!(p, Pt::Tok(TokenTree::Ident(m)) if m.to_string() == "mut"));
                            matches!(first, Some(Pt::Tok(TokenTree::Ident(s))) if s.to_string() == "self")
                        })) =>
            {
                out.push_str(&i.to_string());
                out.push_str(suffix);
                out.push(' ');
            }
            Pt::Tok(t) => {
                if let Some(editions) = editions.as_deref_mut() && matches!(t, TokenTree::Ident(i) if i == "macro_rules") {
                    editions.marks.push((out.len(), OriginMark::Definition(editions.template)));
                }
                tt_text(t, out);
                // stringify! prints the separate tokens of a template.
                // Joint punctuation in proc_macro2 can cross the boundary
                // between a path separator and a generic argument list.
                if hygiene.in_stringify && !out.ends_with(' ')
                    && (punct(k, '>') && punct(k + 1, ':') && punct(k + 2, ':')
                        || k > 0 && punct(k - 1, ':') && punct(k, ':') && punct(k + 1, '<'))
                {
                    out.push(' ');
                }
            }
            Pt::Group(d, inner, _) => {
                // A generated macro resolves `$crate` when its own rules are expanded.
                let crate_token = if k >= 3 && punct(k - 2, '!')
                    && matches!(&body[k - 3], Pt::Tok(TokenTree::Ident(kw)) if kw == "macro_rules")
                {
                    "$crate"
                } else if k >= 2 && punct(k - 1, '!') && matches!(&body[k - 2], Pt::Var(..))
                    && crate_token == "crate" && !opaque_off()
                {
                    CALLBACK_CRATE
                } else {
                    crate_token
                };
                let (o, c) = match d {
                    Delimiter::Parenthesis => ("(", ")"),
                    Delimiter::Brace => ("{", "}"),
                    Delimiter::Bracket => ("[", "]"),
                    Delimiter::None => ("", ""),
                };
                out.push_str(o);
                // (a module's body in the expansion is no block: its names are items, not the body's `let`s)
                let function_locals;
                let inner = inner.as_slice();
                let scope = if is_mod_body(body, k) {
                    Hygiene { locals: &[], items: &[], ..hygiene }
                } else if let Some(function) = functions.iter().find(|f| f.params == k || f.body == k) {
                    let local = match &body[function.body] {
                        Pt::Group(_, _, span) => span_start(*span).and_then(|at| hygiene.functions.get(&at)),
                        _ => None,
                    };
                    let mut local = local.map_or(std::borrow::Cow::Borrowed(&[][..]), |locals| locals.active(binds));
                    if !function.names.is_empty() {
                        local.to_mut().extend(function.names.iter().cloned());
                    }
                    function_locals = local;
                    Hygiene { locals: &function_locals, ..hygiene }
                } else {
                    hygiene
                };
                let scope = match rules_callee(body, k, hygiene.rules_macro) {
                    Some(in_rules_call) => Hygiene {
                        in_rules_call,
                        in_stringify: matches!(&body[k - 2], Pt::Tok(TokenTree::Ident(name)) if name == "stringify"),
                        ..scope
                    },
                    None => scope,
                };
                let scoped_names;
                let inner_lets = if scope.locals.is_empty() {
                    scope.items
                } else if scope.items.is_empty() {
                    scope.locals
                } else {
                    scoped_names = scope.locals.iter().chain(scope.items).cloned().collect::<Vec<_>>();
                    &scoped_names
                };
                // (a format string's captures of the body's own names, `n => return write!(f, "{n}")`: renamed as the
                // names are)
                let captured = match (k.checked_sub(2).map(|m| &body[m]), inner_lets.is_empty()) {
                    (Some(Pt::Tok(TokenTree::Ident(m))), false) if punct(k - 1, '!') => fmt_captures(&m.to_string(), inner, inner_lets, suffix),
                    _ => None,
                };
                let inner: &[Pt] = captured.as_deref().unwrap_or(inner);
                // (a struct literal's braces, `S { $x }`: a type's name before them, not an item's)
                let outer_fields = editions.as_deref_mut().filter(|editions| editions.locations.is_some()).map(|editions| {
                    let fields = *d == Delimiter::Brace
                        && k > 0
                        && matches!(&body[k - 1], Pt::Tok(TokenTree::Ident(n)) if n.to_string().starts_with(|c: char| c.is_ascii_uppercase()))
                        && !(k > 1 && matches!(&body[k - 2], Pt::Tok(TokenTree::Ident(kw)) if matches!(kw.to_string().as_str(), "enum" | "struct" | "union" | "trait" | "impl" | "mod")));
                    std::mem::replace(&mut editions.struct_fields, fields)
                });
                // (a struct literal's shorthand fields of the body's own names, `MutSlice { contents, js }`: the field
                // keeps its name, the value is the renamed local, `contents: contents__mh`. A type's name before the
                // braces, and a `,` among them: a block does not have that shape. Nor an item's body, `enum E { value,
                // other }`: its names are variants)
                let shorthand = *d == Delimiter::Brace
                    && k > 0
                    && matches!(&body[k - 1], Pt::Tok(TokenTree::Ident(n)) if n.to_string().starts_with(|c: char| c.is_ascii_uppercase()))
                    && !(k > 1 && matches!(&body[k - 2], Pt::Tok(TokenTree::Ident(kw)) if matches!(kw.to_string().as_str(), "enum" | "struct" | "union" | "trait" | "impl" | "mod")))
                    && inner.iter().any(|p| matches!(p, Pt::Tok(TokenTree::Punct(q)) if q.as_char() == ','));
                if shorthand && !inner_lets.is_empty() {
                    let mut fixed: Vec<Pt> = Vec::with_capacity(inner.len());
                    let sep = |p: Option<&Pt>| p.is_none_or(|p| matches!(p, Pt::Tok(TokenTree::Punct(q)) if q.as_char() == ','));
                    let mut parts: Vec<(usize, String)> = vec![];
                    for (j, p) in inner.iter().enumerate() {
                        if let Pt::Tok(TokenTree::Ident(n)) = p {
                            let n = n.to_string();
                            if inner_lets.iter().any(|l| *l == n) && (j == 0 || sep(inner.get(j - 1))) && sep(inner.get(j + 1)) {
                                parts.push((j, n));
                            }
                        }
                    }
                    if parts.is_empty() {
                        transcribe(inner, binds, out, scope, editions.as_deref_mut(), true, crate_token)?;
                    } else {
                        let mut last = 0;
                        for (j, n) in &parts {
                            fixed.clear();
                            fixed.extend_from_slice(&inner[last..*j]);
                            transcribe(&fixed, binds, out, scope, editions.as_deref_mut(), true, crate_token)?;
                            out.push_str(&format!("{n}: {n}{suffix} "));
                            last = j + 1;
                        }
                        fixed.clear();
                        fixed.extend_from_slice(&inner[last..]);
                        transcribe(&fixed, binds, out, scope, editions.as_deref_mut(), true, crate_token)?;
                    }
                } else {
                    transcribe(inner, binds, out, scope, editions.as_deref_mut(), true, crate_token)?;
                }
                if let Some(editions) = editions.as_deref_mut() {
                    editions.struct_fields = outer_fields.unwrap_or(false);
                    editions.template_token(out.len(), || match p {
                        Pt::Group(d, _, span) if *d != Delimiter::None => {
                            let range = span.byte_range();
                            (!range.is_empty()).then(|| range.end - 1)
                        }
                        _ => None,
                    });
                }
                out.push_str(c);
                out.push(' ');
            }
            Pt::Var(name, _, var_span) => match binds.get(name) {
                Some(Bind::One(ts, wrap, ty, origin)) => {
                    // proc_macro2 marks the comma in `,$x` as joint with `$`. After substitution it separates
                    // the tokens, which is visible when the expansion passes them to stringify!.
                    if !ts.is_empty() && out.ends_with(',') {
                        out.push(' ');
                    }
                    // (a type, a path of several tokens, or a fragment another macro passed on, in the arguments of a
                    // `macro_rules!` call: one token tree there, as rustc passes it (OPAQUE_FRAGMENT). Also a type of one
                    // token, which an `$i:ident` there does not take: `u8`)
                    let opaque = hygiene.in_rules_call
                        && (*ty && !ts.is_empty() || ts.len() > 1 && matches!(origin, FragmentOrigin::PathOrIdent | FragmentOrigin::Item) || matches!(ts.as_slice(), [t] if is_opaque(t)));
                    // (a type's marker twice (is_opaque_ty): one `$x:ty` took, or one `$x:tt` passes on)
                    let opaque_ty = opaque && (*ty || matches!(ts.as_slice(), [t] if is_opaque_ty(t)));
                    // (`stringify!($e)`: the text of the expression, without the parentheses that keep its precedence)
                    // (a type before `<` in parentheses, also one another macro passed on (`1 as $t << 1`, is_opaque_ty);
                    // not where it is marked: the call's rules see the type alone, as rustc's (opaque_ty_text))
                    let wrap = &(!opaque && (*wrap || ((*ty || matches!(ts.as_slice(), [t] if is_opaque_ty(t))) && punct(k + 1, '<'))) && !{
                        let mut start = out.len().saturating_sub(40);
                        while !out.is_char_boundary(start) {
                            start -= 1;
                        }
                        let tail: String = out[start..].chars().filter(|c| !c.is_whitespace()).collect();
                        // Parentheses added for precedence must not turn a
                        // block-like statement or match arm into the lhs of
                        // a binary operator. The following bar may start a
                        // closure or the next pattern.
                        let boundary = *wrap && punct(k + 1, '|')
                            && (k == 0 || tail.ends_with('{') || tail.ends_with(';') || tail.ends_with("=>"))
                            && matches!(ts.last(), Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Brace)
                            && {
                                use crate::parse::Expr;
                                let expr = ts.iter().cloned().collect::<TokenStream>().to_string();
                                matches!(crate::parse::parse_expr(&expr), Ok(Expr::Block(..) | Expr::If(..) | Expr::Match(..)
                                    | Expr::Loop(..) | Expr::While(..) | Expr::For(..) | Expr::Const(..)))
                            };
                        boundary || tail.ends_with("stringify!(")
                    });
                    // (rustc reports a span that begins at the fragment's first token at the `$x` here: an ident's or a
                    // path's (its token's span is the `$x`), or one of an expression the body goes on with, `$x.len()`,
                    // `$x as T`, as joining a span with the body's tokens puts it at the `$x`. Not a `$($t)*` of
                    // `tt`s, whose spans rustc does not record)
                    // (zustc places a reference, `&$e` / `&mut $e`, at its operand: rustc at the `&`)
                    // (an ident's own place where it names no value: a field's or a method's name, `.$id` / `::$id`,
                    // and a struct literal's shorthand field, `S { $id }`. A type's own place, as zustc reports a
                    // type's errors where rustc does not join its span)
                    if let Some(editions) = editions.as_deref_mut() && editions.locations.is_some() {
                        let field = editions.struct_fields && (k == 0 || punct(k - 1, ',')) && (k + 1 == body.len() || punct(k + 1, ','));
                        let name = field || k > 0 && punct(k - 1, '.') || k > 1 && punct(k - 1, ':') && punct(k - 2, ':');
                        let joined = !name
                            && (*origin == FragmentOrigin::PathOrIdent
                                || (*origin != FragmentOrigin::Raw || mark_metavariable) && !*ty && continues_expression(body.get(k + 1), body.get(k + 2)));
                        let reference = match (k.checked_sub(2).map(|j| &body[j]), k.checked_sub(1).map(|j| &body[j])) {
                            _ if *ty => None,
                            (_, Some(Pt::Tok(amp @ TokenTree::Punct(p)))) if p.as_char() == '&' => Some(amp),
                            (Some(Pt::Tok(amp @ TokenTree::Punct(p))), Some(Pt::Tok(TokenTree::Ident(m)))) if p.as_char() == '&' && m == "mut" => Some(amp),
                            _ => None,
                        };
                        let mut site = span_start(*var_span);
                        if *origin == FragmentOrigin::Parsed && !*ty
                            && let (Some(at), Some(first)) = (site, ts.first())
                            && let Some(key) = span_start(first.span())
                        {
                            if joined {
                                site = editions.fragment_starts.get(&key).copied().or(site);
                            } else {
                                editions.fragment_starts.entry(key).or_insert(at);
                            }
                        }
                        editions.occurrence_at(match reference {
                            Some(amp) => span_start(amp.span()),
                            None if joined => site,
                            None => None,
                        });
                        // (the parentheses that keep its precedence stand for the fragment)
                        if *wrap && let Some(first) = ts.first() {
                            editions.located(out.len(), first.span().byte_range());
                            if let Some((line, col)) = editions.occurrence {
                                editions.marks.push((out.len(), OriginMark::Occurrence(line, col)));
                            }
                        }
                    }
                    if *wrap {
                        out.push('(');
                    }
                    if opaque {
                        for _ in 0..1 + opaque_ty as usize {
                            out.push_str("( ");
                            out.push_str(OPAQUE_FRAGMENT);
                            out.push(' ');
                        }
                        OPAQUE_WRITTEN.with(|c| c.set(true));
                    }
                    let preserve_spacing = hygiene.in_stringify && (*ty || matches!(*origin, FragmentOrigin::PathOrIdent | FragmentOrigin::Parsed));
                    let path = !opaque && !preserve_spacing && *origin == FragmentOrigin::PathOrIdent;
                    let inner;
                    let ts = if path && let [t @ TokenTree::Group(g)] = ts.as_slice() && is_opaque(t) && !is_opaque_ty(t) {
                        inner = g.stream().into_iter().collect::<Vec<_>>();
                        &inner
                    } else { ts };
                    let mut previous_end = None;
                    let mut after_args = 0;
                    for (i, t) in ts.iter().enumerate() {
                        // A path accepts type syntax. Qualify its generic
                        // arguments before an associated item or a call.
                        // A trailing bound like T: $p stays in type syntax.
                        if path && i >= after_args && punct_at(ts, i, '<')
                            && let Some(end) = angle_end(ts, i)
                        {
                            after_args = end;
                            if i > 0 && matches!(ts[i - 1], TokenTree::Ident(_))
                                && (pair_at(ts, end, ':', ':')
                                    || end == ts.len() && matches!(body.get(k + 1), Some(Pt::Group(Delimiter::Parenthesis, ..))))
                            {
                                out.push_str("::");
                            }
                        }
                        if preserve_spacing {
                            preserve_fragment_spacing(out, &mut previous_end, t);
                        }
                        let boundary = i == 0 || i + 1 == ts.len();
                        let metavariable = (boundary && (*origin != FragmentOrigin::Raw || mark_metavariable)).then_some(*origin);
                        let paren = !opaque && opaque_ty_before_lt(t, ts.get(i + 1));
                        if paren {
                            out.push('(');
                        }
                        let nested = if i >= 2 && matches!(&ts[i - 1], TokenTree::Punct(p) if p.as_char() == '!')
                            && let TokenTree::Ident(id) = &ts[i - 2]
                        {
                            is_rules_macro(&id.to_string(), hygiene.rules_macro)
                        } else {
                            false
                        };
                        let macros = opaque_read().then_some(hygiene.rules_macro);
                        tt_text_with_editions(t, out, editions.as_deref_mut(), metavariable, macros, nested, preserve_spacing);
                        if paren {
                            out.push_str(") ");
                        }
                    }
                    if let Some(editions) = editions.as_deref_mut() {
                        editions.occurrence = None;
                    }
                    if *wrap {
                        if let Some(editions) = editions.as_deref_mut() {
                            editions.template_token(out.len(), || None);
                        }
                        out.push(')');
                    }
                    if opaque {
                        out.push_str(if opaque_ty { ") ) " } else { ") " });
                    }
                    // A captured let statement excludes its terminator.
                    // Restore it when emitting the final statement in a
                    // block, keeping forwarding to another matcher intact.
                    if *origin == FragmentOrigin::LetStatement && k + 1 == body.len() && !hygiene.in_rules_call {
                        out.push(';');
                    }
                    // (`$t:tt` の `-` の後に `>` が続く (`->`): Joint の記号の後には空白を入れない)
                    let joint = !*wrap && !opaque && matches!(ts.last(), Some(TokenTree::Punct(p)) if p.spacing() == Spacing::Joint);
                    if !joint {
                        out.push(' ');
                    }
                }
                Some(Bind::Many(_)) => return Err(format!("macro variable `${name}` is still repeating here")),
                // (`$crate` など、束縛されていない `$x` はそのまま)
                // (`$crate::m::f` は `crate::m::f`: モジュールは平らにして最後のセグメントで引く)
                None => {
                    if name == "crate" {
                        out.push_str(crate_token);
                    } else {
                        if let Some(e) = editions.as_deref_mut() {
                            e.template_token(out.len(), || span_start(*var_span));
                        }
                        unbound(name, false);
                        out.push('$');
                        out.push_str(name);
                    }
                    out.push(' ');
                }
            },
            Pt::Rep(inner, sep, op, dollar) => {
                let mut names = vec![];
                collect_vars(inner, &mut names);
                // (no variable of it bound here: a repetition of an inner `macro_rules!` that this body holds (a module
                // file put in a macro's body, serde_core's `crate_root!`): kept as written, for that macro)
                if names.iter().all(|v| binds.get(v).is_none()) {
                    if let Some(n) = names.first() {
                        unbound(n, true);
                    }
                    out.push_str("$(");
                    transcribe(inner, binds, out, hygiene, editions.as_deref_mut(), true, crate_token)?;
                    out.push_str(") ");
                    if let Some(s) = sep {
                        sep_text(s, out);
                    }
                    out.push(*op);
                    out.push(' ');
                    continue;
                }
                let mut counts = names.iter().filter_map(|v| match binds.get(v) {
                    Some(Bind::Many(xs)) => Some((v, xs.len())),
                    _ => None,
                });
                let n = if let Some((first, count)) = counts.next() {
                    if let Some((other, different)) = counts.find(|&(_, n)| n != count) {
                        let location = editions.as_deref().and_then(|e| e.locations.as_ref())
                            .and_then(|loc| (loc.template)(span_start(*dollar)?));
                        let (line, col) = location.unwrap_or((1, 0));
                        return Err(format!("{line}:{}: meta-variable `{first}` repeats {count} times, but `{other}` repeats {different} times", col + 1));
                    }
                    count
                } else { 0 };
                let mark_metavariable = sep.is_some() || *op == '?' || !matches!(inner.as_slice(), [Pt::Var(..)]);
                for k in 0..n {
                    if k > 0 {
                        if let Some(s) = sep {
                            sep_text(s, out);
                        }
                    }
                    let mut layer: HashMap<&str, &Bind> = HashMap::default();
                    for v in &names {
                        if let Some(Bind::Many(xs)) = binds.get(v) {
                            if let Some(x) = xs.get(k) {
                                layer.insert(v.as_str(), x);
                            }
                        }
                    }
                    transcribe(inner, &Binds::Layer(layer, binds), out, hygiene, editions.as_deref_mut(), mark_metavariable, crate_token)?;
                }
            }
        }
    }
    Ok(())
}

#[cold]
fn bad_follow(e: (String, String, String)) {
    BAD_FOLLOW.with(|c| {
        if c.borrow().is_none() {
            *c.borrow_mut() = Some(e);
        }
    });
}

/// A token that can come first in a part of a matcher, as rustc's FIRST sets have it: a token's text (`=>` as one), a
/// fragment (its name and kind), or the end of a delimited group
#[derive(Clone)]
enum Ft {
    Tok(String),
    Frag(String, String),
    Close,
}

/// The tokens one of rustc's (`=>`, `>>`, `::`) is made of, written together
const GLUED: &[&str] = &["..=", "...", "<<=", ">>=", "=>", ">>", "<<", "::", "->", "<-", "==", "!=", "<=", ">=", "&&", "||", "..", "+=", "-=", "*=", "/=", "%=", "^=", "&=", "|="];

/// The first token of seq[i..] when seq[i] is no repetition
fn first_tok(seq: &[Pt], i: usize) -> Ft {
    match &seq[i] {
        Pt::Tok(TokenTree::Punct(p)) => {
            let mut s = p.as_char().to_string();
            let (mut k, mut sp) = (i, p.spacing());
            while sp == Spacing::Joint && s.len() < 3 {
                let Some(Pt::Tok(TokenTree::Punct(q))) = seq.get(k + 1) else { break };
                s.push(q.as_char());
                k += 1;
                sp = q.spacing();
            }
            while s.len() > 1 && !GLUED.contains(&s.as_str()) {
                s.pop();
            }
            Ft::Tok(s)
        }
        Pt::Tok(t) => Ft::Tok(t.to_string()),
        Pt::Group(d, _, _) => Ft::Tok(match d {
            Delimiter::Parenthesis => "(",
            Delimiter::Bracket => "[",
            Delimiter::Brace => "{",
            Delimiter::None => "",
        }.to_string()),
        Pt::Var(n, k, _) => Ft::Frag(n.clone(), k.clone()),
        Pt::Rep(..) => Ft::Close,
    }
}

/// FIRST of a matcher's sequence: its tokens, and whether it can match nothing (rustc's FirstSets)
fn first_of(seq: &[Pt]) -> (Vec<Ft>, bool) {
    let mut out = vec![];
    for i in 0..seq.len() {
        let Pt::Rep(inner, sep, op, _) = &seq[i] else {
            out.push(first_tok(seq, i));
            return (out, false);
        };
        let (f, empty) = first_of(inner);
        out.extend(f);
        if empty {
            if let Some(s) = sep {
                out.push(Ft::Tok(s.to_string()));
            }
        }
        if *op == '+' && !empty {
            return (out, false);
        }
    }
    (out, true)
}

/// Whether a fragment of kind k may be followed by t (rustc 1.100's is_in_follow; `vis` taken as followed by anything)
fn in_follow(t: &Ft, k: &str, pat_with_or: bool) -> bool {
    let tok = |s: &str| matches!(t, Ft::Tok(x) if x == s);
    match t {
        Ft::Close => return true,
        Ft::Frag(_, fk) if fk.is_empty() => return true,
        _ => {}
    }
    match k {
        "expr" | "expr_2021" | "stmt" => tok("=>") || tok(",") || tok(";"),
        "pat" | "pat_param" => tok("=>") || tok(",") || tok("=") || tok("if") || tok("in") || (tok("|") && !(k == "pat" && pat_with_or)),
        "path" | "ty" => ["=>", ",", "=", "|", ";", ":", ">", ">>", "[", "{", "as", "where"].iter().any(|s| tok(s)) || matches!(t, Ft::Frag(_, fk) if fk == "block"),
        _ => true,
    }
}

/// rustc's check_matcher: each fragment of seq against what can follow it (follow: what follows seq). Ok(the
/// fragments that can end seq, whether seq can match nothing), or Err((the fragment, rustc's message))
fn check_follow<'a>(seq: &'a [Pt], follow: &[Ft], pat_with_or: bool) -> Result<(Vec<(&'a str, &'a str)>, bool), (String, String, String)> {
    let mut last: Vec<(&str, &str)> = vec![];
    let mut empty = true;
    for i in 0..seq.len() {
        let (mut next, rest_empty) = first_of(&seq[i + 1..]);
        if rest_empty {
            next.extend(follow.iter().cloned());
        }
        match &seq[i] {
            Pt::Var(n, k, _) => {
                last = vec![(n.as_str(), k.as_str())];
                empty = false;
            }
            Pt::Tok(_) => {
                last.clear();
                empty = false;
            }
            Pt::Group(_, inner, _) => {
                check_follow(inner, &[Ft::Close], pat_with_or)?;
                last.clear();
                empty = false;
            }
            Pt::Rep(inner, sep, _, _) => {
                let mut mine = next.clone();
                if let Some(s) = sep {
                    mine.push(Ft::Tok(s.to_string()));
                }
                let (l, e) = check_follow(inner, &mine, pat_with_or)?;
                if e {
                    last.extend(l);
                } else {
                    last = l;
                    empty = false;
                }
            }
        }
        for &(n, k) in &last {
            if let Some(t) = next.iter().find(|t| !in_follow(t, k, pat_with_or)) {
                let shown = match t {
                    Ft::Tok(x) => x.clone(),
                    Ft::Frag(m, mk) => format!("${m}:{mk}"),
                    Ft::Close => String::new(),
                };
                return Err((format!("${n}:{k}"), format!("`${n}:{k}` is followed by `{shown}`, which is not allowed for `{k}` fragments"), shown));
            }
        }
    }
    Ok((last, empty))
}

/// Locate the illegal follower in the matcher, including the first token
/// inside a repetition and a separator following a repeated fragment.
#[cold]
pub fn follow_err(src: &str, frag: &str, msg: &str, shown: &str) -> Option<String> {
    let (n, k) = frag.strip_prefix('$')?.split_once(':')?;
    let b = src.as_bytes();
    let toks = crate::lexer::tokenize(b);
    let tx = |q: usize| &b[toks[q].1..toks[q].2];
    let q = (0..toks.len().saturating_sub(3)).find(|&q| tx(q) == b"$" && tx(q + 1) == n.as_bytes() && tx(q + 2) == b":" && tx(q + 3) == k.as_bytes())?;
    let follower = crate::lexer::tokenize(shown.as_bytes());
    let mut j = q + 4;
    while j < toks.len() {
        if !follower.is_empty() && j + follower.len() <= toks.len()
            && follower.iter().enumerate().all(|(i, &(_, a, e))| tx(j + i) == &shown.as_bytes()[a..e])
        {
            break;
        }
        if !matches!(tx(j), b"$" | b"(" | b")" | b"*" | b"+" | b"?") { j = q; break; }
        j += 1;
    }
    let off = toks.get(j).unwrap_or(&toks[q]).1;
    let line = 1 + b[..off].iter().filter(|&&c| c == b'\n').count();
    let col = src[..off].chars().rev().take_while(|&c| c != '\n').count() + 1;
    Some(format!("{line}:{col}: {msg}"))
}

/// Whether a matcher is one rustc rejects as it reads it: a name bound twice (seen: the names bound before), a
/// `$name` with no fragment specifier, a repetition with no separator that can match nothing (`$()*`, `$($v:vis)*`)
fn bad_matcher<'a>(pat: &'a [Pt], seen: &mut Vec<&'a str>) -> bool {
    pat.iter().any(|p| match p {
        Pt::Var(n, k, _) if k.is_empty() => n != "crate",
        Pt::Var(n, _, _) => seen.contains(&n.as_str()) || {
            seen.push(n);
            false
        },
        Pt::Rep(inner, None, _, _) if inner.iter().all(|p| matches!(p, Pt::Var(_, k, _) if k == "vis") || matches!(p, Pt::Rep(_, _, '*' | '?', _))) => true,
        Pt::Group(_, inner, _) | Pt::Rep(inner, ..) => bad_matcher(inner, seen),
        _ => false,
    })
}

/// 規則の並び `(matcher) => {transcriber}; ..` (macro_rules! の `{ .. }` の中身のテキスト)
fn parse_rules(inner: &str, edition: u16, external: bool, mut lint_sites: Option<&mut Vec<Option<usize>>>) -> Result<Vec<Rule>, String> {
    let ts = TokenStream::from_str(inner).map_err(|e| format!("1:1: {e}"))?;
    let ts = edition_tokens(ts, inner, edition);
    // parse_pt reports misplaced dollar groups and gated transcriber
    // expressions even in unused arms. Defer only when every dollar
    // starts an ordinary variable or repetition. Let the token parser
    // distinguish comments, strings, and actual diagnostics otherwise.
    let eager = memchr::memchr_iter(b'$', inner.as_bytes()).any(|i| {
        !inner[i + 1..].trim_start().as_bytes().first().is_some_and(|b| b.is_ascii_alphabetic() || matches!(b, b'_' | b'('))
    });
    let body: Vec<TokenTree> = ts.into_iter().collect();
    // (no rule, or one rustc rejects: noted, for the driver to read where it is)
    if body.is_empty() {
        BAD_DEF.with(|c| c.set(true));
    }
    let mut rules = vec![];
    let mut j = 0;
    while j < body.len() {
        // (a rule's doc comment or attribute, `/// doc` before its matcher: rustc's unused_doc_comments warns of it)
        if matches!(&body[j], TokenTree::Punct(p) if p.as_char() == '#') && matches!(body.get(j + 1), Some(TokenTree::Group(g)) if g.delimiter() == proc_macro2::Delimiter::Bracket) {
            j += 2;
            continue;
        }
        let TokenTree::Group(m) = &body[j] else {
            BAD_DEF.with(|c| c.set(true));
            j += 1;
            continue;
        };
        let Some(TokenTree::Group(t)) = body.get(j + 3) else {
            BAD_DEF.with(|c| c.set(true));
            break;
        };
        let pat = parse_pt(m.stream(), true);
        // (`($a:ident, $a:ident)`: a name bound twice, rustc's "duplicate matcher binding"; `($i)`, `$()*`)
        if bad_matcher(&pat, &mut vec![]) {
            BAD_DEF.with(|c| c.set(true));
        }
        // (`($e:expr +)`: a token after a fragment that rustc does not allow there)
        if let Err(e) = check_follow(&pat, &[], edition >= 2021) {
            bad_follow(e);
        }
        if let Some(sites) = &mut lint_sites {
            sites.push((!unused::has_compile_error(t.stream())).then(|| m.span().byte_range().start));
        }
        let source = (inner.len() >= arms::MIN_BYTES && inner.len() <= u32::MAX as usize)
            .then(|| (m.span().byte_range().start as u32, t.span().byte_range().end as u32));
        rules.push(Rule { source, pat, body: RuleBody::new(t.stream(), eager), lets: Default::default(), path_checks: Default::default(), module_scope: false, edition, external, site: None });
        j += 4;
        if matches!(body.get(j), Some(TokenTree::Punct(p)) if p.as_char() == ';') {
            j += 1;
        } else if j < body.len() {
            BAD_DEF.with(|c| c.set(true));
        }
    }
    Ok(rules)
}

/// lexer::tokenize のトークン列で、開き括弧ごとの閉じ括弧の番号 (開きでなければ usize::MAX) と、トークンごとの括弧の深さ
/// (for pm: each bracket's closer, and each token's depth)
pub(crate) fn brackets_of(s: &[u8], toks: &[(u8, usize, usize)]) -> (Vec<usize>, Vec<u32>) {
    brackets(s, toks)
}

fn brackets(s: &[u8], toks: &[(u8, usize, usize)]) -> (Vec<usize>, Vec<u32>) {
    bracket_tables::<true>(s, toks)
}

// Checks of individual macro arguments and definitions only need the
// delimiter pairs. Avoid allocating and filling a depth table for them.
fn bracket_tables<const DEPTH: bool>(s: &[u8], toks: &[(u8, usize, usize)]) -> (Vec<usize>, Vec<u32>) {
    let (close, depth, _, _) = indexed_brackets::<DEPTH, false, false>(s, toks);
    (close, depth)
}

// Expansion consults the same scopes for exported macros, standard macros and
// module_path! on each round. Collect their entry points as the brackets are
// paired, including the openers of the groups enclosing each import or module.
fn indexed_brackets<const DEPTH: bool, const IMPORTS: bool, const CALLS: bool>(
    s: &[u8], toks: &[(u8, usize, usize)],
) -> (Vec<usize>, Vec<u32>, Vec<usize>, Vec<usize>) {
    // Keep the delimiter tables local to the token we are visiting.
    // Whole-crate expansion can walk millions of tokens over several
    // rounds. Pre-filling both tables writes the same pages twice.
    let mut close = Vec::with_capacity(toks.len());
    let mut depth = if DEPTH { Vec::with_capacity(toks.len()) } else { vec![] };
    let mut st: Vec<usize> = vec![];
    let mut sites = vec![];
    let mut calls = vec![];
    const OPEN: u8 = 1;
    const CLOSE: u8 = 2;
    const CALL: u8 = 3;
    const IMPORT: u8 = 4;
    const KIND: [u8; 256] = {
        let mut table = [0; 256];
        table[b'(' as usize] = OPEN;
        table[b'[' as usize] = OPEN;
        table[b'{' as usize] = OPEN;
        table[b')' as usize] = CLOSE;
        table[b']' as usize] = CLOSE;
        table[b'}' as usize] = CLOSE;
        table[b'!' as usize] = CALL;
        table[b'u' as usize] = IMPORT;
        table[b'e' as usize] = IMPORT;
        table
    };
    // Only this prefix of the current stack has already been emitted.
    let mut emitted = 0;
    for (k, t) in toks.iter().enumerate() {
        close.push(usize::MAX);
        if DEPTH { depth.push(st.len() as u32); }
        match KIND[s[t.1] as usize] {
            IMPORT if IMPORTS && t.0 == 0 && matches!(&s[t.1..t.2], b"use" | b"extern") => {
                sites.extend_from_slice(&st[emitted..]);
                sites.push(k);
                emitted = st.len();
            }
            OPEN if t.0 == 1 => {
                st.push(k);
                if IMPORTS && s[t.1] == b'{' && k >= 2 && toks[k - 1].0 == 0
                    && &s[toks[k - 2].1..toks[k - 2].2] == b"mod"
                {
                    sites.extend_from_slice(&st[emitted..]);
                    emitted = st.len();
                }
            }
            CLOSE if t.0 == 1 => {
                if let Some(o) = st.pop() {
                    close[o] = k;
                }
                if IMPORTS { emitted = emitted.min(st.len()); }
                if DEPTH { depth[k] = st.len() as u32; }
            }
            // Keep candidates in source order, including nested invocations.
            // The token after the bang has no known matching close yet.
            CALL if CALLS && t.0 == 1 && k > 0 && k + 1 < toks.len() && toks[k - 1].0 == 0 => calls.push(k - 1),
            _ => {}
        }
    }
    (close, depth, sites, calls)
}

/// The second argument of matches! is a pattern up to its guard.
/// Include tuple and variant subpatterns but stop at another macro.
fn matches_pattern(b: &[u8], toks: &[(u8, usize, usize)], close: &[usize], depth: &[u32], i: usize) -> bool {
    if depth[i] == 0 { return false; }
    let word = |k: usize| &b[toks[k].1..toks[k].2];
    for open in (2..i).rev() {
        if close[open] == usize::MAX || close[open] <= i { continue; }
        if word(open - 1) != b"!" {
            if word(open) == b"{" && word(open - 1) != b"(" { return false; }
            continue;
        }
        if word(open - 2) != b"matches" { return false; }
        let mut pattern = false;
        for k in open + 1..i {
            if depth[k] != depth[open] + 1 { continue; }
            if word(k) == b"," { pattern = true; }
            if pattern && word(k) == b"if" { return false; }
        }
        return pattern;
    }
    false
}

/// トークン i を直接包む括弧が `mod m {` / `impl .. {` / `trait .. {` の中括弧か (アイテムが並ぶ所)
fn item_scope(b: &[u8], toks: &[(u8, usize, usize)], close: &[usize], depth: &[u32], i: usize) -> bool {
    let tk = |k: usize| -> &[u8] { &b[toks[k].1..toks[k].2] };
    let mut o = i;
    loop {
        if o == 0 {
            return false;
        }
        o -= 1;
        if close[o] != usize::MAX && close[o] > i && depth[o] + 1 == depth[i] {
            break;
        }
    }
    if tk(o) != b"{" {
        return false;
    }
    let mut k = o;
    // (inside `<..>` of the head, `=` binds an associated type: `where I: Iterator<Item = T>`)
    let mut angle = 0i32;
    // (back to the head's start however long it is, a `;` / `{` / `}` before it at the latest: combine's
    // `impl<Input, Output, A, .., T> ChoiceParser<Input> for (A, .., T) where A: Parser<Input, Output = Output>, ..`
    // is some 300 tokens, its `parse_mode_choice!(Input);` an impl item whose `;` goes with it)
    while k > 0 {
        k -= 1;
        let t = tk(k);
        // (a braced const argument inside the head's `<..>`, `impl C<{ m!() * 3 }> {`: stepped over, back to its `{`)
        if toks[k].0 == 1 && t == b"}" && angle > 0 {
            let mut d = 0i32;
            while k > 0 {
                if toks[k].0 == 1 && tk(k) == b"}" {
                    d += 1;
                } else if toks[k].0 == 1 && tk(k) == b"{" {
                    d -= 1;
                    if d == 0 {
                        break;
                    }
                }
                k -= 1;
            }
            continue;
        }
        // (a bracketed or parenthesized group of the head, `impl<T, const N: usize> Tr for [T; N] {` (yoke), `Fn(u8)`:
        //  stepped over, back to where it opens; its `;` ends nothing)
        if toks[k].0 == 1 && (t == b"]" || t == b")") {
            let mut d = 0i32;
            while k > 0 {
                if toks[k].0 == 1 && matches!(tk(k), b"]" | b")") {
                    d += 1;
                } else if toks[k].0 == 1 && matches!(tk(k), b"[" | b"(") {
                    d -= 1;
                    if d == 0 {
                        break;
                    }
                }
                k -= 1;
            }
            continue;
        }
        if toks[k].0 == 1 && (t == b";" || t == b"{" || t == b"}") {
            return false;
        }
        // The lexer separates the raw prefix. In `mod r#struct` the
        // identifier must not hide the enclosing item list's keyword.
        if toks[k].0 == 0 && b[..toks[k].1].ends_with(b"r#") {
            continue;
        }
        // (`extern "C" { .. }`: foreign items. `extern "C" fn f() {` meets `fn` first, going back)
        // (an `impl` that starts an item: not `impl Trait` in a type, `fn f() -> impl Display { m!() * 3 }`)
        let impl_head = || k == 0 || (toks[k - 1].0 == 1 && matches!(tk(k - 1), b";" | b"{" | b"}" | b"]")) || (toks[k - 1].0 == 0 && matches!(tk(k - 1), b"unsafe" | b"default"));
        // (a brace inside the head's `<..>` is a const argument, an expression: `impl S<{ m!() * 3 }> {}`)
        if toks[k].0 == 0 && (t == b"mod" || (t == b"impl" && impl_head()) || t == b"trait" || t == b"extern") {
            return angle >= 0;
        }
        // (not a fn pointer type's `fn(`, the self type of `impl<T: Debug> ValueTree for fn() -> T { noshrink!(); }`
        // (proptest): an impl whose `m!();` is an impl item)
        let fn_pointer = t == b"fn" && toks.get(k + 1).is_some_and(|n| n.0 == 1 && &b[n.1..n.2] == b"(");
        if toks[k].0 == 0 && ((t == b"fn" && !fn_pointer) || t == b"struct" || t == b"enum" || t == b"union" || t == b"let") {
            return false;
        }
        // (the `>` of `->` / `=>` is none)
        let arrow = k > 0 && toks[k - 1].0 == 1 && matches!(tk(k - 1), b"-" | b"=") && toks[k - 1].2 == toks[k].1;
        if toks[k].0 == 1 && t == b">" && !arrow {
            angle += 1;
        } else if toks[k].0 == 1 && t == b"<" {
            angle -= 1;
        } else if toks[k].0 == 1 && t == b"=" && angle <= 0 {
            return false;
        }
    }
    false
}

/// ソースの中の macro_rules! を展開する。なければ None。
/// ソース全体は速い lexer::tokenize で見て、proc_macro2 の字句解析は定義と呼び出しの括弧の中だけにする
/// (全体を proc_macro2 で読むと、大きなソース (zustc 自身) で遅い)。結果は expand_reference と同じ
/// The line that separates a crate's own text from the `macro_rules!` of its dependencies appended for its
/// expansion (session's workspace build)
pub const DEP_MACROS_MARKER: &str = "\n// __zustc_dep_macros__\n";

/// How deep macro expansion may go: the crate's `#![recursion_limit = "N"]`, else rustc's default, 128
pub fn recursion_limit(src: &str) -> usize {
    // (an attribute's `#` first: a source with none is not searched for the name)
    if memchr::memchr(b'#', src.as_bytes()).is_none() || memchr::memmem::find(src.as_bytes(), b"recursion_limit").is_none() {
        return 128;
    }
    // (by tokens, so a comment or a string that spells the attribute changes nothing)
    let b = src.as_bytes();
    let toks = crate::lexer::tokenize(b);
    let tk = |k: usize| -> &[u8] { &b[toks[k].1..toks[k].2] };
    for k in 0..toks.len().saturating_sub(6) {
        if tk(k) == b"#" && tk(k + 1) == b"!" && tk(k + 2) == b"[" && tk(k + 3) == b"recursion_limit" && tk(k + 4) == b"=" && toks[k + 5].0 == 2 {
            let lit = tk(k + 5);
            if let Some(n) = std::str::from_utf8(lit).ok().map(|l| l.trim_matches('"')).and_then(|l| l.trim().parse::<usize>().ok()) {
                return n;
            }
        }
    }
    128
}

/// Expand the declarative macros as source text, retaining source-location builtins.
pub fn expand(src: &str) -> Result<Option<String>, String> {
    expand_with_alias_hint(src, None, &[], None, false, false, None, None, None).map(|(expanded, _)| expanded)
}

/// ソースの中の macro_rules! の定義のテキスト (`macro_rules! m { .. }` を改行で並べたもの)。
/// ワークスペースで、依存するクレートのマクロを使う側の展開に渡す
/// (only the `#[macro_export]` ones: a crate's other macros are in no other crate's scope. libc's own `cfg_if!`, which
/// expands to items, is not the `cfg_if!` that getrandom imports from cfg-if)
pub fn macro_defs(src: &str) -> String {
    let mut out = String::new();
    if memchr::memmem::find(src.as_bytes(), b"macro_rules!").is_none() {
        return out;
    }
    let b = src.as_bytes();
    let toks = crate::lexer::tokenize_shared(b);
    let (close, _) = bracket_tables::<false>(b, &toks);
    let tk = |k: usize| -> &[u8] { &b[toks[k].1..toks[k].2] };
    let sym = |k: usize, c: u8| k < toks.len() && toks[k].0 == 1 && b[toks[k].1] == c;
    let mut i = 0;
    while i + 3 < toks.len() {
        if toks[i].0 == 0 && tk(i) == b"macro_rules" && sym(i + 1, b'!') && toks[i + 2].0 == 0 && close[i + 3] != usize::MAX {
            let ge = close[i + 3];
            // (its attributes, `#[macro_export] #[doc(hidden)]`, back from the `macro_rules`)
            let mut exported = false;
            let mut at = i;
            while at >= 3 && sym(at - 1, b']') && close.get(at - 1).is_some() {
                let Some(o) = (0..at - 1).rev().find(|&o| close[o] == at - 1) else { break };
                if o == 0 || !sym(o - 1, b'#') {
                    break;
                }
                exported |= o + 1 < at - 1 && tk(o + 1) == b"macro_export";
                at = o - 1;
            }
            if exported {
                out.push_str(&src[toks[i].1..toks[ge].2]);
                out.push('\n');
            }
            i = ge + 1;
            continue;
        }
        i += 1;
    }
    out
}

/// Write a dependency's macro definitions with `$crate` paths anchored at its crate.
/// Exported definitions generated by expansion may have whitespace between the two tokens.
pub fn append_dependency_macros(out: &mut String, definitions: &str, name: &str) {
    if !definitions.contains('$') || !definitions.contains("crate") {
        out.push_str(definitions);
        return;
    }
    let tokens = crate::lexer::tokenize(definitions.as_bytes());
    let mut start = 0;
    for (i, pair) in tokens.windows(2).enumerate() {
        let (dollar_kind, dollar_start, dollar_end) = pair[0];
        let (word_kind, word_start, word_end) = pair[1];
        if dollar_kind == 1 && word_kind == 0 && &definitions[dollar_start..dollar_end] == "$"
            && &definitions[word_start..word_end] == "crate"
        {
            // A bare use of $crate must be diagnosed if this arm is selected.
            if i > 0 && &definitions[tokens[i - 1].1..tokens[i - 1].2] == "use"
                && tokens.get(i + 2).is_some_and(|&(_, a, b)| &definitions[a..b] == ";")
            {
                continue;
            }
            out.push_str(&definitions[start..dollar_start]);
            out.push_str("::");
            out.push_str(name);
            start = word_end;
        }
    }
    out.push_str(&definitions[start..]);
}

/// expand と同じだが、展開した後のソースの `#[cfg(..)]` を周ごとに評価する (`#[cfg(p)] m! { .. }` を展開する前に)
/// The top-level items of a macro's expansion (`struct S;`, `fn f() {..}`, `impl ..`, `macro_rules! m {..}` ..) and the
/// other statements, as two texts; None when there is no item
fn split_items(body: &str, editions: &[(usize, OriginMark)]) -> Option<(String, String, OriginMarks, OriginMarks)> {
    let b = body.as_bytes();
    let toks = crate::lexer::tokenize(b);
    let n = toks.len();
    let tk = |k: usize| -> &[u8] { &b[toks[k].1..toks[k].2] };
    let sym = |k: usize, c: u8| k < n && toks[k].0 == 1 && b[toks[k].1] == c;
    const KW: &[&[u8]] = &[b"struct", b"enum", b"fn", b"impl", b"trait", b"mod", b"use", b"union", b"type", b"static", b"extern", b"macro_rules"];
    let (mut items, mut rest) = (String::new(), String::new());
    let (mut item_editions, mut rest_editions) = (Vec::new(), Vec::new());
    let mut marks = editions.iter().peekable();
    let mut any = false;
    let mut i = 0;
    while i < n {
        // (attributes, `pub` / `pub(crate)`, `unsafe` / `async` / `const` before the keyword)
        let st = i;
        let mut k = i;
        while sym(k, b'#') && sym(k + 1, b'[') {
            let mut d = 0;
            k += 1;
            while k < n {
                if sym(k, b'[') {
                    d += 1;
                } else if sym(k, b']') {
                    d -= 1;
                    if d == 0 {
                        k += 1;
                        break;
                    }
                }
                k += 1;
            }
        }
        if k < n && tk(k) == b"pub" {
            k += 1;
            if sym(k, b'(') {
                while k < n && !sym(k, b')') {
                    k += 1;
                }
                k += 1;
            }
        }
        while k < n && matches!(tk(k), b"unsafe" | b"async") {
            k += 1;
        }
        let const_fn = k + 1 < n && tk(k) == b"const" && tk(k + 1) == b"fn";
        if const_fn {
            k += 1;
        }
        let is_item = k < n && toks[k].0 == 0 && KW.contains(&tk(k));
        // (`static` / `type` / `use` end at the `;`; the others at it or at their first `{ .. }`)
        let semi_only = k < n && matches!(tk(k), b"static" | b"type" | b"use");
        let block_item = is_item && !semi_only;
        // (a braced macro call is a statement by itself, `crate::m! { .. }`, up to its `}`: not on to the items after it)
        let braced_call = !is_item && {
            let mut c = k;
            if sym(c, b':') && sym(c + 1, b':') {
                c += 2;
            }
            while c + 2 < n && toks[c].0 == 0 && sym(c + 1, b':') && sym(c + 2, b':') {
                c += 3;
            }
            c + 2 < n && toks[c].0 == 0 && sym(c + 1, b'!') && sym(c + 2, b'{')
        };
        // the statement's end
        let mut j = k.max(st);
        let mut d = 0i32;
        let mut angles = 0u32;
        let mut end = n;
        while j < n {
            if block_item && d == 0 && sym(j, b'<') {
                angles += 1;
            } else if angles > 0 && d == 0 && sym(j, b'>') {
                let at = toks[j].1;
                if at == 0 || !matches!(b[at - 1], b'-' | b'=') {
                    angles -= 1;
                }
            } else if sym(j, b'(') || sym(j, b'[') || sym(j, b'{') {
                d += 1;
            } else if sym(j, b')') || sym(j, b']') || sym(j, b'}') {
                d -= 1;
                // A const argument can contain a block before the actual item body.
                if d == 0 && angles == 0 && sym(j, b'}') && (block_item || braced_call) {
                    end = if sym(j + 1, b';') { j + 2 } else { j + 1 };
                    break;
                }
            } else if d == 0 && sym(j, b';') {
                end = j + 1;
                break;
            }
            j += 1;
        }
        let a = toks[st].1;
        let e = if end < n { toks[end].1 } else { body.len() };
        let (part, part_editions) = if is_item {
            any = true;
            (&mut items, &mut item_editions)
        } else {
            (&mut rest, &mut rest_editions)
        };
        while marks.peek().is_some_and(|&&(at, _)| at < e) {
            let &(at, edition) = marks.next().unwrap();
            if at >= a {
                part_editions.push((part.len() + at - a, edition));
            }
        }
        part.push_str(&body[a..e]);
        part.push(' ');
        i = end;
    }
    any.then_some((items, rest, item_editions, rest_editions))
}

/// Group an expansion for the parser without adding a scope to a block it
/// already contains or turning a place expression into a value expression.
fn wrap_expanded_expression(body: &str, editions: &mut OriginMarks) -> String {
    let trimmed = body.trim();
    let paren = |editions: &mut OriginMarks| {
        editions.iter_mut().for_each(|(at, _)| *at += 1);
        format!("({body})")
    };
    if trimmed.starts_with('{') && trimmed.ends_with('}') {
        let bytes = trimmed.as_bytes();
        let tokens = crate::lexer::tokenize(bytes);
        if brackets(bytes, &tokens).0.first().is_some_and(|&close| close == tokens.len() - 1) {
            return paren(editions);
        }
    }
    if trimmed.as_bytes().last().is_some_and(|&end| {
        end.is_ascii_alphanumeric() || !end.is_ascii() || matches!(end, b'_' | b'>' | b')' | b']' | b'}')
    }) && let Ok(expr) = crate::parse::parse_expr(trimmed) {
        use crate::parse::Expr;
        let mut place = &expr;
        while let Expr::Paren(inner) = place {
            place = inner;
        }
        // A nested invocation is expanded in a later round and may itself yield a place.
        if matches!(place, Expr::Path(..) | Expr::Field(..) | Expr::Index(..) | Expr::Macro(..))
            || matches!(place, Expr::Unary(op, ..) if op == "*")
        {
            return paren(editions);
        }
        // An expression that starts with a block-like one, `if c { a } else { b } as c_int` (unsafe-libyaml's
        // AS_HEX_AT): in a block its `if` would end a statement, so it is parenthesized there too.
        let mut first = place;
        while let Expr::Cast(x, _) | Expr::Binary(_, x, ..) | Expr::MethodCall(x, ..) | Expr::Field(x, ..) | Expr::Index(x, ..)
            | Expr::Try(x) | Expr::Call(x, _) = first
        {
            first = x;
        }
        if !std::ptr::eq(first, place)
            && matches!(first, Expr::If(..) | Expr::Match(..) | Expr::Block(..) | Expr::Loop(..) | Expr::While(..) | Expr::For(..))
        {
            editions.iter_mut().for_each(|(at, _)| *at += 4);
            return format!("({{ ({body}) }})");
        }
    }
    editions.iter_mut().for_each(|(at, _)| *at += 3);
    format!("({{ {body} }})")
}

/// A statement-position call's expansion: its items, then a block of the rest. When the call is a statement by itself
/// (`alone`: `;`, the block's end or nothing after it, or braces, `m! { .. }`, not followed by `.` / `?`), the items
/// alone when they are all of it, and a lone macro call as it is (a statement there too, expanded next round):
/// `const _: () = { a! { .. } b! { .. } impl S {} };` (pin-project-lite's) gets no `({ })` between them, which would
/// need a `;` before the next item. Macro calls after the items, and an expansion that is only calls or nothing, stay
/// statements likewise: bitflags' `__impl_internal_bitflags!` gives items and three `$crate::m! { .. }`, and the
/// `__impl_external_bitflags! { .. }` after it nothing, which as `({ .. }) ({ })` would be a call. A call an expression
/// goes on after keeps its block: `outer!() * 3` with `outer!()` giving `inner! {}` is `({ inner! {} }) * 3`
/// (`more`: a braced call with more of the block after it, not `;`: its `({ .. })` takes the `;` that ends it as a
/// statement: quote's `{ let mut _s = ..; quote_each_token! {_s #(#x),*} _s }`, whose repetition is one block)
fn stmt_expansion(body: String, alone: bool, more: bool, editions: &mut OriginMarks) -> String {
    let semi = if more { ";" } else { "" };
    match split_items(&body, editions) {
        Some((items, rest, item_editions, rest_editions)) => {
            *editions = item_editions;
            if alone && rest.trim().is_empty() {
                return items;
            }
            let spliced = alone && calls_only(&rest);
            let offset = items.len() + if spliced { 1 } else { 4 };
            editions.extend(rest_editions.into_iter().map(|(at, ed)| (at + offset, ed)));
            if spliced { format!("{items} {rest}") } else { format!("{items} ({{ {rest} }}){semi}") }
        }
        // (nothing, too: `({ })` before an item would need a `;`)
        None if alone && calls_only(&body) => body,
        None => format!("{}{semi}", wrap_expanded_expression(&body, editions)),
    }
}

/// Whether body is macro calls and nothing else, each a statement by itself: `crate::m! { .. } n!(..);`, `m!(..)` (a
/// call in parentheses or brackets takes a `;`, but the last)
fn calls_only(body: &str) -> bool {
    let b = body.as_bytes();
    let toks = crate::lexer::tokenize(b);
    let n = toks.len();
    let sym = |k: usize, c: u8| k < n && toks[k].0 == 1 && b[toks[k].1] == c;
    let mut close = None;
    let mut k = 0;
    while k < n {
        if sym(k, b':') && sym(k + 1, b':') {
            k += 2;
        }
        while k + 3 < n && toks[k].0 == 0 && sym(k + 1, b':') && sym(k + 2, b':') {
            k += 3;
        }
        if !(k + 2 < n && toks[k].0 == 0 && sym(k + 1, b'!') && (sym(k + 2, b'(') || sym(k + 2, b'[') || sym(k + 2, b'{'))) {
            return false;
        }
        let close: &Vec<usize> = close.get_or_insert_with(|| bracket_tables::<false>(b, &toks).0);
        let e = close[k + 2];
        if e == usize::MAX {
            return false;
        }
        k = if sym(e + 1, b';') {
            e + 2
        } else if sym(k + 2, b'{') || e + 1 == n {
            e + 1
        } else {
            return false;
        };
    }
    true
}

/// 1. `macro_rules!` の定義を集めて消す (関数の本体や `mod m { .. }` の中の定義も)
/// `first` gets, for each name, the offset of its first definition (usize::MAX when one is `#[macro_export]`: a path
/// to it works anywhere in the crate)
/// `site_at` (with MacroSpans::with_locations): where the rules between two offsets of the text are in the source
fn collect_defs(
    text: &mut String, macros: &mut MacroRules, mut first: Option<&mut HashMap<String, usize>>,
    crate_module: Option<&str>, may_have_std_aliases: bool, origin_at: &dyn Fn(usize) -> (u16, bool, Option<usize>),
    mut generated_exports: Option<&mut String>, site_at: Option<&dyn Fn(usize, usize) -> DefinitionSite>,
    mut usage: Option<(&mut unused::Usage, &dyn Fn(usize) -> Option<(u32, u32)>)>,
    local: &mut LocalMacros, edit_count: usize,
) -> Result<Vec<String>, String> {
        let b = text.as_bytes();
        let toks = crate::lexer::tokenize_shared(b);
        let (close, depth, sites, calls) = definition_brackets(b, &toks, may_have_std_aliases);
        let tk_str = |k: usize| toks.get(k).map_or("", |&(_, a, e)| &text[a..e]);
        let std_aliases = if may_have_std_aliases {
            standard_aliases_for_definitions(text, &toks, &close, crate_module, &sites, &calls)
        } else {
            MacroAliases::default()
        };
        let tk = |k: usize| -> &[u8] { &b[toks[k].1..toks[k].2] };
        let sym = |k: usize, c: u8| k < toks.len() && toks[k].0 == 1 && b[toks[k].1] == c;
        let mut cut: Vec<(usize, usize)> = vec![];
        let dependencies_from = memchr::memmem::find(b, DEP_MACROS_MARKER.as_bytes()).unwrap_or(usize::MAX);
        // (the `#[macro_export]` ones defined here: two of one name are E0428, as both are at the crate's root)
        let mut exported_here: Vec<String> = vec![];
        let lint_scopes = usage.is_some().then(|| unused::Scope::all(b, &toks, &close));
        let mut scope = (0, toks.len());
        let mut i = 0;
        while i + 3 < toks.len() {
            let is_def = toks[i].0 == 0 && tk(i) == b"macro_rules" && sym(i + 1, b'!') && toks[i + 2].0 == 0 && close[i + 3] != usize::MAX;
            // (a macro call's arguments are its input, not items: `stringify!(macro_rules! m { .. })` is text, and quote's
            //  `__quote![ macro_rules! quote { .. } ]` defines `quote!` only when the call expands, in a later round)
            //  A std macro's arguments are not expanded by macro_rules, so a definition there is collected now:
            //  `println!("{}", { macro_rules! foo { .. } foo!(1) })`)
            if !is_def && toks[i].0 == 0 && tk(i) != b"macro_rules" && sym(i + 1, b'!') && close[i + 2] != usize::MAX
                && (sym(i + 2, b'(') || sym(i + 2, b'[') || sym(i + 2, b'{'))
                && !macro_arguments_are_code(std_aliases.standard_call(i, tk_str).map_or(tk_str(i), |(_, _, name)| name))
            {
                // Do not consume a mismatched closing delimiter as part of an invocation.
                let open = i + 2;
                let expected = match b[toks[open].1] { b'(' => b')', b'[' => b']', _ => b'}' };
                if !sym(close[open], expected) && let Some(e) = crate::lexer::delimiter_error(b, &toks) {
                    return Err(e);
                }
                i = close[open] + 1;
                continue;
            }
            if !is_def {
                i += 1;
                continue;
            }
            let ge = close[i + 3];
            let name = String::from_utf8_lossy(tk(i + 2)).into_owned();
            let (edition, external, dependency) = origin_at(toks[i].1);
            let appended = toks[i].1 > dependencies_from;
            let body_start = toks[i + 3].2;
            let (deny_macro, deny_rules) = lint_scopes.as_ref().filter(|_| !external && dependency.is_none())
                .map_or((false, false), |scopes| unused::Scope::denied(scopes, i));
            let mut lint_sites = Vec::new();
            // (a dependency's macro is reported at its calls, as rustc reports an external macro)
            let site = site_at.filter(|_| !external).map(|site_at| std::rc::Rc::new(site_at(toks[i + 3].2, toks[ge].1)));
            // (a dependency's, after the marker: read when a call asks for it)
            let rules = if appended && !deny_macro && !deny_rules {
                Rules::later(&text[body_start..toks[ge].1], edition, external, site)
            } else {
                let inner = &text[body_start..toks[ge].1];
                let mut rules = parse_rules(inner, edition, external, deny_rules.then_some(&mut lint_sites))
                    .map_err(|msg| match TokenStream::from_str(inner) {
                        Err(e) => macro_lex_error(text, body_start, inner, e),
                        Ok(_) => msg,
                    })?;
                // Only the follow set of `pat` changes in the 2021 edition.
                // Reuse the matcher check so nested repetitions are covered too.
                if edition < 2021 && !external && !appended && dependency.is_none()
                    && lint_scopes.as_deref().is_some_and(|s| unused::Scope::or_patterns_denied(s, i))
                    && let Some((_, location)) = &usage
                {
                    for rule in &rules {
                        if let Err((fragment, _, _)) = check_follow(&rule.pat, &[], true)
                            && fragment.ends_with(":pat") && check_follow(&rule.pat, &[], false).is_ok()
                            && let Some((line, col)) = location(toks[i].1)
                        {
                            return Err(format!("{line}:{}: the meaning of the `pat` fragment specifier is changing in Rust 2021, which may affect this macro", col + 1));
                        }
                    }
                }
                let module_scope = !external && (depth[i] == 0 || item_scope(b, &toks, &close, &depth, i));
                if !module_scope && !external && !appended && depth[i] != 0 {
                    local.captures.collect(&mut rules, text, &toks, &depth, i, edit_count);
                }
                for rule in &mut rules {
                    rule.site = site.clone();
                    rule.module_scope = module_scope;
                }
                Rules::now(rules.into())
            };
            if let Some(start) = dependency {
                macros.insert(dependency_macro_key(start, &name), rules.clone());
            }
            // `#[macro_export]` などの属性も消す (all of them: `#[macro_export] #[doc(hidden)] macro_rules! m`)
            let mut st = toks[i].1;
            let mut at = i;
            while at >= 3 && sym(at - 1, b']') {
                let mut o = at - 1;
                while o > 0 && close[o - 1] != at - 1 {
                    o -= 1;
                }
                if o >= 2 && sym(o - 1, b'[') && sym(o - 2, b'#') {
                    st = toks[o - 2].1;
                    at = o - 2;
                } else {
                    break;
                }
            }
            let exported = st != toks[i].1 && text[st..toks[i].1].contains("macro_export");
            if exported {
                // Definitions forwarded as item fragments can arrive in
                // later expansion rounds. They share the crate root.
                if dependency.is_none() && !appended {
                    if local.exported.contains(&name) {
                        dup_export(&name);
                    }
                    local.exported.push(name.clone());
                }
                EXPORTED.with(|c| c.borrow_mut().push(name.clone()));
                exported_here.push(name.clone());
                if let Some(defs) = &mut generated_exports {
                    let definition = &text[toks[i].1..toks[ge].2];
                    if !opaque_off() && (opaque_read() && definition.contains(OPAQUE_FRAGMENT) || definition.contains(CALLBACK_CRATE)) {
                        let mut exported = definition.to_owned();
                        resolve_callback_crate(&mut exported, "$crate");
                        transport_fragments(&mut exported, true);
                        defs.push_str(&exported);
                    } else {
                        defs.push_str(definition);
                    }
                    defs.push('\n');
                }
            }
            if !exported && (deny_macro || deny_rules) && let Some((usage, location)) = &mut usage {
                usage.add(rules.get(), &name, deny_macro.then(|| location(toks[i + 2].1)).flatten(),
                    lint_sites.into_iter().map(|site| site.and_then(|site| location(body_start + site))).collect());
            }
            let dependency_definition = dependency.is_some() || appended;
            if dependency_definition && local.names.contains_key(&name)
                && !local.dependency_collisions.contains(&name)
            {
                local.dependency_collisions.push(name.clone());
            }
            if !dependency_definition {
                // Cache the surrounding group for consecutive definitions in the same scope.
                if (depth[i] != scope.0 || i >= scope.1) && depth[i] != 0 {
                    let end = (0..i).rev().map(|open| close[open]).find(|&end| end != usize::MAX && end > i).unwrap_or(toks.len());
                    scope = (depth[i], end);
                }
                let end = if depth[i] == 0 { text.len() } else { toks.get(scope.1).map_or(text.len(), |token| token.1) };
                local.add(&name, toks[i].1..end, edit_count, rules.clone());
            }
            macros.insert(name.clone(), rules);
            if let Some(f) = first.as_deref_mut() {
                let at = if exported { usize::MAX } else { toks[i].1 };
                f.entry(name.clone()).and_modify(|o| *o = (*o).min(at)).or_insert(at);
            }
            let mut en = toks[ge].2;
            if sym(ge + 1, b';') {
                en = toks[ge + 1].2;
            }
            cut.push((st, en));
            i = ge + 1;
        }
        let mut bb = text.clone().into_bytes();
        for (a, e) in cut {
            for x in &mut bb[a..e] {
                if *x != b'\n' {
                    *x = b' ';
                }
            }
        }
        *text = String::from_utf8(bb).map_err(|e| e.to_string())?;
        Ok(exported_here)
}

/// Textual bindings survive blanking the definitions and can be imported by
/// an unqualified use item. They keep their identity even when names repeat.
#[derive(Default)]
struct LocalMacros {
    captures: captures::Captures,
    names: HashMap<String, Vec<usize>>,
    definitions: Vec<LocalMacro>,
    dependency_collisions: Vec<String>,
    exported: Vec<String>,
}

struct LocalMacro {
    range: std::ops::Range<usize>,
    edit_count: usize,
    key: String,
    rules: Rules,
}

impl LocalMacros {
    fn add(&mut self, name: &str, range: std::ops::Range<usize>, edit_count: usize, rules: Rules) {
        let id = self.definitions.len();
        if let Some(indices) = self.names.get_mut(name) {
            indices.push(id);
        } else {
            self.names.insert(name.to_string(), vec![id]);
        }
        self.definitions.push(LocalMacro { range, edit_count, key: format!("\0{id}"), rules });
    }

    // Only unqualified leaves can see a textual binding. A use tree whose
    // first segment is already qualified can keep the usual fast path.
    fn may_import(&self, text: &str, tokens: &[(u8, usize, usize)]) -> bool {
        if self.names.is_empty() {
            return false;
        }
        crate::lexer::match_indices_mm(text, "use").any(|(at, _)| {
            let Ok(i) = tokens.binary_search_by_key(&at, |token| token.1) else { return false };
            if tokens[i].2 != at + 3 {
                return false;
            }
            let Some(&(_, start, end)) = tokens.get(i + 1) else { return false };
            let name = &text[start..end];
            name == "{" || self.names.contains_key(name)
                && tokens.get(i + 2).is_none_or(|token| text.as_bytes()[token.1] != b':')
        })
    }

    fn target(&self, name: &str, mut at: usize, edits: &[(usize, usize, usize)]) -> Option<&str> {
        let mut through = edits.len();
        let mut chosen = None::<(usize, &str)>;
        for &id in self.names.get(name)?.iter().rev() {
            let def = &self.definitions[id];
            let prior = &edits[def.edit_count..through];
            at = ExpansionOrigins::before_edits(at, prior);
            if let Some((start, _)) = &mut chosen {
                *start = ExpansionOrigins::before_edits(*start, prior);
            }
            through = def.edit_count;
            if def.range.contains(&at) && chosen.is_none_or(|(start, _)| start < def.range.start) {
                chosen = Some((def.range.start, &def.key));
            }
        }
        chosen.map(|(_, key)| key)
    }

    fn get(&self, key: &str) -> Option<&std::rc::Rc<[Rule]>> {
        let id = key.strip_prefix('\0')?.parse::<usize>().ok()?;
        Some(self.definitions.get(id)?.rules.get())
    }

    fn rules<'a>(&'a self, key: &str, macros: &'a MacroRules) -> Option<&'a std::rc::Rc<[Rule]>> {
        if key.starts_with('\0') { self.get(key) } else { macros.get(key) }
    }

}

fn scoped_assertion(name: &[u8]) -> Option<&'static str> {
    Some(match name {
        b"assert" => "assert",
        b"assert_eq" => "assert_eq",
        b"assert_ne" => "assert_ne",
        b"debug_assert" => "debug_assert",
        b"debug_assert_eq" => "debug_assert_eq",
        b"debug_assert_ne" => "debug_assert_ne",
        _ => return None,
    })
}

/// Two `macro_rules!` of one name (serde_core's `seq_impl` in de/impls.rs and in ser/impls.rs): textual scope, a call
/// is the definition last above it. Each definition gets a name of its own (`seq_impl__zm1`) and each call the name of
/// the definition before it. Not for a `#[macro_export]` one, which a path names anywhere
fn rename_shadowed_macros(text: &str, origins: &mut ExpansionOrigins, original: Option<&str>, crate_module: Option<&str>) -> Option<String> {
    let b = text.as_bytes();
    let track_file = origins.track_file;
    let track_module_path = origins.track_module_path;
    let builtin = |name: &[u8]| match name {
        b"stringify" => Some("stringify"),
        b"file" if track_file => Some("file"),
        b"module_path" if track_module_path => Some("module_path"),
        b"panic" => Some("panic"),
        _ => scoped_assertion(name),
    };
    // (first a look at the bytes: most sources define no name twice, or twice the same (a generated module's copy),
    // and need no tokens for it. A definition's text: to the bracket that closes its body, brackets counted)
    {
        let def_text = |k: usize| -> &[u8] {
            let mut d = 0i32;
            let mut j = k;
            while j < b.len() {
                match b[j] {
                    b'{' | b'(' | b'[' => d += 1,
                    b'}' | b')' | b']' => {
                        d -= 1;
                        if d == 0 {
                            return &b[k..=j];
                        }
                    }
                    _ => {}
                }
                j += 1;
            }
            &b[k..]
        };
        let mut names: Vec<(&[u8], &[u8])> = vec![];
        let mut twice = false;
        // (`macro_rules ! inner` too, as an expansion writes it)
        for (k, _) in crate::lexer::match_indices_mm(text, "macro_rules") {
            let bang = text.len() - crate::cfg::trim_trivia(&text[k + "macro_rules".len()..]).len();
            if b.get(bang) != Some(&b'!') {
                continue;
            }
            let rest = crate::cfg::trim_trivia(&text[bang + 1..]);
            let a = text.len() - rest.len();
            let mut e = a;
            while e < b.len() && (b[e].is_ascii_alphanumeric() || b[e] == b'_') {
                e += 1;
            }
            // (a standard macro's name: a definition of it in a module shadows the standard one only there)
            if builtin(&b[a..e]).is_some() || std::str::from_utf8(&b[a..e]).is_ok_and(crate::lexer::is_std_macro) { twice = true; break; }
            let body = def_text(e);
            match names.iter().find(|(n, _)| *n == &b[a..e]) {
                Some((_, t)) if *t == body && !origins.track_macro_usage => {}
                Some(_) => {
                    twice = true;
                    break;
                }
                None => names.push((&b[a..e], body)),
            }
        }
        if !twice {
            return None;
        }
    }
    let toks = crate::lexer::tokenize_shared(b);
    let may_have_aliases = may_use_std_macro_alias(text);
    let (close, depth, sites, calls) = definition_brackets(b, &toks, may_have_aliases);
    let tk = |k: usize| -> &[u8] { &b[toks[k].1..toks[k].2] };
    let tk_str = |k: usize| toks.get(k).map_or("", |&(_, a, e)| &text[a..e]);
    let sym = |k: usize, c: u8| k < toks.len() && toks[k].0 == 1 && toks[k].2 == toks[k].1 + 1 && b[toks[k].1] == c;
    let attribute_before = |next: usize| {
        let end = next.checked_sub(1).filter(|&i| sym(i, b']'))?;
        let start = (1..end).rev().find(|&i| depth[i] <= depth[end])?;
        (close[start] == end && sym(start, b'[') && sym(start - 1, b'#')).then_some(start)
    };
    let std_aliases = if may_have_aliases {
        standard_aliases_for_definitions(text, &toks, &close, crate_module, &sites, &calls)
    } else {
        MacroAliases::default()
    };
    // (the input of `stringify!` / `concat_idents!` / `log_syntax!` is text, not code: no definition or call there,
    // as collect_defs reads it)
    let mut opaque = vec![false; toks.len()];
    for i in 0..toks.len().saturating_sub(2) {
        if toks[i].0 == 0 && matches!(tk(i), b"stringify" | b"concat_idents" | b"log_syntax") && sym(i + 1, b'!')
            && close[i + 2] != usize::MAX && std_aliases.standard_call(i, tk_str).is_none()
        {
            opaque[i + 2..close[i + 2]].fill(true);
        }
    }
    // An invocation receives its input as written. A captured definition starts its textual
    // scope only if the transcriber emits it as code, where its enclosing block is then known.
    let mut deferred = vec![false; toks.len()];
    {
        let mut i = 0;
        while i + 2 < toks.len() {
            if toks[i].0 == 0 && tk(i) != b"macro_rules" && sym(i + 1, b'!') && close[i + 2] != usize::MAX
                && !crate::lexer::is_std_macro(tk_str(i)) && std_aliases.standard_call(i, tk_str).is_none() {
                let end = close[i + 2];
                // A macro can select between sibling definitions passed as
                // items, including definitions grouped in a cfg_if branch.
                // Parenthesized token groups and those conditional branches
                // disappear on expansion. Function and module bodies keep
                // their own scopes, so distinguish their definitions now.
                let mut body_end = i + 2;
                for k in i + 3..end {
                    if sym(k, b'{') && close[k] < end && !matches!(tk(k - 1), b"]" | b"else") {
                        body_end = body_end.max(close[k]);
                    } else if tk(k) == b"macro_rules" && k + 2 < end {
                        deferred[k] = k >= body_end || builtin(tk(k + 2)).is_some();
                    }
                }
                i = end + 1;
            } else { i += 1; }
        }
    }
    // (name -> the tokens of its definitions' names, in order; exported: a local definition is `#[macro_export]`)
    let dependency_start = memchr::memmem::find(text.as_bytes(), DEP_MACROS_MARKER.as_bytes()).unwrap_or(text.len());
    let mut defs: HashMap<&[u8], (Vec<usize>, bool)> = HashMap::default();
    let mut exported_builtin = Vec::new();
    for i in 0..toks.len().saturating_sub(3) {
        if toks[i].0 == 0 && !opaque[i] && tk(i) == b"macro_rules" && sym(i + 1, b'!') && toks[i + 2].0 == 0 {
            if deferred[i] {
                continue;
            }
            let mut attr = i;
            let mut exported = false;
            while let Some(start) = attribute_before(attr) {
                exported |= tk(start + 1) == b"macro_export";
                attr = start - 1;
            }
            if exported && builtin(tk(i + 2)).is_some() { exported_builtin.push(i + 2); }
            let e = defs.entry(tk(i + 2)).or_default();
            e.0.push(i + 2);
            e.1 |= exported && toks[i].1 < dependency_start;
        }
    }
    // (a name a `use` imports (`pub(crate) use m;`, a path-based binding) keeps its definitions' names: the
    // import names them)
    let mut used: Vec<&[u8]> = vec![];
    let mut i = 0;
    // A use inside the appended dependencies' definitions belongs to its
    // expansion, never to the module containing the local macro definition.
    while i < toks.len() && toks[i].1 < dependency_start {
        if toks[i].0 == 0 && tk(i) == b"use" && !opaque[i] {
            let mut j = i + 1;
            let root = if sym(j, b':') && sym(j + 1, b':') { j + 2 } else { j };
            let from_std = root < toks.len() && matches!(tk(root), b"std" | b"core" | b"alloc");
            let standard_import = (track_file || track_module_path) && from_std && !matches!(tk(root), b"alloc");
            while j < toks.len() && !sym(j, b';') {
                // Only a binding can name a local macro. A path segment in
                // `use std::error::Error` does not import the macro `error!`,
                // nor does a binding of a standard crate's item: `use
                // core::fmt;` beside bitvec's two `macro_rules! fmt`.
                if toks[j].0 == 0 && !sym(j + 1, b':')
                    && !(standard_import && matches!(builtin(tk(j)), Some("file" | "module_path")))
                    && !(from_std && builtin(tk(j)).is_none())
                {
                    used.push(tk(j));
                }
                j += 1;
            }
            i = j;
        }
        i += 1;
    }
    // (one local definition of a standard macro's name (rustc-demangle's `macro_rules! write` in `mod v0`): renamed
    // with the calls in its textual scope, so that a call outside it (`write!` in lib.rs) stays the standard macro)
    let std_shadow = |name: &[u8], ds: &[usize]| {
        ds.len() == 1 && toks[ds[0]].1 < dependency_start && std::str::from_utf8(name).is_ok_and(crate::lexer::is_std_macro)
    };
    let mut dup: HashMap<&[u8], Vec<usize>> = defs.into_iter().filter_map(|(name, (ds, exported))| {
        let track = if builtin(name).is_some() { exported || !used.contains(&name) }
            else { (ds.len() > 1 || std_shadow(name, &ds)) && !exported && !used.contains(&name) };
        track.then_some((name, ds))
    }).collect();
    if dup.is_empty() {
        return None;
    }
    // (the token ranges of the `macro_rules!` bodies: a call in one is resolved where that macro is called, not known
    // here; the definition nearest it is taken (`tuple_impls!`'s `tuple_impl_body!` beside the one of its module))
    let mut in_body = vec![false; toks.len()];
    for i in 0..toks.len().saturating_sub(3) {
        if toks[i].0 == 0 && tk(i) == b"macro_rules" && sym(i + 1, b'!') && toks[i + 2].0 == 0 && (sym(i + 3, b'{') || sym(i + 3, b'(')) {
            let mut d = 0i32;
            let mut j = i + 3;
            while j < toks.len() {
                if sym(j, b'{') || sym(j, b'(') || sym(j, b'[') {
                    d += 1;
                } else if sym(j, b'}') || sym(j, b')') || sym(j, b']') {
                    d -= 1;
                    if d == 0 {
                        break;
                    }
                }
                j += 1;
            }
            for x in &mut in_body[i + 4..j.min(toks.len())] {
                *x = true;
            }
        }
    }
    // (a definition's textual scope: to the end of the block or module around it, and past a `#[macro_use] mod`'s end
    // to its parent's. Outside every definition's scope a call keeps its name: "cannot find macro" as before)
    let mut open: Vec<usize> = vec![];
    let mut encl = vec![usize::MAX; toks.len()];
    let mut close_of = vec![usize::MAX; toks.len()];
    for k in 0..toks.len() {
        encl[k] = open.last().copied().unwrap_or(usize::MAX);
        if sym(k, b'{') {
            open.push(k);
        } else if sym(k, b'}') {
            if let Some(o) = open.pop() {
                close_of[o] = k;
            }
        }
    }
    let macro_use_module = |open: usize| {
        if open < 2 || toks[open - 1].0 != 0 || tk(open - 2) != b"mod" {
            return false;
        }
        let mut before = crate::srcmap::module_attr_start(b, &toks, open - 2);
        while let Some(attribute) = attribute_before(before) {
            if crate::srcmap::is_macro_use_attr(&text[toks[attribute].2..toks[before - 1].1]) {
                return true;
            }
            before = attribute - 1;
        }
        false
    };
    let scope_end = |d: usize| -> usize {
        let mut o = encl[d];
        loop {
            if o == usize::MAX {
                return toks.len();
            }
            // (`#[macro_use] mod m {`: the scope goes on in the parent)
            if macro_use_module(o) {
                o = encl[o];
                continue;
            }
            return if close_of[o] == usize::MAX { toks.len() } else { close_of[o] };
        }
    };
    // A redefinition in the same scope is selected at the invocation's site, even when another macro
    // produces the invocation by substituting a callback's name.
    let mut textual = Vec::new();
    dup.retain(|name, ds| {
        if builtin(name).is_some() {
            // Dependency macros were imported into the root and can be called before their appended definitions.
            ds.retain(|&d| !in_body[d] && toks[d].1 < dependency_start);
            return !ds.is_empty();
        }
        // (in a later round, a name that the expansions define again, each definition for the calls in its textual
        // scope: wide's `impl_formatting_trait!`, which each `define_simd!` call defines and calls, or one in each of
        // the modules the calls give. Bound by scope, under names the text does not have yet, as those of the first
        // round may be)
        if original.is_some() {
            ds.retain(|&d| !in_body[d] && toks[d].1 < dependency_start);
            if ds.len() > 1 {
                textual.push(*name);
                return true;
            }
            return false;
        }
        if ds.iter().any(|&d| toks[d].1 >= dependency_start) {
            // Retain the dependency's original name for its imports and qualified calls.
            // The local definitions shadow it only in their textual scopes.
            ds.retain(|&d| !in_body[d] && toks[d].1 < dependency_start);
            if ds.is_empty() {
                return false;
            }
            textual.push(*name);
            return true;
        }
        let mut scopes: Vec<usize> = ds.iter().filter(|&&d| !in_body[d]).map(|&d| encl[d]).collect();
        scopes.sort_unstable();
        if scopes.windows(2).any(|w| w[0] == w[1]) {
            textual.push(*name);
            ds.retain(|&d| !in_body[d]);
        }
        true
    });
    if dup.is_empty() {
        return None;
    }
    let ends: HashMap<usize, usize> = dup.values().flat_map(|v| v.iter().map(|&d| (d, scope_end(d)))).collect();
    let mut scoped_defs = HashMap::default();
    for (name, defs) in &dup {
        let kind = if let Some(kind) = builtin(name) {
            kind
        } else if textual.contains(name) {
            std::str::from_utf8(name).expect("macro names are UTF-8")
        } else {
            continue;
        };
        for &definition in defs {
            let end = toks.get(ends[&definition]).map_or(text.len(), |t| t.1);
            let index = origins.scoped_bindings.len();
            let name = if exported_builtin.contains(&definition) {
                kind.to_string()
            } else {
                let mut name = format!("{kind}__zm{index}");
                while text.contains(&name) || original.is_some_and(|src| src.contains(&name)) { name.push('_'); }
                name
            };
            origins.scoped_bindings.push((origins.edits.len(), toks[definition].1, end, kind.to_owned(), name));
            scoped_defs.insert(definition, index);
        }
    }
    // (a call has its brackets after the `!`: `m != 0` is a comparison; not a path's last segment `a::name!`)
    let is_call = |k: usize| sym(k + 1, b'!') && (sym(k + 2, b'(') || sym(k + 2, b'[') || sym(k + 2, b'{')) && !(k >= 1 && sym(k - 1, b':'));
    // (the block / module a definition is in contains k, up to the definition's scope's end)
    let in_region = |d: usize, k: usize| (encl[d] == usize::MAX || encl[d] < k) && k < ends[&d];
    // (a call in a macro body that no definition's block contains (`invoke!` at the top calling the `pick!` that
    // `mod a` and `mod b` each define) is resolved where `invoke!` is called, which this pass does not know: the
    // name keeps its definitions' names, as before)
    let mut unknown: Vec<&[u8]> = vec![];
    for k in 0..toks.len() {
        if in_body[k] && toks[k].0 == 0 && !opaque[k] && is_call(k) {
            if let Some(ds) = dup.get(tk(k)) {
                if builtin(tk(k)).is_none() && !textual.contains(&tk(k))
                    && !ds.iter().any(|&d| in_region(d, k)) && !unknown.contains(&tk(k))
                {
                    unknown.push(tk(k));
                }
            }
        }
    }
    dup.retain(|n, _| !unknown.contains(n));
    if dup.is_empty() {
        return None;
    }
    // A forwarded identifier can become a macro call after the original calls have been rewritten.
    // Keep the names and regions of the definitions renamed in separate scopes too.
    for (name, definitions) in &dup {
        if builtin(name).is_some() || textual.contains(name) {
            continue;
        }
        let name = std::str::from_utf8(name).expect("macro names are UTF-8");
        for (index, &definition) in definitions.iter().enumerate().filter(|(_, definition)| !in_body[**definition]) {
            let end = toks.get(ends[&definition]).map_or(text.len(), |token| token.1);
            origins.scoped_bindings.push((origins.edits.len(), toks[definition].1, end, name.to_owned(), format!("{name}__zm{index}")));
        }
    }
    let mut out = String::with_capacity(text.len() + 64);
    let mut last = 0;
    for k in 0..toks.len() {
        if toks[k].0 != 0 || opaque[k] {
            continue;
        }
        let Some(ds) = dup.get(tk(k)) else { continue };
        // (a definition's name, or a call `name!`, not a path's last segment `a::name!`)
        if exported_builtin.contains(&k) { continue; }
        let is_def = ds.contains(&k);
        let is_call = is_call(k);
        if !is_def && (!is_call || builtin(tk(k)).is_some() || textual.contains(&tk(k))) {
            continue;
        }
        let n = if is_def {
            ds.iter().position(|&d| d == k)
        } else if in_body[k] {
            (0..ds.len()).filter(|&n| in_region(ds[n], k)).min_by_key(|&n| ds[n].abs_diff(k))
        } else {
            ds.iter().rposition(|&d| d <= k && k < ends[&d])
        };
        let Some(n) = n else { continue };
        out.push_str(&text[last..toks[k].1]);
        let start = out.len();
        if let Some(&index) = scoped_defs.get(&k) {
            out.push_str(&origins.scoped_bindings[index].4);
        } else {
            out.push_str(&format!("{}__zm{}", String::from_utf8_lossy(tk(k)), n));
        }
        origins.record(start, tk(k).len(), out.len() - start);
        last = toks[k].2;
    }
    out.push_str(&text[last..]);
    Some(out)
}

pub fn expand_cfg(src: &str, cfg: Option<&crate::cfg::CfgSet>) -> Result<Option<String>, String> {
    expand_with(src, cfg, &[])
}

/// A name that can be a segment of a path (`crate`, `self`, `super`, `Self` and identifiers, no other keyword): a
/// macro call's path stops at `return ::pm::m!()`'s `return`
fn path_seg(t: &[u8]) -> bool {
    !matches!(
        t,
        b"return" | b"break" | b"continue" | b"in" | b"as" | b"let" | b"mut" | b"ref" | b"move" | b"if" | b"else" | b"match" | b"while" | b"for"
            | b"loop" | b"fn" | b"pub" | b"unsafe" | b"async" | b"await" | b"dyn" | b"impl" | b"where" | b"use" | b"const" | b"static" | b"struct"
            | b"enum" | b"type" | b"mod" | b"trait" | b"box" | b"yield" | b"extern"
    )
}

/// Whether the path of the macro call at toks[i] (its name) starts from `core`, `std` or `alloc`: `::core::assert!`,
/// `std::println!`
fn std_path(b: &[u8], toks: &[(u8, usize, usize)], i: usize) -> bool {
    let tk = |k: usize| -> &[u8] { &b[toks[k].1..toks[k].2] };
    let colons = |k: usize| toks[k].0 == 1 && b[toks[k].1] == b':' && toks[k + 1].0 == 1 && b[toks[k + 1].1] == b':';
    let mut k = i;
    // (a label is no segment: `break 'a ::std::m!()`)
    while k >= 3 && toks[k - 3].0 == 0 && path_seg(tk(k - 3)) && colons(k - 2) && !(toks[k - 3].1 > 0 && b[toks[k - 3].1 - 1] == b'\'') {
        k -= 3;
    }
    k < i && matches!(tk(k), b"core" | b"std" | b"alloc")
}

/// Macro imports with token spans for their lexical scopes.
#[derive(Default)]
struct MacroAliases<'a> {
    names: HashMap<String, Vec<MacroImport<'a>>>,
    has_local: bool,
    root: usize,
    modules: Vec<(usize, usize)>,
    standard_named_modules: Vec<(&'a str, usize, usize, usize)>,
    module_macros: Option<Box<ModuleMacros<'a>>>,
}

struct ModuleMacros<'a> {
    paths: HashMap<(usize, &'a str), usize>,
    exports: HashMap<usize, HashMap<String, &'a str>>,
    imports: HashMap<String, Vec<ModuleImport<'a>>>,
    self_aliases: Vec<&'a str>,
    root_exports: &'a [String],
    dependencies: Option<&'a DependencyMacroRoutes<'a>>,
}

impl ModuleMacros<'_> {
    fn may_emit_call(&self, text: &str) -> bool {
        if !text.as_bytes().contains(&b'!') || !text.contains("::") {
            return false;
        }
        self.exports.values().any(|aliases| aliases.keys().any(|name| text.contains(name.as_str())))
            || self.dependencies.is_some_and(|dependencies| {
                dependencies.values().flat_map(|modules| modules.values())
                    .any(|aliases| aliases.keys().any(|name| text.contains(name)))
            })
    }
}

#[derive(PartialEq)]
struct ModuleImport<'a> {
    start: usize,
    end: usize,
    owner: usize,
    target: ImportedMacroModule<'a>,
}

enum ImportedMacroModule<'a> {
    Local(usize),
    Dependency { modules: &'a DependencyMacroModules<'a>, path: String },
}

impl PartialEq for ImportedMacroModule<'_> {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Local(left), Self::Local(right)) => left == right,
            (Self::Dependency { modules: left, path: left_path }, Self::Dependency { modules: right, path: right_path }) => {
                std::ptr::eq(*left, *right) && left_path == right_path
            }
            _ => false,
        }
    }
}

struct MacroImport<'a> {
    start: usize,
    end: usize,
    target: &'a str,
    standard_root: Option<&'a str>,
    absolute: bool,
    public: bool,
    glob: bool,
    module: usize,
}

struct ExportedMacroImport<'a> {
    start: usize,
    end: usize,
    module: usize,
    public: bool,
    absolute: bool,
    module_only: bool,
    path: Vec<String>,
    alias: String,
    local_target: Option<&'a str>,
}

#[derive(Clone, Copy)]
struct LocalMacroSources<'a> {
    macros: &'a LocalMacros,
    edits: &'a [(usize, usize, usize)],
}

impl<'a> LocalMacroSources<'a> {
    fn prefer_rules(self, alias: &str, offset: usize, imported: &str, qualified: bool) -> Option<&'a std::rc::Rc<[Rule]>> {
        let rules = self.macros.get(imported)?;
        // A textual definition visible at an unqualified call shadows its import.
        if !qualified
            && let Some(key) = self.macros.target(alias, offset, self.edits)
            && let Some(local) = self.macros.get(key)
        {
            return Some(local);
        }
        Some(rules)
    }
}

#[derive(Clone, Copy)]
enum MacroSources<'a> {
    Exported {
        names: &'a [String],
        dependencies: Option<&'a DependencyMacroRoutes<'a>>,
        public_only: bool,
        local: Option<LocalMacroSources<'a>>,
    },
    Standard(&'a [&'a str]),
    Derive,
}

type MacroModuleExports<'a> = HashMap<&'a str, String>;
type DependencyMacroModules<'a> = HashMap<String, MacroModuleExports<'a>>;
type DependencyMacroRoutes<'a> = HashMap<&'a str, DependencyMacroModules<'a>>;

impl<'a> MacroAliases<'a> {
    fn new(text: &'a str, toks: &[(u8, usize, usize)], close: &[usize], crate_module: Option<&str>, sources: MacroSources<'a>) -> Self {
        Self::from_sites(text, toks, close, crate_module, sources, None)
    }

    fn from_sites(
        text: &'a str, toks: &[(u8, usize, usize)], close: &[usize], crate_module: Option<&str>, sources: MacroSources<'a>,
        mut sites: Option<&[usize]>,
    ) -> Self {
        let tk = |k: usize| toks.get(k).map_or("", |&(_, a, e)| &text[a..e]);
        let ident = |k: usize| toks.get(k).is_some_and(|t| t.0 == 0);
        let mut aliases = Self::default();
        let (start, end) = match crate_module {
            Some(name) if tk(0) == "pub" && tk(1) == "mod" && tk(2) == name && tk(3) == "{" && close[3] != usize::MAX => (4, close[3]),
            Some(_) => return aliases,
            None => (0, toks.len()),
        };
        aliases.root = start;
        // Each group also records the start of its enclosing module. A `use`
        // in a macro's delimited arguments cannot affect the caller's scope.
        let mut scopes = vec![(start, end, start)];
        let mut module_paths = HashMap::default();
        let mut module_parents = HashMap::default();
        let mut exported_imports = Vec::new();
        let bytes = text.as_bytes();
        let mut self_aliases = Vec::new();
        let mut k = start;
        while k < end {
            if let Some(remaining) = &mut sites {
                // A use tree can advance k past several entries at once.
                while remaining.first().is_some_and(|&i| i < k) {
                    *remaining = &remaining[1..];
                }
                let Some((&site, rest)) = remaining.split_first() else { break };
                if site >= end { break; }
                k = site;
                *remaining = rest;
            }
            // (only an opening bracket, `use` or `extern` does anything: the others are passed over in a tight loop.
            // The scopes a token ends are popped at the next one that does something: the same ones, as their ends only
            // grow toward the top)
            let (_, a, e) = toks[k];
            if !match e - a {
                1 => matches!(bytes[a], b'{' | b'(' | b'['),
                3 => &bytes[a..e] == b"use",
                6 => &bytes[a..e] == b"extern",
                _ => false,
            } {
                k += 1;
                continue;
            }
            while scopes.last().is_some_and(|s| k >= s.1) {
                scopes.pop();
            }
            let (start, end, module) = *scopes.last().expect("token in crate root");
            let token = tk(k);
            if matches!(token, "extern" | "use") && start == aliases.root && matches!(sources, MacroSources::Exported { .. }) {
                // Cfg stripping lowers `extern crate self as name;` to `use self as name;`.
                let alias = if token == "extern" && tk(k + 1) == "crate"
                    && let Some((name, Some(alias), _)) = crate::cfg::extern_crate_names(text.as_bytes(), toks, k)
                    && tk(name) == "self"
                {
                    Some(tk(alias))
                } else if token == "use" && tk(k + 1) == "self" && tk(k + 2) == "as"
                    && ident(k + 3) && tk(k + 4) == ";"
                {
                    Some(tk(k + 3))
                } else {
                    None
                };
                if let Some(alias) = alias.filter(|&name| name != "_") {
                    self_aliases.push(alias);
                }
            }
            if matches!(token, "{" | "(" | "[") && close[k] != usize::MAX {
                let module = if token == "{" && k >= 2 && tk(k - 2) == "mod" && ident(k - 1) {
                    aliases.modules.push((k + 1, close[k]));
                    if matches!(sources, MacroSources::Exported { .. }) {
                        module_paths.insert((module, tk(k - 1)), k + 1);
                        module_parents.insert(k + 1, module);
                    }
                    if matches!(sources, MacroSources::Standard(_)) && standard_crate(tk(k - 1)) {
                        aliases.standard_named_modules.push((tk(k - 1), start, end, k + 1));
                    }
                    k + 1
                } else {
                    module
                };
                scopes.push((k + 1, close[k], module));
            }
            if token == "use" {
                let public = k.checked_sub(1).is_some_and(|before| {
                    tk(before) == "pub" || (tk(before) == ")" && (0..before).rev().find(|&open| close[open] == before)
                        .and_then(|open| open.checked_sub(1)).is_some_and(|i| tk(i) == "pub"))
                });
                if matches!(sources, MacroSources::Derive) && tk(k + 1) == "derive"
                    && tk(k + 2) == "as" && ident(k + 3) && tk(k + 4) == ";"
                {
                    aliases.names.entry(tk(k + 3).into()).or_default().push(MacroImport {
                        start, end, target: "derive", standard_root: None, glob: false, absolute: false, public, module
                    });
                }
                if let MacroSources::Exported { public_only, local, .. } = sources {
                    let mut semi = k + 1;
                    while semi < end && tk(semi) != ";" {
                        semi = if close[semi] != usize::MAX { close[semi] + 1 } else { semi + 1 };
                    }
                    if semi < end && (!public_only || k > 0 && tk(k - 1) == "pub") {
                        let mut paths = Vec::new();
                        let mut flags = Vec::new();
                        crate::lexer::use_walk_leaves(toks, text.as_bytes(), k + 1, semi, vec![], false, &mut paths,
                            &mut |index, module_only, absolute| {
                                if module_only || absolute {
                                    flags.push((index, module_only, absolute));
                                }
                            });
                        let mut flags = flags.into_iter().peekable();
                        for (index, (path, alias)) in paths.into_iter().enumerate() {
                            let (module_only, absolute) = flags.next_if(|&(i, _, _)| i == index)
                                .map_or((false, false), |(_, module_only, absolute)| (module_only, absolute));
                            let path = path.into_iter().map(String::from_utf8).collect::<Result<Vec<_>, _>>();
                            if let (Ok(path), Ok(alias)) = (path, String::from_utf8(alias))
                                && alias != "_"
                            {
                                let local_target = match (&path[..], local) {
                                    ([name], Some(local)) if !absolute && !module_only && alias != "*" => {
                                        local.macros.target(name, toks[k].1, local.edits)
                                    }
                                    _ => None,
                                };
                                exported_imports.push(ExportedMacroImport { start, end, module, public, absolute, module_only, path, alias, local_target });
                            }
                        }
                        k = semi + 1;
                        continue;
                    }
                }
                let mut root = k + 1;
                let absolute = matches!(sources, MacroSources::Standard(_)) && tk(root) == ":" && tk(root + 1) == ":";
                if absolute {
                    root += 2;
                }
                let local = matches!(sources, MacroSources::Standard(_)) && standard_crate(tk(root));
                if !local || tk(root + 1) != ":" || tk(root + 2) != ":" {
                    k += 1;
                    continue;
                }
                let mut add = |name: usize, terminators: &[&str]| {
                    let macro_name = tk(name);
                    // Types and values can share an imported name with a macro.
                    let alias = if tk(name + 1) == "as" && ident(name + 2) && terminators.contains(&tk(name + 3)) {
                        tk(name + 2)
                    } else if terminators.contains(&tk(name + 1)) {
                        macro_name
                    } else {
                        return;
                    };
                    let standard_root = match sources {
                        // An import under its original name still shadows an enclosing alias.
                        MacroSources::Standard(standard) if standard.contains(&macro_name) && alias != "_" => Some(tk(root)),
                        _ => return,
                    };
                    aliases.names.entry(alias.to_string()).or_default().push(MacroImport { start, end, target: macro_name, standard_root, absolute, public, module, glob: false });
                };
                let mut add_path = |item, terminators: &[&str]| {
                    if matches!(tk(root), "core" | "std") && tk(item) == "pin"
                        && tk(item + 1) == ":" && tk(item + 2) == ":"
                    {
                        let leaf = item + 3;
                        if tk(leaf) == "pin" {
                            add(leaf, terminators);
                        } else if tk(leaf) == "{" && close[leaf] != usize::MAX {
                            let mut entry = leaf + 1;
                            while entry < close[leaf] {
                                if tk(entry) == "pin" {
                                    add(entry, &[",", "}"]);
                                }
                                while entry < close[leaf] && tk(entry) != "," {
                                    entry += 1;
                                }
                                entry += 1;
                            }
                        }
                    } else if tk(item) != "pin" {
                        add(item, terminators);
                    }
                };
                let item = root + 3;
                if tk(item) == "{" && close[item] != usize::MAX {
                    let end = close[item];
                    let mut entry = item + 1;
                    while entry < end {
                        add_path(entry, &[",", "}"]);
                        while entry < end && tk(entry) != "," {
                            entry = if close[entry] == usize::MAX { entry + 1 } else { close[entry] + 1 };
                        }
                        entry += 1;
                    }
                    k = end + 1;
                    continue;
                }
                add_path(item, &[";"]);
            }
            k += 1;
        }
        if let MacroSources::Exported { names, dependencies, .. } = sources {
            aliases.resolve_exported(names, &exported_imports, module_paths, &module_parents, self_aliases, dependencies);
        }
        aliases
    }

    fn resolve_exported(
        &mut self, exported: &'a [String], imports: &[ExportedMacroImport<'a>],
        modules: HashMap<(usize, &'a str), usize>, parents: &HashMap<usize, usize>,
        self_aliases: Vec<&'a str>,
        dependencies: Option<&'a DependencyMacroRoutes<'a>>,
    ) {
        let root = self.root;
        // Each pass resolves imports against the previous pass's module exports.
        // Named imports shadow a glob, and different glob targets are ambiguous.
        let mut prior: HashMap<usize, HashMap<String, &'a str>> = HashMap::default();
        // Private local macro aliases can feed another import in this
        // scope. They must not become exports of the module.
        let mut local_prior = HashMap::default();
        let mut module_imports: HashMap<String, Vec<ModuleImport<'_>>> = HashMap::default();
        let mut follow_modules = !self_aliases.is_empty();
        for pass in 0..=imports.len() {
            let mut next: HashMap<usize, HashMap<String, (Option<&'a str>, bool)>> = HashMap::default();
            let mut next_module_imports: HashMap<String, Vec<ModuleImport<'_>>> = HashMap::default();
            let mut bindings = Vec::new();
            let mut local_next = HashMap::default();
            for import in imports {
                let glob = import.alias == "*";
                let (name, path) = if glob {
                    ("*", import.path.as_slice())
                } else if let Some((name, path)) = import.path.split_last() {
                    (name.as_str(), path)
                } else {
                    continue;
                };
                let original_path = path;
                let mut start = import.module;
                let mut path = path;
                let self_alias = path.first().filter(|name| self_aliases.contains(&name.as_str())
                    && (import.absolute || !modules.contains_key(&(start, name.as_str()))));
                // A crate alias can also be the root of a second import.
                let shadow = path.first().filter(|name| follow_modules && !import.absolute && **name != import.alias)
                    .and_then(|name| module_imports.get(name))
                    .into_iter().flatten()
                    .filter(|entry| entry.owner == import.module && entry.start <= import.start && import.start < entry.end
                        && (self_alias.is_some() || matches!(entry.target, ImportedMacroModule::Dependency { .. })))
                    .max_by_key(|entry| entry.start).map(|entry| &entry.target);
                let through_self_alias = self_alias.is_some() && shadow.is_none();
                if let Some(ImportedMacroModule::Local(module)) = shadow {
                    start = *module;
                    path = &path[1..];
                } else if through_self_alias || path.first().is_some_and(|p| p == "crate") {
                    start = root;
                    path = &path[1..];
                } else if path.first().is_some_and(|p| p == "self") {
                    path = &path[1..];
                } else if path.is_empty() {
                    start = root;
                } else {
                    while path.first().is_some_and(|p| p == "super") {
                        start = parents.get(&start).copied().unwrap_or(usize::MAX);
                        path = &path[1..];
                    }
                }
                let from = (!import.absolute || through_self_alias) && !matches!(shadow, Some(ImportedMacroModule::Dependency { .. }));
                let from = from
                    .then(|| path.iter().try_fold(start, |at, p| modules.get(&(at, p.as_str())).copied())).flatten();
                let dependency_path = |segments: &[String]| {
                    let (root, tail) = segments.split_first()?;
                    match shadow {
                        Some(ImportedMacroModule::Dependency { modules, path }) => {
                            let mut nested = path.clone();
                            for part in tail {
                                if !nested.is_empty() { nested.push_str("::"); }
                                nested.push_str(part);
                            }
                            Some((*modules, nested))
                        }
                        Some(ImportedMacroModule::Local(_)) => None,
                        None if !through_self_alias => Some((dependencies?.get(root.as_str())?, tail.join("::"))),
                        None => None,
                    }
                };
                if (pass == 0 || follow_modules) && !glob {
                    let local = from.and_then(|from| modules.get(&(from, name))).copied().map(ImportedMacroModule::Local);
                    let target = local.or_else(|| {
                        if from.is_some() && import.path.len() > 1 {
                            return None;
                        }
                        let (modules, path) = dependency_path(&import.path)?;
                        let has_exports = path.is_empty() || modules.contains_key(&path) || modules.keys().any(|export| {
                            export.strip_prefix(&path).is_some_and(|suffix| suffix.starts_with("::"))
                        });
                        has_exports.then_some(ImportedMacroModule::Dependency { modules, path })
                    });
                    if let Some(target) = target {
                        follow_modules |= matches!(target, ImportedMacroModule::Dependency { .. });
                        next_module_imports.entry(import.alias.clone()).or_default().push(ModuleImport {
                            start: import.start, end: import.end, owner: import.module, target,
                        });
                    }
                }
                // `use module::{self}` imports only the type namespace of the module.
                if import.module_only {
                    continue;
                }
                let mut add = |alias: &str, target| {
                    bindings.push((alias.to_string(), target, import, glob));
                    if import.public && import.module == import.start {
                        let entries = next.entry(import.module).or_default();
                        let binding = entries.entry(alias.to_string()).or_insert((Some(target), glob));
                        if binding.1 && !glob {
                            *binding = (Some(target), false);
                        } else if binding.1 == glob && binding.0 != Some(target) {
                            binding.0 = None;
                        }
                    }
                };
                let local = import.local_target.or_else(|| {
                    if !import.absolute && !import.module_only && !glob && import.path.len() == 1 && !local_prior.is_empty() {
                        local_prior.get(&(import.start, name)).copied().flatten()
                    } else { None }
                });
                if let Some(target) = local {
                    let slot = local_next.entry((import.start, import.alias.as_str())).or_insert(Some(target));
                    if *slot != Some(target) { *slot = None; }
                    add(&import.alias, target);
                } else if let Some(from) = from {
                    if glob {
                        for (alias, &target) in prior.get(&from).into_iter().flatten() {
                            add(alias, target);
                        }
                    } else if let Some(target) = (from == root).then(|| exported.iter().find(|n| n.as_str() == name)).flatten() {
                        add(&import.alias, target.as_str());
                    } else if let Some(&target) = prior.get(&from).and_then(|module| module.get(name)) {
                        add(&import.alias, target);
                    }
                } else if let Some((modules, path)) = dependency_path(original_path)
                    && let Some(routes) = modules.get(&path)
                {
                    if glob {
                        for (alias, target) in routes {
                            add(alias, target.as_str());
                        }
                    } else if let Some(target) = routes.get(name) {
                        add(&import.alias, target.as_str());
                    }
                }
            }
            let next = next.into_iter().map(|(m, es)| {
                (m, es.into_iter().filter_map(|(alias, (t, _))| t.map(|t| (alias, t))).collect())
            }).collect();
            // A module import can supply or shadow the root of another import.
            let modules_stable = !follow_modules || next_module_imports == module_imports;
            if pass == 0 || follow_modules {
                module_imports = next_module_imports;
            }
            if next == prior && modules_stable && local_prior == local_next {
                if !prior.is_empty() || dependencies.is_some() || !self_aliases.is_empty() {
                    self.module_macros = Some(Box::new(ModuleMacros {
                        paths: modules, exports: prior, imports: module_imports, self_aliases,
                        root_exports: exported, dependencies,
                    }));
                }
                for (alias, target, import, glob) in &bindings {
                    if bindings.iter().any(|(n, t, item, g)| n == alias && item.start == import.start
                        && (*glob && !g || glob == g && t != target))
                    {
                        continue;
                    }
                    self.has_local |= target.starts_with('\0');
                    self.names.entry(alias.clone()).or_default().push(MacroImport {
                        start: import.start, end: import.end, target, standard_root: None,
                        absolute: false, public: import.public, module: import.module, glob: *glob,
                    });
                }
                break;
            }
            local_prior = local_next;
            prior = next;
        }
    }

    #[cold]
    #[inline(never)]
    fn exported_module_call(
        &self, macros: &ModuleMacros<'a>, call: usize, token: impl Fn(usize) -> &'a str, ident: impl Fn(usize) -> bool,
    ) -> Option<&'a str> {
        let colons = |index| index >= 2 && token(index - 2) == ":" && token(index - 1) == ":";
        if !colons(call) { return None; }
        let mut start = call;
        while start >= 3 && colons(start) && ident(start - 3) && path_seg(token(start - 3).as_bytes()) {
            start -= 3;
        }
        let mut parts = (start..call).step_by(3).map(&token).peekable();
        let mut scopes = self.modules.iter().rev().filter(|&&(start, end)| start <= call && call < end);
        let current = scopes.next().map_or(self.root, |&(start, _)| start);
        let mut owner = current;
        let mut through_self_alias = false;
        match parts.peek().copied()? {
            "crate" => {
                owner = self.root;
                parts.next();
            }
            "self" => { parts.next(); }
            "super" => {
                while parts.peek() == Some(&"super") {
                    if owner == self.root { return None; }
                    owner = scopes.next().map_or(self.root, |&(start, _)| start);
                    parts.next();
                }
            }
            name => {
                let absolute = colons(start);
                let self_alias = macros.self_aliases.contains(&name);
                if let Some(import) = macros.imports.get(name).into_iter().flatten()
                    .filter(|entry| (!absolute || !self_alias && matches!(entry.target, ImportedMacroModule::Local(_)))
                        && entry.owner == current && entry.start <= call && call < entry.end)
                    .max_by_key(|entry| entry.start)
                {
                    parts.next();
                    match &import.target {
                        ImportedMacroModule::Local(module) => owner = *module,
                        ImportedMacroModule::Dependency { modules, path } => {
                            if parts.peek().is_none() {
                                return modules.get(path)?.get(token(call)).map(String::as_str);
                            }
                            let mut nested = path.clone();
                            for part in parts {
                                if !nested.is_empty() { nested.push_str("::"); }
                                nested.push_str(part);
                            }
                            return modules.get(&nested)?.get(token(call)).map(String::as_str);
                        }
                    }
                } else if absolute || !macros.paths.contains_key(&(current, name)) {
                    if self_alias {
                        owner = self.root;
                        through_self_alias = true;
                        parts.next();
                    } else if let Some(target) = macros.dependencies.and_then(|dependencies| dependencies.get(name))
                        .and_then(|routes| routes.get(&parts.clone().skip(1).collect::<Vec<_>>().join("::")))
                        .and_then(|routes| routes.get(token(call)))
                    {
                        return Some(target.as_str());
                    }
                }
            }
        }
        let module = parts.try_fold(owner, |owner, part| macros.paths.get(&(owner, part)).copied())?;
        let name = token(call);
        macros.exports.get(&module).and_then(|exports| exports.get(name)).copied().or_else(|| {
            if through_self_alias && module == self.root {
                return macros.root_exports.iter().find(|export| export.as_str() == name).map(String::as_str);
            }
            None
        })
    }

    fn binding(&self, name: &str, call: usize, qualifier: Option<&str>) -> Option<&MacroImport<'a>> {
        let imports = self.names.get(name)?;
        if qualifier == Some("crate") {
            return imports.iter().find(|imp| imp.start == self.root);
        }
        let mut parents = self.modules.iter().rev().filter(|&&(a, e)| a <= call && call < e);
        let module = parents.next().map_or(self.root, |&(a, _)| a);
        let parent = parents.next().map_or(self.root, |&(a, _)| a);
        let in_scope = |imp: &&MacroImport<'_>| match qualifier {
            None => module <= imp.start && imp.start <= call && call < imp.end,
            Some("self") => imp.start == module,
            Some("super") => module != self.root && imp.start == parent,
            _ => false,
        };
        imports.iter().filter(in_scope).max_by_key(|imp| imp.start)
    }

    fn has_local_alias(&self, name: &str) -> bool {
        self.has_local && self.names.get(name).is_some_and(|imports| imports.iter().any(|import| import.target.starts_with('\0')))
    }

    fn standard_call(&self, at: usize, token: impl Fn(usize) -> &'a str) -> Option<(usize, &'a str, &'a str)> {
        if self.names.is_empty() {
            return None;
        }
        let colons = |k: usize| k >= 2 && token(k - 2) == ":" && token(k - 1) == ":";
        let (start, qualifier) = if !colons(at) {
            (at, None)
        } else if at >= 3 && !colons(at - 3) && matches!(token(at - 3), "self" | "super" | "crate") {
            (at - 3, Some(token(at - 3)))
        } else {
            return None;
        };
        let binding = self.binding(token(at), at, qualifier)?;
        let (root, target) = self.standard_source(binding)?;
        Some((start, root, target))
    }

    /// Follow re-exports from a source module that shadows an external crate.
    fn standard_source<'b>(&'b self, mut binding: &'b MacroImport<'a>) -> Option<(&'a str, &'a str)> {
        let mut visited = Vec::new();
        loop {
            let root = binding.standard_root?;
            let local = (!binding.absolute).then(|| {
                self.standard_named_modules.iter()
                    .filter(|&&(name, start, end, _)| name == root && binding.module <= start && start <= binding.start && binding.start < end)
                    .max_by_key(|&&(_, start, _, _)| start)
            }).flatten();
            let Some(&(_, _, _, module)) = local else { return Some((root, binding.target)) };
            if visited.contains(&(module, binding.target)) {
                return None;
            }
            visited.push((module, binding.target));
            binding = self.names.get(binding.target)?.iter().find(|imp| imp.start == module && imp.public)?;
        }
    }
}

/// Routes to this crate's exported macro_rules definitions by their original names and re-exports.
pub fn exported_macro_aliases(source: &str, crate_module: &str, definitions: &str) -> Vec<(Vec<String>, String)> {
    if definitions.is_empty() {
        return Vec::new();
    }
    let tokens = crate::lexer::tokenize(definitions.as_bytes());
    let (close, _) = bracket_tables::<false>(definitions.as_bytes(), &tokens);
    let mut names = Vec::new();
    let mut i = 0;
    while i + 3 < tokens.len() && close[i + 3] != usize::MAX {
        names.push(definitions[tokens[i + 2].1..tokens[i + 2].2].to_string());
        i = close[i + 3] + 1;
    }
    let mut aliases: Vec<_> = names.iter().map(|name| (vec![name.clone()], name.clone())).collect();
    if !source.contains("use") {
        return aliases;
    }
    let tokens = crate::lexer::tokenize(source.as_bytes());
    let (close, _) = bracket_tables::<false>(source.as_bytes(), &tokens);
    let scope = MacroAliases::new(source, &tokens, &close, Some(crate_module), MacroSources::Exported {
        names: &names, dependencies: None, public_only: true, local: None,
    });
    let Some(modules) = scope.module_macros.as_deref() else {
        return aliases;
    };
    let mut visible = HashMap::default();
    visible.insert(scope.root, Vec::<String>::new());
    let mut paths: Vec<_> = modules.paths.iter().collect();
    paths.sort_by_key(|(_, start)| **start);
    for (&(parent, name), &start) in paths {
        if let Some(&(_, begin, end)) = start.checked_sub(4).and_then(|index| tokens.get(index))
            && &source[begin..end] == "pub"
            && let Some(path) = visible.get(&parent)
        {
            let mut path = path.clone();
            path.push(name.to_string());
            visible.insert(start, path);
        }
    }
    for (&module, exports) in &modules.exports {
        let Some(path) = visible.get(&module) else { continue };
        for (alias, target) in exports {
            if path.is_empty() && alias == target { continue; }
            let mut path = path.clone();
            path.push(alias.clone());
            aliases.push((path, target.to_string()));
        }
    }
    aliases.sort();
    aliases
}

/// Whether ranges given from the back of a text (each starting at or before the one before it) overlap
fn overlap_from_back(ranges: impl Iterator<Item = (usize, usize)>) -> bool {
    let mut before = usize::MAX;
    for (a, e) in ranges {
        if e > before || a > before {
            return true;
        }
        before = a;
    }
    false
}

/// Edits of the text (the range each replaces and its new text) given from its back, made in one pass. Made one by
/// one, each moved the whole text after it: an expansion round of a big crate made tens of thousands of them, which
/// was most of the time of a build that expands its dependencies' macros. The loops above make the edits in place
/// themselves when theirs overlap (overlap_from_back), as before. Edits that move less than the whole text in place
/// (each moves the text after it; building the text anew copies all of it) are still made in place: the few edits
/// near its end of most rounds of a small crate
/// The tokens of `text` once splice_from_back has made its `edits` (from the back, none over another), from its tokens
/// now (`toks`): each replacement's own, in its place, and the others moved by what the edits before them changed. None
/// where an edit does not start and end at tokens' edges, or where a replacement's first or last byte and the byte
/// beside it may be one token (`1` before `u32`, `r` before `"`, `/` before `/`): the text is tokenized again
fn spliced_tokens(text: &[u8], toks: &[(u8, usize, usize)], edits: &[(usize, usize, String)]) -> Option<Vec<(u8, usize, usize)>> {
    // (a byte no token goes on past: tokens are a byte's symbol, an identifier, a literal)
    let apart = |c: u8| c.is_ascii_whitespace() || matches!(c, b'(' | b')' | b'{' | b'}' | b'[' | b']' | b',' | b';');
    let mut out = Vec::with_capacity(toks.len() + toks.len() / 8);
    let (mut k, mut delta) = (0usize, 0isize);
    let moved = |t: (u8, usize, usize), d: isize| (t.0, (t.1 as isize + d) as usize, (t.2 as isize + d) as usize);
    for (a, e, r) in edits.iter().rev() {
        let (a, e, r) = (*a, *e, r.as_bytes());
        if a == 0 || e <= a {
            return None;
        }
        // Tokens are ordered and disjoint. An exact start at a also
        // excludes an edit that cuts through the previous token.
        let start = k + toks[k..].partition_point(|t| t.1 < a);
        if toks.get(start)?.1 != a {
            return None;
        }
        if delta == 0 {
            out.extend_from_slice(&toks[k..start]);
        } else {
            out.extend(toks[k..start].iter().map(|&t| moved(t, delta)));
        }
        k = start;
        let mut end = a;
        while k < toks.len() && toks[k].1 < e {
            end = toks[k].2;
            k += 1;
        }
        let (left, right) = (text[a - 1], text.get(e).copied());
        let joins = match (r.first(), r.last()) {
            (Some(&first), Some(&last)) => !(apart(left) || apart(first)) || !(right.is_none_or(apart) || apart(last)),
            _ => !(apart(left) || right.is_none_or(apart)),
        };
        if end != e || joins {
            return None;
        }
        let at = (a as isize + delta) as usize;
        crate::lexer::append_tokens(r, at, &mut out);
        delta += r.len() as isize - (e - a) as isize;
    }
    out.extend(toks[k..].iter().map(|&t| moved(t, delta)));
    Some(out)
}

fn splice_from_back(text: &mut String, edits: Vec<(usize, usize, String)>) {
    let moved = edits.iter().map(|(_, e, _)| text.len() - e).fold(0usize, usize::saturating_add);
    if moved <= text.len() {
        for (a, e, r) in edits {
            text.replace_range(a..e, &r);
        }
        return;
    }
    let len = edits.iter().fold(text.len(), |n, (a, e, r)| n - (e - a) + r.len());
    let mut out = String::with_capacity(len);
    let mut at = 0;
    for (a, e, r) in edits.iter().rev() {
        out.push_str(&text[at..*a]);
        out.push_str(r);
        at = *e;
    }
    out.push_str(&text[at..]);
    *text = out;
}

/// The outermost attribute and derive uses of the text, expanded (crate::pm::expand_items) and put in its place with
/// as many lines as they had; the definitions' places (textual scope) move with the text. Whether one ran
fn pm_items(
    text: &mut String, source: &str, pms: &[crate::pm::Lib], env: &[(String, String)], cfg: Option<&crate::cfg::CfgSet>,
    first: &mut HashMap<String, usize>, origins: &mut ExpansionOrigins, tokens: Option<&[(u8, usize, usize)]>,
) -> Result<bool, String> {
    // (the items before the dependencies' macros, with the scope their uses add (pm::tail_uses): the macros' text,
    // which no round changes, is not read again each round)
    let diagnostic = |offset: usize, message: &str| origins.proc_diagnostic(source, text, offset, message);
    let tail = memchr::memmem::find(text.as_bytes(), DEP_MACROS_MARKER.as_bytes()).and_then(|m| Some((m, crate::pm::tail_uses(&text[m..])?)));
    let preps = match &tail {
        Some((m, uses)) => {
            // The dependency marker starts with a newline. Keep complete
            // tokens before it unless a literal straddles the boundary.
            let prefix = tokens.and_then(|all| {
                let end = all.partition_point(|t| t.1 < *m);
                let prefix = &all[..end];
                prefix.last().is_none_or(|t| t.2 <= *m).then_some(prefix)
            });
            crate::pm::expand_items_spanned(&text[..*m], pms, env, Some(uses), prefix, diagnostic)?
        }
        None => crate::pm::expand_items_spanned(text, pms, env, None, tokens, diagnostic)?,
    };
    if preps.is_empty() {
        return Ok(false);
    }
    let one_pass = !overlap_from_back(preps.iter().rev().map(|p| (p.start, p.end)));
    let mut edits = Vec::new();
    for item in preps.into_iter().rev() {
        let (a, e, mut r) = (item.start, item.end, item.text);
        let nl = text[a..e].bytes().filter(|&c| c == b'\n').count();
        for _ in 0..nl {
            r.push('\n');
        }
        let (old_len, new_len) = (e - a, r.len());
        origins.record_proc_inputs(item.origins);
        origins.record(a, old_len, new_len);
        for v in first.values_mut() {
            if *v != usize::MAX && *v >= e {
                *v = *v + new_len - old_len;
            }
        }
        if one_pass { edits.push((a, e, r)) } else { text.replace_range(a..e, &r) }
    }
    splice_from_back(text, edits);
    // (their cfgs now: a macro call in an item they give under a cfg that is off does not run. The strip keeps the
    // text's length and lines)
    if let Some(t) = cfg.and_then(|c| origins.strip_cfg(text, c)) {
        *text = t;
    }
    Ok(true)
}

/// expand_cfg with the proc macros of pms too (crate::pm): at the start of each round the outermost attribute and
/// derive uses, and a function-like call where a `macro_rules!` call would be (a name no `macro_rules!` has)
pub fn expand_with(src: &str, cfg: Option<&crate::cfg::CfgSet>, pms: &[crate::pm::Lib]) -> Result<Option<String>, String> {
    expand_with_crate_root(src, cfg, pms, None)
}

/// Probe a macro call during source discovery, preserving the caller's
/// macro state. A failed probe is left for ordinary expansion to diagnose.
fn probe_expansion(prefix: &str, invocation: &str, cfg: &crate::cfg::CfgSet) -> Option<String> {
    // The isolated source has no enclosing module or workspace source map.
    let probe_cfg = crate::cfg::CfgSet {
        crate_name: None,
        source_files: None,
        source_lines: vec![],
        builtin_reexports: vec![],
        macro_editions: vec![],
        macro_reexports: vec![],
        ..cfg.clone()
    };
    let mut isolated = prefix.to_owned();
    isolated.push('\n');
    const MARKER: &str = "const __zust_file_module_marker: () = ();";
    isolated.push_str(MARKER);
    isolated.push('\n');
    isolated.push_str(invocation);
    let joined = join_macro_rules_bang(&isolated);
    let exports = EXPORTED.with(|exports| std::mem::take(&mut *exports.borrow_mut()));
    let bad_definition = BAD_DEF.with(|bad| bad.replace(false));
    let bad_fragment = BAD_FRAGMENT.with(|bad| bad.take());
    let bad_follow = BAD_FOLLOW.with(|bad| bad.take());
    let expanded = expand_joined(joined.as_deref().unwrap_or(&isolated), Some(&probe_cfg), &[], None, false, false, None, None, Some(MARKER), None);
    EXPORTED.with(|current| *current.borrow_mut() = exports);
    BAD_DEF.with(|bad| bad.set(bad_definition));
    BAD_FRAGMENT.with(|bad| bad.replace(bad_fragment));
    BAD_FOLLOW.with(|bad| bad.replace(bad_follow));
    let expanded = expanded.ok()?.0?;
    let (_, replacement) = expanded.rsplit_once(MARKER)?;
    Some(replacement.trim().to_owned())
}

/// Resolve macro arguments to file and environment builtins before reading
/// their inputs, so overlays and cache dependencies use the actual paths.
pub(crate) fn expand_input_arguments(src: &str, cfg: &crate::cfg::CfgSet) -> Option<String> {
    if (memchr::memmem::find(src.as_bytes(), b"include").is_none()
        && memchr::memmem::find(src.as_bytes(), b"env!").is_none()) || !src.contains("macro_rules")
    {
        return None;
    }
    let tokens = crate::lexer::tokenize(src.as_bytes());
    let (close, depth) = brackets(src.as_bytes(), &tokens);
    let tok = |i| tokens.get(i).map_or("", |&(_, a, b): &(u8, usize, usize)| &src[a..b]);
    let mut out = None::<String>;
    let mut start = 0;
    let mut calls = vec![];
    let mut i = 0;
    while i + 3 < tokens.len() {
        if depth[i] == 0 && matches!(tok(i), ";" | "}") {
            start = tokens[i].2;
        }
        if tok(i) == "macro_rules" && tok(i + 1) == "!" && close[i + 3] != usize::MAX {
            i = close[i + 3];
            if depth[i] == 0 { start = tokens[i].2; }
        } else if tok(i) == "stringify" && tok(i + 1) == "!" && close[i + 2] != usize::MAX {
            i = close[i + 2];
        } else if matches!(tok(i), "include" | "include_str" | "include_bytes" | "env" | "option_env")
            && tok(i + 1) == "!" && tok(i + 2) == "(" && close[i + 2] != usize::MAX
            && tok(i + 4) == "!" && tok(i + 3) != "concat" && start > 0
        {
            let end = close[i + 2];
            calls.push((start, tokens[i + 2].2, tokens[end].1));
            i = end;
        }
        i += 1;
    }
    for (start, a, b) in calls.into_iter().rev() {
        let arg = &src[a..b];
        let Some(expanded) = probe_expansion(&src[..start], arg, cfg) else { continue };
        if let Some(path) = crate::macro_text::literal_string(&expanded) {
            let mut literal = str_literal(&path);
            literal.extend(arg.chars().filter(|&ch| ch == '\n'));
            out.get_or_insert_with(|| src.to_owned()).replace_range(a..b, &literal);
        }
    }
    out
}

/// Expand file-level macro calls that can name an external module through a
/// metavariable. Module loading needs the concrete declaration before the rest
/// of the crate is expanded.
pub(crate) fn expand_file_module_calls(src: &str, cfg: &crate::cfg::CfgSet) -> Option<String> {
    if !src.contains('$') || memchr::memmem::find(src.as_bytes(), b"macro_rules").is_none()
        || !crate::lexer::match_indices_mm(src, "mod").any(|(offset, keyword)| {
            crate::cfg::trim_trivia(&src[offset + keyword.len()..]).starts_with('$')
        })
    {
        return None;
    }
    let bytes = src.as_bytes();
    let tokens = crate::lexer::tokenize(bytes);
    let macro_use_at = tokens.iter().find_map(|&(_, start, end)| {
        matches!(&bytes[start..end], b"macro_use" | b"r#macro_use").then_some(start)
    });
    let (close, depth) = brackets(bytes, &tokens);
    let token = |i: usize| tokens.get(i).map_or(&[][..], |&(_, a, b)| &bytes[a..b]);
    let mut definitions = Vec::new();
    let mut callers = Vec::new();
    let mut i = 0;
    while i + 2 < tokens.len() {
        if depth[i] != 0 {
            i += 1;
            continue;
        }
        if token(i) == b"macro_rules" && token(i + 1) == b"!"
            && let Some(&end) = close.get(i + 3).filter(|&&end| end != usize::MAX)
        {
            let names_module = (i + 4..end).any(|j| {
                token(j) == b"mod" && token(j + 1) == b"$" && token(j + 3) == b";"
            });
            let callees = (i + 4..end).filter(|&j| token(j + 1) == b"!" && close[j + 2] != usize::MAX)
                .map(token).collect::<Vec<_>>();
            definitions.push((token(i + 2), tokens[i].1, names_module, callees));
            i = end + 1;
        } else if tokens[i].0 == 0 && token(i + 1) == b"!" && close[i + 2] != usize::MAX
            && (i == 0 || matches!(token(i - 1), b";" | b"}" | b"]"))
        {
            let end = close[i + 2];
            let last = if token(end + 1) == b";" { end + 1 } else { end };
            callers.push((token(i), tokens[i].1, tokens[last].2));
            i = last + 1;
        } else {
            i += 1;
        }
    }
    let mut names: Vec<_> = definitions.iter().filter_map(|(name, _, emits, _)| emits.then_some(*name)).collect();
    if names.is_empty() {
        return None;
    }
    loop {
        let previous = names.len();
        for &(name, _, _, ref called) in &definitions {
            if !names.contains(&name) && called.iter().any(|callee| names.contains(callee)) {
                names.push(name);
            }
        }
        if names.len() == previous {
            break;
        }
    }
    let mut output = None::<String>;
    for (name, start, end) in callers.into_iter().rev().filter(|(name, _, _)| names.contains(name)) {
        if macro_use_at.is_some_and(|at| at < start)
            || !definitions.iter().any(|(defined, at, ..)| *defined == name && *at < start)
        {
            continue;
        }
        // Replay the preceding items so invocations that define or shadow macros
        // establish the same textual scope. Only the selected invocation is replaced.
        let Some(replacement) = probe_expansion(&src[..start], &src[start..end], cfg) else { continue };
        if !file_module_items(&replacement) && !modules_beside_items(&replacement) {
            continue;
        }
        let invocation = &src[start..end];
        let lines = invocation.bytes().filter(|&c| c == b'\n').count();
        let emitted_lines = replacement.bytes().filter(|&c| c == b'\n').count();
        if emitted_lines > lines {
            continue;
        }
        let mut replacement = format!("{replacement}{}", "\n".repeat(lines - emitted_lines));
        let suffix = src[end..].split('\n').next().unwrap_or("");
        if !crate::lexer::tokenize(suffix.as_bytes()).is_empty() {
            let last_width = |text: &str| text.rsplit('\n').next().unwrap_or("").chars().count();
            let Some(padding) = last_width(invocation).checked_sub(last_width(&replacement)) else {
                // A larger expansion would move source tokens on the same line.
                continue;
            };
            replacement.extend(std::iter::repeat_n(' ', padding));
        }
        output.get_or_insert_with(|| src.to_owned()).replace_range(start..end, &replacement);
    }
    output
}

/// An expansion that declares a file module beside other items, with no macro definition or metavariable left in it
/// (pest's `char_property_functions! { mod binary; static BINARY_PROPERTY_NAMES = [..]; }`, whose expansion is
/// `mod binary;`, a `pub fn` per property and a `pub static`): it takes the call's place before the modules are
/// loaded, so the module is read, and the `mod binary;` the call's input has stays tokens for its matcher
fn modules_beside_items(source: &str) -> bool {
    let bytes = source.as_bytes();
    let tokens = crate::lexer::tokenize(bytes);
    let text = |i: usize| tokens.get(i).map_or(&[][..], |&(_, start, end)| &bytes[start..end]);
    let mut depth = 0i32;
    let mut module = false;
    for i in 0..tokens.len() {
        match text(i) {
            b"{" | b"(" | b"[" => depth += 1,
            b"}" | b")" | b"]" => depth -= 1,
            b"$" | b"macro_rules" => return false,
            b"mod" if depth == 0 && tokens[i + 1..].first().is_some_and(|t| t.0 == 0) && text(i + 2) == b";" => module = true,
            _ => {}
        }
    }
    module && depth == 0
}

/// The discovery result can be loaded before normal expansion when it only
/// introduces modules and imports. Other generated items still need their
/// ordinary macro bindings and origins.
fn file_module_items(source: &str) -> bool {
    let bytes = source.as_bytes();
    let tokens = crate::lexer::tokenize(bytes);
    let text = |&(_, start, end): &(u8, usize, usize)| &bytes[start..end];
    let mut found = false;
    for item in tokens.split_inclusive(|token| text(token) == b";") {
        // (each under its attributes, and a constant beside them: xattr's `platforms!`, whose `#[cfg(any(target_os =
        // ..))] mod $module;` come with `#[cfg_attr(..)]` and a doc-commented `pub const SUPPORTED_PLATFORM: bool =
        // cfg!(..);`)
        let mut item = item;
        while item.first().is_some_and(|token| text(token) == b"#") && item.get(1).is_some_and(|token| text(token) == b"[") {
            let mut depth = 0usize;
            let Some(close) = item.iter().position(|token| {
                match text(token) {
                    b"[" => depth += 1,
                    b"]" => depth -= 1,
                    _ => {}
                }
                depth == 0 && text(token) == b"]"
            }) else {
                return false;
            };
            item = &item[close + 1..];
        }
        if item.first().is_some_and(|token| text(token) == b"pub") {
            item = &item[1..];
            if item.first().is_some_and(|token| text(token) == b"(") {
                let Some(close) = item.iter().position(|token| text(token) == b")") else { return false };
                item = &item[close + 1..];
            }
        }
        let Some((kind, rest)) = item.split_first() else { return false };
        if rest.last().is_none_or(|token| text(token) != b";") {
            return false;
        }
        match text(kind) {
            b"mod" if rest.len() == 2 && rest[0].0 == 0 => found = true,
            b"use" if rest.len() > 1 && !rest.iter().any(|token| text(token) == b"!") => {}
            b"const" | b"static" if rest.len() > 3 && !rest.iter().any(|token| matches!(text(token), b"{" | b"}" | b"$")) => {}
            _ => return false,
        }
    }
    found
}

/// Workspace libraries are expanded inside their generated outer module.
pub fn expand_with_crate_root(
    src: &str, cfg: Option<&crate::cfg::CfgSet>, pms: &[crate::pm::Lib], crate_module: Option<&str>,
) -> Result<Option<String>, String> {
    expand_with_alias_hint(src, cfg, pms, crate_module, false, true, None, None, None).map(|(expanded, _)| expanded)
}

/// Expand a workspace crate and retain the origins of its emitted tokens.
pub fn expand_with_spans(
    src: &str, cfg: &crate::cfg::CfgSet, pms: &[crate::pm::Lib], crate_module: Option<&str>,
) -> Result<(Option<String>, MacroSpans), String> {
    let mut spans = MacroSpans::new(if cfg.edition == 0 { 2021 } else { cfg.edition });
    let (expanded, _) = expand_with_alias_hint(src, Some(cfg), pms, crate_module, false, true, Some(&mut spans), None, None)?;
    Ok((expanded, spans))
}

/// Expand a workspace crate and retain declarative macros that the expansion exports.
pub fn expand_workspace(
    src: &str, cfg: &crate::cfg::CfgSet, pms: &[crate::pm::Lib], crate_module: Option<&str>,
    spans: Option<&mut MacroSpans>, exports: &mut String,
) -> Result<Option<String>, String> {
    expand_workspace_cached(src, cfg, pms, crate_module, spans, exports, None)
}

/// Expand with an optional index of previously matched dependency arms.
pub fn expand_workspace_cached(
    src: &str, cfg: &crate::cfg::CfgSet, pms: &[crate::pm::Lib], crate_module: Option<&str>,
    spans: Option<&mut MacroSpans>, exports: &mut String, arms: Option<&ArmCache>,
) -> Result<Option<String>, String> {
    expand_with_alias_hint(src, Some(cfg), pms, crate_module, false, true, spans, Some(exports), arms).map(|(expanded, _)| expanded)
}

/// Preprocessing can skip alias lowering when the expansion found no candidate imports.
pub(crate) fn expand_for_prep_with_spans(
    src: &str, cfg: Option<&crate::cfg::CfgSet>, spans: Option<&mut MacroSpans>,
) -> Result<(Option<String>, bool), String> {
    expand_with_alias_hint(src, cfg, &[], None, true, true, spans, None, None)
}

fn expand_with_alias_hint(
    src: &str, cfg: Option<&crate::cfg::CfgSet>, pms: &[crate::pm::Lib], crate_module: Option<&str>, track_aliases: bool,
    resolve_columns: bool, spans: Option<&mut MacroSpans>, generated_exports: Option<&mut String>, arms: Option<&ArmCache>,
) -> Result<(Option<String>, bool), String> {
    // (one scan, as before, for a source with no macro at all)
    if pms.is_empty() && memchr::memmem::find(src.as_bytes(), b"macro_rules").is_none() && !may_use_pin_module(src)
        && cfg.is_none_or(|cfg| cfg.source_files.is_none() && cfg.source_lines.is_empty()
            && (cfg.crate_name.is_none() || memchr::memmem::find(src.as_bytes(), b"module_path").is_none()))
    {
        return Ok((None, true));
    }
    let expanded = match join_macro_rules_bang(src) {
        Some(t) => expand_joined(&t, cfg, pms, crate_module, track_aliases, resolve_columns, spans, generated_exports, None, arms)
            .map(|(expanded, may_have_aliases)| (Some(expanded.unwrap_or(t)), may_have_aliases)),
        None => expand_joined(src, cfg, pms, crate_module, track_aliases, resolve_columns, spans, generated_exports, None, arms),
    };
    expanded.map_err(|error| macro_expansion_error(src, error))
}

#[cold]
fn macro_expansion_error(src: &str, error: String) -> String {
    if BAD_DEF.with(|bad| bad.get()) && (error.contains(": no rules ") || error.ends_with(": unexpected end of macro invocation"))
        && let Some(definition_error) = macro_def_err(src)
    {
        return definition_error;
    }
    error
}

/// `macro_rules !` with whitespace before the `!`, which rustc accepts, written `macro_rules!` with that whitespace
/// after the `!`: the text keeps its length and lines, and every position past the `!`. And a macro's raw name as the
/// plain one (unraw_macro_names). None when there is none
pub fn join_macro_rules_bang(src: &str) -> Option<String> {
    let joined = join_bang(src);
    unraw_macro_names(joined.as_deref().unwrap_or(src)).or(joined)
}

/// A macro's raw name written as the plain one, `macro_rules! r#try_recurse` and `r#try_recurse!(..)` as
/// `try_recurse` (cpp_demangle), which is the same macro to rustc: two spaces in place of the `r#`, so the text keeps
/// its length and lines. Not a keyword's (`r#try!` is no `try!`). None when there is none
fn unraw_macro_names(src: &str) -> Option<String> {
    let b = src.as_bytes();
    // (the text's candidates first, a raw name with a `!` after it or `macro_rules!` before it; the tokens only then)
    let ident = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let candidate = memchr::memmem::find_iter(b, b"r#").any(|at| {
        let start = at + 2;
        if at > 0 && ident(b[at - 1]) || !b.get(start).is_some_and(|&c| c.is_ascii_alphabetic() || c == b'_') {
            return false;
        }
        let end = start + b[start..].iter().take_while(|&&c| ident(c)).count();
        let after = b[end..].iter().position(|c| !c.is_ascii_whitespace()).map(|i| end + i);
        let before = b[..at].iter().rposition(|c| !c.is_ascii_whitespace());
        after.is_some_and(|i| b[i] == b'!') || before.is_some_and(|i| b[i] == b'!' && b[..i].ends_with(b"macro_rules"))
    });
    if !candidate {
        return None;
    }
    let toks = crate::lexer::tokenize(b);
    let tk = |k: usize| -> &[u8] { &b[toks[k].1..toks[k].2] };
    let sym = |k: usize, c: u8| k < toks.len() && toks[k].0 == 1 && toks[k].2 == toks[k].1 + 1 && b[toks[k].1] == c;
    let mut out: Option<Vec<u8>> = None;
    // (`r#name` is three tokens: `r`, `#` and the name, each right after the other)
    for k in 0..toks.len().saturating_sub(2) {
        if !(toks[k].0 == 0 && tk(k) == b"r" && sym(k + 1, b'#') && toks[k + 1].1 == toks[k].2
            && toks[k + 2].0 == 0 && toks[k + 2].1 == toks[k + 1].2 && !crate::lexer::is_keyword(tk(k + 2)))
        {
            continue;
        }
        let defined = k >= 2 && toks[k - 2].0 == 0 && tk(k - 2) == b"macro_rules" && sym(k - 1, b'!');
        let called = sym(k + 3, b'!') && (sym(k + 4, b'(') || sym(k + 4, b'[') || sym(k + 4, b'{'));
        if defined || called {
            let o = out.get_or_insert_with(|| b.to_vec());
            o[toks[k].1] = b' ';
            o[toks[k].1 + 1] = b' ';
        }
    }
    out.map(|o| String::from_utf8(o).unwrap_or_else(|_| src.to_string()))
}

/// join_macro_rules_bang's `macro_rules !` alone
fn join_bang(src: &str) -> Option<String> {
    let b = src.as_bytes();
    // (the text's candidates first; the tokens, only when there is one, keep a string's or a comment's text as is)
    let mut cands: Vec<(usize, usize)> = vec![];
    for (k, _) in crate::lexer::match_indices_mm(src, "macro_rules") {
        let a = k + "macro_rules".len();
        let e = src.len() - crate::cfg::trim_trivia(&src[a..]).len();
        if e > a && e < b.len() && b[e] == b'!' {
            cands.push((k, e));
        }
    }
    if cands.is_empty() {
        return None;
    }
    let toks = crate::lexer::tokenize(b);
    let mut out: Option<Vec<u8>> = None;
    for w in toks.windows(2) {
        let ((k0, a, _), (k1, e, _)) = (w[0], w[1]);
        if k0 == 0 && k1 == 1 && b[e] == b'!' && &b[a..e.min(a + 11)] == b"macro_rules" && cands.iter().any(|&(k, ce)| k == a && ce == e) {
            let a = a + "macro_rules".len();
            let o = out.get_or_insert_with(|| b.to_vec());
            o[a] = b'!';
            o[a + 1..=e].copy_from_slice(&b[a..e]);
        }
    }
    out.map(|o| String::from_utf8(o).unwrap_or_else(|_| src.to_string()))
}

/// Identify simple references whose binding would otherwise come from the
/// caller. Skip paths, explicit named arguments and captured fragments.
fn template_value(body: &[Pt]) -> Option<&proc_macro2::Ident> {
    match body {
        [Pt::Tok(TokenTree::Ident(n))] => Some(n),
        [Pt::Tok(TokenTree::Ident(m)), Pt::Tok(TokenTree::Punct(bang)), Pt::Group(_, args, _), ..]
            if bang.as_char() == '!' && matches!(m.to_string().as_str(),
                "println" | "print" | "eprintln" | "eprint" | "format" | "format_args") =>
        {
            args.split(|part| matches!(part, Pt::Tok(TokenTree::Punct(p)) if p.as_char() == ','))
                .skip(1).find_map(|part| match part {
                    [Pt::Tok(TokenTree::Ident(n))] => Some(n),
                    _ => None,
                })
        }
        _ => None,
    }
}

/// A literal control label or receiver belongs to the macro's definition
/// environment. Only the caller's metavariables can bring them into a
/// template defined at module scope.
fn free_template_control(body: &[Pt]) -> Option<(proc_macro2::Span, String)> {
    for pair in body.windows(2) {
        if let [Pt::Tok(TokenTree::Ident(receiver)), Pt::Tok(TokenTree::Punct(dot))] = pair
            && receiver == "self" && dot.as_char() == '.'
        {
            return Some((receiver.span(), "cannot find value `self` in this scope (E0424)".into()));
        }
    }
    for window in body.windows(3) {
        if let [Pt::Tok(TokenTree::Ident(jump)), Pt::Tok(TokenTree::Punct(quote)), Pt::Tok(TokenTree::Ident(label))] = window
            && (jump == "break" || jump == "continue") && quote.as_char() == '\''
        {
            return Some((quote.span(), format!("use of undeclared label `'{label}` (E0426)")));
        }
    }
    None
}

// Builtins that expand an argument to a literal before parsing it. A
// surrounding block would turn the literal into a different expression.
fn eager_literal_builtin(name: &str) -> bool {
    matches!(name, "concat" | "format_args" | "format_args_nl" | "const_format_args"
        | "include" | "include_str" | "include_bytes" | "env" | "option_env")
}

fn literal_argument_expansion(body: &str) -> bool {
    use crate::parse::Expr;
    match crate::parse::parse_expr(body) {
        Ok(Expr::Lit(..) | Expr::Macro(..)) => true,
        Ok(Expr::Unary(op, inner, _)) => op == "-" && matches!(*inner, Expr::Lit(..)),
        _ => false,
    }
}

// An expansion may introduce a stronger binding for its own path.
// A named import wins over a glob, and a block module shadows an
// outer module. Neither can retroactively select a different macro.
fn expansion_shadows_path(body: &str, name: &str, qualifier: Option<&str>, weak: bool) -> bool {
    let body = body.trim_start();
    if let Some(module) = qualifier {
        if !body.starts_with("mod") { return false; }
        let ts = crate::lexer::tokenize(body.as_bytes());
        let token = |i| ts.get(i).map_or("", |&(_, a, b)| &body[a..b]);
        return token(0) == "mod" && token(1) == module && token(2) == "{";
    }
    if !weak || !body.starts_with("use") { return false; }
    let ts = crate::lexer::tokenize(body.as_bytes());
    let token = |i| ts.get(i).map_or("", |&(_, a, b)| &body[a..b]);
    if token(0) != "use" { return false; }
    let Some(end) = (1..ts.len()).find(|&i| token(i) == ";") else { return false };
    end > 1 && token(end - 1) == name && !ts[1..end].iter().any(|&(_, a, b)| &body[a..b] == "{")
}

fn expand_joined(
    src: &str, cfg: Option<&crate::cfg::CfgSet>, pms: &[crate::pm::Lib], crate_module: Option<&str>, track_aliases: bool,
    resolve_columns: bool, out_spans: Option<&mut MacroSpans>, mut generated_exports: Option<&mut String>,
    module_discovery_marker: Option<&str>, arms: Option<&ArmCache>,
) -> Result<(Option<String>, bool), String> {
    let _opaque = OpaqueScope::new(src);
    let mut has_pin_module = may_use_pin_module(src);
    let source_files = cfg.and_then(|cfg| cfg.source_files.as_deref()).unwrap_or(&[]);
    let builtin_reexports = cfg.map_or(&[][..], |cfg| &cfg.builtin_reexports);
    let source_lines = cfg.map_or(&[][..], |cfg| &cfg.source_lines);
    let src_lines = SourceLines { source: src, newlines: std::cell::OnceCell::new() };
    let crate_name = cfg.and_then(|cfg| cfg.crate_name.as_deref());
    let track_module_path = crate_name.is_some() && (memchr::memmem::find(src.as_bytes(), b"module_path").is_some() || !pms.is_empty()
        || builtin_reexports.iter().any(|(_, builtin)| *builtin == ReexportedBuiltinMacro::ModulePath));
    if memchr::memmem::find(src.as_bytes(), b"macro_rules!").is_none() && pms.is_empty() && !has_pin_module && source_files.is_empty() && source_lines.is_empty()
        && !track_module_path
    {
        return Ok((None, true));
    }
    let edition = cfg.map(|c| c.edition).filter(|&e| e != 0).unwrap_or(2021);
    let macro_editions = cfg.map_or(&[][..], |c| c.macro_editions.as_slice());
    let macro_reexports = cfg.map_or(&[][..], |c| c.macro_reexports.as_slice());
    let mut dependency_routes = DependencyMacroRoutes::default();
    for dependency in macro_reexports {
        for root in &dependency.roots {
            let modules = dependency_routes.entry(root.as_str()).or_default();
            for (path, target) in &dependency.aliases {
                let Some((alias, modules_path)) = path.split_last() else { continue };
                let routes = modules.entry(modules_path.join("::")).or_default();
                routes.insert(alias.as_str(), dependency_macro_key(dependency.definitions.start, target));
            }
        }
    }
    let dependency_routes = (!dependency_routes.is_empty()).then_some(&dependency_routes);
    let origin_at = |origins: &ExpansionOrigins, offset| {
        if macro_editions.is_empty() {
            return (edition, false);
        }
        let offset = match origins.definition_origin(offset) {
            Ok(offset) => offset,
            Err(edition) => {
                let external = origins.spans.as_ref().is_some_and(|spans| spans.at(offset).context.external);
                return (edition, external);
            }
        };
        macro_editions.iter().find(|&&(start, end, _)| start <= offset && offset < end)
            .map_or((edition, false), |&(_, _, edition)| (edition, true))
    };
    let definition_at = |origins: &ExpansionOrigins, at| {
        let (edition, external) = origin_at(origins, at);
        let dependency = if macro_reexports.is_empty() { None } else {
            let offset = origins.source_offset(at);
            macro_reexports.iter().find(|dependency| dependency.definitions.contains(&offset))
                .map(|dependency| dependency.definitions.start)
        };
        (edition, external || dependency.is_some(), dependency)
    };
    let mut origins = ExpansionOrigins::default();
    origins.spans = out_spans.as_deref().cloned();
    let mut usage = (module_discovery_marker.is_none() && !cfg.is_some_and(|c| c.cap_lints) && unused::Usage::enabled(src))
        .then(unused::Usage::default);
    if usage.is_some() {
        origins.track_macro_usage = true;
        origins.spans = Some(origins.spans.take().unwrap_or_else(|| MacroSpans::new(edition)).with_locations());
    }
    origins.track_file = !source_files.is_empty();
    origins.track_module_path = track_module_path;
    let resolve_columns = resolve_columns && (memchr::memmem::find(src.as_bytes(), b"column").is_some() || !pms.is_empty());
    if resolve_columns && origins.spans.is_none() {
        origins.spans = Some(MacroSpans::new(edition));
    }
    // (where the tokens of local macros' expansions are in the source: asked for again for a check's errors)
    let track_locations = origins.spans.as_ref().is_some_and(MacroSpans::tracks_locations);
    let lines = track_locations.then(|| LineIndex::new(src));
    // Template errors need only the definition site. Build the line
    // index lazily when full expansion provenance is disabled.
    let error_lines = std::cell::OnceCell::new();
    let gated_macros = memchr::memmem::find(src.as_bytes(), b"allow_internal_").is_some();
    let mut text = rename_shadowed_macros(src, &mut origins, None, crate_module).unwrap_or_else(|| src.to_string());
    if text.contains(EXPORTED_FRAGMENT) && let Some(at) = memchr::memmem::find(text.as_bytes(), DEP_MACROS_MARKER.as_bytes()) {
        let mut dependencies = text.split_off(at);
        if transport_fragments(&mut dependencies, false) {
            OPAQUE_WRITTEN.with(|c| c.set(true));
            if opaque_off() {
                blank_fragment_groups(&mut dependencies);
            }
        }
        text.push_str(&dependencies);
    }
    let mut macros = MacroRules::default();
    let mut local_macros = LocalMacros::default();
    let mut first: HashMap<String, usize> = HashMap::default();
    let env: &[(String, String)] = cfg.map_or(&[], |c| &c.env[..]);
    let mut initial_item_expansion = false;
    // (the outermost attribute uses before the definitions are read: an attribute macro gets its item whole, a
    // `macro_rules!` in it too. Those in its output are read with the others)
    // (each pass runs the outermost of an item's attributes: again while one runs, `#[a] #[pm::rules] fn ..`)
    if !pms.is_empty() {
        for _ in 0..64 {
            if !pm_items(&mut text, src, pms, env, cfg, &mut first, &mut origins, None)? {
                break;
            }
            initial_item_expansion = true;
        }
    }
    let mut may_have_std_aliases = may_use_std_macro_alias(&text);
    let site_at = |origins: &ExpansionOrigins, start: usize, end: usize| DefinitionSite {
        source: origins.original_range(start, end),
        expanded: origins.spans.as_ref().map_or_else(Vec::new, |spans| spans.locations_in(start, end)),
    };
    let lint_at = |origins: &ExpansionOrigins, at| {
        origins.spans.as_ref().and_then(|spans| spans.proc_location(at)).or_else(|| {
            lines.as_ref()?.at(origins.source_offset(at))
        })
    };
    let lint_location = |at| lint_at(&origins, at);
    collect_defs(&mut text, &mut macros, Some(&mut first), crate_module, may_have_std_aliases, &|at| definition_at(&origins, at), None,
        Some(&|start, end| site_at(&origins, start, end)),
        usage.as_mut().map(|usage| (usage, &lint_location as &dyn Fn(usize) -> _)), &mut local_macros, origins.edits.len())?;
    let mut exported: Vec<String> = first.iter().filter(|&(_, &at)| at == usize::MAX).map(|(name, _)| name.clone()).collect();
    // (a dependency's macros, after the marker, are in scope from the top: `#[macro_use] extern crate x;` or a
    //  `use` brought them in, and the dependency was checked on its own)
    if let Some(mpos) = memchr::memmem::find(text.as_bytes(), DEP_MACROS_MARKER.as_bytes()) {
        for d in first.values_mut() {
            if *d != usize::MAX && *d > mpos {
                *d = usize::MAX;
            }
        }
    }
    // (and so are the macros of a `#[macro_use] mod m { .. }`: srcmap appends a file's modules at its end, keeping
    //  that attribute, so `#[macro_use] mod macros;` at the top of lib.rs puts libc's `cfg_if!` below its uses)
    let mut has_macro_use_extern = false;
    if memchr::memmem::find(text.as_bytes(), b"macro_use").is_some() {
        let b = text.as_bytes();
        let toks = crate::lexer::tokenize_shared(b);
        let (close, _) = bracket_tables::<false>(b, &toks);
        let tk = |k: usize| -> &[u8] { &b[toks[k].1..toks[k].2] };
        let mut spans: Vec<(usize, usize)> = vec![];
        for k in 0..toks.len().saturating_sub(4) {
            if tk(k) == b"#" && tk(k + 1) == b"[" && tk(k + 2) == b"macro_use" && tk(k + 3) == b"]" {
                let mut j = k + 4;
                has_macro_use_extern |= tk(j) == b"extern";
                while j < toks.len() && matches!(tk(j), b"pub") {
                    j += 1;
                }
                if j + 2 < toks.len() && tk(j) == b"mod" && toks[j + 1].0 == 0 && tk(j + 2) == b"{" && close[j + 2] != usize::MAX {
                    spans.push((toks[j + 2].1, toks[close[j + 2]].2));
                }
            }
        }
        for d in first.values_mut() {
            if spans.iter().any(|&(a, e)| *d >= a && *d < e) {
                *d = usize::MAX;
            }
        }
    }
    if macros.is_empty() && pms.is_empty() && !has_pin_module && source_files.is_empty() && source_lines.is_empty()
        && !track_module_path
    {
        return Ok((Some(text), may_have_std_aliases));
    }
    // Item macros expanded above may have emitted env! before the first round.
    let mut pending_env = initial_item_expansion && may_use_env(&text);
    // 2. 呼び出しを展開する (いちばん外側の呼び出しだけ。展開したものの中の呼び出しは次の周)
    let limit = text.len().saturating_mul(64).max(16 << 20);
    let depth_limit = recursion_limit(&text);
    let mut deep: Option<(String, usize)> = None;
    // When expanding with source locations, report the nested call that exceeded
    // the limit. Without them, retain the original invocation as the fallback.
    let depth_error = |origins: &ExpansionOrigins, at: usize, name: &str| {
        let (line, col) = origins.spans.as_ref()?.proc_location(at)?;
        let name = display_macro_name(name);
        Some(format!("{line}:{}: recursion limit reached while expanding `{name}!` (recursion limit {depth_limit})", col + 1))
    };
    let mut recheck_local_imports = true;
    let mut may_have_local_imports = false;
    // (whether the last round's expansions wrote `macro_rules`: a definition they gave)
    let mut defined = false;
    // (the tokens of the text as the last round's expansions left it, where they could be told from the tokens
    // before (spliced_tokens): nothing else changed the text since)
    let mut next_toks: Option<Vec<(u8, usize, usize)>> = None;
    let verify_toks = std::env::var_os("ZUSTC_MACRO_TOKENS_VERIFY").is_some();
    // (each round as before both: the definitions read again and the text tokenized again, to compare with)
    let full_rounds = std::env::var_os("ZUSTC_MACRO_FULL_ROUNDS").is_some();
    // (one more round than the limit: the last one only finds that nothing is left to expand)
    let mut growing_at = None;
    for round in 0..=depth_limit {
        // (definitions an expansion produced: `macro_rules! foo { () => { macro_rules! bar { .. } } }`)
        if round > 0 && memchr::memmem::find(text.as_bytes(), b"macro_rules").is_some() {
            if module_discovery_marker
                .and_then(|marker| text.rsplit_once(marker))
                .is_some_and(|(_, emitted)| emitted.contains("macro_rules"))
            {
                return Ok((None, may_have_std_aliases));
            }
            // (only after expansions that gave one: the text's other `macro_rules!` are where the reading and the
            // renaming left them a round before, in the arguments of calls not expanded, in comments and in strings.
            // syn's doc comments kept both running, over the whole text, at each of its 45 rounds)
            if defined || full_rounds {
                next_toks = None;
                origins.rename_forwarded(&mut text, src, crate_module);
                let lint_location = |at| lint_at(&origins, at);
                exported.extend(collect_defs(&mut text, &mut macros, None, crate_module, may_have_std_aliases,
                    &|at| definition_at(&origins, at), generated_exports.as_deref_mut(),
                    Some(&|start, end| site_at(&origins, start, end)),
                    usage.as_mut().map(|usage| (usage, &lint_location as &dyn Fn(usize) -> _)), &mut local_macros, origins.edits.len())?);
            }
            recheck_local_imports = true;
        }
        // (proc macros: the outermost attribute and derive uses. What they give is read again next round; the
        // `macro_rules!` they give are definitions now, not calls to run: `pm::fail!()` in an unused one does not run)
        // Item attributes inspect the same text as the macro call scan.
        // Both can read the previous round's tokens until an edit occurs.
        let mut pm_done = !pms.is_empty() && pm_items(&mut text, src, pms, env, cfg, &mut first, &mut origins, next_toks.as_deref())?;
        recheck_local_imports |= pm_done;
        if pm_done && !may_have_std_aliases {
            may_have_std_aliases = may_use_std_macro_alias(&text);
        }
        if pm_done && memchr::memmem::find(text.as_bytes(), b"macro_rules").is_some() {
            origins.rename_forwarded(&mut text, src, crate_module);
            let lint_location = |at| lint_at(&origins, at);
            exported.extend(collect_defs(&mut text, &mut macros, None, crate_module, may_have_std_aliases,
                &|at| definition_at(&origins, at), generated_exports.as_deref_mut(),
                Some(&|start, end| site_at(&origins, start, end)),
                usage.as_mut().map(|usage| (usage, &lint_location as &dyn Fn(usize) -> _)), &mut local_macros, origins.edits.len())?);
        }
        let b = text.as_bytes();
        // (a proc macro's items may have changed the text: tokenized again)
        let shared;
        let spliced = next_toks.take().filter(|_| !pm_done);
        let toks = match &spliced {
            Some(toks) => {
                if verify_toks && *toks != crate::lexer::tokenize(b) {
                    panic!("internal: the tokens moved with the expansions differ from the text's");
                }
                toks
            }
            None => {
                shared = crate::lexer::tokenize_shared(b);
                &*shared
            }
        };
        let local = LocalMacroSources { macros: &local_macros, edits: &origins.edits };
        if recheck_local_imports && !may_have_local_imports {
            may_have_local_imports = local_macros.may_import(&text, toks);
        }
        let need_aliases = dependency_routes.is_some()
            || !exported.is_empty() && (text.contains("use") || text.contains("extern")) || may_have_local_imports;
        if pm_done && !has_pin_module {
            has_pin_module = may_use_pin_module(&text);
        }
        let need_std = has_pin_module || track_module_path
            || may_have_std_aliases && (may_import_as_stringify(&text) || origins.track_file || !source_lines.is_empty());
        // Rounds without imports need only the brackets. When tracking module_path!
        // we always build the standard aliases and the module sites together.
        let (close, depth, sites, calls) = if need_aliases || need_std {
            indexed_brackets::<true, true, true>(b, toks)
        } else {
            indexed_brackets::<true, false, true>(b, toks)
        };
        let aliases = if need_aliases {
            MacroAliases::from_sites(&text, toks, &close, crate_module, MacroSources::Exported {
                names: &exported, dependencies: dependency_routes, public_only: false, local: may_have_local_imports.then_some(local),
            }, Some(&sites))
        } else {
            MacroAliases::default()
        };
        let std_aliases = if need_std {
            standard_aliases_for_definitions(&text, toks, &close, crate_module, &sites, &calls)
        } else {
            MacroAliases::default()
        };
        let tk_str = |k: usize| toks.get(k).map_or("", |&(_, a, e)| &text[a..e]);
        let modules: Vec<_> = if track_module_path {
            sites.iter().filter_map(|&open| {
                let i = open.checked_sub(2)?;
                (tk_str(i) == "mod" && toks[i + 1].0 == 0 && tk_str(i + 2) == "{" && close[i + 2] != usize::MAX
                    && !(i == 1 && crate_module == Some(tk_str(i + 1)) && tk_str(0) == "pub"))
                    .then(|| (i + 2, close[i + 2], tk_str(i + 1).trim_start_matches("r#")))
            }).collect()
        } else {
            vec![]
        };
        let pm_scope = (!pms.is_empty()).then(|| crate::pm::Scope::with_brackets(pms, b, toks, &close));
        let tk = |k: usize| -> &[u8] { &b[toks[k].1..toks[k].2] };
        let sym = |k: usize, c: u8| k < toks.len() && toks[k].0 == 1 && b[toks[k].1] == c;
        let mut reps: Vec<(usize, usize, String, OriginMarks, Option<Context>)> = vec![];
        let mut eager_args: Vec<(usize, u32)> = vec![];
        let mut generated_definitions: Vec<(String, usize, usize)> = vec![];
        let mut i = 0;
        let n = toks.len();
        // Skip calls inside ranges already consumed by a preceding expansion.
        for candidate in calls {
            if candidate < i || close[candidate + 2] == usize::MAX { continue; }
            i = candidate;
            while eager_args.last().is_some_and(|&(end, _)| i >= end) {
                eager_args.pop();
            }
            // (the builtin's: `stringify!`, `std::stringify!` / `core::stringify!` and their absolute `::std::` form; not
            // a library's macro of that name, `re::stringify!` / `re::std::stringify!`, which can be another macro
            // re-exported under it, nor a `macro_rules! stringify` of the crate's own, which only the bare name calls:
            // `core::stringify!` is core's beside it, as std_path makes it)
            let colons = |k: usize| k >= 2 && sym(k - 1, b':') && sym(k - 2, b':');
            // (a label or a lifetime is no path segment: `break 'done ::std::stringify!(..)`. The tokens keep only its
            // name; the quote is the byte before it)
            let label = |k: usize| toks[k].1 > 0 && b[toks[k].1 - 1] == b'\'';
            let (_, ident_start, ident_end) = toks[i];
            let name = text.get(ident_start..ident_end).unwrap_or("");
            let is_stringify = name == "stringify";
            let qualified = colons(i);
            let bare_stringify = is_stringify && !qualified;
            // A textual definition made by a previous invocation is
            // more expanded than an already visible outer binding.
            if !qualified && !generated_definitions.is_empty() {
                let display = display_macro_name(name);
                if generated_definitions.iter().any(|(n, start, end)| i < *end && n == display
                    && (crate::lexer::is_std_macro(display) || first.get(name).is_some_and(|at| at < start)))
                {
                    let at = crate::parse::pos_at(&text, ident_start, crate::parse::Pos { line: 1, col: 0 });
                    return Err(format!("{}:{}: `{display}` is ambiguous (E0659)", at.line, at.col + 1));
                }
            }
            // An arm can outlive the lookup below. Keep any scope-specific
            // spelling separate from the spans updated by transcription.
            let scoped = if qualified || origins.scoped_bindings.is_empty() {
                None
            } else {
                Some(origins.scoped_name(name, ident_start).to_owned())
            };
            let key = scoped.as_deref().unwrap_or(name);
            let module_target = aliases.module_macros.as_deref().and_then(|paths| {
                aliases.exported_module_call(paths, i, tk_str, |segment| toks[segment].0 == 0 && !label(segment))
            });
            let imported = || {
                if aliases.names.is_empty() {
                    return None;
                }
                let qualifier = if !colons(i) {
                    None
                } else if i >= 3 && toks[i - 3].0 == 0 && !colons(i - 3) {
                    std::str::from_utf8(tk(i - 3)).ok()
                } else {
                    return None;
                };
                Some((aliases.binding(key, i, qualifier)?.target, qualifier.is_some()))
            };
            let choice = arms::Choice::default();
            let arm_cache = arms.filter(|_| usage.is_none());
            let call_edition = if arm_cache.is_some() { origin_at(&origins, toks[i + 2].2).0 } else { edition };
            let arm_input = || (&text[toks[i + 2].2..toks[close[i + 2]].1], call_edition);
            let direct_rules = |target: &str| Some(choice.select(macros.0.get(target)?, arm_cache, arm_input));
            let lookup = |key: &str| if key.starts_with('\0') { local_macros.get(key) } else { direct_rules(key) };
            let mut rules = if let Some(target) = module_target {
                lookup(target)
            } else {
                let preferred = || {
                    let (target, qualified) = imported()?;
                    local.prefer_rules(name, ident_start, target, qualified)
                };
                aliases.has_local.then(preferred).flatten().or_else(|| {
                    // A qualified call to a local alias can wait for its
                    // module to be emitted in another round.
                    if qualified && aliases.has_local_alias(key) {
                        return None;
                    }
                    // A local location macro shadows the built-in only inside
                    // the textual range of its definition. An aliased import
                    // elsewhere must not change earlier uses.
                    if !qualified && matches!(key, "module_path" | "file" | "line" | "column")
                        && local_macros.names.contains_key(key)
                        && local_macros.target(key, ident_start, &origins.edits).is_none()
                    {
                        return None;
                    }
                    let direct = macros.0.get(key)?;
                    // A generated local macro can be defined at several sites. Its
                    // literal references belong to the definition visible here.
                    if !qualified
                        && (local_macros.dependency_collisions.iter().any(|name| name == key)
                            || local_macros.names.get(key).is_some_and(|defs| defs.len() > 1))
                        && let Some(target) = local_macros.target(key, ident_start, &origins.edits)
                    {
                        return local_macros.get(target);
                    }
                    // The unqualified entry can belong to a transitive
                    // dependency. A visible import selects the definition
                    // even when it keeps the original name. A textual
                    // macro above still wins over that import.
                    if direct.0.later.is_some() && dependency_routes.is_some()
                        && let Some((target, _)) = imported()
                        && target != key
                        && let Some(selected) = lookup(target)
                    {
                        return Some(selected);
                    }
                    // The workspace appends exports of transitive dependencies as well, for
                    // qualified calls in expansions. They do not shadow a prelude macro.
                    if !qualified && matches!(key, "println" | "print" | "eprintln" | "eprint" | "write" | "writeln"
                        | "format" | "format_args" | "vec" | "dbg" | "panic" | "assert" | "assert_eq" | "assert_ne"
                        | "debug_assert" | "debug_assert_eq" | "debug_assert_ne" | "matches" | "unreachable" | "todo" | "unimplemented")
                        && direct.0.later.is_some()
                        && imported().is_none() && !has_macro_use_extern
                    {
                        return None;
                    }
                    Some(choice.select(direct, arm_cache, arm_input))
                })
            }.or_else(|| lookup(imported()?.0));
            if is_stringify
                && ((bare_stringify && rules.is_none())
                    || (i >= 3
                        && toks[i - 3].0 == 0
                        && matches!(tk(i - 3), b"std" | b"core")
                        && !(colons(i - 3) && i >= 6 && toks[i - 6].0 == 0 && path_seg(tk(i - 6)) && !label(i - 6))))
                && std_aliases.standard_call(i, tk_str).is_none()
            {
                // Built-in `stringify!` keeps its input as written, including calls to proc macros.
                i = close[i + 2] + 1;
                continue;
            }
            if has_pin_module {
                let explicit = (name == "pin" && i >= 6 && colons(i) && tk(i - 3) == b"pin"
                    && colons(i - 3) && matches!(tk(i - 6), b"core" | b"std") && std_path(b, toks, i))
                    .then(|| if colons(i - 6) { i - 8 } else { i - 6 });
                // A local macro_rules! binding has textual precedence over
                // an import. Macros supplied by dependencies do not.
                let imported = || {
                    let (start, _, target) = std_aliases.standard_call(i, tk_str)?;
                    let after_call = first.get(name).is_some_and(|&definition| {
                        definition != usize::MAX && definition > origins.source_offset(ident_start)
                    });
                    (target == "pin" && (after_call || rules.is_none_or(|rules| rules.iter().all(|rule| rule.external))))
                        .then_some(start)
                };
                if let Some(start) = explicit.or_else(imported) {
                    let end = close[i + 2];
                    let first = toks[i + 2].2;
                    let last = if end > i + 3 && sym(end - 1, b',') { toks[end - 1].1 } else { toks[end].1 };
                    let arg = &text[first..last];
                    if !crate::parse::valid_expr_fragment(arg) {
                        let before = &text[..ident_start];
                        let line = before.bytes().filter(|&c| c == b'\n').count() + 1;
                        let col = before.rsplit('\n').next().unwrap_or("").chars().count() + 1;
                        return Err(format!("{line}:{col}: pin! expects one expression"));
                    }
                    const PREFIX: &str = "(::core::pin::Pin { pointer: &mut { ";
                    let replacement = format!("{PREFIX}{arg} }} }})");
                    let start = toks[start].1;
                    let mut marks = Vec::new();
                    if let Some(spans) = &origins.spans {
                        marks.extend(toks[i + 3..end].iter().filter(|&&(_, at, _)| at < last).map(|&(_, at, _)| {
                            (PREFIX.len() + at - first, OriginMark::Token(spans.at(at)))
                        }));
                        marks.push((PREFIX.len() + arg.len(), OriginMark::Token(spans.at(start))));
                    }
                    if round == depth_limit && deep.is_none() {
                        deep = Some((name.to_string(), origins.source_offset(start)));
                    }
                    reps.push((start, toks[end].2, replacement, marks, None));
                    i = end + 1;
                    continue;
                }
            }
            // (a path from `core` / `std` / `alloc` names their macro, not a `macro_rules!` of that name: embassy's
            // `macro_rules! assert { .. => { ::core::assert!($($x)*); } }`, which would call itself without end)
            if rules.is_some() && i >= 3 && sym(i - 1, b':') && std_path(b, toks, i) && module_target.is_none() {
                rules = None;
            }
            // (a proc macro's function-like call: `name!(..)`, `path::name!(..)`, a name no `macro_rules!` has. A path
            // from a proc-macro crate's name, or a library's that re-exports its macro (`pm::answer!()`,
            // `re::answer!()`), is that crate's even beside a `macro_rules! answer`)
            let pm_bang = match &pm_scope {
                Some(sc) if tk(i) != b"macro_rules" => {
                    let mut segs = vec![name];
                    let mut k = i;
                    while k >= 3 && toks[k - 3].0 == 0 && path_seg(tk(k - 3)) && sym(k - 2, b':') && sym(k - 1, b':') {
                        segs.insert(0, std::str::from_utf8(tk(k - 3)).unwrap_or(""));
                        k -= 3;
                    }
                    let own = sc.names_crate_at(&segs, i);
                    if rules.is_none() || own {
                        sc.resolve_at(&segs, crate::pm::Kind::Bang, i).inspect(|_| rules = None)
                    } else {
                        None
                    }
                }
                _ => None,
            };
            let builtin_reexport = if !builtin_reexports.is_empty() && pm_bang.is_none() {
                builtin_reexport_call(toks, i, tk_str, builtin_reexports)
            } else {
                None
            };
            if let Some((start, builtin @ (ReexportedBuiltinMacro::Concat | ReexportedBuiltinMacro::Stringify))) = builtin_reexport {
                let end = close[i + 2];
                let name = if builtin == ReexportedBuiltinMacro::Concat { "concat" } else { "stringify" };
                reps.push((toks[start].1, ident_end, format!("::core::{name}"), Vec::new(), None));
                i = end + 1;
                continue;
            }
            if origins.track_file && close[i + 2] == i + 3 && pm_bang.is_none()
                && let Some((start, filename)) = file_macro_expansion(
                    &src_lines, source_files, &origins, &std_aliases, b, toks, i, rules.is_none(),
                    builtin_reexport.filter(|&(_, macro_)| macro_ == ReexportedBuiltinMacro::File).map(|(start, _)| start),
                )
            {
                reps.push((start, toks[i + 3].2, filename, Vec::new(), None));
                i += 4;
                continue;
            }
            // (`line!()`: the line in the call's file, where the source's lines are not its files' (cfg::source_lines))
            let line_call = match builtin_reexport {
                Some((start, ReexportedBuiltinMacro::Line)) => Some(start),
                // (not a `macro_rules!` a path names: `std::line!()` of a local `mod std`)
                None if !source_lines.is_empty() && pm_bang.is_none() && rules.is_none() => {
                    location_macro_start("line", &std_aliases, b, toks, i, rules.is_none())
                }
                _ => None,
            };
            if close[i + 2] == i + 3 && let Some(start) = line_call {
                let line = src_lines.line(&origins, toks[start].1);
                if let Some(index) = source_lines.partition_point(|&(first, _)| first <= line).checked_sub(1) {
                    let (first, original) = source_lines[index];
                    reps.push((toks[start].1, toks[i + 3].2, format!("{}u32", original + line - first), Vec::new(), None));
                    i += 4;
                    continue;
                }
            }
            if track_module_path && close[i + 2] == i + 3 && pm_bang.is_none()
                && let Some(start) = builtin_reexport.filter(|&(_, macro_)| macro_ == ReexportedBuiltinMacro::ModulePath).map(|(start, _)| start)
                    .or_else(|| location_macro_start("module_path", &std_aliases, b, toks, i, rules.is_none()))
            {
                let mut path = crate_name.unwrap().to_owned();
                for &(_, _, name) in modules.iter().filter(|&&(open, end, _)| open < i && i < end) {
                    path.push_str("::");
                    path.push_str(name);
                }
                reps.push((toks[start].1, toks[i + 3].2, format!("{path:?}"), Vec::new(), None));
                i += 4;
                continue;
            }
            if rules.is_none() && pm_bang.is_none() {
                // A built-in column emitted by the macro template uses the
                // original invocation site, before expansion made it wider.
                if resolve_columns && name == "column" && !colons(i) && close[i + 2] == i + 3
                    && origins.spans.as_ref().is_some_and(|spans| spans.at(ident_start).context.expansion != 0)
                {
                    let original = origins.source_offset(ident_start);
                    if let Some(prefix) = src.get(..original) {
                        let column = prefix.rsplit('\n').next().unwrap_or("").chars().count() + 1;
                        reps.push((ident_start, toks[i + 3].2, format!("{column}u32"), Vec::new(), None));
                        i += 4;
                        continue;
                    }
                }
                if eager_literal_builtin(name) && (!colons(i) || std_path(b, toks, i)) {
                    eager_args.push((close[i + 2], depth[i] + 1));
                }
                i += 1;
                continue;
            }
            // Each enclosing eager builtin uses a recursion level of its own.
            if !eager_args.is_empty() && round.saturating_add(eager_args.len()) >= depth_limit {
                return Err(depth_error(&origins, ident_start, name).unwrap_or_else(||
                    too_deep(src, Some((name.to_owned(), origins.source_offset(ident_start))), depth_limit)));
            }
            // (textual scope: a `macro_rules!` macro is usable only after its definition; E0433-like
            // "cannot find macro" for `m!()` above the only `macro_rules! m` (not `crate::m!` / exported ones))
            if rules.is_some() && round == 0 && !(i >= 2 && sym(i - 1, b':')) {
                // (`use m;` after the definition makes it a path-scoped item, usable above too)
                let later = first.get(name).is_some_and(|&d| d != usize::MAX && toks[i].1 < d)
                    && !(0..toks.len().saturating_sub(1)).any(|k| toks[k].0 == 0 && tk(k) == b"use" && {
                        let mut j = k + 1;
                        // Only the imported name can supply a path-scoped
                        // macro. `fmt` in `use std::fmt::Display` names a
                        // module, and `use m as other` introduces only other.
                        while j + 1 < toks.len() && !sym(j, b';') {
                            if toks[j].0 == 0 && tk(j) == name.as_bytes()
                                && (sym(j + 1, b';') || sym(j + 1, b',') || sym(j + 1, b'}'))
                            {
                                return true;
                            }
                            j += 1;
                        }
                        false
                    });
                // (`pub m!(..);` in an item list)
                let vis = i >= 1 && toks[i - 1].0 == 0 && tk(i - 1) == b"pub";
                if later || vis {
                    let at = toks[if vis { i - 1 } else { i }].1;
                    let line = b[..at].iter().filter(|&&c| c == b'\n').count() + 1;
                    let ls = b[..at].iter().rposition(|&c| c == b'\n').map(|k| k + 1).unwrap_or(0);
                    let col = text[ls..at].chars().count();
                    if vis {
                        return Err(format!("{line}:{}: can't qualify macro invocation with `pub`", col + 1));
                    }
                    return Err(format!("{line}:{}: cannot find macro `{name}` in this scope", col + 1));
                }
            }
            let ge = close[i + 2];
            // The expression guard and replacement both need the containing
            // scope. Scanning back to the opening brace can cross a large body.
            let item_position = std::cell::OnceCell::new();
            let in_items = || *item_position.get_or_init(|| depth[i] == 0 || item_scope(b, toks, &close, &depth, i));
            // (`line:col` of the call, for an error: counted only then, as it reads the text up to the call)
            let at = toks[i].1;
            let pos = || {
                let line = b[..at].iter().filter(|&&c| c == b'\n').count() + 1;
                let ls = b[..at].iter().rposition(|&c| c == b'\n').map(|k| k + 1).unwrap_or(0);
                (line, text[ls..at].chars().count())
            };
            let mut definition_editions = Vec::new();
            let mut template_context = None;
            let body: Option<String> = match rules {
                Some(rules) => {
                    let args_start = toks[i + 2].2;
                    let arguments = &text[args_start..toks[ge].1];
                    let ts = macro_arguments(arguments).map_err(|e| macro_lex_error(&text, args_start, arguments, e))?;
                    let ts = edition_tokens(ts, arguments, origin_at(&origins, args_start).0);
                    let mut args: Vec<TokenTree> = ts.into_iter().collect();
                    let mut found = None;
                    FRAG_FATAL.with(|c| c.set(None));
                    // (the rule that takes the opaque fragments other macros passed on, as rustc's; else the rules
                    // read with their tokens, as before)
                    let mut opaque = None;
                    let off = opaque_off();
                    if arguments.contains(OPAQUE_FRAGMENT) && opaque_read() {
                        let kept = opaque_fragments(&args, true);
                        opaque = opaque_match(rules, &kept, |r| r.edition).map(|index| (index, kept));
                        args = opaque_fragments(&args, false);
                    }
                    let rules_macro = |name: &str| !off && macros.contains_key(name);
                    for (index, r) in rules.iter().enumerate() {
                        let mut binds = HashMap::default();
                        let matched = match &opaque {
                            Some((chosen, kept)) => index == *chosen && match_pat(&r.pat, kept, &mut binds, r.edition),
                            None => match_pat(&r.pat, &args, &mut binds, r.edition),
                        };
                        if matched {
                            choice.remember(arms, rules, r);
                            if let Some(usage) = &mut usage {
                                usage.mark(rules, index);
                            }
                            if r.edition >= 2018 && arguments.contains("async") && !src.contains("async_trait_bounds")
                                && let Some(lc) = async_bound_fragment(&r.pat, &binds)
                            {
                                let base = crate::parse::pos_at(&text, args_start, crate::parse::Pos { line: 1, col: 0 });
                                let line = base.line as usize + lc.line - 1;
                                let col = if lc.line == 1 { base.col as usize + lc.column } else { lc.column };
                                return Err(format!("{line}:{}: `async` trait bounds are unstable (E0658)", col + 1));
                            }
                            if may_name_keyword_lifetime(arguments) {
                                if let Some((lc, label)) = keyword_lifetime_fragment(&r.pat, &binds) {
                                    let base = crate::parse::pos_at(&text, args_start, crate::parse::Pos { line: 1, col: 0 });
                                    let line = base.line as usize + lc.line - 1;
                                    let col = if lc.line == 1 { base.col as usize + lc.column } else { lc.column };
                                    return Err(format!("{line}:{}: {} cannot use keyword names", col + 1, if label { "labels" } else { "lifetimes" }));
                                }
                            }
                            let mut body = String::new();
                            template_context = origins.spans.as_mut().map(|spans| spans.expansion(r.edition, r.external));
                            let input_edition = |at| origin_at(&origins, args_start + at).0;
                            let input_span = |at| origins.spans.as_ref().unwrap().at(args_start + at);
                            let proc_input = |at| {
                                let input = args_start + at;
                                origins.proc_input_offset(input).map(|_| input)
                            };
                            // (an argument an expansion wrote is where it recorded it; one the source wrote, there. A call
                            // in a template is no source's: the walk back through the edits is for the others)
                            let call_base = track_locations
                                .then(|| origins.spans.as_ref().is_some_and(|spans| spans.at(toks[i + 2].1).context.expansion == 0))
                                .filter(|&own| own)
                                .and_then(|_| origins.original_range(args_start, toks[ge].1));
                            let input_location = |at: usize| {
                                let spans = origins.spans.as_ref()?;
                                spans.proc_location(args_start + at).or_else(|| lines.as_ref()?.at(call_base? + at))
                            };
                            let template_location = |local: usize| r.site.as_ref()?.locate(local, lines.as_ref()?);
                            let mut editions = (!macro_editions.is_empty() || template_context.is_some()).then(|| DefinitionEditions {
                                template: r.edition,
                                input: &input_edition,
                                spans: template_context.map(|template| SpanTranscription {
                                    template,
                                    input: &input_span,
                                    uniform: origins.spans.as_ref()
                                        .filter(|_| !track_locations && origins.proc_inputs.is_empty())
                                        .and_then(|s| s.uniform_origin(args_start, toks[ge].1)),
                                    proc_input: (!origins.proc_inputs.is_empty()).then_some(&proc_input as &dyn Fn(usize) -> Option<usize>),
                                }),
                                marks: Vec::new(),
                                locations: track_locations.then_some(LocationTranscription { template: &template_location, input: &input_location }),
                                occurrence: None,
                                fragment_starts: HashMap::default(),
                                struct_fields: false,
                            });
                            if (!binds.is_empty() || r.pat.is_empty()) && let Some((span, input, msg)) = restricted_path(r, &binds, src, || matches_pattern(b, toks, &close, &depth, i)) {
                                // For an argument generated by another local rule, replay
                                // with token locations only on the diagnostic path. Procedural
                                // macros must not run a second time.
                                if input && round > 0 && !track_locations && pms.is_empty()
                                    && origins.original_range(args_start, toks[ge].1).is_none()
                                {
                                    let mut located = out_spans.as_deref().cloned().unwrap_or_else(|| MacroSpans::new(edition)).with_locations();
                                    if let Err(error) = expand_joined(src, cfg, pms, crate_module, track_aliases, resolve_columns, Some(&mut located), None, module_discovery_marker, None) {
                                        return Err(error);
                                    }
                                }
                                let location = span_start(span).and_then(|at| {
                                    if input {
                                        input_location(at).or_else(|| LineIndex::new(&text).at(args_start + at))
                                    } else if r.external {
                                        // Dependency definitions are appended after the user's source.
                                        None
                                    } else {
                                        r.site.as_ref()?.locate(at, lines.as_ref().unwrap_or_else(|| error_lines.get_or_init(|| LineIndex::new(src))))
                                    }
                                });
                                let (line, col) = location.unwrap_or_else(|| {
                                    let (l, c) = pos();
                                    (l as u32, c as u32)
                                });
                                return Err(format!("{line}:{}: {msg}", col + 1));
                            }
                            // In a growing recursion, keep the site of the
                            // recursive invocation from the selected arm.
                            if round > 1 && growing_at.is_none() && text.len() > limit / 8 {
                                fn recursive_call(body: &[Pt], name: &str) -> Option<proc_macro2::Span> {
                                    for (i, part) in body.iter().enumerate() {
                                        match part {
                                            Pt::Tok(TokenTree::Ident(id)) if id == name &&
                                                matches!(body.get(i+1), Some(Pt::Tok(TokenTree::Punct(p))) if p.as_char() == '!') => return Some(id.span()),
                                            Pt::Group(_, children, _) | Pt::Rep(children, ..) => {
                                                if let Some(at) = recursive_call(children, name) { return Some(at); }
                                            }
                                            _ => {}
                                        }
                                    }
                                    None
                                }
                                growing_at = recursive_call(&r.body, tk_str(i)).and_then(span_start).and_then(|at| {
                                    r.site.as_ref()?.locate(at, lines.as_ref().unwrap_or_else(|| error_lines.get_or_init(|| LineIndex::new(src))))
                                });
                            }
                            let template_error = |span, message: &str| {
                                let (line, col) = span_start(span).and_then(|at| {
                                    r.site.as_ref()?.locate(at, lines.as_ref().unwrap_or_else(|| error_lines.get_or_init(|| LineIndex::new(src))))
                                }).unwrap_or_else(|| {
                                    let (l, c) = pos();
                                    (l as u32, c as u32)
                                });
                                format!("{line}:{}: {message}", col + 1)
                            };
                            if r.module_scope && !in_items() {
                                if let Some((span, msg)) = free_template_control(&r.body) {
                                    return Err(template_error(span, &msg));
                                }
                                // A captured expression keeps its own context. A literal
                                // name in a module-level macro cannot see the caller's let.
                                if r.pat.is_empty() && i != 0 && !matches!(tk(i - 1), b"let" | b"<" | b":" | b"as" | b"->")
                                    && let Some(n) = template_value(&r.body)
                                {
                                    let name = n.to_string();
                                    let local = (1..i).rev().find(|&k| tk(k) == name.as_bytes()
                                        && (tk(k - 1) == b"let" || tk(k - 1) == b"for" && tk(k + 1) == b"in"));
                                    if let Some(k) = local && (k..i).all(|j| depth[j] >= depth[k])
                                        && !(1..toks.len()).any(|j| tk(j) == name.as_bytes()
                                            && matches!(tk(j - 1), b"fn" | b"static" | b"const" | b"struct" | b"use" | b"as"))
                                    {
                                        return Err(template_error(n.span(), &format!("cannot find value `{n}` in this scope (E0425)")));
                                    }
                                }
                            }
                            if i >= 3 && tk(i - 3) == b"format_args" && sym(i - 2, b'!') && sym(i - 1, b'(')
                                && let [Pt::Group(Delimiter::Brace, _, span)] = r.body.as_slice()
                            {
                                return Err(template_error(*span, "format argument must be a string literal"));
                            }
                            if gated_macros && !r.external && let Some((span, msg)) = nested_macro_gate(&r.body, src) {
                                let (line, col) = span_start(span).and_then(template_location).unwrap_or_else(|| {
                                    let (line, col) = pos();
                                    (line as u32, col as u32)
                                });
                                return Err(format!("{line}:{}: {msg} (E0658)", col + 1));
                            }
                            // An invocation in item position consumes its own
                            // semicolon. It cannot lend it to the invocation
                            // emitted by the selected transcriber.
                            if let [Pt::Var(..) | Pt::Tok(TokenTree::Ident(_)), Pt::Tok(TokenTree::Punct(bang)),
                                Pt::Group(Delimiter::Parenthesis | Delimiter::Bracket, _, span)] = r.body.as_slice()
                                && bang.as_char() == '!' && (i == 0 || matches!(tk(i - 1), b"{" | b"}" | b";" | b"]"))
                                // Preserve an explicit diagnostic from the selected arm.
                                && !matches!(&r.body[0], Pt::Tok(TokenTree::Ident(name)) if name == "compile_error")
                                && in_items()
                            {
                                let msg = "macros that expand to items must be delimited with braces or followed by a semicolon";
                                if r.external {
                                    let (line, col) = pos();
                                    return Err(format!("{line}:{}: {msg}", col + 1));
                                }
                                return Err(template_error(*span, msg));
                            }
                            if !r.external && let [Pt::Var(name, _, span)] = r.body.as_slice() {
                                let diagnostic = if matches!(binds.get(name), Some(Bind::Many(_))) {
                                    Some(format!("variable `{name}` is still repeating at this depth"))
                                } else if matches!(fragment(&r.pat, name), Some("expr" | "expr_2021"))
                                    && i > 0 && matches!(tk(i - 1), b"{" | b";" | b"}")
                                    && item_scope(b, toks, &close, &depth, i)
                                {
                                    Some("macro expansion ignores `expr` metavariable in item context".to_owned())
                                } else { None };
                                if let Some(msg) = diagnostic {
                                    let (line, col) = span_start(*span).and_then(template_location).unwrap_or_else(|| {
                                        let (line, col) = pos();
                                        (line as u32, col as u32)
                                    });
                                    return Err(format!("{line}:{}: {msg}", col + 1));
                                }
                            }
                            if !r.external && let [Pt::Tok(TokenTree::Ident(kw))] = r.body.as_slice()
                                && kw == "let" && in_items()
                            {
                                let (line, col) = span_start(kw.span()).and_then(template_location).unwrap_or_else(|| {
                                    let (line, col) = pos();
                                    (line as u32, col as u32)
                                });
                                return Err(format!("{line}:{}: macro expansion ignores keyword `let` in item context", col + 1));
                            }
                            // A parenthesized invocation at the end of a block
                            // or directly after `=` must supply an expression.
                            // Check before wrapping the expansion in a block.
                            if r.external && sym(ge, b')')
                                && matches!(r.body.last(), Some(Pt::Tok(TokenTree::Punct(p))) if p.as_char() == ';')
                                && !cfg.is_some_and(|c| c.cap_lints)
                                && memchr::memmem::find(b, b"semicolon_in_expressions_from_non_local_macros").is_some()
                            {
                                let mut start = i;
                                while start >= 3 && colons(start) && toks[start - 3].0 == 0 { start -= 3; }
                                if start > 0 && (sym(start - 1, b'=') || start > 1 && sym(start - 2, b'=') && sym(start - 1, b'>')
                                    || sym(ge + 1, b'}') && matches!(tk(start - 1), b"{" | b";" | b"}") && !in_items())
                                    && unused::Scope::foreign_semicolon_denied(&unused::Scope::all(b, toks, &close), i)
                                {
                                    let at = crate::parse::pos_at(&text, toks[start].1, crate::parse::Pos { line: 1, col: 0 });
                                    return Err(format!("{}:{}: trailing semicolon in macro used in expression position", at.line, at.col + 1));
                                }
                            }
                            // Wrapping an expression expansion in a block would
                            // silently accept additional statements. Diagnose the
                            // first ignored token before constructing that block.
                            // A braced invocation in statement position can
                            // expand to items followed by a tail expression.
                            if !r.external && i > 0 && (sym(i - 1, b'=') || sym(i - 1, b'(')
                                || tk(i - 1) == b"return" || i > 1 && sym(i - 2, b'=') && sym(i - 1, b'>')
                                || !sym(ge, b'}') && sym(ge + 1, b'}') && matches!(tk(i - 1), b"{" | b";" | b"}") && !in_items())
                                && !matches!(r.body.first(), Some(Pt::Tok(TokenTree::Ident(id))) if id == "let")
                            {
                                for pair in r.body.windows(2) {
                                    if let [Pt::Tok(prev), Pt::Tok(next)] = pair
                                        && (matches!(prev, TokenTree::Punct(p) if p.as_char() == ';')
                                            || matches!((prev, next), (TokenTree::Literal(_), TokenTree::Literal(_))))
                                    {
                                        return Err(template_error(next.span(), &format!("macro expansion ignores `{next}` and any tokens following")));
                                    }
                                }
                            }
                            if !r.external && sym(ge, b')') && i > 0
                                && (sym(i - 1, b'=') || i > 1 && sym(i - 2, b'=') && sym(i - 1, b'>')
                                    || sym(ge + 1, b'}') && matches!(tk(i - 1), b"{" | b";" | b"}")
                                    && !in_items())
                            {
                                let error = match r.body.as_slice() {
                                    [] => Some((None, "macro expansion ends with an incomplete expression")),
                                    [Pt::Tok(TokenTree::Punct(p)), ..] if p.as_char() == ';' =>
                                        Some((Some(p.span()), "expected expression, found `;`")),
                                    [Pt::Tok(TokenTree::Ident(name)), ..] if name == "struct" || name == "enum" || name == "let" || name == "extern" =>
                                        Some((Some(name.span()), "expected expression, found keyword")),
                                    [.., Pt::Tok(TokenTree::Punct(p))] if p.as_char() == ';'
                                        && memchr::memmem::find(text.as_bytes(), b"semicolon_in_expressions_from_macros").is_none() && memchr::memmem::find(text.as_bytes(), b"allow(future_incompatible").is_none() =>
                                        Some((Some(p.span()), "trailing semicolon in macro used in expression position")),
                                    _ => None,
                                };
                                if let Some((span, message)) = error {
                                    let (line, col) = span.and_then(span_start).and_then(template_location).unwrap_or_else(|| {
                                        let (line, col) = pos();
                                        (line as u32, col as u32)
                                    });
                                    return Err(format!("{line}:{}: {message}", col + 1));
                                }
                            }
                            transcribe_h(r, &binds, &mut body, editions.as_mut(), arguments.contains("__mh"), &rules_macro)?;
                            if i > 0 && tk(i - 1) == b"let" && sym(ge + 1, b'=')
                                && let [Pt::Tok(TokenTree::Ident(n))] = r.body.as_slice()
                                && n.to_string().starts_with(char::is_lowercase)
                                && n != "true" && n != "false" && n != "self"
                            {
                                body = format!("{n}__mh");
                            }
                            let expansion = body.trim_start();
                            // Source loading has already checked written file modules.
                            // A generated declaration inside a block needs a path too.
                            if !r.external && expansion.starts_with("mod ") && !in_items()
                                && file_module_items(expansion)
                                && let Some(Pt::Tok(TokenTree::Ident(kw))) = r.body.first()
                                && kw == "mod"
                            {
                                let at = span_start(kw.span()).and_then(|at| r.site.as_ref()?.locate(at,
                                    lines.as_ref().unwrap_or_else(|| error_lines.get_or_init(|| LineIndex::new(src)))));
                                let (line, col) = at.unwrap_or_else(|| (pos().0 as u32, pos().1 as u32));
                                return Err(format!("{line}:{}: {}", col + 1, crate::srcmap::BLOCK_FILE_MODULE));
                            }
                            // An empty statement captured by a stmt fragment can carry
                            // outer attributes. Diagnose the substituted statement
                            // at its occurrence in the template.
                            if !r.external && expansion.starts_with('#') && expansion.trim_end().ends_with(';')
                                && let Some(Pt::Var(_, _, span)) = r.body.last()
                                && !in_items() && !cfg.is_some_and(|c| c.cap_lints)
                            {
                                let ts = crate::lexer::tokenize(expansion.as_bytes());
                                let (ends, _) = brackets(expansion.as_bytes(), &ts);
                                let mut j = 0;
                                while j + 1 < ts.len() && expansion.as_bytes()[ts[j].1] == b'#'
                                    && expansion.as_bytes()[ts[j + 1].1] == b'[' && ends[j + 1] != usize::MAX {
                                    j = ends[j + 1] + 1;
                                }
                                if j + 1 == ts.len() && unused::Scope::redundant_semicolons_denied(&unused::Scope::all(b, toks, &close), i) {
                                    let at = span_start(*span).and_then(|at| r.site.as_ref()?.locate(at,
                                        lines.as_ref().unwrap_or_else(|| error_lines.get_or_init(|| LineIndex::new(src)))));
                                    let (line, col) = at.unwrap_or_else(|| (pos().0 as u32, pos().1 as u32));
                                    return Err(format!("{line}:{}: unnecessary trailing semicolon", col + 1));
                                }
                            }
                            if r.external && (expansion.starts_with("use") || expansion.starts_with("mod")) {
                                let qualifier = if qualified && i >= 3 && !colons(i - 3) { Some(tk_str(i - 3)) } else { None };
                                let weak = !qualified && aliases.binding(name, i, None).is_some_and(|binding| {
                                    binding.glob || depth.get(binding.start).is_some_and(|&d| d < depth[i])
                                });
                                if expansion_shadows_path(expansion, name, qualifier, weak) {
                                    let (line, col) = pos();
                                    let segment = qualifier.unwrap_or(name);
                                    return Err(format!("{line}:{}: `{segment}` is ambiguous (E0659)", col + 1));
                                }
                            }
                            if expansion.starts_with("macro_rules") {
                                let ts = crate::lexer::tokenize(expansion.as_bytes());
                                if let [(_, _, a), (_, b, c), (0, start, end), ..] = ts.as_slice()
                                    && &expansion[..*a] == "macro_rules" && &expansion[*b..*c] == "!"
                                {
                                    let scope_end = (0..i).rev().find_map(|j| (close[j] < n && close[j] > i).then_some(close[j])).unwrap_or(n);
                                    generated_definitions.push((display_macro_name(&expansion[*start..*end]).into(), ident_start, scope_end));
                                }
                            }
                            if (r.edition >= 2018 || edition >= 2018)
                                && body.trim_start().strip_prefix("use").is_some_and(|s| s.trim_start().starts_with('*'))
                            {
                                let (line, col) = pos();
                                return Err(format!("{line}:{}: cannot glob-import all possible crates", col + 1));
                            }
                            // Root extern bindings introduced during expansion cannot shadow
                            // an explicit crate or an entry in the extern prelude. Check the
                            // actual substitution before cfg lowers the item to a use alias.
                            if !r.external && depth[i] == 0 && body.trim_start().starts_with("extern")
                                && let Some(cfg) = cfg
                                && let Some(message) = expanded_extern_error(&body, cfg, src)
                            {
                                let at = match r.body.first() {
                                    Some(Pt::Tok(TokenTree::Ident(kw))) => span_start(kw.span()).and_then(|at| r.site.as_ref()?.locate(at, lines.as_ref().unwrap_or_else(|| error_lines.get_or_init(|| LineIndex::new(src))))),
                                    _ => None,
                                };
                                let (line, col) = at.unwrap_or_else(|| {
                                    let (line, col) = pos();
                                    (line as u32, col as u32)
                                });
                                return Err(format!("{line}:{}: {message}", col + 1));
                            }
                            if let Some(editions) = editions {
                                definition_editions = editions.marks;
                            }
                            found = Some(body);
                            break;
                        }
                        if let Some(kind) = FRAG_FATAL.with(|c| c.get()) {
                            let (line, col) = pos();
                            return Err(bad_fragment_error(line, col, tk(i), kind));
                        }
                    }
                    found
                }
                None => {
                    let (lib, name) = pm_bang.expect("a proc macro's call");
                    pm_done = true;
                    let args_start = toks[i + 2].2;
                    // (a proc macro takes the fragments' tokens: the markers of the fragments a transcription passed on
                    // to its name, as a `macro_rules!` one of the same name's (`pm::make!($t)` beside a
                    // `macro_rules! make`), are blank, the places in the text kept)
                    let input = without_opaque_markers(&text[args_start..toks[ge].1]);
                    let expansion = crate::pm::expand_kind(lib, crate::pm::Kind::Bang, &name, None, &input, env).map_err(|error| {
                        let offset = error.span.map_or(at, |span| args_start + span.range.start);
                        origins.proc_diagnostic(src, &text, offset, &error.message)
                    })?;
                    definition_editions.extend(expansion.spans.into_iter().map(|(output, span)| {
                        (output, OriginMark::ProcInput(args_start + span.range.start))
                    }));
                    Some(expansion.text)
                }
            };
            let Some(body) = body else {
                // (rustc's "no rules expected `!`", at the furthest token a rule's leading literal tokens reach: the
                // `//!` a `(#[$m:meta])` rule cannot take)
                if let Some(e) = no_rules_expected(&text, toks[i + 2].2, toks[ge].1, rules.map(|rules| rules.as_ref()), origins.spans.as_ref()) {
                    return Err(e);
                }
                let (line, col) = pos();
                if ge == i + 3 {
                    return Err(format!("{line}:{}: unexpected end of macro invocation", col + 1));
                }
                return Err(format!("{line}:{}: no rules of `{}!` matched this call", col + 1, String::from_utf8_lossy(tk(i))));
            };
            // 式の位置は `({ .. })`、トップレベルと `mod` / `impl` / `trait` の中はアイテムとしてそのまま
            // (`const C: T = m!();` at the top or in an impl is an expression)
            // (`crate::m!(..);` / `::m!(..);` / `pm::bind!();`: where its path starts (not at a keyword before a
            // leading `::`, `return ::pm::m!()`))
            let mut ps = i;
            while colons(ps) {
                let colon = ps - 2;
                if colon == 0 || toks[colon - 1].0 != 0 || !path_seg(tk(colon - 1))
                    || origins.separates_tokens(toks[colon - 1].1, toks[colon].1)
                {
                    if toks[colon].2 == toks[colon + 1].1 {
                        ps = colon;
                    }
                    break;
                }
                ps -= 3;
            }
            // (`const N: i32 = pm::sum!() * 3;`: after `=` from the path's start)
            let top = in_items() && !(ps > 0 && sym(ps - 1, b'='));
            // (a call in statement position: the items it expands to are items of the enclosing block, not
            // of the `({ .. })` around the rest: `fn main() { m!(); S }` with `struct S;` from m)
            let stmt_pos = ps == 0 || sym(ps - 1, b';') || sym(ps - 1, b'{') || sym(ps - 1, b'}');
            // A braced call emitted separately after a tail expression may expand to disabled cfg arms
            // before it expands to nothing. Splice the continuation so cfg can remove it without
            // leaving a call of the tail expression, such as `value ({ })`.
            let after_expr = !top
                && !stmt_pos
                && sym(ge, b'}')
                && ps > 0
                && (body.trim().is_empty() || body.trim_start().starts_with('#')
                    && only_cfg_attrs(&body) && origins.separates_tokens(toks[ps - 1].1, toks[ps].1))
                && (toks[ps - 1].0 == 0 && !matches!(tk(ps - 1), b"return" | b"break" | b"in" | b"match" | b"if" | b"while" | b"else" | b"move" | b"mut") || toks[ps - 1].0 == 2 || tk(ps - 1).first().is_some_and(|c| c.is_ascii_digit()) || sym(ps - 1, b')') || (sym(ps - 1, b']') && !{
                    // (not an attribute's `]`, `#[allow(unused)] m! {}`: a statement's attribute, the call its statement)
                    let mut d = 0i32;
                    let mut j = ps - 1;
                    loop {
                        if sym(j, b']') {
                            d += 1;
                        } else if sym(j, b'[') {
                            d -= 1;
                            if d == 0 {
                                break;
                            }
                        }
                        if j == 0 {
                            break;
                        }
                        j -= 1;
                    }
                    j >= 1 && (sym(j - 1, b'#') || (sym(j - 1, b'!') && j >= 2 && sym(j - 2, b'#')))
                }));
            // (at the top, a call is an item only where an item starts: after an attribute too. Elsewhere it is
            // in an item's expression or type, `const N: u32 = 0 + m!(u8);`, and keeps the `;` after it; after
            // a binary operator its expansion is one operand, as rustc's is)
            let item_start = stmt_pos || sym(ps - 1, b']');
            let operand = top && !item_start && matches!(tk(ps - 1), b"+" | b"-" | b"*" | b"/" | b"%" | b"^" | b"|" | b"&" | b"!");
            // (not with attributes: a `#[cfg(false)]` item removed later would leave the attributes before it)
            // (`m! { .. }` in statement position is a statement by itself, whatever follows: `defer! { .. }
            // let x = ..;`)
            //  Attributes that are only `#[cfg(..)]` / `#[cfg_attr(..)]` (cfg-if's expansions) are evaluated with what they
            //  are on, so they leave nothing behind)
            //  A braced call followed by `.` / `?` is an expression's operand, `outer! {}.abs()`: kept in its block. A
            //  `..` / `..=` after it is no such `.`: `{ noop! {} .. }` is `..`)
            let dot = sym(ge + 1, b'.') && !(sym(ge + 2, b'.') && toks[ge + 2].1 == toks[ge + 1].2);
            let ends = ge + 1 >= toks.len() || sym(ge + 1, b';') || sym(ge + 1, b'}');
            let more = !ends && sym(ge, b'}') && !dot && !sym(ge + 1, b'?');
            let alone = ends || more;
            let spliced = !top && stmt_pos && alone && only_cfg_attrs(&body);
            // (the call's own `;` goes when the expansion ends a statement itself: no stray `;` after attributes)
            let drop_semi = spliced && sym(ge + 1, b';') && body.trim_end().ends_with(';');
            // A direct eager argument can expand to a literal or to another macro call that produces one.
            let eager_literal = eager_args.last().is_some_and(|&(_, arg_depth)| depth[i] == arg_depth)
                && literal_argument_expansion(&body);
            let rep = if operand {
                definition_editions.iter_mut().for_each(|(at, _)| *at += 1);
                format!("({body})")
            } else if top || after_expr || eager_literal {
                body
            } else if spliced {
                // (followed by `;` or the block's end: the statements go into the block as they are; the
                // expansion's own `let`s are already renamed for hygiene, so they do not capture names)
                if more { attributed_block_statement(body) } else { body }
            } else if stmt_pos {
                stmt_expansion(body, alone, more, &mut definition_editions)
            } else {
                wrap_expanded_expression(&body, &mut definition_editions)
            };
            let a = toks[ps].1;
            // (トップレベルの `name!(..);` の `;` も取る)
            let mut e = toks[ge].2;
            if ((top && item_start) || drop_semi) && sym(ge + 1, b';') {
                e = toks[ge + 1].2;
            }
            if round == depth_limit && deep.is_none() {
                if let Some(error) = depth_error(&origins, toks[i].1, tk_str(i)) {
                    return Err(error);
                }
                deep = Some((String::from_utf8_lossy(tk(i)).into_owned(), origins.source_offset(a)));
            }
            reps.push((a, e, rep, definition_editions, template_context));
            i = ge + 1;
        }
        if reps.is_empty() && !pm_done && !pending_env {
            if let Some(usage) = &usage {
                usage.check()?;
            }
            local_macros.captures.finish(&mut text, &mut origins);
            blank_opaque_markers(&mut text);
            if let Some(out) = out_spans {
                origins.finish_spans(out, src);
            }
            return Ok((Some(text), may_have_std_aliases));
        }
        defined = reps.iter().any(|r| r.2.contains("macro_rules"));
        // 後ろから置き換える (1 行に収めるので、置き換えた範囲の改行は残す)
        reps.sort_by_key(|r| std::cmp::Reverse(r.0));
        // (展開したものの中にマクロの名前が無ければ、もう一周しなくてよい。proc macro の出力は次の周でも読む)
        // (also when it names a proc macro: a `macro_rules!` that gives `pm::answer!()` or a `#[wasm_bindgen]` item)
        let names_pm = |t: &str| {
            pms.iter().any(|l| l.macros.iter().any(|(m, _)| t.contains(m.as_str())) || l.via.iter().any(|(_, a, _)| a != "*" && t.contains(a.as_str())))
                || pm_scope.as_ref().is_some_and(|sc| sc.aliases().any(|a| t.contains(a)))
        };
        let emits_pin_path = reps.iter().any(|r| may_reference_pin_module(&r.2));
        has_pin_module |= emits_pin_path;
        let again = pm_done || emits_pin_path || reps.iter().any(|r| {
            r.2.contains("macro_rules") || origins.has_macro(&r.2, &macros) || names_pm(&r.2)
                || aliases.names.keys().any(|name| r.2.contains(name.as_str()))
                || aliases.module_macros.as_deref().is_some_and(|modules| modules.may_emit_call(&r.2))
                || resolve_columns && r.2.contains("column")
                || !source_files.is_empty() && may_use_file_macro(&r.2)
                || !source_lines.is_empty() && may_use_line_macro(&r.2)
                || track_module_path && r.2.contains("module_path")
                || builtin_reexports.iter().any(|(path, _)| path.last().is_some_and(|leaf| r.2.contains(leaf.as_str())))
                || matches!(r.2.as_str(), "::core::concat" | "::core::stringify")
                || has_pin_module && r.2.as_bytes().contains(&b'!')
        });
        recheck_local_imports = !may_have_local_imports && reps.iter().any(|r| r.2.contains("use"));
        if (again || track_aliases) && !may_have_std_aliases {
            may_have_std_aliases = reps.iter().any(|r| may_import_std_macro_alias(&r.2));
        }
        let has_cfg = cfg.is_some_and(|c| {
            pm_done || reps.iter().any(|r| r.2.contains("cfg") || memchr::memmem::find(r.2.as_bytes(), b"extern crate").is_some() || (!c.test_harness && crate::cfg::may_have_test_attr(&r.2)))
        });
        let has_select = !has_cfg && reps.iter().any(|r| r.2.contains("cfg_select"));
        // (`env!($k)` in a template: its name is known only now)
        let has_env = std::mem::take(&mut pending_env) || pm_done || reps.iter().any(|r| r.2.contains("env"));
        // (the locations are put in their places once for the round's replacements, not moved at each)
        let located = if track_locations { origins.spans.as_mut().map(MacroSpans::take_locations) } else { None };
        let mut located_edits: Vec<crate::macro_spans::LocatedEdit> = Vec::new();
        let one_pass = !overlap_from_back(reps.iter().map(|r| (r.0, r.1)));
        let mut edits = Vec::new();
        for (a, e, rep, mut editions, context) in reps {
            let nl = text[a..e].bytes().filter(|&c| c == b'\n').count();
            let mut r = rep;
            let preserved = if r.starts_with("(::core::pin::Pin { pointer: &mut {") {
                r.bytes().filter(|&c| c == b'\n').count()
            } else {
                0
            };
            for _ in preserved..nl {
                r.push('\n');
            }
            if origins.spans.is_some() || !local_macros.captures.is_empty() || again && round < depth_limit {
                if located.is_some() {
                    let (mut own, mut occurrences) = (Vec::new(), Vec::new());
                    editions.retain(|&(at, mark)| match mark {
                        OriginMark::Located(line, col) => {
                            own.push((at, line, col));
                            false
                        }
                        OriginMark::Occurrence(line, col) => {
                            occurrences.push((at, line, col));
                            false
                        }
                        _ => true,
                    });
                    for marks in [&mut own, &mut occurrences] {
                        marks.sort_by_key(|&(at, _, _)| at);
                        marks.dedup_by_key(|&mut (at, _, _)| at);
                    }
                    located_edits.push((a, e - a, r.len(), own, occurrences));
                }
                if !pms.is_empty() && !editions.is_empty() {
                    origins.record_proc_inputs(editions.iter().filter_map(|&(output, mark)| match mark {
                        OriginMark::ProcInput(input) => Some((output, input)),
                        _ => None,
                    }).collect());
                    editions.retain(|(_, mark)| !matches!(mark, OriginMark::ProcInput(_)));
                }
                if let Some(spans) = origins.spans.as_mut() {
                    let default = context.map_or_else(|| spans.at(a), TokenOrigin::from);
                    let marks = editions.iter().filter_map(|&(at, mark)| match mark {
                        OriginMark::Token(origin) => Some((at, origin)),
                        _ => None,
                    });
                    spans.replace(a, e - a, r.len(), std::iter::once((0, default)).chain(marks));
                    editions.retain(|(_, mark)| matches!(mark, OriginMark::Definition(_)));
                }
                if !editions.is_empty() {
                    origins.definition_editions.push((origins.edits.len(), editions));
                }
                origins.edits.push((a, e - a, r.len()));
            }
            if one_pass { edits.push((a, e, r)) } else { text.replace_range(a..e, &r) }
        }
        // Only a subsequent expansion round can consume these tokens.
        next_toks = if again && one_pass && !full_rounds { spliced_tokens(text.as_bytes(), toks, &edits) } else { None };
        splice_from_back(&mut text, edits);
        if let Some(located) = located {
            located_edits.reverse();
            if let Some(spans) = origins.spans.as_mut() {
                spans.splice_located(located, &located_edits);
            }
        }
        // (a macro whose expansion grows each round (`m!($({ x } $t)*)` calling itself) would fill the memory long
        // before the round limit: stop at 64 times the source, as an error)
        if text.len() > limit {
            let (line, col) = growing_at.unwrap_or((1, 0));
            return Err(format!("{line}:{}: macro expansion is too large (a recursive macro that grows)", col + 1));
        }
        if has_cfg {
            // The cfg pass needs the tokens we just moved. Seed the
            // shared cache so it can also track its own edits instead
            // of lexing the whole crate again after each expansion.
            if crate::lexer::tracks_tokens(text.len()) && let Some(toks) = next_toks.take() {
                if verify_toks && toks != crate::lexer::tokenize_text(text.as_bytes()) {
                    panic!("internal: the tokens moved with the expansions differ from the text's");
                }
                crate::lexer::keep_tokens_of(text.as_bytes(), std::sync::Arc::new(toks));
            }
            if let Some(t) = origins.strip_cfg(&text, cfg.unwrap()) {
                text = t;
                next_toks = None;
            }
        } else if has_select {
            // (`cfg_select!` an expansion produced, without a configuration given: the default one's)
            if let Some(t) = crate::cfg::expand_select_noting(&text, &crate::cfg::CfgSet { debug_assertions: true, ..Default::default() }, &mut |at, len| origins.record(at, 0, len)) {
                text = t;
                next_toks = None;
            }
        }
        if has_env {
            let none = crate::cfg::CfgSet::default();
            if let Some(t) = expand_env_with_origins(&text, cfg.unwrap_or(&none), Some(&mut origins)) {
                text = t;
                next_toks = None;
            }
            // (`env!` values can grow it too)
            if text.len() > limit {
                return Err("1:1: macro expansion is too large (a recursive macro that grows)".into());
            }
        }
        if !again {
            if let Some(usage) = &usage {
                usage.check()?;
            }
            local_macros.captures.finish(&mut text, &mut origins);
            blank_opaque_markers(&mut text);
            if let Some(out) = out_spans {
                origins.finish_spans(out, src);
            }
            return Ok((Some(text), may_have_std_aliases));
        }
    }
    Err(too_deep(src, deep, depth_limit))
}

/// Built-in macros that use the location of their invocation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ReexportedBuiltinMacro {
    File,
    Line,
    ModulePath,
    Concat,
    Stringify,
}

// Most dependencies never re-export a built-in. Check for a possible
// public import before tokenizing the whole dependency and pairing its
// brackets. Let the token walker handle comments and grouped imports.
fn may_export_builtin(bytes: &[u8]) -> bool {
    memchr::memmem::find_iter(bytes, b"pub").any(|at| {
        let tail = bytes[at + 3..].trim_ascii_start();
        let Some(tail) = tail.strip_prefix(b"use") else { return tail.starts_with(b"/") };
        let tail = tail.trim_ascii_start();
        let tail = tail.strip_prefix(b"::").unwrap_or(tail).trim_ascii_start();
        let Some(tail) = tail.strip_prefix(b"std").or_else(|| tail.strip_prefix(b"core")) else {
            return matches!(tail.first(), Some(b'/' | b':'));
        };
        let tail = tail.trim_ascii_start();
        let Some(tail) = tail.strip_prefix(b"::") else { return matches!(tail.first(), Some(b'/' | b':')) };
        let tail = tail.trim_ascii_start();
        matches!(tail.first(), Some(b'/' | b'{' | b'r'))
            || [b"file".as_slice(), b"line", b"module_path", b"concat", b"stringify"].iter().any(|name| tail.starts_with(name))
    })
}

/// Direct public imports of supported built-in macros through public modules.
pub fn exported_builtin_macros(source: &str, crate_name: &str) -> Vec<(Vec<String>, ReexportedBuiltinMacro)> {
    let bytes = source.as_bytes();
    if !may_export_builtin(bytes) {
        return Vec::new();
    }
    let tokens = crate::lexer::tokenize_shared(bytes);
    let (close, _) = bracket_tables::<false>(bytes, &tokens);
    let token = |i: usize| tokens.get(i).map_or("", |&(_, a, b)| &source[a..b]);
    let mut exported = Vec::new();
    let mut modules = vec![crate_name.to_owned()];
    let mut module_ends = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        if module_ends.last() == Some(&i) {
            module_ends.pop();
            modules.pop();
        }
        if token(i) == "pub" && token(i + 1) == "mod" && token(i + 3) == "{" && close[i + 3] != usize::MAX {
            modules.push(token(i + 2).trim_start_matches("r#").to_owned());
            module_ends.push(close[i + 3]);
            i += 4;
            continue;
        }
        if token(i) == "pub" && token(i + 1) == "use" {
            let start = if token(i + 2) == ":" && token(i + 3) == ":" { i + 4 } else { i + 2 };
            let mut end = start;
            while end < tokens.len() && token(end) != ";" {
                end = if close[end] == usize::MAX { end + 1 } else { close[end] + 1 };
            }
            if end < tokens.len() && matches!(token(start), "std" | "core") {
                let mut imports = Vec::new();
                crate::lexer::use_walk_in(&tokens, bytes, start, end, Vec::new(), &mut imports, &mut Vec::new());
                for (segments, alias) in imports {
                    let [root, name] = segments.as_slice() else { continue };
                    if !matches!(root.as_slice(), b"std" | b"core") || alias == b"_" {
                        continue;
                    }
                    let builtin = match name.as_slice() {
                        b"file" => ReexportedBuiltinMacro::File,
                        b"line" => ReexportedBuiltinMacro::Line,
                        b"module_path" => ReexportedBuiltinMacro::ModulePath,
                        b"concat" => ReexportedBuiltinMacro::Concat,
                        b"stringify" => ReexportedBuiltinMacro::Stringify,
                        _ => continue,
                    };
                    let Ok(alias) = String::from_utf8(alias) else { continue };
                    let mut path = modules.clone();
                    path.push(alias);
                    exported.push((path, builtin));
                }
            }
            i = end + 1;
            continue;
        }
        i = if close[i] == usize::MAX { i + 1 } else { close[i] + 1 };
    }
    exported
}

/// Look up a fully qualified invocation among the built-in macros exported by dependencies.
fn builtin_reexport_call<'a>(
    tokens: &[(u8, usize, usize)],
    call: usize,
    token: impl Fn(usize) -> &'a str,
    reexports: &[(Vec<String>, ReexportedBuiltinMacro)],
) -> Option<(usize, ReexportedBuiltinMacro)> {
    let colons = |i: usize| i >= 2 && token(i - 2) == ":" && token(i - 1) == ":";
    if !colons(call) {
        return None;
    }
    let mut root = call;
    while root >= 3 && colons(root) && tokens[root - 3].0 == 0 && path_seg(token(root - 3).as_bytes()) {
        root -= 3;
    }
    reexports.iter().find(|(path, _)| path.len() == (call - root) / 3 + 1
        && path.iter().zip((root..=call).step_by(3)).all(|(name, at)| name == token(at)))
        .map(|(_, builtin)| (if colons(root) { root - 2 } else { root }, *builtin))
}

/// Resolve a built-in file macro and map its expansion to the original invocation's file.
#[cold]
fn file_macro_expansion<'a>(
    source: &SourceLines,
    files: &[(u32, String)],
    origins: &ExpansionOrigins,
    aliases: &MacroAliases<'a>,
    text: &'a [u8],
    tokens: &[(u8, usize, usize)],
    call: usize,
    no_rules: bool,
    reexport: Option<usize>,
) -> Option<(usize, String)> {
    let start = reexport.or_else(|| location_macro_start("file", aliases, text, tokens, call, no_rules))?;
    let offset = tokens[start].1;
    let line = source.line(origins, offset);
    let index = files.partition_point(|(first, _)| *first <= line).checked_sub(1)?;
    let (_, filename) = &files[index];
    Some((offset, format!("{filename:?}")))
}

/// The source before the edits, for the line of a location macro's call: its newlines are found once, at the first call
struct SourceLines<'a> {
    source: &'a str,
    newlines: std::cell::OnceCell<Vec<usize>>,
}

impl SourceLines<'_> {
    fn line(&self, origins: &ExpansionOrigins, offset: usize) -> u32 {
        let at = origins.source_offset(offset).min(self.source.len());
        let newlines = self.newlines.get_or_init(|| {
            self.source.bytes().enumerate().filter(|&(_, byte)| byte == b'\n').map(|(i, _)| i).collect()
        });
        newlines.partition_point(|&newline| newline < at) as u32 + 1
    }
}

/// The first token of a direct or imported standard location macro invocation.
#[cold]
fn location_macro_start<'a>(
    builtin: &str,
    aliases: &MacroAliases<'a>,
    text: &'a [u8],
    tokens: &[(u8, usize, usize)],
    call: usize,
    no_rules: bool,
) -> Option<usize> {
    let bytes = |i: usize| &text[tokens[i].1..tokens[i].2];
    let name = |i: usize| tokens.get(i).map_or("", |&(_, start, end)| {
        std::str::from_utf8(&text[start..end]).unwrap_or("")
    });
    let colons = |i: usize| i >= 2 && bytes(i - 1) == b":" && bytes(i - 2) == b":";
    let is_named_qualifier = |i: usize| {
        tokens[i].0 == 0 && path_seg(bytes(i))
            && (tokens[i].1 == 0 || text[tokens[i].1 - 1] != b'\'')
    };
    let alias = no_rules.then(|| aliases.standard_call(call, name)).flatten()
        .filter(|&(_, root, target)| target == builtin && matches!(root, "std" | "core"));
    if let Some((start, _, _)) = alias {
        Some(start)
    } else if bytes(call) != builtin.as_bytes() {
        None
    } else if !colons(call) && no_rules {
        Some(call)
    } else if call >= 3 && colons(call) && matches!(bytes(call - 3), b"std" | b"core")
        && !(colons(call - 3) && call >= 6 && is_named_qualifier(call - 6))
    {
        Some(if colons(call - 3) { call - 5 } else { call - 3 })
    } else {
        None
    }
}

/// Replacements in the order applied. An offset in generated text maps to the beginning of the
/// call for diagnostics, while a generated macro definition can retain its own edition.
#[derive(Default)]
struct ExpansionOrigins {
    // (edit count when collected, definition start, lexical scope end, original name, renamed binding)
    scoped_bindings: Vec<(usize, usize, usize, String, String)>,
    track_file: bool,
    track_module_path: bool,
    track_macro_usage: bool,
    edits: Vec<(usize, usize, usize)>,
    // The edit and the offsets and editions of the `macro_rules` keywords it inserted.
    definition_editions: Vec<(usize, OriginMarks)>,
    /// Output positions of an edit and the input positions they retained, in the text before that edit.
    proc_inputs: Vec<(usize, Vec<(usize, usize)>)>,
    spans: Option<MacroSpans>,
}

/// One of a batch's disjoint edits, with offsets before and after the entire batch.
struct ProcEdit<'a> {
    input: std::ops::Range<usize>,
    output: std::ops::Range<usize>,
    marks: &'a [(usize, usize)],
}

impl ExpansionOrigins {
    fn names_builtin(&self, text: &str) -> bool {
        text.contains("stringify") || text.contains("assert") || self.track_file && text.contains("file")
            || self.track_module_path && memchr::memmem::find(text.as_bytes(), b"module_path").is_some()
    }

    fn scoped_name<'a>(&'a self, original: &'a str, at: usize) -> &'a str {
        if self.scoped_bindings.is_empty() { return original; }
        let mut pos = at;
        let mut through = self.edits.len();
        let mut chosen: Option<(usize, &str)> = None;
        for (epoch, start, end, kind, name) in self.scoped_bindings.iter().rev() {
            if kind != original { continue; }
            let edits = &self.edits[*epoch..through];
            pos = Self::before_edits(pos, edits);
            if let Some((previous, _)) = &mut chosen {
                *previous = Self::before_edits(*previous, edits);
            }
            through = *epoch;
            // Among scopes containing the call, the last definition in textual order wins.
            // Compare both starts in the same expansion, keeping a generated binding on a tie.
            if *start <= pos && pos < *end && chosen.is_none_or(|(previous, _)| *start > previous) {
                chosen = Some((*start, name));
            }
        }
        chosen.map_or(original, |(_, name)| name)
    }

    fn rename_forwarded(&mut self, text: &mut String, src: &str, crate_module: Option<&str>) {
        if memchr::memmem::find(text.as_bytes(), b"macro_rules").is_none() {
            return;
        }
        // The transcriber can supply the definition's name through a metavariable.
        if self.names_builtin(text) {
            if let Some(joined) = join_macro_rules_bang(text) { *text = joined; }
        }
        // (and a name the expansions define more than once, each in its own textual scope: wide's
        // `impl_formatting_trait!`, which each `define_simd!` call defines for its type and calls)
        if let Some(renamed) = rename_shadowed_macros(text, self, Some(src), crate_module) { *text = renamed; }
    }

    fn has_macro(&self, text: &str, macros: &MacroRules) -> bool {
        (!self.scoped_bindings.is_empty() && self.names_builtin(text))
            || self.scoped_bindings.iter().any(|(_, _, _, original, _)| text.contains(original))
            || macros.keys().any(|name| text.contains(name.as_str()))
    }

    fn record(&mut self, start: usize, old_len: usize, new_len: usize) {
        self.edits.push((start, old_len, new_len));
        if let Some(spans) = self.spans.as_mut() {
            spans.replace(start, old_len, new_len, [(0, spans.at(start))]);
        }
    }

    fn record_proc_inputs(&mut self, mut marks: Vec<(usize, usize)>) {
        if !marks.is_empty() {
            marks.dedup_by_key(|(output, _)| *output);
            self.proc_inputs.push((self.edits.len(), marks));
        }
    }

    fn proc_diagnostic(&self, source: &str, text: &str, offset: usize, message: &str) -> String {
        match self.proc_input_offset(offset) {
            Some(original) => crate::pm::diagnostic_at(source, original, message),
            None => crate::pm::diagnostic_at(text, offset, message),
        }
    }

    fn proc_input_offset(&self, mut at: usize) -> Option<usize> {
        if self.proc_inputs.is_empty() {
            return None;
        }
        let mut inputs = self.proc_inputs.iter().rev().peekable();
        let mut has_origin = false;
        for (index, &(start, old_len, new_len)) in self.edits.iter().enumerate().rev() {
            let marks = inputs.next_if(|(edit, _)| *edit == index).map(|(_, marks)| marks);
            if at >= start + new_len {
                at = at - new_len + old_len;
            } else if at >= start {
                let offset = at - start;
                let input = marks.and_then(|marks| marks.binary_search_by_key(&offset, |&(output, _)| output).ok().map(|i| marks[i].1));
                if let Some(input) = input {
                    at = input;
                    has_origin = true;
                } else if has_origin {
                    at = start;
                } else {
                    return None;
                }
            }
        }
        has_origin.then_some(at)
    }

    fn finish_spans(&mut self, out: &mut MacroSpans, source: &str) {
        let Some(mut spans) = self.spans.take() else { return };
        if !self.proc_inputs.is_empty() {
            spans.set_proc_locations(self.proc_locations(source));
        }
        *out = spans;
    }

    /// Resolve output tokens through batches of edits applied from right to left.
    #[cold]
    fn proc_locations(&self, source: &str) -> Vec<(usize, u32, u32)> {
        let mut batches = Vec::new();
        let mut first = 0;
        for batch in self.edits.chunk_by(|right, left| left.0 < right.0 && left.0 + left.1 <= right.0) {
            let (mut input_end, mut output_end) = (0, 0);
            let mut ranges = Vec::with_capacity(batch.len());
            for (index, &(start, old_len, new_len)) in batch.iter().enumerate().rev() {
                let output = output_end + (start - input_end);
                input_end = start + old_len;
                output_end = output + new_len;
                let marks = self.proc_inputs.binary_search_by_key(&(first + index), |&(index, _)| index)
                    .map_or(&[][..], |i| self.proc_inputs[i].1.as_slice());
                ranges.push(ProcEdit { input: start..input_end, output: output..output_end, marks });
            }
            first += batch.len();
            batches.push(ranges);
        }

        let mut resolved = Vec::new();
        for (index, batch) in batches.iter().enumerate() {
            for edit in batch {
                'token: for &(local, mut input) in edit.marks {
                    let mut output = edit.output.start + local;
                    for later in &batches[index + 1..] {
                        let n = later.partition_point(|edit| edit.input.start <= output);
                        if let Some(previous) = n.checked_sub(1).map(|i| &later[i]) {
                            if output < previous.input.end {
                                continue 'token;
                            }
                            output = previous.output.end + (output - previous.input.end);
                        }
                    }
                    if edit.input.contains(&input) {
                        // Edits to the right of this token left its input offset alone.
                        for earlier in batches[..index].iter().rev() {
                            let n = earlier.partition_point(|edit| edit.output.start <= input);
                            if let Some(previous) = n.checked_sub(1).map(|i| &earlier[i]) {
                                input = if input < previous.output.end {
                                    let local = input - previous.output.start;
                                    let mark = previous.marks.binary_search_by_key(&local, |&(at, _)| at)
                                        .map_or(previous.input.start, |i| previous.marks[i].1);
                                    if !previous.input.contains(&mark) {
                                        let Some(original) = self.proc_input_offset(output) else { continue 'token };
                                        input = original;
                                        break;
                                    }
                                    mark
                                } else {
                                    previous.input.end + (input - previous.output.end)
                                };
                            }
                        }
                    } else if let Some(original) = self.proc_input_offset(output) {
                        input = original;
                    } else {
                        continue;
                    }
                    resolved.push((input, output));
                }
            }
        }
        // Walk the original source in order even when a macro reordered its input tokens.
        resolved.sort_unstable();
        let mut previous = 0;
        let mut pos = crate::parse::Pos { line: 1, col: 0 };
        let mut locations: Vec<_> = resolved.into_iter().filter_map(|(input, output)| {
            let between = source.get(previous..input)?;
            pos = crate::parse::pos_at(between, between.len(), pos);
            previous = input;
            Some((output, pos.line, pos.col))
        }).collect();
        locations.sort_unstable_by_key(|&(output, _, _)| output);
        locations
    }

    fn strip_cfg(&mut self, text: &str, cfg: &crate::cfg::CfgSet) -> Option<String> {
        crate::cfg::strip_noting_insertions(text, cfg, &mut None, &mut vec![], &mut |at, len| self.record(at, 0, len))
    }

    fn source_offset(&self, at: usize) -> usize {
        Self::before_edits(at, &self.edits)
    }

    /// The offset in the text before the edits of a range of the text no edit wrote into, None when one did
    fn original_range(&self, mut start: usize, mut end: usize) -> Option<usize> {
        for &(at, old_len, new_len) in self.edits.iter().rev() {
            if at + new_len <= start {
                start = start - new_len + old_len;
                end = end - new_len + old_len;
            } else if at < end {
                return None;
            }
        }
        Some(start)
    }

    /// The original source offset, or the edition carried by a transcribed `macro_rules` keyword.
    fn definition_origin(&self, mut at: usize) -> Result<usize, u16> {
        if self.definition_editions.is_empty() {
            return Ok(self.source_offset(at));
        }
        let mut marked = self.definition_editions.iter().rev().peekable();
        for (index, &(start, old_len, new_len)) in self.edits.iter().enumerate().rev() {
            if let Some((_, marks)) = marked.next_if(|(i, _)| *i == index) {
                if let Some(offset) = at.checked_sub(start) {
                    if let Some(&(_, OriginMark::Definition(edition))) = marks.iter().find(|&&(mark, _)| mark == offset) {
                        return Err(edition);
                    }
                }
            }
            if at >= start + new_len {
                at = at - new_len + old_len;
            } else if at >= start {
                at = start;
            }
        }
        Ok(at)
    }

    fn before_edits(mut at: usize, edits: &[(usize, usize, usize)]) -> usize {
        for &(start, old_len, new_len) in edits.iter().rev() {
            if at >= start + new_len {
                at = at - new_len + old_len;
            } else if at >= start {
                at = start;
            }
        }
        at
    }

    /// Adjacent tokens from separate replacements do not form one path. A macro
    /// can emit a tail expression before the expansion of a later `::dep::m! {}`.
    fn separates_tokens(&self, mut left: usize, mut right: usize) -> bool {
        for &(start, old_len, new_len) in self.edits.iter().rev() {
            if right < start {
                continue;
            }
            let end = start + new_len;
            if right < end {
                return left < start;
            }
            if left >= end {
                left = left - new_len + old_len;
            } else if left >= start {
                return true;
            }
            right = right - new_len + old_len;
        }
        false
    }
}

/// The final identifier of a macro path, including paths with trivia around `::` or `!`.
fn call_name(call: &str) -> Option<&str> {
    let b = call.as_bytes();
    let mut name = None;
    for (kind, a, e) in crate::lexer::tokenize(b) {
        match (kind, &b[a..e]) {
            (0, _) => name = Some(&call[a..e]),
            (1, b":") => name = None,
            (1, b"!") => return name,
            _ => return None,
        }
    }
    None
}

#[cold]
fn too_deep(src: &str, deep: Option<(String, usize)>, limit: usize) -> String {
    let Some((name, at)) = deep else {
        return format!("1:1: macro expansion is too deep (recursion limit {limit})");
    };
    // (`m__zm1`, rename_shadowed_macros's name for one of two `macro_rules! m`, is `m`)
    let deep_name = display_macro_name(&name);
    let before = src.get(..at).unwrap_or("");
    let line = before.bytes().filter(|&c| c == b'\n').count() + 1;
    let col = before.rsplit('\n').next().unwrap_or("").chars().count() + 1;
    let first = src.get(at..).and_then(call_name).unwrap_or(&deep_name);
    if first == deep_name {
        format!("{line}:{col}: recursion limit reached while expanding `{deep_name}!` (recursion limit {limit})")
    } else {
        format!("{line}:{col}: recursion limit reached while expanding `{deep_name}!` (recursion limit {limit}), in the expansion of this call of `{first}!`")
    }
}

fn display_macro_name(name: &str) -> &str {
    match name.rfind("__zm") {
        Some(k) if k > 0 && name.len() > k + 4 && name[k + 4..].bytes().all(|c| c.is_ascii_digit()) => &name[..k],
        _ => name,
    }
}

/// 前の版の expand (ソース全体を proc_macro2 で読む)。expand と結果が同じかを確かめるため
#[doc(hidden)]
pub fn expand_reference(src: &str) -> Result<Option<String>, String> {
    let joined = join_macro_rules_bang(src);
    let src = joined.as_deref().unwrap_or(src);
    let _opaque = OpaqueScope::new(src);
    if memchr::memmem::find(src.as_bytes(), b"macro_rules!").is_none() {
        return Ok(None);
    }
    // (macro names two textual scopes define, as expand_cfg renames them)
    let mut origins = ExpansionOrigins::default();
    let mut text = rename_shadowed_macros(src, &mut origins, None, None).unwrap_or_else(|| src.to_string());
    let mut macros = MacroRules::default();
    let mut local_macros = LocalMacros::default();
    // 1. 定義を集めて消す (関数の本体や `mod m { .. }` の中の定義も)
    {
        let ts = TokenStream::from_str(&text).map_err(|e| format!("1:1: {e}"))?;
        let mut cut: Vec<(usize, usize)> = vec![];
        let std_calls = standard_code_alias_offsets(&text);
        // The reference still discovers definitions via proc_macro2. Resolve
        // their captured lets using the same lexical scopes as collect_defs.
        struct Scopes {
            tokens: Vec<(u8, usize, usize)>,
            close: Vec<usize>,
            depth: Vec<u32>,
        }
        let tokens = crate::lexer::tokenize(text.as_bytes());
        let (close, depth) = brackets(text.as_bytes(), &tokens);
        let scopes = Scopes { tokens, close, depth };
        fn collect(
            ts: TokenStream, text: &str, macros: &mut MacroRules,
            cut: &mut Vec<(usize, usize)>, std_calls: &[usize],
            local: &mut LocalMacros, scope_end: usize, edit_count: usize, scopes: &Scopes,
        ) {
            let toks: Vec<TokenTree> = ts.into_iter().collect();
            let mut i = 0;
            while i < toks.len() {
                let is_def = i + 3 < toks.len()
                    && matches!(&toks[i], TokenTree::Ident(x) if x == "macro_rules")
                    && matches!(&toks[i + 1], TokenTree::Punct(p) if p.as_char() == '!');
                if !is_def {
                    // (中に macro_rules の無い括弧は辿らない。`stringify!(..)` などの入力は文字: as expand_cfg's collect_defs)
                    let opaque = i >= 2
                        && matches!(&toks[i - 2], TokenTree::Ident(x) if !macro_arguments_are_code(&x.to_string())
                            && std_calls.binary_search(&x.span().byte_range().start).is_err())
                        && matches!(&toks[i - 1], TokenTree::Punct(p) if p.as_char() == '!');
                    if let (TokenTree::Group(g), false) = (&toks[i], opaque) {
                        let r = g.span().byte_range();
                        let inner = if r.start <= r.end && r.end <= text.len() { &text[r.start..r.end] } else { "" };
                        if inner.is_empty() || inner.contains("macro_rules") {
                            collect(g.stream(), text, macros, cut, std_calls, local, r.end.saturating_sub(1), edit_count, scopes);
                        }
                    }
                    i += 1;
                    continue;
                }
                let (TokenTree::Ident(name), TokenTree::Group(g)) = (&toks[i + 2], &toks[i + 3]) else {
                    i += 1;
                    continue;
                };
                let mut rules = vec![];
                let body: Vec<TokenTree> = g.stream().into_iter().collect();
                let mut j = 0;
                while j < body.len() {
                    // (matcher) => {transcriber} ;
                    let TokenTree::Group(m) = &body[j] else { j += 1; continue };
                    let Some(TokenTree::Group(t)) = body.get(j + 3) else { break };
                    rules.push(Rule { source: None, pat: parse_pt(m.stream(), true), body: RuleBody::new(t.stream(), true), lets: Default::default(), path_checks: Default::default(), module_scope: false, edition: 2021, external: false, site: None });
                    j += 4;
                    if let Some(TokenTree::Punct(p)) = body.get(j) {
                        if p.as_char() == ';' {
                            j += 1;
                        }
                    }
                }
                let name = name.to_string();
                let start = toks[i].span().byte_range().start;
                if let Ok(at) = scopes.tokens.binary_search_by_key(&start, |t| t.1)
                    && scopes.depth[at] != 0
                    && !item_scope(text.as_bytes(), &scopes.tokens, &scopes.close, &scopes.depth, at)
                {
                    local.captures.collect(&mut rules, text, &scopes.tokens, &scopes.depth, at, edit_count);
                }
                let rules = Rules::now(rules.into());
                // `#[macro_export]` などの属性も消す
                let mut st = start;
                local.add(&name, st..scope_end, edit_count, rules.clone());
                macros.insert(name, rules);
                if i >= 2 {
                    if let (TokenTree::Punct(h), TokenTree::Group(a)) = (&toks[i - 2], &toks[i - 1]) {
                        if h.as_char() == '#' && a.delimiter() == Delimiter::Bracket {
                            st = h.span().byte_range().start;
                        }
                    }
                }
                let mut en = g.span().byte_range().end;
                if let Some(TokenTree::Punct(p)) = toks.get(i + 4) {
                    if p.as_char() == ';' {
                        en = p.span().byte_range().end;
                    }
                }
                cut.push((st, en));
                i += 4;
            }
        }
        collect(ts, &text, &mut macros, &mut cut, &std_calls, &mut local_macros, text.len(), origins.edits.len(), &scopes);
        let mut b = text.into_bytes();
        for (a, e) in cut {
            for x in &mut b[a..e] {
                if *x != b'\n' {
                    *x = b' ';
                }
            }
        }
        text = String::from_utf8(b).map_err(|e| e.to_string())?;
    }
    if macros.is_empty() {
        return Ok(Some(text));
    }
    // 2. 呼び出しを展開する (展開したものの中の呼び出しも)
    let limit = text.len().saturating_mul(64).max(16 << 20);
    let depth_limit = recursion_limit(&text);
    let mut deep: Option<(String, usize)> = None;
    let mut exported = Vec::new();
    for round in 0..=depth_limit {
        if round > 0 && memchr::memmem::find(text.as_bytes(), b"macro_rules").is_some() {
            origins.rename_forwarded(&mut text, src, None);
            let may_have_std_aliases = may_use_std_macro_alias(&text);
            exported.extend(collect_defs(&mut text, &mut macros, None, None, may_have_std_aliases, &|_| (2021, false, None), None, None, None,
                &mut local_macros, origins.edits.len())?);
        }
        let ts = TokenStream::from_str(&text).map_err(|e| format!("1:1: {e}"))?;
        let mut reps: Vec<(usize, usize, String)> = vec![];
        let std_calls = if may_import_as_stringify(&text) { standard_code_alias_offsets(&text) } else { Vec::new() };
        let tokens = if text.contains("use") && (!exported.is_empty() || !local_macros.names.is_empty()) {
            crate::lexer::tokenize(text.as_bytes())
        } else {
            Vec::new()
        };
        let aliases = (!tokens.is_empty()).then(|| {
            let (close, _) = bracket_tables::<false>(text.as_bytes(), &tokens);
            MacroAliases::new(&text, &tokens, &close, None, MacroSources::Exported {
                names: &exported, dependencies: None, public_only: false,
                local: Some(LocalMacroSources { macros: &local_macros, edits: &origins.edits }),
            })
        });
        let scope = ReferenceScope {
            depth: 0, brace: false, item: true, literal_args: false, eager_depth: 0, remaining: depth_limit - round,
            aliases: aliases.as_ref().map(|aliases| (aliases, tokens.as_slice())),
        };
        find_calls(ts, &macros, &local_macros, &origins, &text, &std_calls, scope, &mut reps)?;
        if reps.is_empty() {
            local_macros.captures.finish(&mut text, &mut origins);
            blank_opaque_markers(&mut text);
            return Ok(Some(text));
        }
        // 後ろから置き換える (1 行に収めるので、置き換えた範囲の改行は残す)
        reps.sort_by_key(|r| std::cmp::Reverse(r.0));
        if let (true, Some(&(a, e, _))) = (round == depth_limit, reps.last()) {
            if let Some(name) = call_name(&text[a..e]) {
                deep = Some((name.to_string(), origins.source_offset(a)));
            }
        }
        // (展開したものの中にマクロの名前が無ければ、もう一周しなくてよい)
        let again = reps.iter().any(|r| r.2.contains("macro_rules") || origins.has_macro(&r.2, &macros)
            || aliases.as_ref().is_some_and(|aliases| aliases.names.keys().any(|name| r.2.contains(name))
                || aliases.module_macros.as_deref().is_some_and(|modules| modules.may_emit_call(&r.2))));
        let one_pass = !overlap_from_back(reps.iter().map(|r| (r.0, r.1)));
        let mut edits = Vec::new();
        for (a, e, rep) in reps {
            let nl = text[a..e].bytes().filter(|&c| c == b'\n').count();
            let mut r = rep;
            for _ in 0..nl {
                r.push('\n');
            }
            if !local_macros.captures.is_empty() || again && round < depth_limit {
                origins.record(a, e - a, r.len());
            }
            if one_pass { edits.push((a, e, r)) } else { text.replace_range(a..e, &r) }
        }
        splice_from_back(&mut text, edits);
        // (a macro whose expansion grows each round (`m!($({ x } $t)*)` calling itself) would fill the memory long
        // before the round limit: stop at 64 times the source, as an error)
        if text.len() > limit {
            return Err("1:1: macro expansion is too large (a recursive macro that grows)".into());
        }
        if !again {
            local_macros.captures.finish(&mut text, &mut origins);
            blank_opaque_markers(&mut text);
            return Ok(Some(text));
        }
    }
    Err(too_deep(src, deep, depth_limit))
}

/// std_path for find_calls's token trees: whether the path of the call named at toks[i] starts from `core` / `std` /
/// `alloc`
fn std_path_tt(toks: &[TokenTree], i: usize) -> bool {
    let mut k = i;
    while k >= 3
        && matches!((&toks[k - 3], &toks[k - 2], &toks[k - 1]), (TokenTree::Ident(seg), TokenTree::Punct(c1), TokenTree::Punct(c2)) if c1.as_char() == ':' && c2.as_char() == ':' && path_seg(seg.to_string().as_bytes()))
    {
        k -= 3;
    }
    k < i && matches!(&toks[k], TokenTree::Ident(r) if r == "core" || r == "std" || r == "alloc")
}

#[derive(Clone, Copy)]
struct ReferenceScope<'a> {
    depth: usize,
    brace: bool,
    item: bool,
    literal_args: bool,
    eager_depth: usize,
    remaining: usize,
    aliases: Option<(&'a MacroAliases<'a>, &'a [(u8, usize, usize)])>,
}

/// `name!(..)` / `name![..]` / `name!{..}` の呼び出し (いちばん外側だけ。中は次の周で展開する)
fn find_calls(
    ts: TokenStream,
    macros: &MacroRules,
    local_macros: &LocalMacros,
    origins: &ExpansionOrigins,
    text: &str,
    std_calls: &[usize],
    scope: ReferenceScope<'_>,
    out: &mut Vec<(usize, usize, String)>,
) -> Result<(), String> {
    let ReferenceScope { depth, brace, item, literal_args, eager_depth, remaining, aliases } = scope;
    let toks: Vec<TokenTree> = ts.into_iter().collect();
    let mut i = 0;
    while i < toks.len() {
        if i + 2 < toks.len() {
            if let (TokenTree::Ident(name), TokenTree::Punct(p), TokenTree::Group(g)) = (&toks[i], &toks[i + 1], &toks[i + 2]) {
                if p.as_char() == '!' {
                    // (as expand_joined: `::core::assert!` is core's, not a `macro_rules! assert`)
                    let name_text = name.to_string();
                    let unqualified = !(i >= 2 && pair_at(&toks, i - 2, ':', ':'));
                    let key = if unqualified {
                        origins.scoped_name(&name_text, name.span().byte_range().start)
                    } else {
                        &name_text
                    };
                    let imported = || {
                        let (aliases, tokens) = aliases?;
                        if aliases.names.is_empty() { return None; }
                        let offset = name.span().byte_range().start;
                        let call = tokens.binary_search_by_key(&offset, |token| token.1).ok()?;
                        let qualified = i >= 2 && pair_at(&toks, i - 2, ':', ':');
                        let module = if qualified {
                            if i < 3 || i >= 5 && pair_at(&toks, i - 5, ':', ':') { return None; }
                            let TokenTree::Ident(module) = &toks[i - 3] else { return None };
                            Some(module.to_string())
                        } else {
                            None
                        };
                        let binding = aliases.binding(key, call, module.as_deref())?;
                        Some((binding.target, qualified))
                    };
                    let module = || {
                        let (aliases, tokens) = aliases?;
                        let paths = aliases.module_macros.as_deref()?;
                        let offset = name.span().byte_range().start;
                        let call = tokens.binary_search_by_key(&offset, |token| token.1).ok()?;
                        let target = aliases.exported_module_call(paths, call, |i| {
                            tokens.get(i).map_or("", |&(_, start, end)| &text[start..end])
                        }, |i| tokens[i].0 == 0)?;
                        local_macros.rules(target, macros)
                    };
                    let preferred = || {
                        if !aliases.is_some_and(|(aliases, _)| aliases.has_local) { return None; }
                        let (target, qualified) = imported()?;
                        let local = LocalMacroSources { macros: local_macros, edits: &origins.edits };
                        local.prefer_rules(&name_text, name.span().byte_range().start, target, qualified)
                    };
                    let direct = || {
                        if !unqualified && aliases.is_some_and(|(aliases, _)| aliases.has_local_alias(key)) {
                            None
                        } else if unqualified && matches!(key, "module_path" | "file" | "line" | "column")
                            && local_macros.names.contains_key(key)
                            && local_macros.target(key, name.span().byte_range().start, &origins.edits).is_none()
                        {
                            None
                        } else if unqualified && local_macros.names.get(key).is_some_and(|defs| defs.len() > 1)
                            && let Some(target) = local_macros.target(key, name.span().byte_range().start, &origins.edits)
                        {
                            local_macros.get(target)
                        } else {
                            macros.get(key)
                        }
                    };
                    if let Some(rules) = module().or_else(preferred).or_else(direct)
                        .or_else(|| local_macros.rules(imported()?.0, macros)).filter(|_| !std_path_tt(&toks, i))
                    {
                        if eager_depth != 0 && eager_depth >= remaining {
                            let lc = name.span().start();
                            return Err(format!("{}:{}: recursion limit reached while expanding `{name}!`", lc.line, lc.column + 1));
                        }
                        let original = text.get(g.span().byte_range());
                        let mut args: Vec<TokenTree> = raw_doc_arguments(g.stream(), text, original.unwrap_or("")).into_iter().collect();
                        let mut done = false;
                        FRAG_FATAL.with(|c| c.set(None));
                        // (as the fast expansion: the rule that takes the opaque fragments, else the tokens' rule)
                        let mut opaque = None;
                        let off = opaque_off();
                        if opaque_read() && has_opaque_marker(&args) {
                            let kept = opaque_fragments(&args, true);
                            opaque = opaque_match(rules, &kept, |_| 2021).map(|index| (index, kept));
                            args = opaque_fragments(&args, false);
                        }
                        let rules_macro = |name: &str| !off && macros.contains_key(name);
                        for (index, r) in rules.iter().enumerate() {
                            let mut binds = HashMap::default();
                            let matched = match &opaque {
                                Some((chosen, kept)) => index == *chosen && match_pat(&r.pat, kept, &mut binds, 2021),
                                None => match_pat(&r.pat, &args, &mut binds, 2021),
                            };
                            if matched {
                                let mut body = String::new();
                                if !binds.is_empty() && let Some((_, _, msg)) = restricted_path(r, &binds, "", || false) {
                                    let lc = name.span().start();
                                    return Err(format!("{}:{}: {msg}", lc.line, lc.column + 1));
                                }
                                transcribe_h(r, &binds, &mut body, None, original.is_none_or(|args| args.is_empty() || args.contains("__mh")), &rules_macro)?;
                                // 式の位置は `({ .. })`、トップレベルはアイテムとしてそのまま
                                // (as expand_cfg: a call in statement position in a block puts its statements into the
                                // block (followed by `;` or the block's end), or its items before the `({ .. })`)
                                // (`crate::m!(..);`: where its path starts)
                                let mut ps = i;
                                while ps >= 3
                                    && matches!((&toks[ps - 3], &toks[ps - 2], &toks[ps - 1]), (TokenTree::Ident(seg), TokenTree::Punct(c1), TokenTree::Punct(c2)) if c1.as_char() == ':' && c2.as_char() == ':' && path_seg(seg.to_string().as_bytes()))
                                {
                                    ps -= 3;
                                }
                                // (`::m!(..)`, and not a keyword before it: `return ::pm::m!()`)
                                let colons = |k: usize| {
                                    k >= 2
                                        && matches!((&toks[k - 2], &toks[k - 1]), (TokenTree::Punct(c1), TokenTree::Punct(c2)) if c1.as_char() == ':' && c2.as_char() == ':' && c1.spacing() == proc_macro2::Spacing::Joint)
                                        && !(k >= 3 && matches!(&toks[k - 3], TokenTree::Ident(seg) if path_seg(seg.to_string().as_bytes())))
                                };
                                if colons(ps) {
                                    ps -= 2;
                                }
                                // (`const N: i32 = m!() * 3;`: after `=` an expression, also at the top)
                                // (a `mod m { .. }` body is a place of items too, as expand_cfg's item_scope reads it)
                                let top = (depth == 0 || item) && !(ps > 0 && matches!(&toks[ps - 1], TokenTree::Punct(q) if q.as_char() == '='));
                                let stmt_pos = brace
                                    && (ps == 0
                                        || matches!(&toks[ps - 1], TokenTree::Punct(q) if q.as_char() == ';')
                                        || matches!(&toks[ps - 1], TokenTree::Group(pg) if pg.delimiter() == proc_macro2::Delimiter::Brace));
                                let next_semi = matches!(toks.get(i + 3), Some(TokenTree::Punct(q)) if q.as_char() == ';');
                                // (`m! { .. }` is a statement by itself, whatever follows, as in expand_cfg)
                                let braced = matches!(toks.get(i + 2), Some(TokenTree::Group(cg)) if cg.delimiter() == proc_macro2::Delimiter::Brace);
                                // (a braced call followed by `.` / `?` is an expression's operand: kept in its block;
                                // not one followed by `..` / `..=`)
                                let postfix = matches!(toks.get(i + 3), Some(TokenTree::Punct(q)) if q.as_char() == '?'
                                    || (q.as_char() == '.' && op_len(&toks, i + 3) == 1));
                                let more = braced && !postfix && !next_semi && toks.get(i + 3).is_some();
                                let alone = next_semi || toks.get(i + 3).is_none() || more;
                                let spliced = depth > 0 && stmt_pos && alone && only_cfg_attrs(&body);
                                let drop_semi = spliced && next_semi && body.trim_end().ends_with(';');
                                // (as expand_cfg: at the top, an item only where an item starts (after an attribute
                                // too); after a binary operator, one operand that keeps the `;` after it)
                                let item_start = ps == 0
                                    || matches!(&toks[ps - 1], TokenTree::Punct(q) if q.as_char() == ';')
                                    || matches!(&toks[ps - 1], TokenTree::Group(pg) if matches!(pg.delimiter(), proc_macro2::Delimiter::Brace | proc_macro2::Delimiter::Bracket));
                                let operand = top
                                    && !item_start
                                    && matches!(&toks[ps - 1], TokenTree::Punct(q) if matches!(q.as_char(), '+' | '-' | '*' | '/' | '%' | '^' | '|' | '&' | '!'));
                                // (a braced call right after an expression's last token that gives nothing: nothing, as
                                // expand_cfg's after_expr (cfg_if!'s last, empty step after its branch's expression))
                                let after_expr = !top
                                    && !stmt_pos
                                    && braced
                                    && body.trim().is_empty()
                                    && ps > 0
                                    && match &toks[ps - 1] {
                                        TokenTree::Ident(id) => !matches!(id.to_string().as_str(), "return" | "break" | "in" | "match" | "if" | "while" | "else" | "move" | "mut"),
                                        TokenTree::Literal(_) => true,
                                        // (not an attribute's brackets, `#[allow(unused)] m! {}`)
                                        TokenTree::Group(g) => {
                                            matches!(g.delimiter(), proc_macro2::Delimiter::Parenthesis)
                                                || (matches!(g.delimiter(), proc_macro2::Delimiter::Bracket)
                                                    && !(ps >= 2 && matches!(&toks[ps - 2], TokenTree::Punct(q) if q.as_char() == '#' || q.as_char() == '!')))
                                        }
                                        _ => false,
                                    };
                                let rep = if operand {
                                    format!("({body})")
                                } else if spliced && more {
                                    attributed_block_statement(body)
                                } else if top || spliced || after_expr || literal_args && literal_argument_expansion(&body) {
                                    body
                                } else if stmt_pos {
                                    stmt_expansion(body, alone, more, &mut Vec::new())
                                } else {
                                    wrap_expanded_expression(&body, &mut Vec::new())
                                };
                                let mut a = name.span().byte_range().start;
                                // (`crate::m!(..)` / `self::m!(..)`: 前のパスも消す)
                                let mut k = i;
                                while k >= 3 {
                                    match (&toks[k - 3], &toks[k - 2], &toks[k - 1]) {
                                        (TokenTree::Ident(seg), TokenTree::Punct(c1), TokenTree::Punct(c2))
                                            if c1.as_char() == ':' && c2.as_char() == ':' && path_seg(seg.to_string().as_bytes()) =>
                                        {
                                            a = seg.span().byte_range().start;
                                            k -= 3;
                                        }
                                        _ => break,
                                    }
                                }
                                if colons(k) {
                                    a = toks[k - 2].span().byte_range().start;
                                }
                                let mut e = g.span().byte_range().end;
                                // (トップレベルの `name!(..);` の `;` も取る)
                                if (top && item_start) || drop_semi {
                                    if let Some(TokenTree::Punct(s)) = toks.get(i + 3) {
                                        if s.as_char() == ';' {
                                            e = s.span().byte_range().end;
                                        }
                                    }
                                }
                                out.push((a, e, rep));
                                done = true;
                                break;
                            }
                            if let Some(kind) = FRAG_FATAL.with(|c| c.get()) {
                                let lc = name.span().start();
                                return Err(bad_fragment_error(lc.line, lc.column, name.to_string().as_bytes(), kind));
                            }
                        }
                        if !done {
                            let lc = name.span().start();
                            return Err(format!("{}:{}: no rules of `{name}!` matched this call", lc.line, lc.column + 1));
                        }
                        i += 3;
                        continue;
                    }
                }
            }
        }
        // (中にマクロの名前が無い括弧は辿らない: 括弧ごとに中身を写すと、深く入れ子になったソースで遅い)
        // (nor the arguments of the builtin `stringify!(..)`: they are its text, not calls, as in expand_with. The
        // builtin's path only, as there: `stringify!` (when no `macro_rules! stringify` takes the bare name),
        // `std::` / `core::stringify!`, `::std::stringify!`)
        let punct = |k: usize, c: char| matches!(&toks[k], TokenTree::Punct(p) if p.as_char() == c);
        let colons = |k: usize| k >= 2 && punct(k - 1, ':') && punct(k - 2, ':');
        let inert = i >= 2
            && matches!(&toks[i - 2], TokenTree::Ident(x) if x == "stringify"
                && std_calls.binary_search(&x.span().byte_range().start).is_err())
            && punct(i - 1, '!')
            && {
                let s = i - 2;
                (!colons(s) && !macros.contains_key(origins.scoped_name("stringify", toks[s].span().byte_range().start)))
                    || (s >= 3
                        && matches!(&toks[s - 3], TokenTree::Ident(x) if x == "std" || x == "core")
                        && !(colons(s - 3)
                            && s >= 6
                            && matches!(&toks[s - 6], TokenTree::Ident(x) if path_seg(x.to_string().as_bytes()))
                            && !(s >= 7 && punct(s - 7, '\''))))
            };
        if let (TokenTree::Group(g), false) = (&toks[i], inert) {
            let r = g.span().byte_range();
            let inner = if r.start <= r.end && r.end <= text.len() { &text[r.start..r.end] } else { "" };
            if inner.is_empty() || origins.has_macro(inner, macros)
                || aliases.is_some_and(|(aliases, _)| aliases.names.keys().any(|name| inner.contains(name)))
            {
                let brace = g.delimiter() == proc_macro2::Delimiter::Brace;
                // (a place of items, as expand_cfg's item_scope reads it: the body of a `mod`, `impl`, `trait` or
                // `extern` block, going back over its head to the item before it; not a fn's or a struct's body)
                let module = brace && {
                    let mut k = i;
                    let mut found = false;
                    // (a brace inside the head's `<..>` is a const argument, an expression: `impl S<{ m!() * 3 }> {}`)
                    let mut angle = 0i32;
                    while k > 0 {
                        k -= 1;
                        match &toks[k] {
                            TokenTree::Punct(q) if q.as_char() == '>' && !(k > 0 && matches!(&toks[k - 1], TokenTree::Punct(a) if matches!(a.as_char(), '-' | '=') && a.spacing() == proc_macro2::Spacing::Joint)) => angle += 1,
                            TokenTree::Punct(q) if q.as_char() == '<' => angle -= 1,
                            TokenTree::Punct(q) if q.as_char() == ';' => break,
                            // (a braced const argument inside the head's `<..>`: stepped over)
                            TokenTree::Group(pg) if pg.delimiter() == proc_macro2::Delimiter::Brace && angle > 0 => {}
                            TokenTree::Group(pg) if pg.delimiter() == proc_macro2::Delimiter::Brace => break,
                            // (not a fn pointer type's `fn(`, as item_scope: `impl<T> ValueTree for fn() -> T { .. }`)
                            TokenTree::Ident(w) if w == "fn" && matches!(toks.get(k + 1), Some(TokenTree::Group(pg)) if pg.delimiter() == proc_macro2::Delimiter::Parenthesis) => {}
                            TokenTree::Ident(w) if matches!(w.to_string().as_str(), "fn" | "struct" | "enum" | "union" | "let") => break,
                            // (an `impl` that starts an item, as item_scope: not `-> impl Display`)
                            TokenTree::Ident(w) if w == "impl" && !(k == 0
                                || matches!(&toks[k - 1], TokenTree::Punct(q) if q.as_char() == ';')
                                || matches!(&toks[k - 1], TokenTree::Group(pg) if matches!(pg.delimiter(), proc_macro2::Delimiter::Brace | proc_macro2::Delimiter::Bracket))
                                || matches!(&toks[k - 1], TokenTree::Ident(u) if u == "unsafe" || u == "default")) => {}
                            TokenTree::Ident(w) if matches!(w.to_string().as_str(), "mod" | "impl" | "trait" | "extern") => {
                                found = angle >= 0;
                                break;
                            }
                            _ => {}
                        }
                    }
                    found
                };
                let literal_args = i >= 2 && punct(i - 1, '!') && matches!(&toks[i - 2], TokenTree::Ident(name) if {
                    let name = name.to_string();
                    eager_literal_builtin(&name) && ((!colons(i - 2) && !macros.contains_key(&name)) || std_path_tt(&toks, i - 2))
                });
                let inner_scope = ReferenceScope { depth: depth + 1, brace, item: module, literal_args, eager_depth: eager_depth + usize::from(literal_args), ..scope };
                find_calls(g.stream(), macros, local_macros, origins, text, std_calls, inner_scope, out)?;
            }
        }
        i += 1;
    }
    Ok(())
}

fn standard_crate(name: &str) -> bool {
    matches!(name, "std" | "core" | "alloc")
}

/// Only code-bearing macros leave input for this expansion pass to inspect.
fn macro_arguments_are_code(name: &str) -> bool {
    !matches!(name, "stringify" | "concat_idents" | "log_syntax") && crate::lexer::is_std_macro(name)
}

fn standard_code_alias_offsets(text: &str) -> Vec<usize> {
    if !may_use_std_macro_alias(text) {
        return Vec::new();
    }
    let toks = crate::lexer::tokenize(text.as_bytes());
    let (close, _, sites, calls) = indexed_brackets::<false, true, true>(text.as_bytes(), &toks);
    let aliases = standard_aliases_for_definitions(text, &toks, &close, None, &sites, &calls);
    let tk = |k: usize| toks.get(k).map_or("", |&(_, a, e)| &text[a..e]);
    toks.iter().enumerate().filter_map(|(i, &(_, start, _))| {
        (tk(i + 1) == "!" && aliases.standard_call(i, tk).is_some_and(|(_, _, name)| macro_arguments_are_code(name)))
            .then_some(start)
    }).collect()
}

const STD_MACRO_ALIASES: &[&str] = &[
    "assert", "assert_eq", "assert_ne", "debug_assert", "debug_assert_eq", "debug_assert_ne", "panic", "unreachable",
    "unimplemented", "todo", "println", "print", "eprintln", "eprint", "format", "write", "writeln", "vec", "matches", "dbg", "pin",
    "file", "module_path",
];

pub fn may_use_pin_module(src: &str) -> bool {
    may_reference_pin_module(src) && src.as_bytes().contains(&b'!')
}

fn may_reference_pin_module(src: &str) -> bool {
    if memchr::memmem::find(src.as_bytes(), b"pin").is_none() {
        return false;
    }
    crate::lexer::match_indices_mm(src, "pin").any(|(at, _)| {
        let word = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
        (at == 0 || !word(src.as_bytes()[at - 1]))
            && crate::cfg::trim_trivia(&src[at + 3..]).starts_with("::")
    })
}

fn may_use_std_macro_alias(src: &str) -> bool {
    src.as_bytes().contains(&b'!') && may_import_std_macro_alias(src)
}

fn may_import_std_macro_alias(src: &str) -> bool {
    // Use the substring check to skip the occurrence iterator on sources without imports.
    if memchr::memmem::find(src.as_bytes(), b"use").is_none() {
        return false;
    }
    let s = src.as_bytes();
    let word = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    crate::lexer::match_indices_mm(src, "use").any(|(at, _)| {
        if at > 0 && word(s[at - 1]) || s.get(at + 3).is_some_and(|&c| word(c)) {
            return false;
        }
        let path = crate::cfg::trim_trivia(&src[at + 3..]);
        let path = path.strip_prefix("::").map_or(path, crate::cfg::trim_trivia);
        let after_root = path.strip_prefix("std").or_else(|| path.strip_prefix("core")).or_else(|| path.strip_prefix("alloc"));
        let Some(rest) = after_root.and_then(|tail| crate::cfg::trim_trivia(tail).strip_prefix("::")) else { return false };
        let rest = crate::cfg::trim_trivia(rest);
        if let Some(group) = rest.strip_prefix('{') {
            return group.split_once(';').is_some_and(|(items, _)| items.contains("as") || may_reference_pin_module(items));
        }
        let name_end = rest.bytes().take_while(|&c| word(c)).count();
        let tail = crate::cfg::trim_trivia(&rest[name_end..]);
        STD_MACRO_ALIASES.contains(&&rest[..name_end]) && (tail.starts_with("as") || &rest[..name_end] == "pin" && tail.starts_with("::"))
    })
}

fn may_import_as_stringify(src: &str) -> bool {
    crate::lexer::match_indices_mm(src, "stringify").any(|(at, name)| {
        // An imported name ends its use item or a branch of its use tree. Most occurrences are calls.
        crate::cfg::trim_trivia(&src[at + name.len()..]).starts_with([';', ',', '}'])
    })
}

fn definition_brackets(
    src: &[u8], toks: &[(u8, usize, usize)], aliases: bool,
) -> (Vec<usize>, Vec<u32>, Vec<usize>, Vec<usize>) {
    if aliases {
        indexed_brackets::<true, true, true>(src, toks)
    } else {
        indexed_brackets::<true, false, false>(src, toks)
    }
}

fn standard_aliases_for_definitions<'a>(
    src: &'a str, toks: &[(u8, usize, usize)], close: &[usize], crate_module: Option<&str>, sites: &[usize], calls: &[usize],
) -> MacroAliases<'a> {
    let mut aliases = MacroAliases::from_sites(src, toks, close, crate_module, MacroSources::Standard(STD_MACRO_ALIASES), Some(sites));
    if !aliases.names.is_empty() {
        let tk = |i: usize| toks.get(i).map_or("", |&(_, a, b)| &src[a..b]);
        // Bracket pairing already found each name followed by a bang.
        // Skip nested candidates inside definitions and opaque arguments.
        let mut skip = 0;
        for &i in calls {
            if i < skip || tk(i + 1) != "!" {
                continue;
            }
            if tk(i) == "macro_rules" && toks[i + 2].0 == 0
                && let Some(end) = close.get(i + 3).copied().filter(|&end| end != usize::MAX)
            {
                aliases.names.remove(tk(i + 2));
                skip = end + 1;
            } else if matches!(tk(i + 2), "(" | "[" | "{") && close[i + 2] != usize::MAX
                && !macro_arguments_are_code(aliases.standard_call(i, tk).map_or(tk(i), |(_, _, name)| name))
            {
                skip = close[i + 2] + 1;
            }
        }
    }
    aliases
}

/// Resolve imports of the builtin attribute macro before deriving impls.
/// A module starts a new import scope, while blocks inherit outer aliases.
pub(crate) fn lower_derive_aliases(src: &str, spans: Option<&mut MacroSpans>) -> Option<String> {
    if memchr::memmem::find(src.as_bytes(), b"derive as").is_none() { return None; }
    let tokens = crate::lexer::tokenize_shared(src.as_bytes());
    let (close, _) = bracket_tables::<false>(src.as_bytes(), &tokens);
    let aliases = MacroAliases::new(src, &tokens, &close, None, MacroSources::Derive);
    let t = |k: usize| tokens.get(k).map_or("", |&(_, a, b)| &src[a..b]);
    let mut edits = Vec::new();
    let mut out = String::new();
    let mut from = 0;
    for (k, &(_, a, b)) in tokens.iter().enumerate().skip(2) {
        if t(k - 2) == "#" && t(k - 1) == "[" && t(k + 1) == "(" && aliases.binding(t(k), k, None).is_some() {
            out.push_str(&src[from..a]);
            out.push_str("derive");
            edits.push((a, b, "derive".len()));
            from = b;
        }
    }
    if edits.is_empty() { return None; }
    out.push_str(&src[from..]);
    crate::lexer::note_rewrite(src.as_bytes(), out.as_bytes(), &edits);
    if let Some(spans) = spans { spans.rewrite(edits); }
    Some(out)
}

/// Lower standard macro aliases after declarative and procedural macros have consumed their input.
pub fn lower_std_macro_aliases(src: &str, crate_module: Option<&str>) -> Option<String> {
    lower_std_macro_aliases_with_spans(src, crate_module, None)
}

pub fn lower_std_macro_aliases_with_spans(
    src: &str, crate_module: Option<&str>, spans: Option<&mut MacroSpans>,
) -> Option<String> {
    if !may_use_std_macro_alias(src) {
        return None;
    }
    let s = src.as_bytes();
    let toks = crate::lexer::tokenize_shared(s);
    let (close, _) = bracket_tables::<false>(s, &toks);
    let t = |k: usize| toks.get(k).map_or("", |&(_, a, b)| &src[a..b]);
    let id = |k: usize| toks.get(k).is_some_and(|x| x.0 == 0);
    let colons = |k: usize| k >= 2 && t(k - 2) == ":" && t(k - 1) == ":";
    let aliases = MacroAliases::new(src, &toks, &close, crate_module, MacroSources::Standard(STD_MACRO_ALIASES));
    if aliases.names.is_empty() {
        return None;
    }
    let mut out = String::new();
    let mut at = 0;
    let mut opaque_end = 0;
    let mut edits = Vec::new();
    for i in 0..toks.len() {
        if i < opaque_end || !id(i) || t(i + 1) != "!" || !matches!(t(i + 2), "(" | "[" | "{")
            || i > 0 && t(i - 1) == "$"
        {
            continue;
        }
        let alias = aliases.standard_call(i, t);
        let code = alias.map_or_else(
            || (!colons(i) || std_path(s, &toks, i)) && macro_arguments_are_code(t(i)),
            |(_, _, name)| macro_arguments_are_code(name),
        );
        if !code && close[i + 2] != usize::MAX {
            opaque_end = close[i + 2];
        }
        if let Some((start, root, target)) = alias {
            // A direct import already has its builtin spelling. An unrelated
            // module importing an alias must not change this call's text or
            // columns when it enables the alias pass on the joined source.
            if start == i && t(i) == target && target != "pin" {
                continue;
            }
            if at == 0 {
                out.reserve(src.len());
            }
            out.push_str(&src[at..toks[start].1]);
            let out_start = out.len();
            out.push_str("::");
            out.push_str(root);
            out.push_str("::");
            out.extend(src[toks[start].1..toks[i].1].chars().filter(|&c| c == '\n'));
            out.push_str(target);
            at = toks[i].2;
            edits.push((toks[start].1, at, out.len() - out_start));
        }
    }
    if at == 0 {
        return None;
    }
    out.push_str(&src[at..]);
    crate::lexer::note_rewrite(s, out.as_bytes(), &edits);
    if let Some(spans) = spans {
        spans.rewrite(edits);
    }
    Some(out)
}

/// Check for a direct `file!` call or an import that gives it another name.
#[inline]
pub fn may_use_file_macro(src: &str) -> bool {
    memchr::memmem::find(src.as_bytes(), b"file").is_some() && contains_macro_token(src, "file")
}

/// Check for a direct `line!` call or an import that gives it another name.
#[inline]
pub fn may_use_line_macro(src: &str) -> bool {
    memchr::memmem::find(src.as_bytes(), b"line").is_some() && contains_macro_token(src, "line")
}

/// An explicit crate name overrides the standalone source file's stem.
pub fn crate_name_attribute(src: &str) -> Option<&str> {
    if memchr::memmem::find(src.as_bytes(), b"crate_name").is_none() {
        return None;
    }
    crate::lexer::tokenize(src.as_bytes()).windows(7).find_map(|attr| {
        let token = |i: usize| &src[attr[i].1..attr[i].2];
        if [token(0), token(1), token(2), token(3), token(4), token(6)] == ["#", "!", "[", "crate_name", "=", "]"] {
            token(5).strip_prefix('"')?.strip_suffix('"')
        } else {
            None
        }
    })
}

#[cold]
fn contains_macro_token(src: &str, macro_name: &str) -> bool {
    memchr::memmem::find_iter(src.as_bytes(), macro_name.as_bytes()).any(|at| {
        if at > 0 && (src.as_bytes()[at - 1].is_ascii_alphanumeric() || src.as_bytes()[at - 1] == b'_') {
            return false;
        }
        let tail = crate::cfg::trim_trivia(&src[at + macro_name.len()..]);
        tail.starts_with('!') || tail.strip_prefix("as").is_some_and(|rest| {
            rest.as_bytes().first().is_some_and(|c| c.is_ascii_whitespace() || *c == b'/')
        })
    })
}

/// Whether src may call `env!` / `option_env!` (also written `env !` or `env /* .. */ !`): the one look a file gets
/// before expand_env
pub fn may_use_env(src: &str) -> bool {
    let b = src.as_bytes();
    crate::lexer::match_indices_mm(src, "env").any(|(k, _)| {
        b.get(crate::cfg::skip_trivia(b, k + 3)) == Some(&b'!')
    })
}

/// `env!("NAME")` / `env!("NAME", "message")` and `option_env!("NAME")` with the crate's compile-time environment
/// (`CfgSet::env`, then zustc's own): `env!` becomes the value as a string literal, `option_env!` `Some("value")`.
/// A name that is not set is left as written: `option_env!` is then `None` (acg), and `env!` the error that names it.
/// Found by tokens, so the text of string literals and comments is not read. The value goes on one line (newlines
/// escaped), followed by the newlines the invocation spanned, so the lines after it keep their numbers. None: nothing
/// to expand (the caller looks for `env!` first)
pub fn expand_env(src: &str, cfg: &crate::cfg::CfgSet) -> Option<String> {
    expand_env_with_origins(src, cfg, None)
}

fn expand_env_with_origins(src: &str, cfg: &crate::cfg::CfgSet, mut origins: Option<&mut ExpansionOrigins>) -> Option<String> {
    let s = src.as_bytes();
    let toks = crate::lexer::tokenize_shared(s);
    let t = |k: usize| -> &[u8] {
        match toks.get(k) {
            Some(&(_, a, b)) => &s[a..b],
            None => b"",
        }
    };
    let is_lit = |k: usize| toks.get(k).is_some_and(|x| x.0 == 2);
    let mut out = String::with_capacity(src.len());
    let mut at = 0;
    let mut changed = false;
    let mut i = 0;
    while i < toks.len() {
        // (`stringify!(env!("X"))` is the text of the tokens, not their value)
        if t(i) == b"stringify" && t(i + 1) == b"!" && matches!(t(i + 2), b"(" | b"[" | b"{") {
            let mut depth = 0usize;
            let mut j = i + 2;
            while j < toks.len() {
                if toks[j].0 == 1 {
                    match t(j) {
                        b"(" | b"[" | b"{" => depth += 1,
                        b")" | b"]" | b"}" => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                j += 1;
            }
            i = j + 1;
            continue;
        }
        let opt = t(i) == b"option_env";
        if !(toks[i].0 == 0 && (opt || t(i) == b"env") && t(i + 1) == b"!" && t(i + 2) == b"(" && is_lit(i + 3)) {
            i += 1;
            continue;
        }
        // (the arguments: `"NAME"`, `"NAME",`, and for env! `"NAME", "message"`)
        let close = if t(i + 4) == b")" {
            i + 4
        } else if t(i + 4) == b"," && t(i + 5) == b")" {
            i + 5
        } else if !opt && t(i + 4) == b"," && is_lit(i + 5) && t(i + 6) == b")" {
            i + 6
        } else if !opt && t(i + 4) == b"," && is_lit(i + 5) && t(i + 6) == b"," && t(i + 7) == b")" {
            i + 7
        } else {
            i += 1;
            continue;
        };
        let name = match t(i + 3).strip_prefix(b"\"").and_then(|r| r.strip_suffix(b"\"")) {
            Some(n) if !n.is_empty() && !n.contains(&b'\\') => String::from_utf8_lossy(n).into_owned(),
            _ => {
                i = close + 1;
                continue;
            }
        };
        // (`std::env!`, `::core::option_env!`: the path goes too. Another path (`custom::env!`, `a::std::env!`) names
        // a macro of its own: left as it is)
        let back = |k: usize, d: usize| if k >= d { t(k - d) } else { b"" };
        let mut st = i;
        if back(st, 1) == b":" && back(st, 2) == b":" {
            if !matches!(back(st, 3), b"std" | b"core") {
                i = close + 1;
                continue;
            }
            st -= 3;
            if back(st, 1) == b":" && back(st, 2) == b":" {
                // (`a::std::env!`, `<T>::std::env!`: a path of its own; `return ::std::env!(..)`: std's)
                let kw = matches!(back(st, 3), b"return" | b"break" | b"in" | b"if" | b"else" | b"match" | b"while" | b"move" | b"mut" | b"let" | b"yield" | b"unsafe" | b"async");
                if st >= 3 && !kw && (toks[st - 3].0 == 0 || t(st - 3) == b">") {
                    i = close + 1;
                    continue;
                }
                st -= 2;
            }
        }
        let Some(v) = cfg.env_var(&name) else {
            i = close + 1;
            continue;
        };
        let (a, b) = (toks[st].1, toks[close].2);
        out.push_str(&src[at..a]);
        let start = out.len();
        let lit = str_literal(&v);
        if opt {
            out.push_str("Some(");
            out.push_str(&lit);
            out.push(')');
        } else {
            out.push_str(&lit);
        }
        for _ in 0..src[a..b].matches('\n').count() {
            out.push('\n');
        }
        if let Some(origins) = origins.as_deref_mut() {
            origins.record(start, b - a, out.len() - start);
        }
        at = b;
        changed = true;
        i = close + 1;
    }
    if !changed {
        return None;
    }
    out.push_str(&src[at..]);
    Some(out)
}

/// A string literal (on one line) whose value is s
fn str_literal(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 || c as u32 == 0x7f => out.push_str(&format!("\\u{{{:x}}}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Where the code `include!` pasted is in the text it expanded: from line `segs[k].0` of that text on, the lines are
/// those of file `segs[k].1` from its line `segs[k].2` (file 0: the file the text is of; k > 0: `files[k - 1]`, a
/// path from that file's directory, as the include wrote it). Before the first, the file's own lines from 1
#[derive(Clone, Debug, Default)]
pub struct IncludeLines {
    pub files: Vec<std::path::PathBuf>,
    pub segs: Vec<(u32, u32, u32)>,
}

impl IncludeLines {
    /// A line of the expanded text → (file, its line there)
    pub fn locate(&self, line: u32) -> (u32, u32) {
        match self.segs.partition_point(|s| s.0 <= line).checked_sub(1) {
            Some(k) => (self.segs[k].1, self.segs[k].2 + (line - self.segs[k].0)),
            None => (0, line),
        }
    }
}

#[cold]
fn include_failure(src: &str, at: usize, message: String) -> String {
    let before = &src[..at];
    let line = 1 + before.matches('\n').count();
    let column = 1 + before.rsplit('\n').next().unwrap_or_default().chars().count();
    format!("{line}:{column}: {message}")
}

/// `include!("path")` (the code, where the call is), `include_str!("path")` / `include_bytes!("path")` (path は文字列
/// リテラル、`dir` からの相対) を、ファイルの中身のリテラル (改行などはエスケープして 1 行に収める: 後ろの行番号を変えない)
/// に置き換える。無ければ None
pub fn expand_includes(src: &str, dir: &std::path::Path) -> Result<Option<String>, String> {
    expand_includes_with(src, dir, &|p| std::fs::read(p), &mut IncludeLines::default())
}

/// [`expand_includes`], reading the included files with `read` (srcmap: an editor's unsaved documents in place of
/// what is on disk), and noting in `lines` where the code `include!` pasted is
pub fn expand_includes_with(
    src: &str, dir: &std::path::Path, read: &dyn Fn(&std::path::Path) -> std::io::Result<Vec<u8>>, lines: &mut IncludeLines,
) -> Result<Option<String>, String> {
    // (one look at the source for all three macros)
    if memchr::memmem::find(src.as_bytes(), b"include").is_none() {
        return Ok(None);
    }
    let code = expand_include_code(src, dir, 0, read, lines)?;
    let src = code.as_deref().unwrap_or(src);
    if !src.contains("include_str!(") && !src.contains("include_bytes!(") {
        return Ok(code);
    }
    let mut out = String::with_capacity(src.len());
    let mut rest = src;
    let mut changed = false;
    loop {
        let a = rest.find("include_str!(");
        let b = rest.find("include_bytes!(");
        let (i, bytes) = match (a, b) {
            (Some(a), Some(b)) => if a < b { (a, false) } else { (b, true) },
            (Some(a), None) => (a, false),
            (None, Some(b)) => (b, true),
            (None, None) => break,
        };
        let head = if bytes { "include_bytes!(" } else { "include_str!(" };
        // (コメントの中と、文字列の中 (`"include_str!("`) のものは展開しない)
        let abs = src.len() - rest.len() + i;
        let line_start = src[..abs].rfind('\n').map(|k| k + 1).unwrap_or(0);
        let in_comment = src[line_start..abs].contains("//")
            || src[..abs].ends_with(|c: char| c == '"' || c == '_' || c.is_alphanumeric());
        let parsed = (!in_comment).then(|| include_path(&rest[i + head.len() - 1..])).flatten();
        let Some((p, tail, _)) = parsed else {
            out.push_str(&rest[..i + head.len()]);
            rest = &rest[i + head.len()..];
            continue;
        };
        let end_abs = src.len() - tail.len();
        let path = dir.join(p);
        let data = read(&path).map_err(|e| include_failure(src, abs, format!("couldn't read `{}`: {e}", path.display())))?;
        out.push_str(&rest[..i]);
        if bytes {
            out.push_str("b\"");
        } else {
            std::str::from_utf8(&data).map_err(|_| include_failure(src, abs, format!("`{}` wasn't a utf-8 file", path.display())))?;
            out.push('"');
        }
        if bytes {
            for &c in &data {
                match c {
                    b'"' => out.push_str("\\\""),
                    b'\\' => out.push_str("\\\\"),
                    0x20..=0x7e => out.push(c as char),
                    _ => out.push_str(&format!("\\x{c:02x}")),
                }
            }
        } else {
            for ch in std::str::from_utf8(&data).unwrap().chars() {
                match ch {
                    '\n' => out.push_str("\\n"),
                    '\r' => out.push_str("\\r"),
                    '\t' => out.push_str("\\t"),
                    '"' => out.push_str("\\\""),
                    '\\' => out.push_str("\\\\"),
                    c if (c as u32) < 0x20 || c as u32 == 0x7f => out.push_str(&format!("\\u{{{:x}}}", c as u32)),
                    c => out.push(c),
                }
            }
        }
        out.push('"');
        // (a call written over several lines: its line breaks after the literal, so that the lines after it stay)
        let consumed = end_abs - (src.len() - rest.len());
        for _ in 0..rest[i..consumed].matches('\n').count() {
            out.push('\n');
        }
        rest = &rest[consumed..];
        changed = true;
    }
    out.push_str(rest);
    Ok(if changed { Some(out) } else { code })
}

/// The path of `include!("a")` / `include!(concat!("a", "b"))`: (path, the rest after the closing delimiter)
fn include_path(after: &str) -> Option<(String, &str, bool)> {
    let after = after.trim_start();
    let braced = after.starts_with('{');
    let mut t = after.strip_prefix(if braced { '{' } else { '(' })?.trim_start();
    let concat = t.starts_with("concat!(");
    if concat {
        t = t["concat!(".len()..].trim_start();
    }
    let mut path = String::new();
    loop {
        let end = crate::lexer::string_lit_at(t.as_bytes(), 0)?;
        let (false, bytes) = crate::lit::str_lit(t.get(..end)?)? else { return None };
        path.push_str(std::str::from_utf8(&bytes).ok()?);
        t = t[end..].trim_start();
        match t.strip_prefix(',') {
            // (and a trailing comma: `concat!("a", "b",)`)
            Some(x) if concat && !x.trim_start().starts_with(')') => t = x.trim_start(),
            Some(x) if concat => {
                t = x.trim_start();
                break;
            }
            _ => break,
        }
    }
    if concat {
        t = t.strip_prefix(')')?.trim_start();
    }
    Some((path, t.strip_prefix(if braced { '}' } else { ')' })?, braced))
}

/// Expand `include!("file.rs")` in place. Items consume the invocation's semicolon, while expressions keep it.
/// The code starts a line of its own, so that its lines and columns are its file's, and what follows the call goes on
/// a line after it at the column it was at; `lines` notes where each is
fn expand_include_code(
    src: &str, dir: &std::path::Path, depth: u32, read: &dyn Fn(&std::path::Path) -> std::io::Result<Vec<u8>>, lines: &mut IncludeLines,
) -> Result<Option<String>, String> {
    if !src.contains("include!") {
        return Ok(None);
    }
    if depth > 32 {
        return Err("include! nests too deep".into());
    }
    let newlines = |s: &str| s.bytes().filter(|&c| c == b'\n').count() as u32;
    let mut out = String::with_capacity(src.len());
    let mut at = 0;
    let mut changed = false;
    // (the line `out` ends on, and the line `src[at..]` starts on)
    let (mut out_line, mut src_line) = (1, 1);
    while let Some(k) = src[at..].find("include!") {
        let i = at + k;
        let line_start = src[..i].rfind('\n').map(|k| k + 1).unwrap_or(0);
        let skip = src[line_start..i].contains("//") || src[..i].ends_with(|c: char| c == '"' || c == '_' || c == ':' || c.is_alphanumeric());
        let parsed = (!skip).then(|| include_path(&src[i + "include!".len()..])).flatten();
        let Some((p, tail, braced)) = parsed else {
            let n = newlines(&src[at..i + "include!".len()]);
            out.push_str(&src[at..i + "include!".len()]);
            out_line += n;
            src_line += n;
            at = i + "include!".len();
            continue;
        };
        let path = dir.join(&p);
        let code = read(&path)
            .and_then(|b| String::from_utf8(b).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e)))
            .map_err(|e| include_failure(src, i, format!("couldn't read `{}`: {e}", path.display())))?;
        // (a `#!` line that is not an inner attribute is a shebang: dropped where items go (outside any braces),
        // kept, as rustc does, in an expression or a statement. Its line break stays, for the lines after it)
        let top = src[..i].bytes().fold(0i32, |d, b| d + (b == b'{') as i32 - (b == b'}') as i32) == 0;
        let code = match code.strip_prefix("#!") {
            Some(r) if top && !r.trim_start().starts_with('[') => r.find('\n').map_or(String::new(), |e| r[e..].to_string()),
            _ => code,
        };
        // include! parses an item or expression fragment, not a new
        // crate. An inner attribute cannot annotate the enclosing file.
        if let Some(rest) = crate::cfg::trim_trivia(&code).strip_prefix("#!")
            && crate::cfg::trim_trivia(rest).starts_with('[')
        {
            let line = code[..code.len() - rest.len()].matches('\n').count() + 1;
            return Err(include_failure(src, i, format!("in `{}:{line}`: an inner attribute is not permitted in this context", path.display())));
        }
        let sub = dir.join(&p);
        let mut nested = IncludeLines::default();
        let code = match expand_include_code(&code, sub.parent().unwrap_or(dir), depth + 1, read, &mut nested)
            .map_err(|e| include_failure(src, i, format!("in `{}`: {e}", path.display())))? {
            Some(c) => c,
            None => code,
        };
        // (`mod m;` in a file included from another directory: m's file is beside the included file)
        let rel = std::path::Path::new(&p).parent().filter(|r| !r.as_os_str().is_empty());
        let code = match rel {
            Some(rel) if code.contains("mod ") && !code.contains("#[path") => code
                .lines()
                .map(|l| {
                    let t = l.trim_start();
                    let decl = t.strip_prefix("pub ").unwrap_or(t).strip_prefix("mod ").and_then(|r| r.trim_end().strip_suffix(';'));
                    match decl.map(str::trim).filter(|n| !n.is_empty() && n.chars().all(|c| c == '_' || c.is_alphanumeric())) {
                        Some(n) => {
                            let file = if sub.parent().unwrap_or(dir).join(format!("{n}.rs")).exists() { format!("{n}.rs") } else { format!("{n}/mod.rs") };
                            format!("#[path = \"{}\"] {l}", rel.join(file).display())
                        }
                        None => l.to_string(),
                    }
                })
                .collect::<Vec<_>>()
                .join("\n"),
            _ => code,
        };
        let end = src.len() - tail.len();
        // A single identifier is a valid expression, but at the start
        // of a crate the included file must contain complete items.
        if let [(0, _, _)] = crate::lexer::tokenize(code.as_bytes()).as_slice()
            && crate::lexer::tokenize(&src.as_bytes()[..i]).is_empty()
        {
            return Err(include_failure(src, i, format!("expected one of `!` or `::`, found `<eof>` in `{}`", path.display())));
        }
        let mut code = code;
        let stmt = (braced || tail.trim_start().starts_with(';')) && match crate::parse::parse_expr(&code) {
            Ok(_) => false,
            Err(e) if e.contains("unexpected token after expression") && crate::parse::parse_file(&code).is_err() => {
                let tokens = crate::lexer::tokenize(src.as_bytes());
                let (close, _) = bracket_tables::<false>(src.as_bytes(), &tokens);
                let scopes = unused::Scope::all(src.as_bytes(), &tokens, &close);
                let call = tokens.partition_point(|t| t.1 < i);
                if !unused::Scope::incomplete_include_denied(&scopes, call)
                    && let Some((_, end)) = crate::parse::expression_prefix(&code)
                {
                    code.truncate(end);
                    false
                } else {
                    return Err(include_failure(src, i, format!("include macro expected single expression in `{}`", path.display())));
                }
            }
            Err(_) => true,
        };
        let n = newlines(&src[at..i]);
        out.push_str(&src[at..i]);
        out_line += n;
        src_line += n;
        // (items where only the indentation is before them take the call's line; else the code starts the next)
        if stmt && line_start >= at && src[line_start..i].bytes().all(|c| c == b' ' || c == b'\t') {
            out.truncate(out.len() - (i - line_start));
        } else {
            out.push_str(if stmt { "\n" } else { "(\n" });
            out_line += 1;
        }
        let file = lines.files.len() as u32 + 1;
        lines.files.push(std::path::PathBuf::from(&p));
        lines.segs.push((out_line, file, 1));
        // (and the files it included, beside it)
        let beside = std::path::Path::new(&p).parent().unwrap_or(std::path::Path::new(""));
        lines.files.extend(nested.files.iter().map(|f| beside.join(f)));
        lines.segs.extend(nested.segs.iter().map(|&(l, f, first)| (out_line + l - 1, file + f, first)));
        out.push_str(&code);
        out_line += newlines(&code);
        // (a trailing line comment in the included file ends before what follows)
        if !code.ends_with('\n') {
            out.push('\n');
            out_line += 1;
        }
        // (what follows the call: an item's after its `;`, an expression's from its `)`, which closes the code)
        let resume = if stmt && !braced { end + tail.find(';').unwrap() + 1 } else { end };
        let column_at = if stmt { resume } else { end - 1 };
        src_line += newlines(&src[i..resume]);
        lines.segs.push((out_line, 0, src_line));
        let rest = &src[resume..];
        if !stmt || !rest[..rest.find('\n').unwrap_or(rest.len())].trim().is_empty() {
            let column = src[..column_at].rfind('\n').map_or(0, |k| k + 1);
            out.extend(std::iter::repeat_n(' ', src[column..column_at].chars().count()));
        }
        if !stmt {
            out.push(')');
        }
        at = resume;
        changed = true;
    }
    out.push_str(&src[at..]);
    Ok(changed.then_some(out))
}

#[cfg(test)]
mod env_tests {
    #[test]
    fn rendered_literals_keep_line_continuations_and_raw_contents() {
        for (source, expected) in [
            (r#"b"\
                \0asm\
                \xff""#, r#"b"\0asm\xff""#),
            (r##"br#"a
b"#"##, r#"b"a\nb""#),
            (r#"c"a\
                b""#, r#"c"ab""#),
        ] {
            let original = source.parse::<proc_macro2::Literal>().unwrap();
            let mut token_text = String::new();
            super::tt_text(&proc_macro2::TokenTree::Literal(original), &mut token_text);
            assert!(!token_text.contains('\n'), "{token_text:?}");
            let rendered = |text| match crate::lit::lit(text) {
                Some(crate::lit::Lit::ByteStr(bytes) | crate::lit::Lit::CStr(bytes)) => bytes,
                other => panic!("unexpected literal {other:?}"),
            };
            assert_eq!(rendered(token_text.trim_end()), rendered(expected));
        }
    }

    #[test]
    fn unused_transcribers_still_report_definition_errors() {
        use super::*;
        BAD_DEF.with(|bad| {
            let save = bad.replace(false);
            for body in ["$[count($i)]", "($ /*gap*/ [x])", "$  {count($i)}", "[$ $]"] {
                let _ = parse_rules(&format!("() => {{}}; (unused) => {{ {body} }}"), 2021, false, None).unwrap();
                assert!(bad.replace(false), "{body}");
            }
            let _ = parse_rules(r#"() => { "$[x]" }"#, 2021, false, None).unwrap();
            assert!(!bad.replace(save));
        });
    }

    #[test]
    fn raw_token_groups_can_precede_an_arm_selector() {
        use super::*;
        let args = |s: &str| s.parse::<TokenStream>().unwrap().into_iter().collect::<Vec<_>>();
        let raw = parse_pt("start (~$($a:tt)*) {($b:tt) $($c:tt)+} finish".parse().unwrap(), true);
        let wrong = args("start (~a b c) {(d) e} other");
        assert!(!possible_prefix(&raw, &wrong, 2021));
        let good = args("start (~a b c) {(d) e} finish");
        assert!(match_pat(&raw, &good, &mut HashMap::default(), 2021));
        let malformed = args("start (~a b c) {(d)} finish");
        assert!(possible_prefix(&raw, &malformed, 2021));
        assert!(!match_pat(&raw, &malformed, &mut HashMap::default(), 2021));
        let expr = parse_pt("start (~$($a:tt)*) {($b:expr) $($c:tt)+} finish".parse().unwrap(), true);
        let fatal = args("start (~a b c) {(box x) e} other");
        assert!(possible_prefix(&expr, &fatal, 2021));
        FRAG_FATAL.with(|f| {
            let old = f.replace(None);
            assert!(!match_pat(&expr, &fatal, &mut HashMap::default(), 2021));
            assert_eq!(f.replace(old), Some("box"));
        });
    }

    #[test]
    fn fixed_macro_prefix_handles_joint_tokens_and_preserves_fragment_errors() {
        use super::*;
        let rules = parse_rules(
            "($a:tt ($($b:tt)*) $c:tt skip) => { $a }; ($a:tt ($($b:tt)*) $c:tt take) => { $c };",
            2021, true, None,
        ).unwrap();
        let args = |s: &str| s.parse::<TokenStream>().unwrap().into_iter().collect::<Vec<_>>();
        for text in ["'life (a, b) ..= take", ":: () -> take", "[x] (7) 'a take"] {
            let tokens = args(text);
            assert!(!possible_prefix(&rules[0].pat, &tokens, 2021), "{text}");
            assert!(match_pat(&rules[1].pat, &tokens, &mut HashMap::default(), 2021), "{text}");
        }
        assert!(rules.iter().all(|r| r.body.parsed.get().is_none()));
        assert!(matches!(rules[1].body.as_slice(), [Pt::Var(name, ..)] if name == "c"));
        assert!(rules[0].body.parsed.get().is_none());

        // Do not reject a later literal until an earlier expression
        // matcher has had a chance to commit its diagnostic.
        let pat = parse_pt("start ($e:expr) and end".parse().unwrap(), true);
        let tokens = args("start (box x) and wrong");
        assert!(possible_prefix(&pat, &tokens, 2021));
        FRAG_FATAL.with(|fatal| {
            let old = fatal.replace(None);
            assert!(!match_pat(&pat, &tokens, &mut HashMap::default(), 2021));
            assert_eq!(fatal.replace(old), Some("box"));
        });
    }

    /// LineIndex: columns in characters, an offset before the last one asked for on its line as well as one after it
    /// (its memo), and in bytes for an ASCII text
    #[test]
    fn line_index_columns() {
        let text = "ab\nκλmn op\nxyz";
        let lines = super::LineIndex::new(text);
        let want = |offset: usize| {
            let start = text[..offset].rfind('\n').map_or(0, |p| p + 1);
            (text[..offset].matches('\n').count() as u32 + 1, text[start..offset].chars().count() as u32)
        };
        for offset in [7, 9, 5, 3, 10, 12, 1, 14, 9] {
            assert_eq!(lines.at(offset), Some(want(offset)), "{offset}");
        }
        let ascii = super::LineIndex::new("abc\ndef");
        assert_eq!((ascii.at(6), ascii.at(2)), (Some((2, 2)), Some((1, 2))));
    }

    #[test]
    fn batched_proc_locations_match_nested_input_lookup() {
        let source = "abcdefghij\nκλmnopqrstu\nvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
        let mut origins = super::ExpansionOrigins::default();
        origins.record_proc_inputs(vec![(0, 23), (4, 25)]);
        origins.record(23, 4, 6);
        origins.record_proc_inputs(vec![(1, 11), (5, 15)]);
        origins.record(11, 8, 7);
        origins.record_proc_inputs(vec![(0, 2)]);
        origins.record(2, 1, 3);
        origins.record_proc_inputs(vec![(1, 14), (2, 18), (3, 19)]);
        origins.record(12, 9, 4);
        origins.record(6, 0, 3);
        origins.record(28, 2, 0);

        let expected: Vec<_> = (0..source.len() + 10).filter_map(|output| {
            let input = origins.proc_input_offset(output)?;
            if !source.is_char_boundary(input) { return None; }
            let pos = crate::parse::pos_at(source, input, crate::parse::Pos { line: 1, col: 0 });
            Some((output, pos.line, pos.col))
        }).collect();
        assert!(!expected.is_empty());
        assert_eq!(origins.proc_locations(source), expected);
    }

    use super::*;

    #[test]
    fn includes_decode_literal_paths_before_reading() {
        let src = r#"const N: u8 = include!("pa\
            rt.rs");
const S: &str = include_str!(concat!(r"part", ".rs"));
const B: &[u8] = include_bytes!("part\x2ers");"#;
        let mut paths = IncludeLines::default();
        let read = |path: &std::path::Path| {
            assert_eq!(path, std::path::Path::new("dir/part.rs"));
            Ok(b"12".to_vec())
        };
        let expanded = expand_includes_with(src, std::path::Path::new("dir"), &read, &mut paths).unwrap().unwrap();
        assert!(!expanded.contains("include"), "{expanded}");
        assert!(expanded.contains("\"12\""), "{expanded}");
    }

    #[test]
    fn incomplete_include_lint_applies_at_the_call() {
        let read = |_: &std::path::Path| Ok(b"f(); g();".to_vec());
        let expand = |s| expand_includes_with(s, std::path::Path::new(""), &read, &mut IncludeLines::default());
        let src = r#"fn main() { include!("part.rs"); }"#;
        assert!(expand(src).unwrap_err().contains("expected single expression"));
        let expanded = expand(&format!("#[warn(incomplete_include)] {src}")).unwrap().unwrap();
        assert!(expanded.contains("f()") && !expanded.contains("g()"), "{expanded}");
    }

    #[test]
    fn include_rejects_inner_attributes_after_comments() {
        let read = |_: &std::path::Path| Ok(b"// generated\n#![allow(dead_code)]\nstruct S;".to_vec());
        let error = expand_includes_with(r#"include!("part.rs");"#, std::path::Path::new(""), &read, &mut IncludeLines::default()).unwrap_err();
        assert!(error.contains("part.rs:2") && error.contains("inner attribute"), "{error}");
    }

    #[test]
    fn include_preserves_the_semicolon_of_an_expression() {
        let source = r#"include!("items.rs");
const VALUE: V = include!("value.rs");
"#;
        let read = |path: &std::path::Path| match path.to_str().unwrap() {
            "items.rs" => Ok(b"struct V { n: u8 }\n".to_vec()),
            "value.rs" => Ok(b"V { n: 12 } // generated\n".to_vec()),
            _ => unreachable!(),
        };
        let mut lines = IncludeLines::default();
        let expanded = expand_includes_with(source, std::path::Path::new(""), &read, &mut lines).unwrap().unwrap();
        assert!(expanded.starts_with("struct V { n: u8 }\n"));
        assert!(expanded.contains("const VALUE: V = (\nV { n: 12 } // generated\n"));
        // (the `)` and the `;` at their columns, on a line after the code)
        let call = "const VALUE: V = include!(\"value.rs\"";
        assert!(expanded.ends_with(&format!("\n{});\n", " ".repeat(call.len()))), "{expanded:?}");
        assert_eq!(lines.files, [std::path::Path::new("items.rs"), std::path::Path::new("value.rs")]);
        assert_eq!(lines.segs, [(1, 1, 1), (2, 0, 1), (4, 2, 1), (5, 0, 2)]);
    }

    /// `include_str!` / `include_bytes!` of a `concat!` of literals, as `include!` takes it: bindgen's
    /// `include_str!(concat!(env!("OUT_DIR"), "/host-target.txt"))`, once `env!` has given the directory
    #[test]
    fn include_str_of_a_concat() {
        let source = "const T: &str = include_str!(concat!(\"out\", \"/t.txt\"));\nconst B: &[u8] = include_bytes!(concat!(\"out/\", \"b.bin\",));\n";
        let read = |path: &std::path::Path| match path.to_str().unwrap() {
            "out/t.txt" => Ok(b"x86_64\n".to_vec()),
            "out/b.bin" => Ok(vec![1, b'"']),
            other => unreachable!("{other}"),
        };
        let mut lines = IncludeLines::default();
        let expanded = expand_includes_with(source, std::path::Path::new(""), &read, &mut lines).unwrap().unwrap();
        assert_eq!(expanded, "const T: &str = \"x86_64\\n\";\nconst B: &[u8] = b\"\\x01\\\"\";\n");
    }

    /// The lines and columns of the code `include!` puts in are its file's, and those after the call the including
    /// file's: an item after indentation takes the call's line, one after other code and an expression start the next;
    /// what follows the call keeps its column. A file the included code includes is beside it, and a call written over
    /// several lines keeps its lines
    #[test]
    fn included_code_keeps_its_lines_and_columns() {
        let read = |path: &std::path::Path| match path.to_str().unwrap() {
            "consts.rs" => Ok(b"pub const A: u32 = 1;\n// two\n".to_vec()),
            "d/outer.rs" => Ok(b"// outer\n    include!(\"inner.rs\");\nconst O: u8 = 0;\n".to_vec()),
            "d/inner.rs" => Ok(b"const I: u8 = 0;".to_vec()),
            "e.rs" => Ok(b"{\n    1u32\n}\n".to_vec()),
            "s.txt" => Ok(b"text\n".to_vec()),
            other => unreachable!("{other}"),
        };
        let source = "mod m {\n    include!(\"consts.rs\");\n}\nmod n { include!(\"consts.rs\"); const B: u8 = 0; }\ninclude!(\"d/outer.rs\");\nconst S: &str = include_str!(\n    \"s.txt\"\n);\nfn f() -> u32 { include!(\"e.rs\") + 1 }\n";
        let mut lines = IncludeLines::default();
        let expanded = expand_includes_with(source, std::path::Path::new(""), &read, &mut lines).unwrap().unwrap();
        let want = [
            "mod m {",
            "pub const A: u32 = 1;",
            "// two",
            "",
            "}",
            "mod n { ",
            "pub const A: u32 = 1;",
            "// two",
            "                               const B: u8 = 0; }",
            "// outer",
            "const I: u8 = 0;",
            "",
            "const O: u8 = 0;",
            "",
            "const S: &str = \"text\\n\"",
            "",
            ";",
            "fn f() -> u32 { (",
            "{",
            "    1u32",
            "}",
            "                               ) + 1 }",
            "",
        ];
        assert_eq!(expanded.split('\n').collect::<Vec<_>>(), want);
        assert_eq!(lines.files, ["consts.rs", "consts.rs", "d/outer.rs", "d/inner.rs", "e.rs"].map(std::path::PathBuf::from));
        // (the lines of `want` → (file, line): 0 the source, k lines.files[k - 1])
        let located: Vec<_> = (1..=want.len() as u32).map(|l| lines.locate(l)).collect();
        assert_eq!(located, [
            (0, 1), (1, 1), (1, 2), (0, 2), (0, 3), (0, 4), (2, 1), (2, 2), (0, 4), (3, 1), (4, 1), (3, 2), (3, 3),
            (0, 5), (0, 6), (0, 7), (0, 8), (0, 9), (5, 1), (5, 2), (5, 3), (0, 9), (0, 10),
        ]);
    }

    #[test]
    fn local_pin_macro_shadows_the_standard_import_from_its_definition() {
        let source = r#"
            use std::pin::pin;
            fn main() {
                let pinned = pin!(7);
                macro_rules! pin { ($e:expr) => { $e + 1 }; }
                let plain = pin!(5);
            }
        "#;
        let expanded = expand(source).unwrap().unwrap();
        assert!(expanded.contains("pointer: &mut { 7 }"), "{expanded}");
        assert!(expanded.split_whitespace().collect::<Vec<_>>().join(" ").contains("5 + 1"), "{expanded}");
    }

    #[test]
    fn pin_macro_checks_one_expression_and_expands_generated_imports() {
        let source = r#"
            macro_rules! import { () => { use std::pin::pin as hold; }; }
            import!();
            fn f() { let pinned = hold!({ let x = 7; x },); }
        "#;
        let expanded = expand(source).unwrap().unwrap();
        assert!(expanded.contains("pointer: &mut { { let x = 7; x } }"), "{expanded}");
        for args in ["", "1, 2", "let x = 1; x", "1;"] {
            let source = format!("fn f() {{ let p = core::pin::pin!({args}); }}");
            let error = expand(&source).unwrap_err();
            assert!(error.contains("pin! expects one expression"), "{error}");
        }
    }

    #[test]
    fn input_contexts_match_transcription_with_locations() {
        let src = r#"
            macro_rules! pass { ($($x:tt)*) => { $($x)* } }
            macro_rules! apply { ($f:path, $e:expr) => { pass!($f($e, [3])) } }
            fn f() { pass!(let _ = ("あ", [1, 2]);); apply!(g, (1, 2)); }
        "#;
        let cfg = crate::cfg::CfgSet { edition: 2021, ..Default::default() };
        let (text, spans) = expand_with_spans(src, &cfg, &[], None).unwrap();
        let mut full = MacroSpans::new(2021).with_locations();
        let (expected, _) = expand_with_alias_hint(src, Some(&cfg), &[], None, false, true,
            Some(&mut full), None, None).unwrap();
        let text = text.unwrap();
        assert_eq!(text, expected.unwrap());
        assert!(text.contains("あ"));
        assert!(full.has_proc_locations());
        for i in 0..text.len() {
            assert_eq!(spans.at(i), full.at(i), "offset {i}");
        }
    }

    #[test]
    fn mixed_edition_call_spans_keep_their_template_and_input_origins() {
        let definitions = r#"
            #[macro_export] macro_rules! literal { () => { std::env::set_var("k", "v") }; }
            #[macro_export] macro_rules! assemble { ($p:path, $g:tt) => { $p $g }; }
            #[macro_export] macro_rules! separate { ($p:path, $a:expr, $b:expr) => { $p($a, $b) }; }
            #[macro_export] macro_rules! forward { ($e:expr) => { $e }; }
            #[macro_export] macro_rules! tokens { ($($t:tt)*) => { $($t)* }; }
            #[macro_export] macro_rules! nested { ($e:expr) => { tokens!($e) }; }
            #[macro_export] macro_rules! pin_forwarded { ($e:expr) => { ::core::pin::pin!($e) }; }
        "#;
        for (definition, consumer) in [(2021, 2024), (2024, 2021)] {
            for (call, expected) in [
                ("literal!()", definition),
                (r#"assemble!(std::env::set_var, ("k", "v"))"#, definition),
                (r#"separate!(std::env::set_var, "k", "v")"#, definition),
                (r#"forward!(std::env::set_var("k", "v"))"#, consumer),
                (r#"tokens!(std::env::set_var("k", "v"))"#, consumer),
                (r#"nested!(std::env::set_var("k", "v"))"#, consumer),
                (r#"pin_forwarded!(std::env::set_var("k", "v"))"#, consumer),
            ] {
                let user = format!("fn f() {{ {call}; following(); }}{DEP_MACROS_MARKER}");
                let src = format!("{user}{definitions}");
                let cfg = crate::cfg::CfgSet {
                    edition: consumer,
                    macro_editions: vec![(user.len(), src.len(), definition)],
                    ..Default::default()
                };
                let (text, spans) = expand_with_spans(&src, &cfg, &[], None).unwrap();
                let text = text.unwrap();
                let prefix = text.split_once(DEP_MACROS_MARKER).unwrap().0;
                let start = prefix.find("std").unwrap();
                let end = prefix.find("\"v\"").unwrap();
                let close = end + prefix[end..].find(')').unwrap();
                let first = spans.at(start);
                let last = spans.at(close);
                assert_eq!(first.joined(last).edition, expected, "{call}: {prefix} ({first:?} to {last:?})");
                assert_eq!(spans.at(prefix.find("following").unwrap()).context.edition, consumer);
                use crate::parse::{Expr, ItemKind, Stmt, parse_file_with_macro_spans};
                let parsed = parse_file_with_macro_spans(prefix, &spans, 0).unwrap();
                let ItemKind::Fn(_, Some(block)) = &parsed.items[0].kind else { panic!("{prefix}") };
                let Stmt::Expr(expr, _) = &block.stmts[0] else { panic!("{prefix}") };
                let mut expr = expr;
                if call.starts_with("pin_forwarded!") {
                    let Expr::Paren(pin) = expr else { panic!("{prefix}") };
                    let Expr::Struct(_, fields, _) = &**pin else { panic!("{prefix}") };
                    let Expr::Ref(true, argument) = &fields[0].1 else { panic!("{prefix}") };
                    let Expr::Block(_, _, argument) = &**argument else { panic!("{prefix}") };
                    let [Stmt::Expr(value, false)] = argument.stmts.as_slice() else { panic!("{prefix}") };
                    expr = value;
                }
                while let Expr::Paren(inner) = expr {
                    expr = inner;
                }
                let Expr::Call(callee, _) = expr else { panic!("{prefix}") };
                let Expr::Path(_, path) = &**callee else { panic!("{prefix}") };
                assert_eq!(path.call_origin.map(|origin| (origin.edition, origin.external)), Some((expected, expected == definition)), "{call}: {prefix}");
                assert_eq!(text, expand_cfg(&src, Some(&cfg)).unwrap().unwrap());
            }
        }
    }

    /// A local macro's expansion, with locations: a body token at its place in the definition, an argument's at its
    /// place in the call, and the `$x` where rustc begins a span with the argument (an expression the body goes on
    /// with, an ident used as a value) but not where an ident names a field (`S { $i }`)
    #[test]
    fn local_expansions_keep_the_places_of_their_tokens() {
        let src = "macro_rules! m {\n    ($e:expr, $i:ident) => { $e.len() + $i + S { $i }.x };\n}\nfn f() { m!(v, w); }\n";
        let mut spans = MacroSpans::new(2021).with_locations();
        let cfg = crate::cfg::CfgSet { edition: 2021, ..Default::default() };
        let text = expand_with_alias_hint(src, Some(&cfg), &[], None, false, true, Some(&mut spans), None, None).unwrap().0.unwrap();
        let base = text.find("fn f").unwrap();
        let at = |s: &str, n: usize| base + text[base..].match_indices(s).nth(n).unwrap().0;
        let body = src.lines().nth(1).unwrap();
        let arrow = body.find("=>").unwrap();
        let col = |s: &str, n: usize| (arrow + body[arrow..].match_indices(s).nth(n).unwrap().0) as u32;
        let call = src.lines().nth(3).unwrap();
        assert_eq!(spans.proc_location(at("len", 0)), Some((2, col("len", 0))));
        assert_eq!(spans.proc_location(at("v", 0)), Some((4, call.find('v').unwrap() as u32)));
        assert_eq!(spans.occurrence(at("v", 0)), Some((2, col("$e", 0))));
        assert_eq!(spans.proc_location(at("w", 1)), Some((4, call.find('w').unwrap() as u32)));
        assert_eq!((spans.occurrence(at("w", 0)), spans.occurrence(at("w", 1))), (Some((2, col("$i", 0))), None));
        // (without locations asked for, none)
        let mut plain = MacroSpans::new(2021);
        let again = expand_with_alias_hint(src, Some(&cfg), &[], None, false, true, Some(&mut plain), None, None).unwrap().0.unwrap();
        assert_eq!(again, text);
        assert!(!plain.has_proc_locations());
    }

    #[test]
    fn bracket_index_finds_nested_invocations_in_order() {
        let text = r##"outer!(inner![]); n != 0; let s = "ignored!()"; next!{} open!( last!"##;
        let tokens = crate::lexer::tokenize(text.as_bytes());
        let (close, _, _, calls) = indexed_brackets::<true, false, true>(text.as_bytes(), &tokens);
        let names = calls.into_iter().filter(|&i| close[i + 2] != usize::MAX)
            .map(|i| &text[tokens[i].1..tokens[i].2]).collect::<Vec<_>>();
        assert_eq!(names, ["outer", "inner", "next"]);
    }

    #[test]
    fn splicing_keeps_unchanged_tokens_at_their_new_offsets() {
        let src = "fn f() { first; /* gap */ foo(42); mid; let word = \"あ\"; tail; }";
        let tokens = crate::lexer::tokenize(src.as_bytes());
        // No change in length, growing, shrinking and removing whole ranges.
        let mut edits = Vec::new();
        for (old, new) in [("tail", ""), ("mid", "x"), ("foo(42)", "bar(1, 22, 333)"), ("first", "value")] {
            let at = src.find(old).unwrap();
            edits.push((at, at + old.len(), new.to_string()));
        }
        let spliced = spliced_tokens(src.as_bytes(), &tokens, &edits).unwrap();
        let mut expanded = src.to_string();
        splice_from_back(&mut expanded, edits);
        assert_eq!(spliced, crate::lexer::tokenize(expanded.as_bytes()));
    }

    #[test]
    fn splicing_rejects_edits_across_token_boundaries() {
        let text = b" alpha /* comment */ beta ";
        let tokens = crate::lexer::tokenize(text);
        for (a, b) in [(2, 6), (1, 4), (7, 20), (25, 26), (27, 28)] {
            assert!(spliced_tokens(text, &tokens, &[(a, b, "ok".to_string())]).is_none());
        }
    }

    #[test]
    fn bracket_index_keeps_modules_and_ancestors_of_imports() {
        let text = "mod a { fn f() { f(x); { use std::stringify as s; } } mod b {} extern crate self as app; }";
        let tokens = crate::lexer::tokenize(text.as_bytes());
        let (close, depth, sites, _) = indexed_brackets::<true, true, true>(text.as_bytes(), &tokens);
        assert_eq!((close, depth), brackets(text.as_bytes(), &tokens));
        let names = sites.iter().map(|&i| &text[tokens[i].1..tokens[i].2]).collect::<Vec<_>>();
        assert_eq!(names, ["{", "{", "{", "use", "{", "extern"]);
        assert!(sites.windows(2).all(|pair| pair[0] < pair[1]));
    }

    #[test]
    fn standard_macro_aliases_follow_import_scopes() {
        let src = r#"
            pub use std::assert_eq as check;
            mod first {
                use std::assert_eq as check;
                fn call() {
                    self::check!(1, 1);
                    {
                        use std::assert_ne as check;
                        check!(1, 2);
                    }
                    check!(2, 2);
                    let _ = stringify!(check!(3, 3));
                }
            }
            mod second {
                use ::std::assert_ne as check;
                macro_rules! invoke { ($check:ident) => { $check!(1, 2); }; }
                fn call() {
                    check!(3, 4);
                    crate::check!(4, 4);
                    super::check!(5, 5);
                    foreign::check!(5, 6);
                }
            }
        "#;
        let out = lower_std_macro_aliases(src, None).unwrap();
        for call in [
            "::std::assert_eq!(1, 1)", "::std::assert_ne!(1, 2)", "::std::assert_eq!(2, 2)",
            "::std::assert_ne!(3, 4)", "::std::assert_eq!(4, 4)", "::std::assert_eq!(5, 5)", "foreign::check!(5, 6)",
            "stringify!(check!(3, 3))", "$check!(1, 2)",
        ] {
            assert!(out.contains(call), "{out}");
        }
        let wrapper = format!("pub mod lib {{ {src} }}");
        assert!(lower_std_macro_aliases(&wrapper, Some("lib")).unwrap().contains("::std::assert_eq!(4, 4)"));
    }

    #[test]
    fn direct_standard_imports_are_independent_of_other_modules_aliases() {
        let dep = "mod dep { use alloc::vec; use alloc::format; fn f() { let _ = vec![format!(\"x\")]; } }";
        assert!(lower_std_macro_aliases(dep, None).is_none());
        let joined = format!("mod app {{ use std::vec as list; fn g() {{ list![1]; }} }} {dep}");
        let out = lower_std_macro_aliases(&joined, None).unwrap();
        assert!(out.contains("::std::vec![1]"), "{out}");
        assert!(out.ends_with(dep), "{out}");
    }

    #[test]
    fn qualified_standard_macro_alias_preserves_line_numbers() {
        let src = "use std::assert_eq as check;\nfn f() { self::\n    check!(1, 1);\n    next(); }\n";
        let out = lower_std_macro_aliases(src, None).unwrap();
        assert_eq!(out.lines().count(), src.lines().count());
        assert!(out.lines().nth(2).unwrap().contains("assert_eq!(1, 1)"), "{out}");
        assert!(out.lines().nth(3).unwrap().contains("next()"), "{out}");
    }

    #[test]
    fn exported_macros_are_available_through_imported_modules() {
        let src = r#"
            #[macro_export]
            macro_rules! left_report { ($name:ident) => { const $name: u8 = 1; }; }
            #[macro_export]
            macro_rules! right_report { ($name:ident) => { const $name: u8 = 2; }; }

            mod left { pub use crate::left_report as report; }
            mod right { pub use crate::right_report as report; }

            self::left::report!(ROOT);
            mod caller {
                use crate::left as logs;
                logs::report!(OUTSIDE);
                super::right::report!(PARENT);
                crate::left::report!(ABSOLUTE);
                fn nested() {
                    use crate::right as logs;
                    logs::report!(INSIDE);
                }
            }
        "#;
        for (source, wrapper) in [(src.to_string(), None), (format!("pub mod lib {{ {src} }}{DEP_MACROS_MARKER}"), Some("lib"))] {
            let expanded = expand_with_crate_root(&source, None, &[], wrapper).unwrap().unwrap();
            let compact = expanded.split_whitespace().collect::<Vec<_>>().join(" ");
            for (name, value) in [("ROOT", 1), ("OUTSIDE", 1), ("PARENT", 2), ("ABSOLUTE", 1), ("INSIDE", 2)] {
                assert!(compact.contains(&format!("const {name} : u8 = {value}")), "{expanded}");
            }
        }
    }

    #[test]
    fn exported_macro_paths_can_start_from_a_crate_self_alias() {
        let body = r#"
            #[macro_export]
            macro_rules! left_report { ($name:ident) => { const $name: u8 = 1; }; }
            #[macro_export]
            macro_rules! right_report { ($name:ident) => { const $name: u8 = 2; }; }

            mod reports { pub use crate::left_report as report; }
            mod caller {
                use ::library::reports::report as imported;
                library::reports::report!(RELATIVE);
                ::library::reports::report!(ABSOLUTE);
                library::left_report!(AT_ROOT);
                imported!(IMPORTED);
            }
            mod shadowed {
                mod library {
                    pub mod reports { pub use crate::right_report as report; }
                }
                use library::reports::report as imported;
                library::reports::report!(LOCAL);
                imported!(IMPORTED_LOCAL);
                ::library::reports::report!(EXTERN_PRELUDE);
            }
            mod other { pub mod reports { pub use crate::right_report as report; } }
            mod imported_shadow {
                use library::reports::report as imported;
                use crate::other as library;
                library::reports::report!(MODULE_IMPORT);
                imported!(IMPORTED_VIA_MODULE);
                ::library::reports::report!(ABSOLUTE_VIA_MODULE);
            }
        "#;
        for declaration in ["extern crate self as library;", "use self as library;"] {
            let source = format!("pub mod lib {{ {declaration} {body} }}{DEP_MACROS_MARKER}");
            let expanded = expand_with_crate_root(&source, None, &[], Some("lib")).unwrap().unwrap();
            let compact = expanded.split_whitespace().collect::<Vec<_>>().join(" ");
            for name in ["RELATIVE", "ABSOLUTE", "AT_ROOT", "IMPORTED", "EXTERN_PRELUDE", "ABSOLUTE_VIA_MODULE"] {
                assert!(compact.contains(&format!("const {name} : u8 = 1")), "{expanded}");
            }
            for name in ["LOCAL", "IMPORTED_LOCAL", "MODULE_IMPORT", "IMPORTED_VIA_MODULE"] {
                assert!(compact.contains(&format!("const {name} : u8 = 2")), "{expanded}");
            }
            assert!(!expanded.contains("::const"), "{expanded}");
        }
    }

    #[test]
    fn exported_macro_aliases_at_crate_root() {
        let src = r#"
            #[macro_export]
            macro_rules! define {
                ($name:ident) => { const $name: u8 = 1; };
            }
            #[macro_export]
            macro_rules! alternative {
                ($name:ident) => { static $name: u8 = 2; };
            }
            pub use self::{define as alias, other::{define as unrelated}};
            use crate::define as direct;
            macro_rules! forward { () => { alias! { FORWARDED } }; }
            forward!();
            alias! { BARE }
            self::alias! { FROM_SELF }
            direct! { DIRECT }
            unrelated! { OTHER_IMPORT }
            fn block() {
                alias! { BEFORE_IMPORT }
                use crate::alternative as alias;
                { alias! { CHILD_BLOCK } }
                crate::alias! { QUALIFIED_IN_BLOCK }
                self::alias! { SELF_IN_BLOCK }
                let _ = stringify!(use crate::define as alias;);
            }
            alias! { AFTER_BLOCK }
            struct Other;
            fn value() {}
            fn different_namespaces() {
                use crate::Other as alias;
                alias! { WITH_TYPE }
                {
                    use crate::value as alias;
                    alias! { WITH_VALUE }
                }
            }
            mod child {
                crate::alias! { FROM_CHILD }
                dep::alias! { FOREIGN }
                self::alias! { CHILD_SELF }
                alias! { CHILD_BARE }
            }
            mod importing {
                use crate::alternative as alias;
                alias! { IMPORTED }
                self::alias! { MODULE_SELF }
            }
        "#;
        let wrapped = format!("pub mod lib {{ {src} }}{DEP_MACROS_MARKER}");
        for (source, wrapper) in [(src, None), (wrapped.as_str(), Some("lib"))] {
            let out = expand_with_crate_root(source, None, &[], wrapper).unwrap().unwrap();
            for name in ["FORWARDED", "BARE", "FROM_SELF", "DIRECT", "FROM_CHILD", "QUALIFIED_IN_BLOCK", "SELF_IN_BLOCK", "AFTER_BLOCK", "WITH_TYPE", "WITH_VALUE"] {
                assert!(out.contains(&format!("const {name}")), "{out}");
            }
            for name in ["BEFORE_IMPORT", "CHILD_BLOCK", "IMPORTED", "MODULE_SELF"] {
                assert!(out.contains(&format!("static {name}")), "{out}");
            }
            for name in ["OTHER_IMPORT", "FOREIGN", "CHILD_SELF", "CHILD_BARE"] {
                assert!(!out.contains(&format!("const {name}")), "{out}");
            }
        }
    }

    #[test]
    fn env_macros_and_their_paths() {
        let c = crate::cfg::CfgSet { env: vec![("LABEL".into(), "v".into())], ..Default::default() };
        let x = |s: &str| expand_env(s, &c).unwrap_or_else(|| s.to_string());
        assert_eq!(x("f(env!(\"LABEL\"), ::std::env!(\"LABEL\"), core::option_env!(\"LABEL\"));"), "f(\"v\", \"v\", Some(\"v\"));");
        // (another path names a macro of its own)
        assert_eq!(x("custom::env!(\"LABEL\"); a::std::env!(\"LABEL\");"), "custom::env!(\"LABEL\"); a::std::env!(\"LABEL\");");
        assert_eq!(x("env ! (\"LABEL\")"), "\"v\"");
        assert_eq!(x("return ::std::env!(\"LABEL\");"), "return \"v\";");
        assert_eq!(x("stringify!(env!(\"LABEL\")); env!(\"LABEL\")"), "stringify!(env!(\"LABEL\")); \"v\"");
        assert!(may_use_env("let a = env ! (\"X\");") && may_use_env("option_env!(\"X\")"));
        assert!(!may_use_env("use std::env; fn environment() {}"));
        assert!(may_use_env("env /* a comment */ !(\"X\")") && may_use_env("env // why\n !(\"X\")"));
        assert_eq!(x("env /* c */ !(\"LABEL\")"), "\"v\"");
    }

    /// A dependency's macros come after DEP_MACROS_MARKER, at the end of the text: they are in scope from the top
    /// (`#[macro_use] extern crate cfg_if;` as getrandom 0.4 has), unlike the crate's own `macro_rules!`, which is
    /// usable only below its definition
    #[test]
    fn generated_textual_definitions_conflict_only_in_scope() {
        let defs = r#"
macro_rules! example { () => {} }
macro_rules! install { () => { macro_rules! example { () => {} } } }
"#;
        let same = format!("{defs}install!(); example!();");
        let error = expand(&same).unwrap_err();
        assert!(error.contains("`example` is ambiguous (E0659)"), "{error}");
        let nested = format!("{defs}fn inner() {{ install!(); }} example!();");
        assert!(expand(&nested).is_ok());
        let before = format!("{defs}example!(); install!();");
        assert!(expand(&before).is_ok());
    }

    #[test]
    fn dependency_macros_are_in_scope_above_their_text() {
        let own = "fn main() { m!(); }\nmacro_rules! m { () => {}; }\n";
        assert!(expand(own).is_err());
        let dep = format!("fn main() {{ m!(); }}\n{DEP_MACROS_MARKER}macro_rules! m {{ () => {{}}; }}\n");
        assert!(expand(&dep).is_ok(), "{:?}", expand(&dep).err());
    }

    #[test]
    fn definitions_an_expansion_gives_again_keep_their_textual_scopes() {
        // (wide's `define_simd!`: each call defines `impl_formatting_trait!` for its type and calls it; and one
        // definition in each of the modules the calls give)
        let src = r#"
            macro_rules! define {
                ($S:ident) => {
                    pub struct $S(u8);
                    macro_rules! inner { () => { impl $S { pub fn get(&self) -> u8 { self.0 } } }; }
                    inner!();
                };
            }
            define!(A);
            define!(B);
            define!(C);
            macro_rules! define_mod {
                ($m:ident, $v:expr) => { mod $m { macro_rules! val { () => { $v } } pub fn v() -> i32 { val!() } } };
            }
            define_mod!(ma, 17);
            define_mod!(mb, 29);
        "#;
        let expanded = expand(src).unwrap().unwrap();
        let compact = expanded.split_whitespace().collect::<Vec<_>>().join(" ");
        for name in ["A", "B", "C"] {
            assert_eq!(compact.matches(&format!("impl {name} {{")).count(), 1, "{expanded}");
        }
        for value in [17, 29] {
            assert!(compact.contains(&format!("-> i32 {{{value} }}")) || compact.contains(&format!("-> i32 {{ {value} }}")), "{expanded}");
        }
    }

    #[test]
    fn textual_macro_shadows_a_dependency_macro_used_through_an_alias() {
        let own = r#"
            mod caller {
                use dependency::define as imported;
                macro_rules! define {
                    ($name:ident) => { imported!($name, 17); };
                }
                define!(LOCAL);
                dependency::define!(QUALIFIED, 29);
            }
            dependency::define!(OUTSIDE, 31);
        "#;
        let dep = "macro_rules! define { ($name:ident, $value:literal) => { const $name: u8 = $value; }; }";
        let source = format!("{own}{DEP_MACROS_MARKER}{dep}");
        let start = own.len() + DEP_MACROS_MARKER.len();
        let cfg = crate::cfg::CfgSet {
            macro_reexports: vec![DependencyMacroReexports {
                roots: vec!["dependency".into()],
                definitions: start..source.len(),
                aliases: vec![(vec!["define".into()], "define".into())],
            }],
            ..Default::default()
        };
        let expanded = expand_cfg(&source, Some(&cfg)).unwrap().unwrap();
        let compact = expanded.split_whitespace().collect::<Vec<_>>().join(" ");
        for (name, value) in [("LOCAL", 17), ("QUALIFIED", 29), ("OUTSIDE", 31)] {
            assert!(compact.contains(&format!("const {name} : u8 = {value}")), "{expanded}");
        }
    }

    #[test]
    fn macro_use_module_shadows_dependency_macros_after_its_declaration() {
        let src = format!(r#"
            fn before() -> u32 {{ respond!(remote) }}
            #[macro_use]
            pub(self) mod local {{
                macro_rules! respond {{ (input) => {{ 41 }}; }}
            }}
            fn after() -> u32 {{ respond!(input) }}
            {DEP_MACROS_MARKER}
            #[macro_export]
            macro_rules! respond {{ (remote) => {{ 1 }}; }}
        "#);
        let out = expand(&src).unwrap().unwrap();
        let out = out.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(out.contains("fn before() -> u32 { 1 }"), "{out}");
        assert!(out.contains("fn after() -> u32 { 41 }"), "{out}");
    }

    #[test]
    fn raw_identifiers_do_not_change_macro_item_scope() {
        let src = "macro_rules! emit { () => { fn f() {} }; }
            mod r#struct { emit!(); }
            mod r#enum { emit!(); }
            macro_rules! value { () => { 7 }; }
            fn r#mod() -> i32 { value!() }";
        let out = expand(src).unwrap().unwrap();
        let compact: String = out.split_whitespace().collect();
        assert!(compact.contains("modr#struct{fnf(){}}"), "{out}");
        assert!(compact.contains("modr#enum{fnf(){}}"), "{out}");
        assert!(compact.contains("fnr#mod()->i32{7}"), "{out}");
    }

    /// A macro invoked in an `extern` block expands to items there (foreign fns), not to an expression: libc 0.2
    /// calls `cfg_if!` inside `extern "C" { .. }`, and cfg_if calls itself again behind `#[cfg(..)]` (`ci!` here has
    /// the same shape). An `extern "C" fn` body is still a block of statements
    #[test]
    fn macro_in_extern_block_is_items() {
        let src = "macro_rules! decl { ($n:ident) => { pub fn $n(x: i32) -> i32; }; }\nmacro_rules! ci { ($(#[$m:meta] $i:item)*) => { $( #[$m] ci! { @id $i } )* }; (@id $($t:tt)*) => { $($t)* }; }\nunsafe extern \"C\" {\n    ci! { #[cfg(unix)] pub fn abs(x: i32) -> i32; #[cfg(unix)] pub fn labs(x: i32) -> i32; }\n}\nmacro_rules! decl2 { () => { 1 }; }\nextern \"C\" fn g() -> i32 { decl2!() }\n";
        let out = expand(src).unwrap().unwrap();
        let norm = out.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(!norm.contains("({"), "{out}");
        assert!(norm.contains("pub fn abs (x : i32 ) -> i32 ;") && norm.contains("pub fn labs (x : i32 ) -> i32 ;"), "{out}");
        assert!(norm.contains("extern \"C\" fn g() -> i32 { 1 }"), "{out}");
    }

    /// `$($it:item)*` takes each item on its own: two `const` items are two fragments, so `$(#[$m] $it)*` puts the
    /// attribute on both (libc 0.2's `cfg_if!` applies each branch's cfg this way; taking both consts as one item
    /// left the second without its cfg, a duplicate definition)
    #[test]
    fn item_fragments_split_at_each_item() {
        let src = "macro_rules! ap { ($m:meta, $($it:item)*) => { $(#[$m] $it)* }; }\nap! { cfg(any()), pub const A: i32 = 1 << 2; pub const B: i32 = 1; pub static S: u8 = 2; pub fn f() {} }\nfn main() {}\n";
        let c = crate::cfg::CfgSet { debug_assertions: true, ..Default::default() };
        let out = expand_cfg(src, Some(&c)).unwrap().unwrap();
        for n in ["A", "B", "S", "f"] {
            assert!(!out.split(|c: char| !c.is_alphanumeric()).any(|w| w == n), "{n} left: {out}");
        }
    }

    /// A `macro_rules!` inside another macro's arguments is that macro's input, not a definition yet: quote 1.0
    /// wraps its `quote!` in `__quote![ #[macro_export] macro_rules! quote { .. } ];`. Taking it out of the call
    /// left the call empty ("no rules matched"); it is defined when the call's expansion puts it in place
    /// A braced statement call followed by `..` is no operand of a method call: `{ noop! {} .. }` is the full range
    /// `..`, not `({ }) ..` (a range of `()`), while `.abs()` / `?` after one keep its block. (Not a probe: zustc does
    /// not make a `..` value yet)
    #[test]
    fn braced_call_before_a_range_or_a_method() {
        let src = "macro_rules! noop { () => {}; }\nmacro_rules! one { () => { 1_i32 - 2_i32 }; }\nfn f() -> std::ops::RangeFull { noop! {} .. }\nfn g() -> std::ops::RangeToInclusive<i32> { noop! {} ..=5 }\nfn h() -> i32 { one! {}.abs() }\n";
        for (name, e) in [("fast", expand(src)), ("reference", expand_reference(src))] {
            let norm = e.unwrap().unwrap().split_whitespace().collect::<Vec<_>>().join(" ");
            assert!(norm.contains("RangeFull { .. }") && norm.contains("RangeToInclusive<i32> { ..=5 }"), "{name}: {norm}");
            assert!(norm.contains("({ 1_i32 - 2_i32 }) .abs()") || norm.contains("({ 1_i32 - 2_i32 }).abs()"), "{name}: {norm}");
        }
    }

    #[test]
    fn macro_rules_in_call_arguments() {
        let src = "macro_rules! wrap { ($it:item) => { $it }; }\nwrap![ #[macro_export] macro_rules! q { () => { 0 }; ($t:tt) => { $t }; } ];\nfn main() { let _a = q!(); let _b = q!(5); }\n";
        let out = expand(src);
        assert!(out.is_ok(), "{out:?}");
        let norm = out.unwrap().unwrap().split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(norm.contains("let _a = ({ 0 })") && norm.contains("let _b = ({ 5 })"), "{norm}");
    }

    /// ..but a std macro's arguments (`println!("{}", { macro_rules! foo { .. } foo!("rust") })`, tests/ui
    /// macro-nested_definition_issue-31946) are not expanded by macro_rules: a definition there is collected
    #[test]
    fn macro_rules_in_std_macro_arguments() {
        let src = "fn main() {\n    println!(\"{}\", {\n        macro_rules! foo { ($n:expr) => { $n + 1 } }\n        foo!(41)\n    });\n}\n";
        let out = expand(src);
        assert!(out.is_ok(), "{out:?}");
        let norm = out.unwrap().unwrap().split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(!norm.contains("foo!"), "{norm}");
    }

    #[test]
    fn input_arguments_use_the_macro_in_scope_and_skip_stringify() {
        let src = r#"macro_rules! define { () => { macro_rules! path { () => { "a.rs" } } } }
define!();
fn f() { include!(path!()); }
macro_rules! path { () => { "b.rs" } }
fn g() { include_str!(path!()); env!(path!()); stringify!(include!(path!())); }
"#;
        let expanded = expand_input_arguments(src, &Default::default()).unwrap();
        assert!(expanded.contains(r#"include!("a.rs")"#), "{expanded}");
        assert!(expanded.contains(r#"include_str!("b.rs"); env!("b.rs")"#), "{expanded}");
        assert!(expanded.contains("stringify!(include!(path!()))"), "{expanded}");
    }

    #[test]
    fn denied_or_pattern_lint_checks_repetitions_but_allows_pat_param() {
        let src = "#![deny(rust_2021_incompatible_or_patterns)]\nmacro_rules! m { ($($p:pat)+ | $q:pat) => {} }";
        let cfg = crate::cfg::CfgSet { edition: 2018, ..Default::default() };
        let error = expand_cfg(src, Some(&cfg)).unwrap_err();
        assert!(error.starts_with("2:") && error.contains("meaning of the `pat`"), "{error}");
        assert!(expand_cfg(&src.replace("$p:pat", "$p:pat_param"), Some(&cfg)).is_ok());
        assert!(expand_cfg(&src.replace("deny", "allow"), Some(&cfg)).is_ok());
    }

    #[test]
    fn empty_forwarded_statement_preserves_block_tail() {
        let src = "macro_rules! empty { () => {} } macro_rules! fwd { () => { empty!() } } fn f() -> usize { fwd!{} 42 }";
        let expanded = expand(src).unwrap().unwrap();
        crate::parse::parse_file(&expanded).unwrap_or_else(|e| panic!("{e}: {expanded}"));
    }

    #[test]
    fn unused_rules_follow_selected_expansions_and_lint_scopes() {
        let source = "#![deny(unused_macro_rules, unused_macros)]\n\
            macro_rules! count { (used) => { 1 }; (reject) => { compile_error!(\"invalid\"); }; }\n\
            macro_rules! outer { () => { count!(used) }; }\n\
            #[allow(unused)]\n\
            mod exempt { macro_rules! ignore { () => {}; } }\n\
            fn main() { let _ = outer!(); }\n";
        assert!(expand(source).is_ok());
        let source = source.replace("(reject) => { compile_error!(\"invalid\"); };", "(unused) => { 2 };");
        let error = expand(&source).unwrap_err();
        assert!(error.starts_with("2:") && error.contains("rule #2 of macro `count` is never used"), "{error}");

        let source = "#![deny(unused_macros)]\nmacro_rules! make { () => {\n    macro_rules! idle { () => {}; }\n}; }\nmake!();\n";
        let error = expand(source).unwrap_err();
        assert!(error.starts_with("3:") && error.contains("unused macro definition: `idle`"), "{error}");

        let source = "#![deny(unused_macros)]\n\
            macro_rules! same { () => {} }\n\
            mod inner { macro_rules! same { () => {} } fn call() { same!(); } }\n\
            fn main() { same!(); }\n";
        assert!(expand(source).is_ok());
    }

    /// A definition goes with all its attributes: `#[macro_export] #[doc(hidden)] macro_rules! m { .. }` (bitflags
    /// 2) left `#[macro_export]` with no item after it ("unterminated item")
    #[test]
    fn macro_definition_with_several_attributes() {
        let src = "#[macro_export]\n#[doc(hidden)]\nmacro_rules! m { () => { 1 }; }\nfn main() { let _x = m!(); }\n";
        let out = expand(src).unwrap().unwrap();
        assert!(!out.contains("#["), "{out}");
        assert!(crate::parse::parse_file(&out).is_ok(), "{out}");
    }

    /// `$i:item` does not end at a brace inside generic arguments: `struct S<const N: usize = { 1 }>;`
    #[test]
    fn item_fragment_with_braces_in_generics() {
        let src = "macro_rules! keep { ($i:item) => { $i }; }\nkeep! { struct S<const N: usize = { 1 }>; }\nfn main() {}\n";
        let out = expand(src);
        assert!(out.is_ok(), "{out:?}");
        let flat: String = out.unwrap().unwrap().chars().filter(|c| !c.is_whitespace()).collect();
        assert!(flat.contains("structS<constN:usize={1}>;"), "{flat}");
    }

    #[test]
    fn type_and_path_fragment_syntax() {
        let expand = |edition, kind: &str, input: &str| {
            let cfg = crate::cfg::CfgSet { edition, ..Default::default() };
            let src = format!("macro_rules! pick {{ ($x:{kind}) => {{ selected }}; ($($t:tt)*) => {{ fallback }}; }} fn f() {{ pick!({input}); }}");
            super::expand_cfg(&src, Some(&cfg)).map(|s| s.unwrap().contains("selected"))
        };
        for input in ["Vec<,>", "Vec<u8,,>", "Vec<Vec<,>>", "Vec<u8 u16>", "[u8; +]", "[u8; 1 +]", "[u8; std::<u8>::foo()+]", "impl ?", "dyn Send + for"] {
            assert!(expand(2021, "ty", input).is_err(), "{input}");
        }
        for input in ["Vec<>", "Vec<u8,>", "Vec<Item: Copy + Send>", "Vec<fn(u8) -> u8>", "[u8; N + 1]", "[u8; std::<u8>::foo()]", "[u8; match v { (a, a) => 1 }]", "impl ?Sized", "impl Send +"] {
            assert_eq!(expand(2021, "ty", input), Ok(true), "{input}");
        }
        for name in ["async", "await", "dyn", "try"] {
            for kind in ["ty", "path"] {
                assert_eq!(expand(2015, kind, name), Ok(true), "{kind} {name}");
            }
            assert!(expand(2021, "path", name).is_err(), "{name}");
        }
        assert_eq!(expand(2015, "ty", "dyn + Send"), Ok(true));
        for input in ["impl dyn", "Send + dyn", "dyn Send + dyn"] {
            assert_eq!(expand(2021, "ty", input), Ok(false), "{input}");
            assert!(expand(2015, "ty", input).is_err(), "{input}");
        }
        for input in ["impl ?dyn", "impl ?dyn::Trait", "impl ?dyn<u8>", "Send + for<'a> dyn"] {
            assert_eq!(expand(2015, "ty", input), Ok(true), "{input}");
            assert!(expand(2021, "ty", input).is_err(), "{input}");
        }
        assert_eq!(expand(2015, "ty", "impl ?dyn Trait"), Ok(false));
        assert!(expand(2015, "ty", "impl ?for<'a> dyn").is_err());
        for input in ["A::*", "A::{B}", "Send + A::<B>::{}"] {
            assert_eq!(expand(2021, "ty", input), Ok(false), "{input}");
        }
        for input in ["foo::", "impl foo::", "impl async::", "Send + async::"] {
            assert!(expand(2015, "ty", input).is_err(), "{input}");
        }
        assert_eq!(expand(2021, "ty", "async"), Ok(false));
        let repeated = "macro_rules! m { ($($t:ty)*) => { 1 }; (u8 impl async) => { 2 }; } fn f() { m!(u8 impl async); }";
        assert!(super::expand(repeated).unwrap_err().contains("ty` fragment"));
    }

    /// `#![recursion_limit]` is read from the crate's attribute, not from a comment or a string
    #[test]
    fn recursion_limit_from_the_attribute_only() {
        assert_eq!(super::recursion_limit("// #![recursion_limit = \"0\"]\nfn main() {}"), 128);
        assert_eq!(super::recursion_limit("const S: &str = \"#![recursion_limit = \\\"3\\\"]\";"), 128);
        assert_eq!(super::recursion_limit("#![recursion_limit = \"300\"]\nfn main() {}"), 300);
        assert_eq!(super::recursion_limit("#![ recursion_limit = \"64\" ]"), 64);
    }

    #[test]
    fn recursion_error_uses_the_call_that_started_the_chain() {
        let prefix = "#![recursion_limit = \"3\"]\nmacro_rules! ok { () => { 123456789 } }\nmacro_rules! spin { () => { spin!() } }\nmacro_rules! outer { () => { spin!() } }\n";
        for (call, origin) in [("outer!()", "outer"), ("crate::outer ! ()", "outer"), ("spin!()", "spin")] {
            let before = "fn f() { let _ = \"λ\"; ok!(); let _ = ";
            let src = format!("{prefix}{before}{call}; }}");
            let col = before.chars().count() + 1;
            let mut expected = format!("5:{col}: recursion limit reached while expanding `spin!` (recursion limit 3)");
            if origin != "spin" {
                expected.push_str(", in the expansion of this call of `outer!`");
            }
            for result in [expand(&src), expand_reference(&src)] {
                assert_eq!(result.unwrap_err(), expected);
            }
        }
    }

    #[test]
    fn cfg_edits_after_splicing_keep_the_next_expansion_in_sync() {
        let mut src = "// padding for the shared token cache\n".repeat(300);
        src.push_str(r#"
macro_rules! item {
    ($name:ident) => {
        #[cfg(any())] fn discarded() { spin!() }
        #[cfg(all())] fn $name() -> u32 { value!(live_value) }
    };
}
macro_rules! spin { () => { spin!() }; }
macro_rules! value { ($n:ident) => { $n }; }
const live_value: u32 = 123;
item!(first);
item!(second);
"#);
        assert!(crate::lexer::tracks_tokens(src.len()));
        let expanded = expand_cfg(&src, Some(&crate::cfg::CfgSet::default())).unwrap().unwrap();
        let tokens = crate::lexer::tokenize_text(expanded.as_bytes());
        assert_eq!(*crate::lexer::tokenize_shared(expanded.as_bytes()), tokens);
        let words: Vec<_> = tokens.iter().map(|&(_, a, b)| &expanded[a..b]).collect();
        assert!(words.contains(&"first") && words.contains(&"second"));
        assert!(!words.contains(&"discarded"));
        assert!(!words.contains(&"value"));
        assert_eq!(words.iter().filter(|&&w| w == "live_value").count(), 3, "{expanded}");
    }

    #[test]
    fn recursion_error_after_a_cfg_or_env_replacement() {
        let cfg = crate::cfg::CfgSet { env: vec![("LONG".into(), "x".repeat(100))], ..Default::default() };
        for expansion in ["env!(\"LONG\")", "cfg_select! { any() => {} }"] {
            let prefix = format!("#![recursion_limit = \"2\"]\nmacro_rules! setup {{ () => {{ {expansion} }} }}\nmacro_rules! spin {{ () => {{ spin!() }} }}\n");
            let before = "fn f() { setup!(); ";
            let src = format!("{prefix}{before}spin!(); }}");
            let err = expand_cfg(&src, Some(&cfg)).unwrap_err();
            assert_eq!(err, format!("4:{}: recursion limit reached while expanding `spin!` (recursion limit 2)", before.len() + 1));
        }
    }

    /// A limit counts expansion depth: with `#![recursion_limit = "1"]` a call whose expansion needs no more
    /// expansion completes, even though the expansion's text names the macro (`"m"`)
    #[test]
    fn recursion_limit_one_completes() {
        let src = "#![recursion_limit = \"1\"]\nmacro_rules! m { () => { \"m\" }; }\nfn main() { let _ = m!(); }\n";
        assert!(expand(src).is_ok(), "{:?}", expand(src).err());
        assert!(expand_reference(src).is_ok());
    }

    /// A braced call in statement position whose expansion carries only `#[cfg(..)]` attributes (cfg-if's
    /// `cfg_if! { if #[cfg(..)] { let tokens = ..; } else { .. } }`, chacha20 0.10) puts its statements into the
    /// block, so a `let` it declares is seen by what follows (`Self { tokens }`)
    #[test]
    fn statement_cfg_if_declares_into_the_block() {
        let src = "macro_rules! pick { (if #[cfg($m:meta)] { $($a:tt)* } else { $($b:tt)* }) => { #[cfg($m)] pick! { @id $($a)* } #[cfg(not($m))] pick! { @id $($b)* } }; (@id $($t:tt)*) => { $($t)* }; }\nfn f() -> u8 {\n    pick! {\n        if #[cfg(unix)] { let tokens = 1; } else { let tokens = 2; }\n    }\n    tokens\n}\nfn main() {}\n";
        let c = crate::cfg::CfgSet { debug_assertions: true, ..Default::default() };
        let out = expand_cfg(src, Some(&c)).unwrap().unwrap();
        let norm = out.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(!norm.contains("({"), "{norm}");
        assert!(crate::parse::parse_file(&out).is_ok(), "{norm}");
    }

    /// A body's own `let core` is renamed for hygiene, but not a field or method of that name after `.`:
    /// `self.core.core` (chacha20 0.10's `impl_chacha_rng!`). A sibling function's parameter keeps its name
    #[test]
    fn hygiene_keeps_fields_of_a_let_name() {
        let src = "macro_rules! imp { () => { fn h(core: u8) -> u8 { core } fn f(r: &mut R) -> u8 { let core = 1; r.core.core = core; let x = core..core; r.core() } } }\nimp!();\nfn main() {}\n";
        let out = expand_cfg(src, Some(&crate::cfg::CfgSet::default())).unwrap().unwrap();
        let norm: String = out.split_whitespace().collect();
        assert!(norm.contains("r.core.core=core__mh"), "{norm}");
        assert!(norm.contains("core__mh..core__mh"), "{norm}");
        assert!(norm.contains("r.core()"), "{norm}");
        assert!(norm.contains("fnh(core:u8)->u8{core}"), "{norm}");
    }

    /// A format string in a body captures the body's own names as they are renamed (socket2's `n => return write!(f,
    /// "{n}")`): the argument's name and a width's, not `{{n}}`, a char's `\u{..}`, a position, the caller's string,
    /// what `concat!` joins or an assertion compares
    #[test]
    fn hygiene_renames_format_captures() {
        let src = "macro_rules! m { ($v:expr, $s:literal) => {{ let n = $v; let w = 3; let a = 1; println!(\"{n} {n:>w$} {{n}} {0} \\u{a} {n:?}\", n); assert_eq!(\"{n}\", $s, \"{n}\"); let _ = concat!(\"{n}\"); match n { 0 => String::new(), k => format!(\"{k:.w$}\") + &format!($s) } }} }\nfn main() { let n = 1; let _ = m!(2, \"{n}\"); }\n";
        let out = expand_cfg(src, Some(&crate::cfg::CfgSet::default())).unwrap().unwrap();
        let norm: String = out.split_whitespace().collect();
        assert!(norm.contains("println!(\"{n__mh}{n__mh:>w__mh$}{{n}}{0}\\u{a}{n__mh:?}\",n__mh)"), "{norm}");
        assert!(norm.contains("assert_eq!(\"{n}\",\"{n}\",\"{n__mh}\")"), "{norm}");
        assert!(norm.contains("concat!(\"{n}\")"), "{norm}");
        assert!(norm.contains("k__mh=>format!(\"{k__mh:.w__mh$}\")+&format!(\"{n}\")"), "{norm}");
        assert!(crate::parse::parse_file(&out).is_ok(), "{norm}");
    }

    #[test]
    fn legacy_expression_repetitions_preserve_array_lengths() {
        let src = r#"
            macro_rules! array { ($t:ty) => { size_of::<$t>() }; }
            macro_rules! sizes { ($($n:expr_2021)+) => { [$(array!([u8; $n])),+] }; }
            fn main() { let _ = sizes!(1 2 3); }
        "#;
        for result in [expand(src), expand_reference(src)] {
            let text = result.unwrap().unwrap();
            assert_eq!(text.matches("size_of").count(), 3, "{text}");
        }
    }

    #[test]
    fn forwarded_expression_preserves_a_nested_call_before_lt() {
        let src = r#"
            macro_rules! lt { (($x:ty) < end) => { 3 }; ($x:tt < end) => { 4 }; }
            macro_rules! eval { ($e:expr) => { $e }; }
            macro_rules! outer { ($t:ty, $op:tt) => { eval!(lt!($t $op end)) }; }
            fn main() { let _ = outer!(u8, <); }
        "#;
        for result in [expand(src), expand_reference(src)] {
            let text = result.unwrap().unwrap();
            assert!(text.contains('4') && !text.contains(OPAQUE_FRAGMENT), "{text}");
        }
    }

    /// A `ty` or `path` fragment passed on to another `macro_rules!` call is one token tree there (konst's
    /// `__choose!(false $Rev $Self)`); its marker is left in no expansion: passed on through a `tt`, to a builtin
    /// (`stringify!`), through `core::`, inside `stringify!`'s arguments, or to a macro no rule of which matches it so.
    /// A type passed on after `impl` begins no bound (tests/ui parser/bad-recover-ty-after-impl.rs)
    #[test]
    fn opaque_fragments_are_one_token_tree() {
        let src = "macro_rules! choose { (true $a:tt $($b:tt)*) => { $a }; (false $a:tt $b:tt) => { $b }; }\n\
            macro_rules! pick { ($f:ident, $A:ty, $B:path) => { fn $f() -> choose!(false $A $B) { 7 } }; }\n\
            pick!(g, Option<&'static u8>, core::primitive::u32);\n\
            macro_rules! kind { (@ $i:ident) => { 1 }; (@ $t:tt) => { 2 }; }\n\
            macro_rules! again { ($t:tt) => { kind!(@ $t) }; }\n\
            macro_rules! name { ($($t:tt)*) => { stringify!($($t)*) }; }\n\
            macro_rules! uses { ($t:ty) => { (again!($t), name!($t), stringify!($t), core::stringify!($t), stringify!(name!($t)), ::core::matches!(1, 1)) }; }\n\
            macro_rules! eat { ($e:expr) => { $e }; }\n\
            macro_rules! path_call { ($p:path) => { eat!($p(1)) }; }\n\
            macro_rules! prim { ($t:ty) => { prim!(impl $t); }; (impl $t:ty) => { fn h(_: $t) {} }; }\n\
            prim! { Vec<u8> }\n\
            fn main() { let _ = uses!(Vec<u8>); let _ = path_call!(self::f); }\n";
        for out in [expand_cfg(src, Some(&crate::cfg::CfgSet::default())).unwrap().unwrap(), expand_reference(src).unwrap().unwrap()] {
            let norm: String = out.split_whitespace().collect();
            assert!(norm.contains("fng()->core::primitive::u32{7}"), "{norm}");
            assert!(norm.contains("({2})") && !norm.contains("{1}),"), "{norm}");
            assert!(norm.contains("self::f(1)"), "{norm}");
            // (a type passed on begins no bound: `impl $t` is no type, the second rule takes it)
            assert!(norm.contains("fnh(_:Vec<u8>){}"), "{norm}");
            assert!(!out.contains(OPAQUE_FRAGMENT), "{out}");
            assert!(crate::parse::parse_file(&out).is_ok(), "{norm}");
        }
    }

    /// Fragments passed on as rustc reads them (opaque_fragments_are_one_token_tree): a type of one token is no
    /// `$i:ident` there (`u8`), and a type before `<` keeps its parentheses through an expression that takes it
    /// (`1 as $t << 1`, also in a group of the expression), not where the call's rules read it (`(($x:ty) < end)` does not take it, `($x:tt < end)` does).
    /// A type's parse error in the first rule that takes it is the call's: no later rule takes the call's tokens. A
    /// source that writes the marker's name itself keeps its groups, and nothing in it is marked; a comment or a string
    /// of the name is not that
    #[test]
    fn opaque_fragments_as_rustc_reads_them() {
        let src = "macro_rules! inner { ($i:ident) => { 1 }; ($t:ty) => { 2 }; }\n\
            macro_rules! outer { ($t:ty) => { inner!($t) }; }\n\
            macro_rules! eval { ($e:expr) => { $e }; }\n\
            macro_rules! shift { ($t:ty) => { eval!(1 as $t << 1) }; }\n\
            macro_rules! nested { ($t:ty) => { eval!((1 as $t << 2)) }; }\n\
            macro_rules! lt { (($x:ty) < end) => { 3 }; ($x:tt < end) => { 4 }; }\n\
            macro_rules! louter { ($t:ty) => { lt!($t < end) }; }\n\
            fn main() { let _ = outer!(u8); let _ = shift!(core::primitive::u32); let _ = louter!(core::primitive::u8); let _ = nested!(core::primitive::u32); }\n";
        let named = format!("// {OPAQUE_FRAGMENT}\nconst S: &str = \"{OPAQUE_FRAGMENT}\";\n{src}");
        for (i, src) in [src, &named[..]].into_iter().enumerate() {
            for out in [expand_cfg(src, Some(&crate::cfg::CfgSet::default())).unwrap().unwrap(), expand_reference(src).unwrap().unwrap()] {
                let norm: String = out.split_whitespace().collect();
                assert!(norm.contains("({2})") && !norm.contains("({1})"), "{norm}");
                assert!(norm.contains("1as(core::primitive::u32)<<1"), "{norm}");
                // (in a group of the expression: written out where the group is)
                assert!(norm.contains("(1as(core::primitive::u32)<<2)"), "{norm}");
                assert!(norm.contains("({4})") && !norm.contains("({3})"), "{norm}");
                assert!(i == 1 || !out.contains(OPAQUE_FRAGMENT), "{out}");
                assert!(crate::parse::parse_file(&out).is_ok(), "{norm}");
            }
        }
        let fatal = "macro_rules! inner { ($x:ty) => { 1 }; ($($x:tt)*) => { 2 }; }\n\
            macro_rules! outer { ($t:ty) => { inner!(Vec<$t,,>) }; }\n\
            fn main() { let _ = outer!(&u8); }\n";
        let error = expand_cfg(fatal, Some(&crate::cfg::CfgSet::default())).unwrap_err();
        assert!(error.contains("do not parse as a type"), "{error}");
        let own = "macro_rules! id { ($x:tt) => { $x }; }\n\
            macro_rules! pass { ($t:ty) => { id!($t) }; }\n\
            fn main() { let __zust_fragment = 40; let _: pass!(u8) = id!((__zust_fragment + 2)); }\n";
        for out in [expand_cfg(own, Some(&crate::cfg::CfgSet::default())).unwrap().unwrap(), expand_reference(own).unwrap().unwrap()] {
            let norm: String = out.split_whitespace().collect();
            assert!(norm.contains("(__zust_fragment+2)") && norm.contains("u8"), "{norm}");
        }
    }

    #[test]
    fn callback_marker_as_a_user_identifier() {
        let src = "macro_rules! id { ($x:ident) => { $x }; } fn f() { let __zust_callback_crate = 42; id!(__zust_callback_crate) }";
        let out = expand_cfg(src, Some(&crate::cfg::CfgSet::default())).unwrap().unwrap();
        assert_eq!(out.matches("__zust_callback_crate").count(), 2, "{out}");
    }

    /// A body's own `let ptr` is renamed for hygiene, but not the path `ptr::read` (yoke's `unsafe_complex_yoke_impl!`);
    /// a `ty` fragment before `<` goes in parentheses (rand's `1 as $u_scalar << precision`), elsewhere it does not
    #[test]
    fn hygiene_keeps_paths_and_ty_fragments_end() {
        let src = "macro_rules! imp { ($u:ty) => { fn f(p: u32) -> $u { let ptr = &p as *const u32; let _: Vec<$u> = Vec::new(); unsafe { ptr::read(ptr) as $u << 1 } } } }\nimp!(u32);\nfn main() {}\n";
        let out = expand_cfg(src, Some(&crate::cfg::CfgSet::default())).unwrap().unwrap();
        let norm: String = out.split_whitespace().collect();
        assert!(norm.contains("ptr::read(ptr__mh)"), "{norm}");
        assert!(norm.contains("as(u32)<<1") && norm.contains("Vec<u32>") && norm.contains("->u32{"), "{norm}");
        assert!(crate::parse::parse_file(&out).is_ok(), "{norm}");
    }

    /// A let whose initializer calls its own name, `let sign = sign(1);`, stays hygienic: the binding and its uses are
    /// renamed, the call (an outer item's, the binding not being in scope there) keeps its name. Not a field's
    /// `f: value(1)` (no path's `::`), nor where the body has its own `fn sign`: that is renamed with the call
    #[test]
    fn hygiene_keeps_an_initializers_call_of_its_lets_name() {
        let src = "macro_rules! m { ($e:expr) => {{ let sign = sign(1).0; let (value,) = (S { f: value(2) }.f,); $e + sign + value }}; } macro_rules! n { () => {{ fn sign(x: i32) -> i32 { x } let sign = sign(3); sign }}; } fn main() { let _ = m!(1); let _ = n!(); }";
        let out = expand_cfg(src, Some(&crate::cfg::CfgSet::default())).unwrap().unwrap();
        let norm: String = out.split_whitespace().collect();
        assert!(norm.contains("letsign__mh=sign(1).0;"), "{norm}");
        assert!(norm.contains("let(value__mh,)=(S{f:value(2)}.f,);"), "{norm}");
        assert!(norm.contains("+sign__mh+value__mh"), "{norm}");
        assert!(norm.contains("fnsign__mh(x:i32)->i32{x}letsign__mh=sign__mh(3);sign__mh"), "{norm}");
        // (a fn of the name in an inner block is not in the let's scope: the call is the outer fn's)
        let src = "macro_rules! m { () => {{ { fn sign(x: i32) -> i32 { x } } let sign = sign(1); sign }}; } fn main() { let _ = m!(); }";
        let out = expand_cfg(src, Some(&crate::cfg::CfgSet::default())).unwrap().unwrap();
        let norm: String = out.split_whitespace().collect();
        assert!(norm.contains("letsign__mh=sign(1);sign__mh"), "{norm}");
    }

    #[test]
    fn hygiene_preserves_qualified_values_named_like_bindings() {
        let src = "macro_rules! local { () => {{ let current = module::current(); current }}; } fn main() { let _ = local!(); }";
        let out = expand_cfg(src, Some(&crate::cfg::CfgSet::default())).unwrap().unwrap();
        let norm: String = out.split_whitespace().collect();
        assert!(norm.contains("letcurrent__mh=module::current();current__mh"), "{norm}");
    }

    #[test]
    fn hygiene_keeps_a_macro_argument_outside_a_guarded_arm_binding() {
        let src = r#"
macro_rules! combine {
    ($previous:expr, $next:expr) => {{
        match $next {
            Err(e) if !e.is_empty() => Err::<(), _>($previous + e.as_str()),
            res => res,
        }
    }};
}
fn main() {
    let e = String::from("a");
    let _ = combine!(e, Err(String::from("b")));
}
"#;
        let out = expand_cfg(src, Some(&crate::cfg::CfgSet::default())).unwrap().unwrap();
        let norm: String = out.split_whitespace().collect();
        assert!(norm.contains("Err(e__mh)if!e__mh.is_empty()=>Err::<(),_>(e+e__mh.as_str())"), "{norm}");
    }

    #[test]
    fn arrows_in_a_macro_calls_arguments_bind_no_names() {
        // (enumflags2's `for_each_uint!`, whose body calls `implement! { u8 => }`: no match arm there binds `u8`; and an
        // arm with a guard in a repetition, which binds the body's own `y`)
        let src = r#"
            macro_rules! for_each_uint {
                ( $d:tt $tyvar:ident => $($input:tt)* ) => {
                    macro_rules! implement { ( $d $tyvar:ty => ) => { $($input)* } }
                    implement! { u8 => }
                }
            }
            pub trait A { fn a(self) -> Self; }
            for_each_uint! { $ty => impl A for $ty { fn a(self) -> Self { self } } }
            macro_rules! r { ($($e:expr),*) => { match 3 { $( y if $e > 100 => y + $e, )* _ => 0 } } }
            fn f(y: i32) -> i32 { r!(y) }
        "#;
        let expanded = expand(src).unwrap().unwrap();
        let compact = expanded.split_whitespace().collect::<String>();
        assert!(compact.contains("implAforu8{"), "{expanded}");
        assert!(compact.contains("y__mhify>100=>y__mh+y,"), "{expanded}");
    }

    /// A call among the items of `impl .. for [T; N]` is an item there (the `;` in the head's brackets ends nothing):
    /// its `;` goes (yoke, defmt). A statement call's items and the braced calls after them stay statements, and one
    /// that gives nothing leaves nothing (bitflags): no `({ .. }) ({ })`
    #[test]
    fn calls_in_impl_heads_with_brackets_and_in_blocks() {
        let src = "macro_rules! m { () => { fn n(&self) -> usize { N } } }\ntrait T { fn n(&self) -> usize; }\nimpl<const N: usize> T for [u8; N] { m!(); }\nfn main() {}\n";
        let out = expand_cfg(src, Some(&crate::cfg::CfgSet::default())).unwrap().unwrap();
        assert!(crate::parse::parse_file(&out).is_ok(), "{out}");
        let src = "macro_rules! a { () => { impl S { #[inline] fn a() {} } } }\nmacro_rules! z { () => {} }\nmacro_rules! o { () => { impl S { #[inline] fn c() {} } a! {} impl S { #[inline] fn d() {} } } }\nstruct S;\nconst _: () = { o! {} z! {} impl S { #[inline] fn e() {} } };\nfn main() {}\n";
        let out = expand_cfg(src, Some(&crate::cfg::CfgSet::default())).unwrap().unwrap();
        let norm: String = out.split_whitespace().collect();
        assert!(!norm.contains("({"), "{norm}");
        assert!(crate::parse::parse_file(&out).is_ok(), "{norm}");
    }

    #[test]
    fn statement_expansion_keeps_const_arguments_in_impl_headers() {
        let source = r#"
trait Field<F, const VARIANT: u32, const INDEX: u32> { fn get() -> u32; }
const VARIANT: u32 = 0;
macro_rules! field_id { ($slot:literal) => { $slot }; }
macro_rules! tuple_impl {
    ($slot:literal) => {
        impl<T> Field<fn() -> u32, { crate::VARIANT }, { field_id!($slot) }> for (T,) {
            #[inline]
            fn get() -> u32 { $slot }
        }
    }
}
const _: () = { tuple_impl!(3); };
fn main() { println!("{}", <(u8,) as Field<fn() -> u32, 0, 3>>::get()); }
"#;
        let expanded = expand_cfg(source, Some(&crate::cfg::CfgSet::default())).unwrap().unwrap();
        assert!(crate::parse::parse_file(&expanded).is_ok(), "{expanded}");
    }

    /// A body's `let x: ::std::primitive::u8` binds x (the annotation's `:` stands alone before the type's `::`), so
    /// x is renamed apart from the caller's `x`; in `if let E::V = ..` / `let E::W(y) = ..`, `E` is a path's segment
    /// (joint `::`), no binding, and keeps its name
    #[test]
    fn hygiene_let_with_an_absolute_type_and_a_pattern_path() {
        let src = "enum E { V, W(u8) }\nmacro_rules! m { ($e:expr) => {{ let x: ::std::primitive::u8 = 1; let mut z: ::core::primitive::u8 = 2; if let E::V = E::V { z += 1; } let E::W(y) = E::W(3); $e + x + y + z }} }\nfn main() { let x = 10u8; let _ = m!(x); }\n";
        let out = expand_cfg(src, Some(&crate::cfg::CfgSet::default())).unwrap().unwrap();
        let norm: String = out.split_whitespace().collect();
        assert!(norm.contains("letx__mh:::std::primitive::u8=1"), "{norm}");
        assert!(norm.contains("letmutz__mh:::core::primitive::u8=2"), "{norm}");
        assert!(norm.contains("ifletE::V=E::V") && norm.contains("letE::W(y)=E::W(3)") && !norm.contains("E__mh"), "{norm}");
        assert!(norm.contains("x+x__mh+y+z__mh"), "{norm}");
    }

    /// `stringify!(m!())` is the call's text in both expanders (#199), through the builtin's paths; a library's
    /// `re::stringify!` / `re::std::stringify!` can be another macro re-exported under that name, so the calls in its
    /// arguments expand, as before
    #[test]
    fn stringify_keeps_calls_as_text() {
        let both = |call: &str| {
            let src = format!("macro_rules! m {{ () => {{ 7 }}; }}\nfn main() {{ let _ = {call}; }}\n");
            let (a, b) = (expand(&src).unwrap().unwrap(), expand_reference(&src).unwrap().unwrap());
            assert_eq!(a, b, "{call}: the two expanders");
            a
        };
        for call in ["stringify!(m!())", "std::stringify!(m!())", "core::stringify!(m![])", "::std::stringify! { m!() }"] {
            assert!(both(call).contains(call), "{call}");
        }
        // (a label before the absolute path is no path segment: `break 'done ::std::stringify!(..)`)
        let call = "'done: loop { break 'done ::std::stringify!(m!()) }";
        assert!(both(call).contains("::std::stringify!(m!())"), "{call}");
        for call in ["re::stringify!(m!())", "re::std::stringify!(m!())", "::re::core::stringify!(m!())"] {
            assert!(!both(call).contains("m!()"), "{call}");
        }
    }

    #[test]
    fn forwarded_macros_resolve_in_sibling_modules() {
        let source = r#"
macro_rules! invoke { ($macro:ident) => { $macro!(); }; }
mod first {
    macro_rules! callback { () => { const VALUE: u8 = 31; }; }
    invoke!(callback);
}
mod second {
    macro_rules! callback { () => { const VALUE: u8 = 41; }; }
    invoke!(callback);
}
"#;
        let expanded = expand_cfg(source, None).unwrap().unwrap();
        let compact: String = expanded.chars().filter(|c| !c.is_whitespace()).collect();
        assert!(compact.contains("modfirst{constVALUE:u8=31;}"), "{expanded}");
        assert!(compact.contains("modsecond{constVALUE:u8=41;}"), "{expanded}");
    }

    #[test]
    fn stringify_resolves_at_the_textual_call_site() {
        let src = r#"
macro_rules! pass { ($b:block) => { $b }; }
macro_rules! forward { ($b:block) => { pass!($b) }; }

macro_rules! wrap { () => { stringify!(ident) }; }
fn f() {
    let before = wrap!();
    forward!({
        macro_rules! stringify { ($($t:tt)*) => { 37 }; }
        let forwarded = stringify!(token);
        let emitted = wrap!();
    });
    {
        macro_rules /* gap */ ! /* name */ stringify { ($($x:tt)*) => { 41 }; }
        let local = wrap!();
        macro_rules! stringify { ($($x:tt)*) => { 42 }; }
        let shadow = stringify!(missing!());
        let qualified = ::core::stringify!(missing!());
    }
    let sibling = stringify!(missing!());
}
macro_rules! define { ($name:ident, $result:ident) => {
    macro_rules! $name { () => { 48 }; }
    let $result = $name!();
}; }
fn generated_name() {
    macro_rules! stringify { () => { 47 }; }
    let written = stringify!();
    define!(stringify, named);
}
macro_rules! tokens { ($($t:tt)*) => { $($t)* }; }
fn nested() {
    tokens!(macro_rules! stringify { () => { 45 }; });
    {
        macro_rules! stringify { () => { 46 }; }
        let narrow = tokens!(stringify!());
    }
}"#;
        for expand in [expand, expand_reference] {
            let flat: String = expand(src).unwrap().unwrap().chars().filter(|c| !c.is_whitespace()).collect();
            let flat = flat.replace("({", "").replace("})", "");
            for expected in ["forwarded=37", "emitted=37", "before=stringify!(ident)", "local=41", "shadow=42",
                "qualified=::core::stringify!(missing!())", "sibling=stringify!(missing!())", "narrow=46", "written=47", "named=48"] {
                let (binding, value) = expected.split_once('=').unwrap();
                assert!(flat.contains(expected) || flat.contains(&format!("{binding}=({value})")), "{expected}: {flat}");
            }
        }
    }

    #[test]
    fn builtin_reexports_handle_absolute_paths_groups_and_trivia() {
        use ReexportedBuiltinMacro::*;
        for (import, name, which) in [
            ("pub use core::file;", "file", File),
            ("pub use ::std::line as here;", "here", Line),
            ("pub use :: core :: {module_path as path, fmt};", "path", ModulePath),
            ("pub /* nested /* comment */ */ use std::concat;", "concat", Concat),
            ("pub use // crate\n core::stringify as show;", "show", Stringify),
            ("pub use std /* trivia */ :: file as src;", "src", File),
            ("pub use std:: /* trivia */ line;", "line", Line),
        ] {
            let src = format!("pub mod api {{ {import} }}");
            assert_eq!(exported_builtin_macros(&src, "lib"), vec![(vec!["lib".to_string(), "api".into(), name.into()], which)], "{src}");
        }
        assert!(!may_export_builtin(b"use std::file; pub use other::line; pub use core::fmt;"));
    }

    #[test]
    fn generated_exported_builtin_has_both_scopes() {
        let source = include_str!("../../../tests/probe/stringify_generated_export.rs");
        for expand in [expand, expand_reference] {
            let output = expand(source).unwrap().unwrap();
            assert_eq!(output.matches("\"exported\"").count(), 2, "{output}");
            assert_eq!(output.matches("\"written\"").count(), 1, "{output}");
            assert!(output.contains("unexpanded!()"), "{output}");
        }
    }

    #[test]
    fn macro_arguments_preserve_raw_doc_literals() {
        let src = r####"
macro_rules! show { ((#[$outer:meta]), #![$inner:meta], #[$explicit:meta]) => {
    (stringify!($outer), stringify!($inner), stringify!($explicit))
} }
fn main() {
    let _ = show!((/// plain #
    ), /*! quote "## */, #[doc = "explicit"]);
}
"####;
        let expanded = expand(src).unwrap().unwrap();
        assert_eq!(expanded, expand_reference(src).unwrap().unwrap());
        for spelling in [r#"r" plain #""#, r####"r###" quote "## "###"####, r#""explicit""#] {
            assert!(expanded.contains(spelling), "{expanded}");
        }
    }

    #[test]
    fn stringify_keeps_commas_before_substitutions() {
        let src = "macro_rules! show { ($($x:ident),*) => { stringify!(a $(,$x)*) } }\nfn main() { let _ = show!(b, c); }";
        let expanded = expand(src).unwrap().unwrap();
        assert_eq!(expanded, expand_reference(src).unwrap().unwrap());
        assert!(expanded.split_whitespace().collect::<Vec<_>>().windows(5).any(|tokens| tokens == ["(a", ",", "b", ",", "c"]), "{expanded}");
    }

    #[test]
    fn stringify_expansion_handles_a_multibyte_identifier_before_a_comma() {
        let name = format!("é{}", "a".repeat(36));
        let src = format!("macro_rules! show {{ ($x:expr) => {{ stringify!({name},$x) }} }}\nfn main() {{ let _ = show!(1 + 2); }}");
        let expanded = expand(&src).unwrap().unwrap();
        assert_eq!(expanded, expand_reference(&src).unwrap().unwrap());
        assert!(expanded.contains(&name), "{expanded}");
    }

    /// The depth of recursive expansion is limited as in rustc: 128 by default, or the crate's
    /// `#![recursion_limit = "N"]` (libc 0.2's `cfg_if!` chains and `s!` items go deeper than 64)
    #[test]
    fn recursion_limit() {
        let src = |n: usize, attr: &str| {
            format!(
                "{attr}macro_rules! deep {{ () => {{ 0 }}; ($x:tt $($rest:tt)*) => {{ 1 + deep!($($rest)*) }}; }}\nfn main() {{ let _n = deep!({}); }}\n",
                "a ".repeat(n)
            )
        };
        for (n, attr, ok) in [(100, "", true), (150, "", false), (200, "#![recursion_limit = \"300\"]\n", true)] {
            let s = src(n, attr);
            assert_eq!(expand(&s).is_ok(), ok, "fast, depth {n} {attr:?}: {:?}", expand(&s).err());
            assert_eq!(expand_reference(&s).is_ok(), ok, "reference, depth {n} {attr:?}");
        }
    }
}

#[path = "macros_penc.rs"]
mod penc_impl;
