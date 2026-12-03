//! Edition provenance of tokens emitted by declarative macros.

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct Context {
    pub edition: u16,
    pub expansion: u32,
    pub external: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CallOrigin {
    pub edition: u16,
    pub external: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_keep_the_origins_of_retained_interface_tokens() {
        let src = "use std::println as print;\nfn discard() { 2; }\npub fn retain<T>() { print!(\"hi\"); env(); }\n";
        let mut spans = MacroSpans::new(2024);
        let template = spans.expansion(2021, true);
        let discarded = src.find('2').unwrap();
        spans.replace(discarded, 1, 1, [(0, template.into())]);
        let body = src.find("print!(").unwrap();
        let len = "print!(\"hi\"); env();".len();
        spans.replace(body, len, len, [(0, template.into())]);

        let lowered = crate::macros::lower_std_macro_aliases_with_spans(src, None, Some(&mut spans)).unwrap();
        assert_eq!(lowered, crate::macros::lower_std_macro_aliases(src, None).unwrap());
        let stub = crate::stub::interface_text_with_spans(&lowered, Some(&mut spans));
        assert_eq!(stub, crate::stub::interface_text(&lowered));
        let items = crate::stub::items(&stub);
        let keep: Vec<_> = items.iter().map(|item| !item.names.iter().any(|name| name == "discard")).collect();
        let pruned = crate::stub::prune_with_spans(&stub, &items, &keep, Some(&mut spans));
        assert_eq!(pruned, crate::stub::prune(&stub, &items, &keep));
        assert!(!pruned.contains("discard"));
        assert_eq!(spans.at(pruned.find("::std::println!").unwrap()).context, template);
        assert_eq!(spans.at(pruned.find("env()").unwrap()).context, template);
        assert_eq!(spans.at(pruned.find('}').unwrap()).context.edition, 2024);
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct TokenOrigin {
    pub context: Context,
    /// The template occurrence through which this token was substituted.
    pub metavariable: Option<Context>,
}

impl From<Context> for TokenOrigin {
    fn from(context: Context) -> Self {
        Self { context, metavariable: None }
    }
}

impl TokenOrigin {
    /// The origin of a span formed from two tokens. When the original contexts
    /// differ, the template occurrences can place both tokens in the same expansion.
    pub fn joined(self, end: Self) -> Context {
        let a = self.context;
        let b = end.context;
        if a == b {
            return b;
        }
        if end.metavariable == Some(a) {
            return a;
        }
        if self.metavariable == Some(b) {
            return b;
        }
        if let Some(template) = self.metavariable.filter(|&m| end.metavariable == Some(m)) {
            return template;
        }
        if a.expansion == 0 { b } else { a }
    }
}

/// A sidecar indexed by byte offsets in the expanded source. Offsets and
/// contexts are kept out of the source text passed to the lexer.
#[derive(Clone, Debug, Hash)]
pub struct MacroSpans {
    root: TokenOrigin,
    changes: Vec<(usize, TokenOrigin)>,
    next_expansion: u32,
}

impl MacroSpans {
    pub fn new(edition: u16) -> Self {
        Self {
            root: Context { edition, expansion: 0, external: false }.into(),
            changes: Vec::new(),
            next_expansion: 1,
        }
    }

    pub(crate) fn at(&self, offset: usize) -> TokenOrigin {
        let end = self.changes.partition_point(|&(at, _)| at <= offset);
        end.checked_sub(1).map_or(self.root, |i| self.changes[i].1)
    }

    pub fn truncate(&mut self, end: usize) {
        self.changes.truncate(self.changes.partition_point(|&(at, _)| at < end));
        if self.changes.last().is_some_and(|&(_, origin)| origin != self.root) {
            self.changes.push((end, self.root));
        }
    }

    pub fn has_macro_context(&self) -> bool {
        let changes_semantics = |context: Context| context.external || context.edition != self.root.context.edition;
        self.changes.iter().any(|&(_, origin)| {
            changes_semantics(origin.context) || origin.metavariable.is_some_and(changes_semantics)
        })
    }

    /// Append an interface and give its expansions IDs distinct from the ones already present.
    pub fn append(&mut self, start: usize, len: usize, edition: u16, source: Option<&Self>) {
        if len == 0 {
            return;
        }
        self.changes.truncate(self.changes.partition_point(|&(at, _)| at < start));
        let offset = self.next_expansion - 1;
        let remap = |mut context: Context| {
            if context.expansion != 0 {
                context.expansion += offset;
            }
            context
        };
        let remap_origin = |origin: TokenOrigin| TokenOrigin {
            context: remap(origin.context),
            metavariable: origin.metavariable.map(remap),
        };
        let root = Context { edition, expansion: 0, external: false }.into();
        self.changes.push((start, source.map_or(root, |source| remap_origin(source.at(0)))));
        if let Some(source) = source {
            self.changes.extend(source.changes.iter().filter(|&&(at, _)| 0 < at && at < len).map(|&(at, origin)| {
                (start + at, remap_origin(origin))
            }));
            self.next_expansion += source.next_expansion - 1;
        }
        self.changes.push((start + len, self.root));
    }

    /// Copy a relocated fragment of the same source, retaining its expansion IDs.
    pub(crate) fn copy_into_tail(&mut self, dest: usize, source: &Self, start: usize, len: usize) {
        if len == 0 {
            return;
        }
        self.changes.truncate(self.changes.partition_point(|&(at, _)| at < dest));
        self.changes.push((dest, source.at(start)));
        let from = source.changes.partition_point(|&(at, _)| at <= start);
        let end = source.changes.partition_point(|&(at, _)| at < start + len);
        self.changes.extend(source.changes[from..end].iter().map(|&(at, origin)| (dest + at - start, origin)));
        self.changes.push((dest + len, self.root));
    }

    pub(crate) fn reconstructed(&self, len: usize, tokens: Vec<(usize, TokenOrigin)>) -> Self {
        let mut result = Self { root: self.root, changes: Vec::new(), next_expansion: self.next_expansion };
        result.replace(0, 0, len, tokens);
        result
    }

    pub(crate) fn expansion(&mut self, edition: u16, external: bool) -> Context {
        let expansion = self.next_expansion;
        self.next_expansion += 1;
        Context { edition, expansion, external }
    }

    /// Remap a stream of non-overlapping replacements in the original text.
    /// A synthesized token inherits the context at the start of its input range.
    pub(crate) fn rewrite(&mut self, edits: impl IntoIterator<Item = (usize, usize, usize)>) {
        let mut changes = Vec::new();
        let mut index = 0;
        let mut old = 0;
        let mut new = 0;
        let mut previous = self.root;
        let mut push = |at, origin| {
            if previous != origin {
                changes.push((at, origin));
                previous = origin;
            }
        };
        for (start, end, len) in edits {
            debug_assert!(old <= start && start <= end);
            while let Some(&(at, origin)) = self.changes.get(index).filter(|&&(at, _)| at < start) {
                push(new + at - old, origin);
                index += 1;
            }
            new += start - old;
            if len > 0 {
                push(new, self.at(start));
                new += len;
            }
            index += self.changes[index..].partition_point(|&(at, _)| at <= end);
            push(new, self.at(end));
            old = end;
        }
        for &(at, origin) in &self.changes[index..] {
            push(new + at - old, origin);
        }
        self.changes = changes;
    }

    /// Carry provenance through a replacement, retaining the context of all
    /// following text. The replacement's offsets are relative to its first byte.
    pub(crate) fn replace(
        &mut self,
        start: usize,
        old_len: usize,
        new_len: usize,
        replacement: impl IntoIterator<Item = (usize, TokenOrigin)>,
    ) {
        let end = start + old_len;
        let restore = self.at(end);
        let mut previous = start.checked_sub(1).map(|at| self.at(at));
        let before = self.changes.partition_point(|&(at, _)| at < start);
        let after = self.changes.partition_point(|&(at, _)| at <= end);
        for (at, _) in &mut self.changes[after..] {
            *at = *at - old_len + new_len;
        }
        let inserted = replacement.into_iter().filter(|&(at, _)| at < new_len)
            .map(|(at, origin)| (start + at, origin));
        let restore = (start + new_len, restore);
        self.changes.splice(before..after, inserted.chain([restore]).filter(|&(_, origin)| {
            previous.replace(origin) != Some(origin)
        }));
    }
}
