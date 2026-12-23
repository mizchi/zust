use super::Rule;
use proc_macro2::{TokenStream, TokenTree};
use std::{collections::HashMap, rc::Rc};

const MACROS: u8 = 1;
const RULES: u8 = 2;
const WARNINGS: u8 = 4;
const INCOMPLETE_INCLUDE: u8 = 8;
const OR_PATTERNS: u8 = 16;
const FOREIGN_SEMICOLON: u8 = 32;
const REDUNDANT_SEMICOLONS: u8 = 64;

type Token = (u8, usize, usize);
type Position = (u32, u32);

pub(super) struct Scope {
    start: usize,
    end: usize,
    lints: u8,
    level: u8,
}

impl Scope {
    pub(super) fn all(bytes: &[u8], tokens: &[Token], close: &[usize]) -> Vec<Self> {
        let token = |i| tokens.get(i).map_or(&b""[..], |&(_, start, end): &Token| &bytes[start..end]);
        let mut scopes = Vec::new();
        let mut braces = Vec::new();
        for i in 0..tokens.len() {
            if braces.last() == Some(&i) {
                braces.pop();
            }
            if token(i) == b"{" && close[i] != usize::MAX {
                braces.push(close[i]);
            }
            if token(i) != b"#" {
                continue;
            }
            let inner = token(i + 1) == b"!";
            let attr = i + if inner { 2 } else { 1 };
            if token(attr) != b"[" || token(attr + 2) != b"(" || close[attr] == usize::MAX {
                continue;
            }
            let level = match token(attr + 1) {
                b"allow" | b"expect" => 0,
                b"warn" => 1,
                b"deny" => 2,
                b"forbid" => 3,
                _ => continue,
            };
            let end = close[attr + 2];
            if end.checked_add(1) != Some(close[attr]) {
                continue;
            }
            let mut lints = 0;
            for arg in (attr + 3..end).step_by(2) {
                if token(arg + 1) == b"=" {
                    break;
                }
                lints |= match token(arg) {
                    b"unused" => MACROS | RULES | REDUNDANT_SEMICOLONS,
                    b"redundant_semicolons" => REDUNDANT_SEMICOLONS,
                    b"unused_macros" => MACROS,
                    b"unused_macro_rules" => RULES,
                    b"warnings" => WARNINGS,
                    b"incomplete_include" => INCOMPLETE_INCLUDE,
                    b"semicolon_in_expressions_from_non_local_macros" => FOREIGN_SEMICOLON,
                    b"rust_2021_incompatible_or_patterns" | b"rust_2021_compatibility" => OR_PATTERNS,
                    _ => 0,
                };
            }
            if lints == 0 {
                continue;
            }
            let start = close[attr] + 1;
            let end = if inner {
                braces.last().copied().unwrap_or(tokens.len())
            } else {
                let head = crate::cfg::item_head(bytes, tokens, start);
                if head >= tokens.len() {
                    continue;
                }
                crate::cfg::thing_end(bytes, tokens, head, head)
            };
            scopes.push(Self { start, end, lints, level });
        }
        scopes
    }

    pub(super) fn incomplete_include_denied(scopes: &[Self], call: usize) -> bool {
        Self::lint_denied(scopes, call, INCOMPLETE_INCLUDE, 2)
    }

    pub(super) fn redundant_semicolons_denied(scopes: &[Self], call: usize) -> bool {
        Self::lint_denied(scopes, call, REDUNDANT_SEMICOLONS, 1)
    }

    pub(super) fn foreign_semicolon_denied(scopes: &[Self], call: usize) -> bool {
        Self::lint_denied(scopes, call, FOREIGN_SEMICOLON, 0)
    }

    pub(super) fn or_patterns_denied(scopes: &[Self], definition: usize) -> bool {
        Self::lint_denied(scopes, definition, OR_PATTERNS, 0)
    }

    fn lint_denied(scopes: &[Self], call: usize, lint: u8, mut level: u8) -> bool {
        let mut warnings = 1;
        for scope in scopes.iter().filter(|s| s.start <= call && call <= s.end) {
            if scope.lints & lint != 0 && level != 3 { level = scope.level; }
            if scope.lints & WARNINGS != 0 && warnings != 3 { warnings = scope.level; }
        }
        level >= 2 || level == 1 && warnings >= 2
    }

    pub(super) fn denied(scopes: &[Self], definition: usize) -> (bool, bool) {
        let [mut macros, mut rules, mut warnings] = [1, 0, 1];
        for scope in scopes.iter().filter(|scope| scope.start <= definition && definition <= scope.end) {
            for (mask, level) in [(MACROS, &mut macros), (RULES, &mut rules), (WARNINGS, &mut warnings)] {
                if scope.lints & mask != 0 && *level != 3 {
                    *level = scope.level;
                }
            }
        }
        let is_error = |level| level >= 2 || level == 1 && warnings >= 2;
        (is_error(macros), is_error(rules))
    }
}

struct Definition {
    // Retain the rules so their identity cannot be reused by a later expansion.
    _rules: Rc<[Rule]>,
    name: String,
    unused_macro: Option<Position>,
    unused_rules: Vec<Option<Position>>,
    used: bool,
}

#[derive(Default)]
pub(super) struct Usage {
    definitions: HashMap<*const Rule, Definition>,
}

impl Usage {
    pub(super) fn enabled(source: &str) -> bool {
        ["deny", "forbid"].iter().any(|keyword| source.match_indices(keyword).any(|(start, name)| {
            let args = crate::cfg::trim_trivia(&source[start + name.len()..]);
            let Some((names, _)) = args.strip_prefix('(').and_then(|args| args.split_once(')')) else { return false };
            names.split(|c: char| !c.is_alphanumeric() && c != '_').any(|name| {
                matches!(name, "unused" | "unused_macros" | "unused_macro_rules" | "warnings"
                    | "rust_2021_incompatible_or_patterns" | "rust_2021_compatibility")
            })
        }))
    }

    pub(super) fn add(&mut self, rules: &Rc<[Rule]>, name: &str, unused_macro: Option<Position>, unused_rules: Vec<Option<Position>>) {
        if !rules.is_empty() {
            self.definitions.insert(rules.as_ptr(), Definition {
                _rules: rules.clone(),
                name: name.to_owned(),
                unused_macro,
                unused_rules,
                used: false,
            });
        }
    }

    pub(super) fn mark(&mut self, rules: &[Rule], selected: usize) {
        if let Some(definition) = self.definitions.get_mut(&rules.as_ptr()) {
            definition.used = true;
            if let Some(rule) = definition.unused_rules.get_mut(selected) {
                *rule = None;
            }
        }
    }

    pub(super) fn check(&self) -> Result<(), String> {
        // The caller reports malformed definitions before checking usage.
        if super::BAD_DEF.with(std::cell::Cell::get) || super::BAD_FOLLOW.with(|error| error.borrow().is_some())
            || super::BAD_FRAGMENT.with(|error| error.borrow().is_some())
        {
            return Ok(());
        }
        let first = self.definitions.values().filter_map(|definition| {
            let name = super::display_macro_name(&definition.name);
            if !definition.used {
                return definition.unused_macro.map(|pos| (pos, format!("unused macro definition: `{name}`")));
            }
            definition.unused_rules.iter().enumerate().find_map(|(rule, pos)| {
                pos.map(|pos| (pos, format!("rule #{} of macro `{name}` is never used", rule + 1)))
            })
        }).min();
        match first {
            Some(((line, col), message)) => Err(format!("{line}:{}: {message}", col + 1)),
            None => Ok(()),
        }
    }
}

/// A `compile_error!` transcriber exists to handle an invalid invocation.
pub(super) fn has_compile_error(stream: TokenStream) -> bool {
    let tokens: Vec<_> = stream.into_iter().collect();
    tokens.windows(3).any(|window| matches!(window,
        [TokenTree::Ident(name), TokenTree::Punct(bang), TokenTree::Group(_)] if name == "compile_error" && bang.as_char() == '!'
    )) || tokens.into_iter().any(|token| matches!(token, TokenTree::Group(group) if has_compile_error(group.stream())))
}
