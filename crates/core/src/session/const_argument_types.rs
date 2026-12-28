use super::{const_generic_parameters, relocate, FxMap, FxSet, ItemKind, Program, SrcItem, Summary, Ty};
use crate::lit::{Lit, lit};
use crate::parse::{self, Block, Bound, Expr, Fields, GArg, GParam, Generics, Path, Pos, Stmt, Ty as ParsedTy};
use crate::program::PPath;
use crate::types::CONST_GENERIC;

type Error = (Pos, String);
type Parameters = [(String, Vec<String>)];

/// Check types visible in the source before const arguments become value keys.
pub(super) fn check(
    prog: &Program, sums: &[Summary], src: &str, items: &[SrcItem], user: usize, external: &[bool],
) -> Option<String> {
    let mut traits = FxMap::default();
    let mut targets = FxSet::default();
    let mut has_local_parameters = false;
    // Consult summaries first so ordinary crates avoid scanning and reparsing item text.
    for (i, summary) in sums.iter().take(user).enumerate() {
        if external.get(i) == Some(&true) {
            continue;
        }
        let has_const = |params: &Parameters| params.iter().any(|(_, bounds)| declaration(bounds).is_some());
        if let Some(name) = &summary.trait_decl && has_const(&summary.trait_generics) {
            traits.insert(name.as_str(), summary.trait_generics.as_slice());
            targets.insert(name.as_str());
        }
        if has_const(&summary.adt_bounds) {
            has_local_parameters = true;
            targets.extend(summary.structs.iter().map(|(name, _)| name.as_str()));
            targets.extend(summary.enums.iter().map(|(name, _)| name.as_str()));
        }
        if has_const(&summary.impl_generics) {
            has_local_parameters = true;
        }
        targets.extend(summary.fns.iter().filter(|(_, sig)| has_const(&sig.generics)).map(|(name, _)| name.as_str()));
    }
    if !has_local_parameters && targets.is_empty() {
        return None;
    }
    for (i, item) in items.iter().take(user).enumerate() {
        if external.get(i) == Some(&true) {
            continue;
        }
        let source = &src[item.start..item.end];
        let generic_syntax = source.contains('<') && item.idents.iter().any(|&(start, end)| {
            src.get(start as usize..end as usize).is_some_and(|name| targets.contains(name))
        });
        let enclosing = || const_generic_parameters(i, item, sums);
        let may_use_parameter = (source.contains('[') || source.contains('<'))
            && enclosing().any(|(_, bounds)| declaration(bounds).is_some());
        if !generic_syntax && !may_use_parameter {
            continue;
        }
        // Monomorphic bodies already check const arguments during lowering.
        let generic_body = matches!(item.kind, ItemKind::TraitMember(_))
            || enclosing().any(|(name, _)| !name.starts_with('#'));
        let params = enclosing()
            .filter_map(|(name, bounds)| Some((name.as_str(), primitive(prog, declaration(bounds)?)?)))
            .collect();
        let parsed = match item.kind {
            ItemKind::ImplHeader | ItemKind::TraitHeader => parse::parse_file(&format!("{source}}}")),
            ItemKind::TraitMember(_) => parse::parse_trait_member(source),
            _ => parse::parse_file(source),
        };
        let Ok(parsed) = parsed else { continue };
        let checker = Checker { prog, params, traits: &traits };
        if let Some((at, message)) = parsed.items.iter().find_map(|item| checker.item(&item.kind, generic_body)) {
            return Some(relocate(format!("{}:{}: {message}", at.line, at.col + 1), item, src));
        }
    }
    None
}

fn declaration(bounds: &[String]) -> Option<&str> {
    bounds.iter().find_map(|b| b.strip_prefix(CONST_GENERIC)?.strip_prefix(':'))
        .or_else(|| bounds.iter().any(|b| b == CONST_GENERIC).then_some("usize"))
}

fn primitive(prog: &Program, name: &str) -> Option<Ty> {
    Ty::prim(&prog.const_decl(name)).filter(|ty| ty.is_int() || matches!(ty, Ty::Bool | Ty::Char))
}

struct Checker<'a> {
    prog: &'a Program,
    params: FxMap<&'a str, Ty>,
    traits: &'a FxMap<&'a str, &'a Parameters>,
}

impl Checker<'_> {
    fn named(&self, path: &Path, expected: Ty) -> Option<Error> {
        let [seg] = path.segs.as_slice() else { return None };
        if path.global || !seg.args.is_empty() {
            return None;
        }
        let name = seg.name.as_str();
        if let Some(&ty) = self.params.get(name) {
            return (ty != expected).then(|| (path.pos, format!(
                "the constant `{name}` is not of type `{}`", self.prog.tn(expected),
            )));
        }
        self.literal(name, path.pos, expected)
    }

    fn literal(&self, src: &str, pos: Pos, expected: Ty) -> Option<Error> {
        let found = match lit(src)? {
            Lit::Int(n) if n.suffix().is_empty() && expected.is_int() => return None,
            Lit::Int(n) if n.suffix().is_empty() => return Some((pos, format!(
                "mismatched types: expected `{}`, found integer (const argument)", self.prog.tn(expected),
            ))),
            Lit::Int(n) => Ty::from_suffix(n.suffix())?,
            Lit::Bool(_) => Ty::Bool,
            Lit::Char(_) => Ty::Char,
            Lit::Byte(_) => Ty::U8,
            Lit::Float(n) if n.suffix() == "f32" => Ty::F32,
            Lit::Float(_) => Ty::F64,
            _ => return None,
        };
        self.mismatch(pos, expected, found)
    }

    fn mismatch(&self, pos: Pos, expected: Ty, found: Ty) -> Option<Error> {
        (found != expected).then(|| (pos, format!(
            "mismatched types: expected `{}`, found `{}`", self.prog.tn(expected), self.prog.tn(found),
        )))
    }

    fn value(&self, value: &Expr, expected: Ty) -> Option<Error> {
        match value {
            Expr::Lit(src, pos) => self.literal(src, *pos, expected),
            Expr::Path(None, path) => self.named(path, expected),
            Expr::Paren(value) => self.value(value, expected),
            Expr::Block(None, false, block) | Expr::Const(block) => match block.stmts.as_slice() {
                [Stmt::Expr(value, false)] => self.value(value, expected),
                _ => None,
            },
            Expr::Ref(..) => Some((parse::expr_pos(value), crate::program::reference_argument(&format!("`{}`", self.prog.tn(expected))))),
            Expr::Unary(op, value, _) if op == "-" && matches!(value.as_ref(), Expr::Lit(..)) => self.value(value, expected),
            Expr::Cast(_, target) => {
                let ParsedTy::Path(None, path) = target.as_ref() else { return None };
                let [seg] = path.segs.as_slice() else { return None };
                let found = Ty::prim(&self.prog.const_decl(&seg.name))?;
                self.mismatch(parse::expr_pos(value), expected, found)
            }
            _ => None,
        }
    }

    fn argument(&self, arg: &GArg, declared: &str) -> Option<Error> {
        let expected = primitive(self.prog, declared)?;
        match arg {
            GArg::Const(value) => self.value(value, expected),
            GArg::Ty(ParsedTy::Path(None, path)) => self.named(path, expected),
            _ => None,
        }
    }

    fn path(&self, path: &Path, declarations: Option<&Parameters>) -> Option<Error> {
        let last = path.segs.last()?;
        let args = last.args.iter().filter(|arg| !matches!(arg, GArg::Lifetime(_) | GArg::Bind(..)));
        let error = if last.args.is_empty() {
            None
        } else if let Some(params) = declarations {
            args.zip(params.iter().filter(|(name, _)| !name.starts_with(['#', '\'']) && name != "Self"))
                .find_map(|(arg, (_, bounds))| self.argument(arg, declaration(bounds)?))
        } else if let Some(adt) = self.adt(path)
            && let Some(params) = self.prog.const_param_tys.get(&adt)
        {
            args.enumerate().find_map(|(i, arg)| {
                let (_, declared) = params.iter().find(|(index, _)| *index == i)?;
                self.argument(arg, declared)
            })
        } else {
            None
        };
        error.or_else(|| path.segs.iter().find_map(|seg| {
            seg.args.iter().find_map(|arg| match arg {
                GArg::Ty(ty) | GArg::Bind(_, ty) => self.ty(ty),
                GArg::Const(expr) => self.expr(expr),
                GArg::Lifetime(_) => None,
            }).or_else(|| {
                let (params, ret) = seg.fn_args.as_ref()?;
                params.iter().find_map(|ty| self.ty(ty)).or_else(|| ret.as_deref().and_then(|ty| self.ty(ty)))
            })
        }))
    }

    fn adt(&self, path: &Path) -> Option<u32> {
        let mut key = PPath::of(path);
        key.segs.last_mut()?.args = false;
        self.prog.struct_by_p(&key, None)
    }

    fn trait_path(&self, path: &Path) -> Option<Error> {
        let path_key = PPath::of(path);
        let resolved = self.prog.strip_mods_p(&path_key).unwrap_or(path_key);
        let params = match resolved.segs.as_slice() {
            [seg] if !resolved.global => self.traits.get(seg.name.as_str()).copied(),
            _ => None,
        };
        self.path(path, Some(params.unwrap_or(&[])))
    }

    fn bounds(&self, bounds: &[Bound]) -> Option<Error> {
        bounds.iter().find_map(|bound| match bound {
            Bound::Trait(_, path) => self.trait_path(path),
            Bound::Lifetime(_) => None,
        })
    }

    fn ty(&self, ty: &ParsedTy) -> Option<Error> {
        match ty {
            ParsedTy::Path(q, path) => q.as_deref().and_then(|ty| self.ty(ty))
                .or_else(|| self.path(path, q.is_some().then_some(&[]))),
            ParsedTy::Ref(_, _, ty) | ParsedTy::Ptr(_, ty) | ParsedTy::Slice(ty) => self.ty(ty),
            ParsedTy::Array(ty, len) => self.ty(ty).or_else(|| self.value(len, Ty::Usize))
                .or_else(|| self.expr(len)),
            ParsedTy::Tuple(types) => types.iter().find_map(|ty| self.ty(ty)),
            ParsedTy::Fn(params, ret, _) => params.iter().find_map(|ty| self.ty(ty)).or_else(|| self.ty(ret)),
            ParsedTy::Dyn(bounds) | ParsedTy::Impl(bounds) => self.bounds(bounds),
            _ => None,
        }
    }

    fn generics(&self, generics: &Generics) -> Option<Error> {
        generics.params.iter().find_map(|param| match param {
            GParam::Ty(_, bounds, default) => self.bounds(bounds).or_else(|| default.as_ref().and_then(|ty| self.ty(ty))),
            GParam::Const(_, ty, default) => self.ty(ty).or_else(|| {
                let ParsedTy::Path(None, path) = ty else { return None };
                let [seg] = path.segs.as_slice() else { return None };
                self.value(default.as_deref()?, primitive(self.prog, &seg.name)?)
            }),
            GParam::Lifetime(_) => None,
        }).or_else(|| generics.preds.iter().find_map(|(ty, bounds)| self.ty(ty).or_else(|| self.bounds(bounds))))
    }

    fn fields(&self, fields: &Fields) -> Option<Error> {
        match fields {
            Fields::Tuple(fields) => fields.iter().find_map(|ty| self.ty(ty)),
            Fields::Named(fields) => fields.iter().find_map(|(_, ty)| self.ty(ty)),
            Fields::Unit => None,
        }
    }

    fn item(&self, item: &parse::ItemKind, generic_body: bool) -> Option<Error> {
        use parse::ItemKind::*;
        match item {
            Fn(sig, body) => self.generics(&sig.generics)
                .or_else(|| sig.recv_ty.as_ref().and_then(|ty| self.ty(ty)))
                .or_else(|| sig.params.iter().find_map(|(_, ty)| self.ty(ty)))
                .or_else(|| sig.ret.as_ref().and_then(|ty| self.ty(ty)))
                .or_else(|| {
                    let body = body.as_ref().filter(|_| generic_body)?;
                    self.block(body).or_else(|| self.repeat_copy(sig, body))
                }),
            Struct(_, g, fields) | Union(_, g, fields) => self.generics(g).or_else(|| self.fields(fields)),
            Enum(_, g, variants) => self.generics(g)
                .or_else(|| variants.iter().find_map(|(_, fields, _)| self.fields(fields))),
            Trait(_, g, bounds, _) | Type(_, g, bounds, None) => self.generics(g).or_else(|| self.bounds(bounds)),
            Type(_, g, _, Some(ty)) => self.generics(g).or_else(|| self.ty(ty)),
            Impl(g, tr, ty, _) => self.generics(g).or_else(|| tr.as_ref().and_then(|(_, path)| self.trait_path(path)))
                .or_else(|| self.ty(ty)),
            Const(_, ty, value) => ty.as_ref().and_then(|ty| self.ty(ty))
                .or_else(|| self.expr(value.as_ref().filter(|_| generic_body)?)),
            Static(_, _, ty, _) => self.ty(ty),
            _ => None,
        }
    }

    /// Check repeat operands before a const parameter is replaced by a specific length.
    fn repeat_copy(&self, sig: &parse::FnSig, body: &Block) -> Option<Error> {
        if !self.params.values().any(|ty| *ty == Ty::Usize) || self.prog.tdb.user.contains("Copy") {
            return None;
        }
        fn name(path: &Path) -> Option<&str> {
            let [segment] = path.segs.as_slice() else { return None };
            (!path.global && segment.args.is_empty() && segment.fn_args.is_none()).then_some(segment.name.as_str())
        }
        fn path(expr: &Expr) -> Option<&Path> {
            match expr {
                Expr::Path(None, path) => Some(path),
                Expr::Paren(inner) => path(inner),
                _ => None,
            }
        }
        let operands: FxMap<_, _> = sig.params.iter().filter_map(|(pattern, ty)| {
            let (parse::Pat::Ident(_, _, binding, _), ParsedTy::Path(None, ty)) = (pattern, ty) else { return None };
            let ty = name(ty)?;
            let declared = sig.generics.params.iter().find_map(|param| match param {
                GParam::Ty(param, bounds, _) if param == ty => Some(bounds.as_slice()),
                _ => None,
            })?;
            let mut bounds = crate::ast_summary::bound_names(declared).ok()?;
            for (subject, predicates) in &sig.generics.preds {
                if matches!(subject, ParsedTy::Path(None, subject) if name(subject) == Some(ty)) {
                    bounds.extend(crate::ast_summary::bound_names(predicates).ok()?);
                }
            }
            if bounds.iter().any(|bound| self.prog.bound_implies(bound, &["Copy"], true, 0))
                || crate::ast_closure::block_binds_name(body, binding)
            {
                return None;
            }
            Some((binding.as_str(), ty))
        }).collect();
        if operands.is_empty() {
            return None;
        }
        fn walk(
            expr: &Expr, body: &Block, consts: &FxMap<&str, Ty>, operands: &FxMap<&str, &str>,
        ) -> Option<Error> {
            if let Expr::Repeat(operand, length) = expr {
                let length = match &**length {
                    Expr::Block(None, false, block) if let [Stmt::Expr(value, false)] = block.stmts.as_slice() => value,
                    length => length,
                };
                if let Some(count) = path(length).and_then(name)
                    && consts.get(count) == Some(&Ty::Usize)
                    && let Some(operand) = path(operand)
                    && let Some(ty) = name(operand).and_then(|operand| operands.get(operand))
                    && !crate::ast_closure::block_binds_name(body, count)
                {
                    return Some((operand.pos, format!("the trait bound `{ty}: Copy` is not satisfied (E0277)")));
                }
            }
            let mut error = None;
            crate::ast_closure::each_child_pub(expr, &mut |child| {
                if error.is_none() {
                    error = walk(child, body, consts, operands);
                }
            });
            error
        }
        body.stmts.iter().find_map(|stmt| match stmt {
            Stmt::Let(_, _, Some(value), _, _) | Stmt::Expr(value, _) => walk(value, body, &self.params, &operands),
            _ => None,
        })
    }

    fn block(&self, block: &Block) -> Option<Error> {
        block.stmts.iter().find_map(|stmt| match stmt {
            Stmt::Let(_, ty, value, otherwise, _) => ty.as_ref().and_then(|ty| self.ty(ty))
                .or_else(|| value.as_ref().and_then(|value| self.expr(value)))
                .or_else(|| otherwise.as_ref().and_then(|block| self.block(block))),
            Stmt::Expr(expr, _) => self.expr(expr),
            Stmt::Item(_) => None,
        })
    }

    fn expr(&self, expr: &Expr) -> Option<Error> {
        let mut error = match expr {
            Expr::Path(q, path) => q.as_deref().and_then(|ty| self.ty(ty)).or_else(|| {
                let last = path.segs.last()?;
                if q.is_none() && !last.args.is_empty()
                    && let Some(id) = self.prog.fn_by_p(&PPath::of(path), None)
                {
                    let sig = &self.prog.sigs[id as usize];
                    if sig.impl_of.is_none() && sig.trait_of.is_none() && sig.self_ty.is_none() {
                        return self.path(path, Some(&sig.generics));
                    }
                }
                self.path(path, q.is_some().then_some(&[]))
            }),
            Expr::Struct(path, ..) => self.path(path, None),
            Expr::Cast(_, ty) => self.ty(ty),
            Expr::Repeat(_, len) => self.value(len, Ty::Usize),
            Expr::Block(_, _, block) | Expr::Const(block) | Expr::Loop(_, block) => return self.block(block),
            Expr::If(cond, block, otherwise) => return self.expr(cond).or_else(|| self.block(block))
                .or_else(|| otherwise.as_deref().and_then(|expr| self.expr(expr))),
            Expr::While(_, cond, block) | Expr::For(_, _, cond, block) => {
                return self.expr(cond).or_else(|| self.block(block));
            }
            Expr::Closure(_, params, ret, _, _) => params.iter()
                .find_map(|(_, ty)| ty.as_ref().and_then(|ty| self.ty(ty)))
                .or_else(|| ret.as_deref().and_then(|ty| self.ty(ty))),
            _ => None,
        };
        crate::ast_closure::each_child_pub(expr, &mut |child| {
            if error.is_none() {
                error = self.expr(child);
            }
        });
        error
    }
}
