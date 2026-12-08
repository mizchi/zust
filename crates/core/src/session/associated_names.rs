use std::cell::OnceCell;

use crate::fxhash::{FxMap, FxSet};
use crate::lexer::{ItemKind as SourceKind, SrcItem};
use crate::parse::{
    self, Block, Bound, Expr, Fields, GArg, GParam, Generics, ItemKind, Path, Pos, Seg, Stmt, Ty,
};
use crate::types::Summary;

#[derive(Default)]
struct TraitMembers {
    types: Vec<String>,
    constants: Vec<String>,
    supers: Vec<String>,
}

/// Associated types and supertraits of standard traits with complete declarations here.
const STANDARD: &[(&str, &[&str], &[&str])] = &[
    ("Deref", &["Target"], &[]),
    ("DerefMut", &[], &["std::Deref"]),
    ("Index", &["Output"], &[]),
    ("IndexMut", &[], &["std::Index"]),
    ("Iterator", &["Item"], &[]),
    ("DoubleEndedIterator", &[], &["std::Iterator"]),
    ("ExactSizeIterator", &[], &["std::Iterator"]),
    ("FusedIterator", &[], &["std::Iterator"]),
    ("IntoIterator", &["Item", "IntoIter"], &[]),
    ("Future", &["Output"], &[]),
];

fn standard_members(name: &str) -> Option<(&'static [&'static str], &'static [&'static str])> {
    STANDARD.iter().find(|item| item.0 == name).map(|&(_, types, supers)| (types, supers))
}

fn standard_path(segs: &[Seg]) -> bool {
    segs.len() > 1 && matches!(segs[0].name.as_str(), "std" | "core" | "alloc")
}

fn unqualified(path: &Path) -> bool {
    !path.global && path.segs.len() == 1
}

fn self_path(ty: &Ty) -> bool {
    matches!(ty, Ty::Path(None, path) if unqualified(path) && path.segs[0].name == "Self")
}

struct TraitDecl {
    header: usize,
    members_at: Vec<usize>,
    members: OnceCell<Option<TraitMembers>>,
}

struct Check<'s> {
    src: &'s str,
    items: &'s [SrcItem],
    sums: &'s [Summary],
    traits: FxMap<&'s str, Option<TraitDecl>>,
}

impl<'s> Check<'s> {
    fn from_items(src: &'s str, items: &'s [SrcItem], sums: &'s [Summary]) -> Self {
        let mut traits = FxMap::default();
        for (header, sm) in sums.iter().enumerate() {
            let Some(name) = sm.trait_decl.as_deref() else {
                continue;
            };
            traits.entry(name).and_modify(|decl| *decl = None).or_insert_with(|| {
                Some(TraitDecl { header, members_at: Vec::new(), members: OnceCell::new() })
            });
        }
        for (i, item) in items.iter().enumerate() {
            if let SourceKind::TraitMember(header) = item.kind
                && let Some(name) = sums[header as usize].trait_decl.as_deref()
                && let Some(Some(decl)) = traits.get_mut(name)
            {
                decl.members_at.push(i);
            }
        }
        Self { src, items, sums, traits }
    }

    fn read_trait(&self, decl: &TraitDecl) -> Option<TraitMembers> {
        let item = &self.items[decl.header];
        let text = &self.src[item.start..item.end];
        let mut members = TraitMembers::default();
        if !matches!(item.kind, SourceKind::TraitHeader) || super::after_attrs(text).0.contains(':')
        {
            let file = parse::parse_file(&format!("{text}}}")).ok()?;
            let ItemKind::Trait(_, generics, bounds, _) = &file.items.first()?.kind else {
                return None;
            };
            for bound in bounds.iter().chain(
                generics
                    .preds
                    .iter()
                    .filter(|(left, _)| self_path(left))
                    .flat_map(|(_, bounds)| bounds),
            ) {
                if let Bound::Trait(_, path) = bound {
                    // An unresolved supertrait cannot prove an item is absent.
                    let parent = match path.segs.last() {
                        Some(seg) if standard_path(&path.segs) => format!("std::{}", seg.name),
                        Some(seg) if unqualified(path) => seg.name.clone(),
                        _ => String::new(),
                    };
                    members.supers.push(parent);
                }
            }
        }
        for &i in &decl.members_at {
            let summary = &self.sums[i];
            if let Some((name, _)) = summary.assoc_const_decl.as_deref() {
                members.constants.push(name.clone());
                continue;
            }
            if !summary.assoc_bounds.is_empty() {
                members.types.extend(summary.assoc_bounds.iter().map(|(_, name, _)| name.clone()));
                continue;
            }
            // Associated types with defaults do not have an entry in the summary.
            let item = &self.items[i];
            let (text, _) = super::after_attrs(&self.src[item.start..item.end]);
            let first = text.split(|c: char| !(c.is_alphanumeric() || c == '_')).next();
            if !matches!(first, Some("type" | "const")) {
                continue;
            }
            let file = parse::parse_trait_member(text).ok()?;
            match file.items.into_iter().next()?.kind {
                ItemKind::Type(name, ..) => members.types.push(name),
                ItemKind::Const(name, ..) => members.constants.push(name),
                _ => {}
            }
        }
        Some(members)
    }

    fn has_member<'a>(
        &'a self,
        tr: &'a str,
        member: &str,
        types_only: bool,
        seen: &mut FxSet<&'a str>,
    ) -> Option<bool> {
        let member = member.trim_start_matches("r#");
        if let Some(decl) = self.traits.get(tr) {
            let decl = decl.as_ref()?;
            let entry = decl.members.get_or_init(|| self.read_trait(decl)).as_ref()?;
            let contains =
                |names: &[String]| names.iter().any(|name| name.trim_start_matches("r#") == member);
            if contains(&entry.types) || !types_only && contains(&entry.constants) {
                return Some(true);
            }
            if entry.supers.is_empty() || !seen.insert(tr) {
                return Some(false);
            }
            return self.has_super_member(
                entry.supers.iter().map(String::as_str),
                member,
                types_only,
                seen,
            );
        }
        let name = tr.strip_prefix("std::").unwrap_or(tr);
        let (types, supers) = standard_members(name)?;
        if types.contains(&member) {
            return Some(true);
        }
        if supers.is_empty() || !seen.insert(tr) {
            return Some(false);
        }
        self.has_super_member(supers.iter().copied(), member, types_only, seen)
    }

    fn known(&self, tr: &str, member: &str, types_only: bool) -> bool {
        !member.is_empty()
            && self.has_member(tr, member, types_only, &mut FxSet::default()) == Some(true)
    }

    fn has_super_member<'a>(
        &'a self,
        parents: impl Iterator<Item = &'a str>,
        member: &str,
        types_only: bool,
        seen: &mut FxSet<&'a str>,
    ) -> Option<bool> {
        let mut complete = true;
        for parent in parents {
            match self.has_member(parent, member, types_only, seen) {
                Some(true) => return Some(true),
                Some(false) => {}
                None => complete = false,
            }
        }
        complete.then_some(false)
    }

    fn missing(&self, global: bool, segs: &[Seg], member: &str, types_only: bool) -> bool {
        let Some(last) = segs.last() else {
            return false;
        };
        if standard_path(segs) {
            return self.has_member(
                &format!("std::{}", last.name),
                member,
                types_only,
                &mut FxSet::default(),
            ) == Some(false);
        }
        (!global && segs.len() == 1
            || segs.len() == 2 && matches!(segs[0].name.as_str(), "self" | "crate"))
            && self.has_member(&last.name, member, types_only, &mut FxSet::default()) == Some(false)
    }

    fn bound(&self, bound: &Bound, owner: Option<&str>, check_self: bool) -> Found {
        let Bound::Trait(_, path) = bound else {
            return None;
        };
        let last = path.segs.last()?;
        for arg in &last.args {
            if let GArg::Bind(member, _) = arg {
                if self.missing(path.global, &path.segs, member, false) {
                    return Some(Error::new(
                        path.pos,
                        member,
                        format!(
                            "associated type `{member}` not found for `{}` (E0220)",
                            display(&last.name)
                        ),
                    ));
                }
            }
        }
        self.path_args(path, owner, check_self)
    }

    fn path_args(&self, path: &Path, owner: Option<&str>, check_self: bool) -> Found {
        path.segs.iter().find_map(|seg| {
            seg.args
                .iter()
                .find_map(|arg| match arg {
                    GArg::Ty(t) | GArg::Bind(_, t) => self.ty(t, owner, check_self),
                    _ => None,
                })
                .or_else(|| {
                    seg.fn_args.as_ref().and_then(|(args, ret)| {
                        args.iter()
                            .chain(ret.iter().map(Box::as_ref))
                            .find_map(|t| self.ty(t, owner, check_self))
                    })
                })
        })
    }

    fn ty(&self, ty: &Ty, owner: Option<&str>, check_self: bool) -> Found {
        match ty {
            Ty::Path(q, path) => {
                if let Some(base) = q {
                    // The parser supplies token text for the trait path before `>`.
                    if let Some(index) =
                        path.segs.iter().position(|seg| seg.text.is_empty()).filter(|&i| i != 0)
                    {
                        let member = &path.segs[index].name;
                        if self.missing(path.global, &path.segs[..index], member, true) {
                            let tr = display(&path.segs[index - 1].name);
                            return Some(Error::new(
                                path.pos,
                                member,
                                format!(
                                    "cannot find associated type `{member}` in trait `{tr}` (E0576)"
                                ),
                            ));
                        }
                    }
                    if let Some(found) = self.ty(base, owner, check_self) {
                        return Some(found);
                    }
                } else if let (Some(tr), [head, last]) =
                    (owner.filter(|_| check_self), path.segs.as_slice())
                    && q.is_none()
                    && !path.global
                    && head.name == "Self"
                    && self.has_member(tr, &last.name, true, &mut FxSet::default()) == Some(false)
                {
                    let message = if self.has_member(tr, &last.name, false, &mut FxSet::default())
                        == Some(true)
                    {
                        format!("expected type, found constant `Self::{}`", last.name)
                    } else {
                        format!("associated type `{}` not found for `Self` (E0220)", last.name)
                    };
                    return Some(Error::new(path.pos, &last.name, message));
                }
                self.path_args(path, owner, check_self)
            }
            Ty::Dyn(bounds) | Ty::Impl(bounds) => {
                bounds.iter().find_map(|bound| self.bound(bound, owner, check_self))
            }
            Ty::Ref(_, _, inner) | Ty::Ptr(_, inner) | Ty::Slice(inner) | Ty::Array(inner, _) => {
                self.ty(inner, owner, check_self)
            }
            Ty::Tuple(types) => types.iter().find_map(|t| self.ty(t, owner, check_self)),
            Ty::Fn(args, ret) => {
                args.iter().chain([ret.as_ref()]).find_map(|t| self.ty(t, owner, check_self))
            }
            _ => None,
        }
    }

    fn generics(&self, generics: &Generics, owner: Option<&str>, check_self: bool) -> Found {
        generics
            .params
            .iter()
            .find_map(|parameter| match parameter {
                GParam::Ty(_, bounds, default) => bounds
                    .iter()
                    .find_map(|b| self.bound(b, owner, check_self))
                    .or_else(|| default.as_ref().and_then(|t| self.ty(t, owner, check_self))),
                GParam::Const(_, ty, _) => self.ty(ty, owner, check_self),
                GParam::Lifetime(_) => None,
            })
            .or_else(|| {
                generics.preds.iter().find_map(|(ty, bounds)| {
                    self.ty(ty, owner, check_self)
                        .or_else(|| bounds.iter().find_map(|b| self.bound(b, owner, check_self)))
                })
            })
    }

    fn fields(&self, fields: &Fields) -> Found {
        match fields {
            Fields::Unit => None,
            Fields::Tuple(types) => types.iter().find_map(|t| self.ty(t, None, false)),
            Fields::Named(fields) => fields.iter().find_map(|(_, t)| self.ty(t, None, false)),
        }
    }

    fn block(&self, block: &Block) -> Found {
        block.stmts.iter().find_map(|stmt| match stmt {
            Stmt::Let(_, ty, init, otherwise, _) => ty
                .as_ref()
                .and_then(|t| self.ty(t, None, false))
                .or_else(|| init.as_ref().and_then(|e| self.expr(e)))
                .or_else(|| otherwise.as_ref().and_then(|b| self.block(b))),
            Stmt::Expr(expr, _) => self.expr(expr),
            Stmt::Item(_) => None,
        })
    }

    fn expr(&self, expr: &Expr) -> Found {
        match expr {
            Expr::Block(_, _, b) | Expr::Const(b) | Expr::Loop(_, b) => return self.block(b),
            Expr::If(cond, yes, no) => {
                return self
                    .expr(cond)
                    .or_else(|| self.block(yes))
                    .or_else(|| no.as_deref().and_then(|e| self.expr(e)));
            }
            Expr::While(_, cond, body) | Expr::For(_, _, cond, body) => {
                return self.expr(cond).or_else(|| self.block(body));
            }
            Expr::Cast(_, ty) if let Some(found) = self.ty(ty, None, false) => return Some(found),
            _ => {}
        }
        let mut found = None;
        crate::ast_closure::each_child_pub(expr, &mut |child| {
            if found.is_none() {
                found = self.expr(child);
            }
        });
        found
    }

    fn item(&self, item: &ItemKind, trait_owner: Option<&str>) -> Found {
        let generics = match item {
            ItemKind::Fn(sig, _) => Some(&sig.generics),
            ItemKind::Struct(_, g, _)
            | ItemKind::Enum(_, g, _)
            | ItemKind::Union(_, g, _)
            | ItemKind::Impl(g, ..)
            | ItemKind::Trait(_, g, ..)
            | ItemKind::Type(_, g, ..) => Some(g),
            _ => None,
        };
        // A member can give Self additional associated types through its own where clause.
        let check_self = generics.is_none_or(|g| !g.preds.iter().any(|(ty, _)| self_path(ty)));
        if let Some(found) = generics.and_then(|g| self.generics(g, trait_owner, check_self)) {
            return Some(found);
        }
        match item {
            ItemKind::Fn(sig, body) => sig
                .params
                .iter()
                .map(|(_, t)| t)
                .chain(sig.recv_ty.iter())
                .chain(sig.ret.iter())
                .find_map(|t| self.ty(t, trait_owner, check_self))
                .or_else(|| body.as_ref().and_then(|b| self.block(b))),
            ItemKind::Struct(_, _, fields) | ItemKind::Union(_, _, fields) => self.fields(fields),
            ItemKind::Enum(_, _, variants) => {
                variants.iter().find_map(|(_, fields, _)| self.fields(fields))
            }
            ItemKind::Trait(_, _, bounds, _) => {
                bounds.iter().find_map(|b| self.bound(b, None, false))
            }
            ItemKind::Impl(_, _, ty, _) | ItemKind::Static(_, _, ty, _) => self.ty(ty, None, false),
            ItemKind::Type(_, _, bounds, ty) => bounds
                .iter()
                .find_map(|b| self.bound(b, trait_owner, check_self))
                .or_else(|| ty.as_ref().and_then(|t| self.ty(t, trait_owner, check_self))),
            ItemKind::Const(_, Some(ty), _) => self.ty(ty, trait_owner, check_self),
            _ => None,
        }
    }
}

fn display(name: &str) -> &str {
    name.rsplit_once("__u_")
        .map_or_else(|| name.rsplit("__").next().unwrap_or(name), |(_, plain)| plain)
}

struct Error {
    pos: Pos,
    member: String,
    message: String,
}

type Found = Option<Error>;

impl Error {
    fn new(pos: Pos, member: &str, message: String) -> Self {
        Self { pos, member: member.to_owned(), message }
    }

    fn offset(&self, text: &str) -> usize {
        let line = text
            .split_inclusive('\n')
            .take(self.pos.line.saturating_sub(1) as usize)
            .map(str::len)
            .sum::<usize>();
        let start = line + self.pos.col as usize;
        let Some(tail) = text.get(start..) else {
            return line.min(text.len());
        };
        crate::lexer::tokenize(tail.as_bytes())
            .iter()
            .find_map(|&(kind, lo, hi)| {
                (kind == 0
                    && tail[lo..hi].trim_start_matches("r#")
                        == self.member.trim_start_matches("r#"))
                .then_some(start + lo)
            })
            .unwrap_or(start)
    }
}

fn identifier_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '#')
}

fn leading_identifier(text: &str) -> &str {
    text.trim_start().split(|c: char| !identifier_char(c)).next().unwrap_or("")
}

fn angle_head(text: &str, open: usize) -> (&str, bool) {
    let prefix = text[..open].trim_end();
    let prefix = prefix.strip_suffix("::").map_or(prefix, str::trim_end);
    let name = prefix.rsplit(|c: char| !identifier_char(c)).next().unwrap_or("");
    let qualified = prefix[..prefix.len() - name.len()].trim_end().ends_with("::");
    (name, qualified)
}

fn unchecked_angle_binding(text: &str, open: usize, known: impl Fn(&str) -> bool) -> bool {
    let mut depth = 1;
    let mut argument = open + 1;
    let b = text.as_bytes();
    for (i, &symbol) in b[open + 1..].iter().enumerate() {
        let at = open + i + 1;
        match symbol {
            b'<' => depth += 1,
            b'>' if b[at - 1] != b'-' => {
                depth -= 1;
                if depth == 0 {
                    return false;
                }
            }
            b',' if depth == 1 => argument = at + 1,
            b'=' | b':' if depth == 1 => {
                if symbol == b':' && (b.get(at - 1) == Some(&b':') || b.get(at + 1) == Some(&b':'))
                {
                    continue;
                }
                let left = &text[argument..at];
                if !known(leading_identifier(left)) {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

// Reparse an item only when its declarations don't already confirm the member names.
fn candidate<'a>(
    prog: &crate::program::Program,
    text: &str,
    owner: Option<&str>,
    check: impl Fn() -> &'a Check<'a>,
) -> bool {
    let bytes = text.as_bytes();
    if let Some(tr) = owner {
        for at in memchr::memmem::find_iter(bytes, b"Self") {
            if let Some(tail) = text[at + 4..].trim_start().strip_prefix("::")
                && !check().known(tr, leading_identifier(tail), true)
            {
                return true;
            }
        }
    }
    let mut angles = memchr::memchr_iter(b'<', bytes);
    let Some(first) = angles.next() else { return false };
    if memchr::memmem::find(bytes, b" as ").is_some()
        && (text.contains(">::") || text.contains("> ::"))
    {
        return true;
    }
    std::iter::once(first).chain(angles).any(|i| {
        let (name, qualified) = angle_head(text, i);
        (prog.user_traits.contains(name) || standard_members(name).is_some())
            && unchecked_angle_binding(text, i, |member| {
                !qualified && check().known(name, member, false)
            })
    })
}
#[cold]
pub(super) fn check(
    prog: &crate::program::Program,
    src: &str,
    original: &str,
    items: &[SrcItem],
    sums: &[Summary],
    external: &[bool],
    marks: &[(usize, usize)],
) -> Option<String> {
    // Each standard trait here has a name or a suffix starting with D, I or F.
    if prog.user_traits.is_empty() {
        let bytes = original.as_bytes();
        if !memchr::memchr3_iter(b'D', b'I', b'F', bytes)
            .any(|at| STANDARD.iter().any(|(name, ..)| bytes[at..].starts_with(name.as_bytes())))
        {
            return None;
        }
    }
    let checker = OnceCell::new();
    let check = || checker.get_or_init(|| Check::from_items(src, items, sums));
    for (ii, item) in items.iter().enumerate() {
        if external.get(ii) == Some(&true) || matches!(item.kind, SourceKind::InnerAttr) {
            continue;
        }
        let text = &src[item.start..item.end];
        let owner = match item.kind {
            SourceKind::TraitMember(owner) => {
                sums.get(owner as usize).and_then(|s| s.trait_decl.as_deref())
            }
            _ => None,
        };
        if !candidate(prog, text, owner, check) {
            continue;
        }
        let file = match item.kind {
            SourceKind::TraitMember(_) | SourceKind::ImplMember(_) => {
                parse::parse_trait_member(text)
            }
            SourceKind::TraitHeader | SourceKind::ImplHeader => {
                parse::parse_file(&format!("{text}}}"))
            }
            _ => parse::parse_file(text),
        };
        let Ok(file) = file else { continue };
        if let Some(error) = file.items.iter().find_map(|item| check().item(&item.kind, owner)) {
            let (line, col) = super::item_pos(src, original, marks, item, error.offset(text));
            return Some(format!("{line}:{col}: {}", error.message));
        }
    }
    None
}
