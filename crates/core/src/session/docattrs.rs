use std::cell::OnceCell;

use super::{attribute_open, attr_close, lint_attr_in_group, parens};
use crate::cfg::{attr_entries, blank_comments, str_lit, str_value, trim_trivia};

const INVALID: &str = "invalid_doc_attributes";
const UNUSED: &str = "unused_attributes";

#[derive(Clone, Copy)]
pub(super) struct Levels {
    invalid: parens::Levels,
    unused: parens::Levels,
}

impl Default for Levels {
    fn default() -> Self {
        Self { invalid: (1, false), unused: (1, false) }
    }
}

impl Levels {
    pub(super) fn with_attrs(mut self, text: &str, attrs: &[(usize, &str, &str)]) -> Self {
        for meta in metadata(text, attrs) {
            if !meta.contains(INVALID) && !meta.contains("unused") && !meta.contains("warnings") {
                continue;
            }
            let cleaned = blank_comments(meta);
            let compact: String = cleaned.chars().filter(|c| !c.is_whitespace()).collect();
            if let Some((level, names)) = lint_attr_in_group(&compact, INVALID, INVALID) {
                parens::apply(&mut self.invalid, level, names);
            }
            if let Some((level, names)) = lint_attr_in_group(&compact, UNUSED, "unused") {
                parens::apply(&mut self.unused, level, names);
            }
        }
        self
    }
}

/// Module and block lint scopes, kept in the written source when items are flattened.
pub(super) struct Scopes<'a> {
    source: &'a str,
    lines: OnceCell<Vec<usize>>,
    invalid: OnceCell<Vec<parens::ScopedLevel>>,
    unused: OnceCell<Vec<parens::ScopedLevel>>,
}

impl<'a> Scopes<'a> {
    pub(super) fn new(source: &'a str) -> Self {
        Self { source, lines: OnceCell::new(), invalid: OnceCell::new(), unused: OnceCell::new() }
    }

    pub(super) fn apply(&self, mut levels: Levels, line: usize, column: usize) -> Levels {
        let starts = self.lines.get_or_init(|| {
            std::iter::once(0).chain(self.source.match_indices('\n').map(|(at, _)| at + 1)).collect()
        });
        let Some(&start) = line.checked_sub(1).and_then(|line| starts.get(line)) else { return levels };
        let row = self.source[start..].split('\n').next().unwrap_or_default();
        let pos = start + row.char_indices().nth(column).map_or(row.len(), |(offset, _)| offset);
        for (level, scopes, lint, group) in [
            (&mut levels.invalid, &self.invalid, INVALID, INVALID),
            (&mut levels.unused, &self.unused, UNUSED, "unused"),
        ] {
            let scopes = scopes.get_or_init(|| {
                if self.source.contains(group) || self.source.contains("warnings") {
                    parens::levels_around_in_group(self.source, 0, lint, group, false).unwrap_or_default()
                } else {
                    Vec::new()
                }
            });
            parens::apply_surrounding(level, scopes, pos);
        }
        levels
    }
}

/// A configured attribute can hold more than one meta item in its brackets.
pub(super) fn metadata<'a>(text: &'a str, attrs: &[(usize, &str, &str)]) -> impl Iterator<Item = &'a str> {
    attrs.iter().flat_map(move |&(at, _, _)| {
        let Some((open, _)) = attribute_open(text.as_bytes(), at) else { return vec![] };
        let Some(end) = attr_close(text.as_bytes(), open) else { return vec![] };
        attr_entries(&text[open + 1..end])
    })
}

pub(super) enum Target<'a> {
    Crate,
    Item(Option<&'a str>),
    NoAlias(&'a str),
}

pub(super) fn first_doc<'a>(text: &'a str, attrs: &[(usize, &str, &str)]) -> Option<&'a str> {
    metadata(text, attrs).find(|meta| name_and_input(meta).0 == "doc")
}

pub(super) fn offset(text: &str, slice: &str) -> usize {
    slice.as_ptr().addr() - text.as_ptr().addr()
}

pub(super) fn check(
    text: &str, line: usize, attrs: &[(usize, &str, &str)], target: Target<'_>,
    levels: Levels, builtin_compile_error: &impl Fn() -> bool,
) -> Option<String> {
    let mut checker = Checker { target, levels, aliases: Vec::new(), crate_inject_seen: false };
    for meta in metadata(text, attrs) {
        let (name, input) = name_and_input(meta);
        if name != "doc" {
            continue;
        }
        if let Some((at, message)) = checker.attribute(meta, input, builtin_compile_error) {
            let pos = crate::parse::pos_at(text, offset(text, at), crate::parse::Pos { line: line as u32, col: 0 });
            return Some(format!("{}:{}: {message}", pos.line, pos.col + 1));
        }
    }
    None
}

struct Checker<'a> {
    target: Target<'a>,
    levels: Levels,
    aliases: Vec<String>,
    crate_inject_seen: bool,
}

type Error<'a> = Option<(&'a str, String)>;

impl Checker<'_> {
    fn attribute<'a>(&mut self, meta: &'a str, input: &'a str, builtin_compile_error: &impl Fn() -> bool) -> Error<'a> {
        if let Some(value) = input.strip_prefix('=').map(trim_trivia) {
            if str_lit(value) {
                return None;
            }
            if value.contains("compile_error") && let Some(message) = compile_error_message(value)
                && builtin_compile_error()
            {
                return Some((value, message));
            }
            if crate::cfg::attr_value(value) == Ok(false) {
                return self.invalid(value, "malformed `doc` attribute input");
            }
            return None;
        }
        let Some(options) = list(input).filter(|list| !list.is_empty()) else {
            return self.invalid(meta, "malformed `doc` attribute input");
        };
        for option in options {
            let option = trim_trivia(option);
            let (name, input) = name_and_input(option);
            let result = match name {
                "alias" => self.aliases(option, input),
                "test" => self.test(option, input),
                "hidden" | "inline" | "no_inline" | "masked" | "notable_trait" | "fake_variadic" | "search_unbox" => match input {
                    "" => None,
                    _ => self.invalid(option, "this `doc` option takes no arguments"),
                },
                "html_favicon_url" | "html_logo_url" | "html_playground_url" | "html_root_url" | "issue_tracker_base_url" => {
                    if !input.strip_prefix('=').map(trim_trivia).is_some_and(str_lit) {
                        self.invalid(option, "expected this to be of the form `... = \"...\"`")
                    } else if !matches!(self.target, Target::Crate) {
                        self.invalid(option, "this `doc` option can only be used at the crate level")
                    } else {
                        None
                    }
                }
                "html_no_source" | "rust_logo" => {
                    if !input.is_empty() {
                        self.invalid(option, "this `doc` option takes no arguments")
                    } else if !matches!(self.target, Target::Crate) {
                        self.invalid(option, "this `doc` option can only be used at the crate level")
                    } else {
                        None
                    }
                }
                "auto_cfg" | "cfg" | "keyword" | "attribute" => None,
                "" | "true" | "false" => self.invalid(option, "expected this to be of the form `... = \"...\"`"),
                _ => self.invalid(option, format!("unknown `doc` attribute `{name}`")),
            };
            if result.is_some() {
                return result;
            }
        }
        None
    }

    fn invalid<'a>(&self, at: &'a str, message: impl Into<String>) -> Error<'a> {
        parens::denied(self.levels.invalid).then(|| (at, message.into()))
    }

    fn aliases<'a>(&mut self, option: &'a str, input: &'a str) -> Error<'a> {
        let aliases = if let Some(value) = input.strip_prefix('=') {
            vec![value]
        } else if let Some(list) = list(input) {
            list
        } else {
            return Some((option, "doc alias expects a string or a list of strings".into()));
        };
        for alias in aliases.into_iter().map(trim_trivia) {
            if !str_lit(alias) {
                return Some((alias, "malformed `doc` attribute input: expected a string literal (E0539)".into()));
            }
            let Some(value) = str_value(alias) else { continue };
            let shown = "`#[doc(alias = \"...\")]`";
            let error = if value.is_empty() {
                Some(format!("{shown} attribute cannot have empty value"))
            } else if let Some(c) = value.chars().find(|&c| matches!(c, '\'' | '"') || c.is_whitespace() && c != ' ') {
                Some(format!("{c:?} character isn't allowed in {shown}"))
            } else if value.starts_with(' ') || value.ends_with(' ') {
                Some(format!("{shown} cannot start or end with ' '"))
            } else {
                match self.target {
                    Target::Crate => Some("`#![doc(alias = \"...\")]` isn't allowed as a crate-level attribute".into()),
                    Target::NoAlias(kind) => Some(format!("{shown} isn't allowed on {kind}")),
                    Target::Item(Some(name)) if name.trim_start_matches("r#") == value => {
                        Some(format!("{shown} is the same as the item's name"))
                    }
                    Target::Item(_) if parens::denied(self.levels.unused) && self.aliases.contains(&value) => {
                        Some("doc alias is duplicated".into())
                    }
                    _ => None,
                }
            };
            if let Some(error) = error {
                return Some((alias, error));
            }
            self.aliases.push(value);
        }
        None
    }

    fn test<'a>(&mut self, option: &'a str, input: &'a str) -> Error<'a> {
        let Some(options) = list(input) else {
            return self.invalid(option, "`#[doc(test(...))]` takes a list of attributes");
        };
        for entry in options {
            let entry = trim_trivia(entry);
            let (name, input) = name_and_input(entry);
            let result = match name {
                "attr" if list(input).is_some() => None,
                "no_crate_inject" if input.is_empty() => {
                    if !matches!(self.target, Target::Crate) {
                        self.invalid(entry, "`doc(test(no_crate_inject))` can only be used at the crate level")
                    } else if std::mem::replace(&mut self.crate_inject_seen, true) {
                        self.invalid(entry, "duplicate `doc(test(no_crate_inject))`")
                    } else {
                        None
                    }
                }
                "" | "attr" | "no_crate_inject" => self.invalid(entry, "malformed `doc` attribute input"),
                _ => self.invalid(entry, format!("unknown `doc(test)` attribute `{name}`")),
            };
            if result.is_some() {
                return result;
            }
        }
        None
    }
}

pub(super) fn name_and_input(text: &str) -> (&str, &str) {
    let text = trim_trivia(text);
    let Some(first) = text.chars().next().filter(|&c| c.is_alphabetic() || matches!(c, '_' | ':')) else {
        return ("", text);
    };
    let end = text[first.len_utf8()..]
        .find(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | ':' | '#')))
        .map_or(text.len(), |end| end + first.len_utf8());
    (text[..end].strip_prefix("r#").unwrap_or(&text[..end]), trim_trivia(&text[end..]))
}

fn list(input: &str) -> Option<Vec<&str>> {
    Some(attr_entries(input.strip_prefix('(')?.strip_suffix(')')?))
}

fn compile_error_message(value: &str) -> Option<String> {
    let mut expr = crate::parse::parse_expr(value).ok()?;
    while let crate::parse::Expr::Paren(inner) = expr {
        expr = *inner;
    }
    let crate::parse::Expr::Macro(path, arguments, _) = expr else { return None };
    let [name] = path.segs.as_slice() else { return None };
    if path.global || name.name != "compile_error" {
        return None;
    }
    let contents = arguments.get(1..arguments.len().checked_sub(1)?)?;
    let entries = attr_entries(contents);
    let [message] = entries.as_slice() else { return None };
    str_value(trim_trivia(message))
}
