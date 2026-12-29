//! 型推論の単一化器 (型変数・形・union-find・関連型と境界の後回し)。infer.rs (syn の構文木を辿る) から
//! 構文木に依存しない部分を分けたもの。外部クレートに依存しないので zustc 自身でもコンパイルできる。

use crate::program::{PathTail, Program, TyEnv};
use crate::types::{Ty, intern};

pub type R<T> = Result<T, String>;

const FUTURE_OUTPUT: &str = "#tr:Future:Output";

thread_local! {
    /// how deep the typing of generic `impl Trait` fns' bodies is nested (Solver::apply_self)
    static OPAQUE_DEPTH: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

fn forwarded_opaque_parameter(
    params: &[(crate::parse::Pat, crate::parse::Ty)],
    mut body: &crate::parse::Block,
) -> Option<usize> {
    use crate::parse::{Expr, Pat, Stmt};

    loop {
        let [Stmt::Expr(expr, false)] = body.stmts.as_slice() else {
            return None;
        };
        match crate::program::strip_parens(expr) {
            Expr::Block(None, false, inner) => body = inner,
            Expr::Path(None, path) if !path.global => {
                let [segment] = path.segs.as_slice() else {
                    return None;
                };
                if !segment.args.is_empty() || segment.fn_args.is_some() {
                    return None;
                }
                return params.iter().position(|(pat, _)| {
                    matches!(pat, Pat::Ident(false, _, name, None) if *name == segment.name)
                });
            }
            _ => return None,
        }
    }
}

#[derive(Clone, Copy)]
pub enum Shape {
    Known(Ty),
    /// 参照。中身は別の型変数
    Ref(bool, u32),
    /// ジェネリックな struct / enum (定義の id) に、型引数の型変数 (adt_args[start..start+len]) を入れたもの
    Adt(u32, u32, u32),
    /// `[T; N]` (要素の型変数, 長さ)
    Arr(u32, u32),
    /// `[T]`
    Slc(u32),
    /// `*const T` (false) / `*mut T` (true)
    Ptr(bool, u32),
    /// クロージャ: adt_args[start..start+n] が引数、その次が戻り値の型変数
    Clo(u32, u32),
    /// `Box<T>`
    Bx(u32),
    /// A fn pointer type with variables in it (`fn(u32) -> _` written in a `let`): adt_args[start..start+n] are its
    /// parameters, the one after its result
    Fnp(u32, u32, crate::types::FnQualifiers),
}

/// What an impl's type parameter is bound to while fits matches its self type: a type variable, or a known type
#[derive(Clone, Copy)]
pub enum FitBind {
    Var(u32),
    Ty(Ty),
}

#[derive(Default)]
struct ImplFit {
    params: Vec<Vec<FitBind>>,
    concrete: Option<crate::fxhash::FxMap<u32, Ty>>,
}

pub struct Solver<'p> {
    pub prog: &'p Program,
    /// impl の中なら self 型
    pub self_sid: Option<u32>,
    pub env: &'p TyEnv,
    pub parent: Vec<u32>,
    pub shape: Vec<Option<Shape>>,
    /// A refused recursive assignment. An open variable can still be
    /// constrained by a later expression, so diagnose only after solving.
    pub(crate) recursive_assignment: Option<(u32, u32)>,
    /// 整数リテラル由来 (決まらなければ i32 にしてよい) か
    pub int_lit: Vec<bool>,
    /// 接尾辞のない浮動小数点リテラルの型変数 (決まらなければ f64)
    pub float_lit: Vec<bool>,
    /// Explicit pointee holes, including the hidden type in `Box<impl Trait>`.
    boxed_holes: Vec<u32>,
    pub scopes: Vec<Vec<(String, u32)>>,
    pub lets: Vec<(usize, u32)>,
    pub ret: u32,
    /// Shape::Adt の型引数の型変数
    pub adt_args: Vec<u32>,
    /// resolve の入れ子の深さ (形の循環で止まらなくならないように)
    resolve_depth: u32,
    /// occurs の見た印 (型変数ごとの世代の番号) と今の世代
    occ_mark: Vec<u32>,
    occ_gen: u32,
    /// resolve の記憶 (代表の型変数 → 型) と、それが正しい版 (link のたびに rver が進む)
    rcache: crate::fxhash::FxMap<u32, Option<Ty>>,
    rcache_ver: u64,
    rver: u64,
    /// 呼び出しの引数を推論している深さと、本体の推論を後回しにしたクロージャ (式, 引数, 戻り値)
    pub defer: u32,
    /// Opaque calls whose results may become known after checking deferred closure arguments.
    pub(crate) pending_opaque: Vec<(u32, Vec<Option<u32>>, u32)>,
    /// The last call of a generic fn with an `impl Trait` result that has bounds (the fn, its type arguments'
    /// variables): what `foo(42).into()` of a `foo<T>(t: T) -> impl Into<[T; 1]>` gives, `[T; 1]` with them
    pub(crate) last_opaque_call: Option<(u32, Vec<Option<u32>>)>,
    /// The fn of a `foo(7).into()` receiver being inferred: its integer literal arguments wait for the conversion's
    /// expected type (`let a: [u8; 1] = foo(7).into()`) rather than become i32 at the call
    pub(crate) conversion_callee: Option<u32>,
    /// Such calls: the callee's expression, the fn, the result's variable, the type arguments' variables
    /// (finish_waiting_opaque)
    pub(crate) waiting_opaque: Option<Box<Vec<(usize, u32, u32, Vec<Option<u32>>)>>>,
    /// A type parameter's Fn bound whose value is no callable yet: the value's variable, and the variables of the
    /// bound's parameters and result (finish_fn_bound_waits)
    pub(crate) fn_bound_waits: Vec<(u32, Vec<u32>, u32)>,
    /// An `AsyncFn` bound's result and the result of its value, a callable whose body is not inferred yet
    /// (unify_async_fn_bound)
    pub(crate) async_out_waits: Vec<(u32, u32)>,
    /// Calls with a declared trait bound whose hidden type still needs inference.
    pub(crate) deferred_opaque: Option<Box<Vec<DeferredOpaque>>>,
    /// Unifying with a type the program writes (a turbofish): it is the type, whatever the value's arguments say
    pub written: u32,
    /// 囲んでいるループ / ラベル付きブロック: (ラベル, 値の型, ブロックか, break があったか)
    pub brk: Vec<(Option<String>, u32, bool, bool)>,
    /// 後で解く関連型 (基になる型の変数, 名前, 結果の変数)
    pub assoc_later: Vec<(u32, String, u32)>,
    /// Projections being expanded by known_g for this inference context.
    active_projections: Vec<(u32, &'static str)>,
    /// 0 でなければ式の型を記録しない (一時的に parse したノードの推論中)
    pub no_record: u32,
    /// 0 でなければ式の型をソース上の位置で記録する (マクロの引数: codegen も同じ位置のノードを parse し直す)
    pub pos_record: u32,
    /// `it.collect()` の (受け手, 結果): 最後に結果が Vec<T> / HashMap<K, V> なら Item と単一化する
    pub collects: Vec<(u32, u32)>,
    /// `it.partition(f)`: (the receiver, the element of the two Vecs), for partition_into
    pub partitions: Vec<(u32, u32)>,
    /// クロージャの型を解くための文脈: (根の関数, closure_key → 前順の番号)
    pub clo_ctx: Option<(u32, crate::fxhash::FxMap<(usize, usize), u32>)>,
    /// Shape::Clo の st → (クロージャの関数 id, キャプチャの型変数, 注釈のない引数の位置)
    /// (the last: the closure's expression, which lives as long as the inference does)
    pub clo_info: crate::fxhash::FxMap<u32, (u32, Vec<u32>, Vec<usize>, *const crate::parse::Expr)>,
    /// Shape::Clo の st of the closures whose body calls a method of a parameter with no type written
    /// (ast_closure::probes_untyped_param): an object of the program's trait for callables does not give its types
    pub probing_closures: crate::fxhash::FxSet<u32>,
    /// 後でもう一度見る関連型の境界 (呼び先, 型パラメータの型変数)
    pub late: Vec<(u32, Vec<Option<u32>>, bool)>,
    /// a call's callee and its generics' type variables, whose trait bounds may pick the one impl that fits a type not
    /// known yet (finish_bound_hints)
    pub bound_hints: Vec<(u32, Vec<Option<u32>>)>,
    /// a call's generics and their type variables, with the parameters (a bit for each) whose bindings on a trait of
    /// the program's were read while the parameter was not known: read again once it is (finish_open_bindings)
    pub open_bindings: Vec<(&'p [(String, Vec<String>)], Vec<Option<u32>>, u64)>,
    /// a value coerced to a trait object and the object's bounds, when the value's type is not known in full: the one
    /// impl of the object's trait that fits it decides it (finish_bound_hints), as rustc's `T: Trait` obligation of
    /// the unsizing selects it (`let c: &dyn Bar = &5;` with `impl Bar for u8` only). With the object's variable, for
    /// a callee's object whose trait's arguments are its type parameters (dyn_args)
    pub dyn_hints: Vec<(u32, &'static str, u32)>,
    /// a callee's trait object type with its type parameters in the trait's arguments (`dyn clam<A>`): the object's
    /// variable and where its arguments' variables start in adt_args and how many, so the object it is given decides
    /// them (dyn_args_unify)
    pub dyn_args: Vec<(u32, u32, u32)>,
    /// a field's or callee's `dyn Fn(T) -> T` (or a trait object whose trait has a Fn supertrait) with type parameters
    /// in its signature: the object's variable, where its parameters' and result's variables start in adt_args and how
    /// many parameters, so a closure coerced to it decides them (`H { f: Box::new(|x: i64| x - 1) }`, dyn_fn_unify)
    dyn_fn_args: Vec<(u32, u32, u32)>,
    /// The enclosing type parameters used by an object's associated type bindings.
    dyn_object_params: Vec<(u32, &'static str, Vec<(u8, u32)>)>,
    /// the callee's type parameters a turbofish gives (index, variable), for the next apply_self (`tr::<u16>()`)
    pub pre_pv: Vec<(usize, u32)>,
    /// (a type argument of `S<..>` passed where `S<[T]>` is expected (a coercion), the `T`): the argument may be
    /// any `[T; N]`, so only its element is unified, once the argument is known to be an array (finish_unsize)
    pub unsize_later: Vec<(u32, u32)>,
    /// a generic fn named as a value (`map(Path::new)`): (its variable, the fn, its parameters' and result's variables
    /// once a call through it asks for them (callable)). The variable is that instance's fn pointer once they are
    /// known (finish_gen_fns)
    pub gen_fns: Vec<(u32, u32, Option<(Vec<u32>, u32)>)>,
    /// the variables of `mem::transmute` named as a value: an intrinsic, which has no fn pointer type, so none is
    /// inferred for it, nor for a generic fn's value it meets (`if c { transmute } else { other }`, E0308)
    pub intrinsic_vals: Vec<u32>,
    /// an array whose length is a callee's const parameter (`[Mask<V>; BYTES]` of `fn from_teddy<const BYTES: usize,
    /// V>() -> [Mask<V>; BYTES]`), made at a call: the array's variable → that parameter's variable, whose type is
    /// `[(); N]` once the length is known (a const argument's form). The length the shape has is the callee's own
    /// mark, which means nothing in the caller: a later use gives it (`Slim { teddy, masks }`, aho-corasick)
    pub len_vars: crate::fxhash::FxMap<u32, u32>,
    /// In an instance of a generic fn, the arguments of a generic associated type whose value drops them (`T` of `<Check
    /// as Mode>::Output<T>`, `type Output<T> = ();`), by the value's variable. rustc infers the generic body, where two
    /// such projections of one receiver that meet have the same arguments: nom's `OM::Output::bind(Vec::new)`, whose T
    /// the fn's `(I, <OM::Output as Mode>::Output<Vec<O>>)` gives
    pub(crate) gat_args: crate::fxhash::FxMap<u32, Vec<u32>>,
    pub(crate) keep_gat_args: bool,
    /// The own arguments of the projection that gat_var has just left open, of a type parameter's
    open_gat: Option<Vec<u32>>,
}

pub(crate) struct DeferredOpaque {
    pub site: usize,
    pub callee: u32,
    pub result: u32,
    pub factory_args: Vec<Option<u32>>,
    pub trait_name: String,
    pub trait_args: Vec<u32>,
    /// the bound's associated types (`impl Parser<I, Output = O, Error = E>`)
    pub bindings: Vec<(String, u32)>,
    /// Of an `impl Fn(A, ..) -> R` result (FnMut, FnOnce): trait_args are its inputs, then its output
    pub callable: bool,
}

impl<'p> Solver<'p> {
    pub fn new(prog: &'p Program, env: &'p TyEnv) -> Solver<'p> {
        Solver {
            recursive_assignment: None,
            prog,
            self_sid: env.self_sid,
            env,
            parent: vec![],
            shape: vec![],
            int_lit: vec![],
            float_lit: vec![],
            boxed_holes: Default::default(),
            scopes: vec![vec![]],
            lets: vec![],
            ret: 0,
            adt_args: vec![],
            resolve_depth: 0,
            occ_mark: vec![],
            occ_gen: 0,
            rcache: Default::default(),
            rcache_ver: 0,
            rver: 0,
            defer: 0,
            pending_opaque: vec![],
            last_opaque_call: None,
            conversion_callee: None,
            waiting_opaque: None,
            fn_bound_waits: vec![],
            async_out_waits: vec![],
            deferred_opaque: None,
            written: 0,
            brk: vec![],
            assoc_later: vec![],
            active_projections: vec![],
            no_record: 0,
            pos_record: 0,
            collects: vec![],
            partitions: vec![],
            clo_ctx: None,
            clo_info: Default::default(),
            probing_closures: Default::default(),
            late: vec![],
            bound_hints: vec![],
            open_bindings: vec![],
            dyn_hints: vec![],
            dyn_args: vec![],
            dyn_fn_args: vec![],
            dyn_object_params: vec![],
            pre_pv: vec![],
            unsize_later: vec![],
            gen_fns: vec![],
            intrinsic_vals: vec![],
            len_vars: Default::default(),
            gat_args: Default::default(),
            keep_gat_args: false,
            open_gat: None,
        }
    }
}

impl<'p> Solver<'p> {
    pub fn var(&mut self) -> u32 {
        self.parent.push(self.parent.len() as u32);
        self.shape.push(None);
        self.int_lit.push(false);
        self.float_lit.push(false);
        self.parent.len() as u32 - 1
    }
    pub fn with(&mut self, sh: Shape) -> u32 {
        let v = self.var();
        self.shape[v as usize] = Some(sh);
        v
    }
    pub fn known(&mut self, t: Ty) -> u32 {
        match t {
            Ty::Ref(m, inner) => {
                let i = self.known(*inner);
                self.with(Shape::Ref(m, i))
            }
            Ty::Box(inner) => {
                let i = self.known(*inner);
                if *inner == Ty::Param(crate::program::HOLE) {
                    self.boxed_holes.push(i);
                }
                self.with(Shape::Bx(i))
            }
            // 関連型 (まだ決まっていない) は分からないものとして扱う
            Ty::Assoc(_) => self.var(),
            // (`_` written in a type: a new variable)
            Ty::Param(crate::program::HOLE) => self.var(),
            Ty::Array(e, n) => {
                let i = self.known(*e);
                self.with(Shape::Arr(i, n))
            }
            Ty::Ptr(m, e) => {
                let i = self.known(*e);
                self.with(Shape::Ptr(m, i))
            }
            Ty::Slice(e) => {
                let i = self.known(*e);
                self.with(Shape::Slc(i))
            }
            // 型パラメータを含む (まだ記号的な) インスタンスは Adt の形にする
            Ty::Struct(_) if self.prog.has_param(t) => {
                let mut pv = vec![];
                self.known_g(t, &mut pv)
            }
            Ty::Dyn(s) if Self::open_callable_result(s) => {
                let v = self.with(Shape::Known(t));
                self.dyn_param_args(v, s, &mut vec![]);
                v
            }
            t => self.with(Shape::Known(t)),
        }
    }
    pub fn adt(&mut self, base: u32, vars: Vec<u32>) -> u32 {
        let start = self.adt_args.len() as u32;
        let len = vars.len() as u32;
        self.adt_args.extend(vars);
        self.with(Shape::Adt(base, start, len))
    }
    pub fn adt_vars_of(&self, start: u32, len: u32) -> Vec<u32> {
        self.adt_args[start as usize..(start + len) as usize].to_vec()
    }
    /// v をジェネリックな定義 base のインスタンスとして見たときの型引数の型変数
    /// (分からなければ v にその形を与える)。非ジェネリックなら空
    pub fn adt_view(&mut self, v: u32, base: u32) -> Vec<u32> {
        let n = self.prog.structs[base as usize].generics.len();
        if n == 0 {
            return vec![];
        }
        let r = self.find(v);
        match self.shape[r as usize] {
            Some(Shape::Adt(b, st, len)) if b == base => self.adt_vars_of(st, len),
            Some(Shape::Known(Ty::Struct(i))) if self.prog.base_of(i) == base => {
                let args = self.prog.structs[i as usize].args.clone();
                args.into_iter().map(|a| self.known(a)).collect()
            }
            None => {
                let vars: Vec<u32> = (0..n).map(|_| self.var()).collect();
                let a = self.adt(base, vars.clone());
                self.unify(r, a);
                vars
            }
            _ => (0..n).map(|_| self.var()).collect(),
        }
    }
    /// ジェネリックな定義 base のフィールド型 (Param を含む) を、型引数の型変数 vars で具体化した型変数
    pub fn field_var(&mut self, t: Ty, vars: &[u32]) -> u32 {
        let mut pv: Vec<Option<u32>> = vars.iter().map(|&v| Some(v)).collect();
        self.known_g(t, &mut pv)
    }
    pub fn find(&mut self, mut v: u32) -> u32 {
        while self.parent[v as usize] != v {
            let p = self.parent[v as usize];
            self.parent[v as usize] = self.parent[p as usize];
            v = p;
        }
        v
    }
    pub fn link(&mut self, from: u32, to: u32) {
        self.rver += 1;
        self.parent[from as usize] = to;
        self.int_lit[to as usize] |= self.int_lit[from as usize];
        self.float_lit[to as usize] |= self.float_lit[from as usize];
        if !self.gat_args.is_empty() {
            self.join_gat_args(from, to);
        }
    }

    /// The arguments kept for a generic associated type's projection (gat_args), of two variables that are one now: both
    /// projections' arguments are equal
    #[cold]
    #[inline(never)]
    fn join_gat_args(&mut self, from: u32, to: u32) {
        let Some(from) = self.gat_args.remove(&from) else { return };
        match self.gat_args.get(&to).cloned() {
            Some(to) => from.into_iter().zip(to).for_each(|(x, y)| self.unify(x, y)),
            None => _ = self.gat_args.insert(to, from),
        }
    }

    /// `==` の両辺: Vec と配列 (`PartialEq<[U; N]> for Vec<T>`) なら要素の型どうし、それ以外は普通に単一化する
    pub fn seq_unify(&mut self, a: u32, b: u32) {
        let (fa, fb) = (self.find(a), self.find(b));
        if let Some(Shape::Arr(element, 0)) = self.shape[fb as usize] {
            let root = self.find(element);
            if self.shape[root as usize].is_none() && !self.int_lit[root as usize] && !self.float_lit[root as usize] {
                let slice = match self.shape[fa as usize] {
                    Some(Shape::Ref(_, inner)) => self.find(inner),
                    _ => fa,
                };
                if let Some(Shape::Slc(peer)) = self.shape[slice as usize]
                    && let Some(ty) = self.resolve(peer)
                    && self.prog.unique_scalar_eq_rhs(ty)
                {
                    self.unify(element, peer);
                    return;
                }
            }
        }
        // An integral or floating inference variable can flow through a generic call. Its
        // comparison with a user type constrains it through PartialEq<Rhs>.
        if !self.prog.peq.is_empty() && self.shape[fb as usize].is_none()
            && (self.int_lit[fb as usize] || self.float_lit[fb as usize])
            && matches!(self.shape[fa as usize], Some(Shape::Known(Ty::Struct(_)) | Shape::Adt(..)))
        {
            if let Some(lhs) = self.resolve(fa) {
                if let Some(rhs) = self.prog.numeric_eq_rhs(lhs, self.float_lit[fb as usize]) {
                    let want = self.known(rhs);
                    self.unify(b, want);
                }
                return;
            }
        }
        let elem = |s: &mut Self, v: u32| -> Option<u32> {
            // (`&[T]` against `[U; N]` (`PartialEq<[U; N]> for &[T]`): the slice's element. So for a reference to an
            // array, a `&[_]` initialized from one: `let e: &[_] = &[1, 2, 3]; assert_eq!(e, ORDER)`)
            let v = match s.shape[v as usize] {
                Some(Shape::Ref(_, i)) => {
                    let i = s.find(i);
                    if matches!(s.shape[i as usize], Some(Shape::Slc(_) | Shape::Arr(..))) { i } else { v }
                }
                _ => v,
            };
            // (and a VecDeque's, which std compares with a Vec, a slice or an array as a Vec is: `d == [1, 2]` of a
            // `d: VecDeque<u8>`, its literals u8)
            match s.shape[v as usize] {
                Some(Shape::Arr(x, _)) | Some(Shape::Slc(x)) => Some(x),
                Some(Shape::Adt(vb, st, 1)) if s.is_vec(vb) || s.is_std_deque(vb) => Some(s.adt_args[st as usize]),
                Some(Shape::Known(Ty::Struct(sid))) if s.is_vec(s.prog.base_of(sid)) || s.is_std_deque(s.prog.base_of(sid)) => {
                    s.prog.structs[sid as usize].args.first().map(|&t| s.known(t))
                }
                Some(Shape::Known(Ty::Array(e, _) | Ty::Slice(e))) => Some(s.known(*e)),
                _ => None,
            }
        };
        // Comparing two references delegates to their referents'
        // PartialEq impl. An array of literals can thus get its element
        // type from a borrowed Vec even though the containers differ.
        if let (Some(Shape::Ref(_, x)), Some(Shape::Ref(_, y))) = (self.shape[fa as usize], self.shape[fb as usize]) {
            let (x, y) = (self.find(x), self.find(y));
            if shape_tag(&self.shape[x as usize]) != shape_tag(&self.shape[y as usize])
                && let (Some(left), Some(right)) = (elem(self, x), elem(self, y))
            {
                self.elem_hint(left, right);
                return;
            }
        }
        // (two values of one generic type with a reference to a slice against a reference to an array for an argument,
        // `Option<&[u8]> == Some(&lang)` of a `lang: [u8; 2]` (whoami's lang_str_eq): the right operand coerces to the
        // left's type there, so that argument is compared as the references are, not one type)
        if let (Some(Shape::Adt(ba, sa, la)), Some(Shape::Adt(bb, sb, lb))) = (self.shape[fa as usize], self.shape[fb as usize])
            && ba == bb && la == lb
        {
            let (xs, ys) = (self.adt_vars_of(sa, la), self.adt_vars_of(sb, lb));
            let seq_ref = |s: &mut Self, v: u32| -> Option<(bool, u32)> {
                let v = s.find(v);
                match s.shape[v as usize] {
                    Some(Shape::Ref(_, i)) => {
                        let i = s.find(i);
                        match s.shape[i as usize] {
                            Some(Shape::Slc(e)) => Some((false, e)),
                            Some(Shape::Arr(e, _)) => Some((true, e)),
                            Some(Shape::Known(Ty::Slice(e))) => Some((false, s.known(*e))),
                            Some(Shape::Known(Ty::Array(e, _))) => Some((true, s.known(*e))),
                            _ => None,
                        }
                    }
                    Some(Shape::Known(Ty::Ref(_, Ty::Slice(e)))) => Some((false, s.known(**e))),
                    Some(Shape::Known(Ty::Ref(_, Ty::Array(e, _)))) => Some((true, s.known(**e))),
                    _ => None,
                }
            };
            let mut pairs = Vec::with_capacity(xs.len());
            for (&x, &y) in xs.iter().zip(&ys) {
                pairs.push(match (seq_ref(self, x), seq_ref(self, y)) {
                    (Some((ax, ex)), Some((ay, ey))) if ax != ay => Some((ex, ey)),
                    _ => None,
                });
            }
            if pairs.iter().any(Option::is_some) {
                for ((&x, &y), pair) in xs.iter().zip(&ys).zip(pairs) {
                    match pair {
                        Some((ex, ey)) => self.elem_hint(ex, ey),
                        None => self.unify(x, y),
                    }
                }
                return;
            }
        }
        let same_kind = shape_tag(&self.shape[fa as usize]) == shape_tag(&self.shape[fb as usize]);
        match (elem(self, fa), elem(self, fb)) {
            (Some(x), Some(y)) if !same_kind || matches!(self.shape[fa as usize], Some(Shape::Adt(..) | Shape::Known(Ty::Struct(_)))) => {
                // (要素どうしも型が違ってよい (`Vec<String> == [&str]`): 片方が分からないときだけ決める)
                self.elem_hint(x, y)
            }
            _ => {
                // (片方がまだ分からず、もう片方が配列・スライス (の参照): Vec かもしれないので決めない
                //  (`v == b"crate"` の v = `x.to_vec()`))
                let seq_or_ref = |s: &mut Self, v: u32| -> bool {
                    let v = s.find(v);
                    let v = match s.shape[v as usize] {
                        Some(Shape::Ref(_, i)) => s.find(i),
                        _ => v,
                    };
                    matches!(s.shape[v as usize], Some(Shape::Arr(..) | Shape::Slc(_)) | Some(Shape::Known(Ty::Array(..) | Ty::Slice(_))))
                };
                let unknown = |s: &Self, v: u32| s.shape[v as usize].is_none() && !s.int_lit[v as usize];
                if (unknown(self, fa) && seq_or_ref(self, fb)) || (unknown(self, fb) && seq_or_ref(self, fa)) {
                    return;
                }
                // (an Option of a slice's reference against one of an array's, `l == Some(&lang)` of an `l:
                //  Option<&[u8]>` and a `lang: [u8; 2]`: the constructor's argument is a coercion site, which rustc's
                //  expected type `Option<&[u8]>` unsizes. The elements are one type; the two options are not unified)
                if let (Some(Shape::Adt(x, xs, 1)), Some(Shape::Adt(y, ys, 1))) = (self.shape[fa as usize], self.shape[fb as usize])
                    && x == y && self.is_std_option(x)
                    && let (Some(l), Some(r)) = (self.ref_seq_elem(self.adt_args[xs as usize]), self.ref_seq_elem(self.adt_args[ys as usize]))
                    && l.1 != r.1
                {
                    self.unify(l.0, r.0);
                    return;
                }
                self.unify(a, b)
            }
        }
    }

    /// A shared reference to a slice or an array: its element, and whether it is the array's
    fn ref_seq_elem(&mut self, v: u32) -> Option<(u32, bool)> {
        let v = self.find(v);
        let Some(Shape::Ref(false, inner)) = self.shape[v as usize] else { return None };
        let inner = self.find(inner);
        match self.shape[inner as usize] {
            Some(Shape::Slc(e)) => Some((e, false)),
            Some(Shape::Arr(e, _)) => Some((e, true)),
            _ => None,
        }
    }

    /// 要素の型: 片方がまだ決まっていなければ単一化する (整数・浮動小数のリテラルを相手の型にする)
    pub fn elem_hint(&mut self, x: u32, y: u32) {
        let (fx, fy) = (self.find(x), self.find(y));
        // Sequence equality also constrains literals in nested arrays. Keep
        // the array types independent, since their elements may implement
        // cross-type equality.
        if let (Some(Shape::Arr(a, m)), Some(Shape::Arr(b, n))) = (self.shape[fx as usize], self.shape[fy as usize]) {
            if m == n {
                self.elem_hint(a, b);
            }
            return;
        }
        // (数のリテラルだけ: 要素の型がまだ決まっていない Vec と文字列の配列は単一化しない)
        let lit = |s: &Self, v: u32| s.shape[v as usize].is_none() && (s.int_lit[v as usize] || s.float_lit[v as usize]);
        if lit(self, fx) || lit(self, fy) {
            self.unify(x, y);
        }
    }

    /// 型変数 v が t の形の中に現れるか (単一化で無限の型を作らないため)。形は共有された部分を持つ (DAG) ので、
    /// 見た型変数に印を付けて 1 度だけ辿る (印は世代の番号で、毎回消さない)
    pub(crate) fn occurs(&mut self, v: u32, t: u32, _depth: u32) -> bool {
        self.occ_gen = self.occ_gen.wrapping_add(1);
        if self.occ_gen == 0 {
            self.occ_mark.iter_mut().for_each(|m| *m = 0);
            self.occ_gen = 1;
        }
        let g = self.occ_gen;
        let mut stack = vec![t];
        while let Some(t) = stack.pop() {
            let t = self.find(t);
            if t == v {
                return true;
            }
            let ti = t as usize;
            if self.occ_mark.len() <= ti {
                self.occ_mark.resize(self.shape.len().max(ti + 1), 0);
            }
            if self.occ_mark[ti] == g {
                continue;
            }
            self.occ_mark[ti] = g;
            match self.shape[ti] {
                Some(Shape::Ref(_, i) | Shape::Arr(i, _) | Shape::Slc(i) | Shape::Ptr(_, i) | Shape::Bx(i)) => stack.push(i),
                Some(Shape::Adt(_, st, n)) => stack.extend_from_slice(&self.adt_args[st as usize..(st + n) as usize]),
                Some(Shape::Clo(st, n) | Shape::Fnp(st, n, _)) => stack.extend_from_slice(&self.adt_args[st as usize..(st + n + 1) as usize]),
                _ => {}
            }
        }
        false
    }

    fn is_closure_var(&mut self, v: u32) -> bool {
        let r = self.find(v);
        matches!(self.shape[r as usize], Some(Shape::Clo(..)))
    }

    fn can_infer_array_length(&mut self, generic_elem: u32, concrete_elem: u32) -> bool {
        let elem = self.find(concrete_elem) as usize;
        self.int_lit[elem] || self.float_lit[elem] || self.resolve(generic_elem).is_some()
    }

    /// The pointee to which a concrete Box can unsize. Keep both boxes' identities
    /// and use the object's associated types to constrain the concrete pointee.
    pub(crate) fn box_object_target(&mut self, x: u32, y: u32) -> Option<u32> {
        let (xr, yr) = (self.find(x), self.find(y));
        let (target, source, bound) = match (self.shape[xr as usize], self.shape[yr as usize]) {
            (Some(Shape::Known(Ty::Dyn(_))), Some(Shape::Known(Ty::Dyn(_)))) => return None,
            (Some(Shape::Known(Ty::Dyn(bound))), _) => (x, yr, bound),
            (_, Some(Shape::Known(Ty::Dyn(bound)))) => (y, xr, bound),
            _ => return None,
        };
        // An explicitly unknown pointee can itself be the trait object. A
        // deferred expression, such as an async block, still needs its own type.
        let source_index = source as usize;
        if self.shape[source_index].is_none() && !self.int_lit[source_index] && !self.float_lit[source_index]
            && (0..self.boxed_holes.len()).any(|i| self.find(self.boxed_holes[i]) == source)
        {
            return None;
        }
        if matches!(self.shape[source as usize], Some(Shape::Clo(..))) {
            self.unify(source, target);
        }
        self.object_bindings(source, bound, target);
        Some(target)
    }

    /// A value coerced to a trait object that writes associated type bindings (`dyn Iterator<Item = &Path>`): the
    /// value's own associated types are those, so a closure whose output they are is typed by them
    /// (`&mut v.iter().map(AsRef::as_ref)` for a `&mut dyn Iterator<Item = &Path>`)
    fn object_bindings(&mut self, source: u32, bound: &'static str, object: u32) {
        let r = self.find(source);
        if matches!(self.shape[r as usize], None | Some(Shape::Adt(..))) {
            self.dyn_hints.push((source, bound, object));
        }
        let bound = crate::types::dyn_autos(bound).0;
        self.hint_object_callable(source, bound, object);
        if let Some((tr, _)) = bound.split_once('<').filter(|_| bound.contains('=')) {
            let tr = tr.trim();
            let tr = tr.path_tail().unwrap_or(tr);
            if self.prog.trait_ngen.get(tr) == Some(&1) && !self.known_in_full(source, 0) {
                for (name, syn) in crate::ast_summary::assoc_bindings(bound) {
                    // (a binding of a supertrait's associated type is the value's projection on that supertrait:
                    // `Box<dyn DoubleEndedIterator<Item = isize>>` types a `vec![1, 2]`'s `<IntoIter<_> as
                    // Iterator>::Item`)
                    let owner = self.prog.object_binding_owner(tr, &name)
                        .filter(|o| *o != tr && self.prog.trait_ngen.get(*o) == Some(&1)).unwrap_or(tr);
                    let name = format!("{}{owner}:{name}", crate::ast_types::TRAIT_ASSOC);
                    if let Ok(want) = self.prog.resolve_g(&syn, &[])
                        && let Some(found) = self.assoc_var(source, &name)
                    {
                        let expected = self.known(want);
                        self.unify(found, expected);
                    }
                }
            }
        }
    }

    /// An object binding can determine a callable's output through the only
    /// compatible associated type impl for the concrete pointee.
    #[cold]
    fn hint_object_callable(&mut self, source: u32, bound: &'static str, target: u32) {
        let prog = self.prog;
        if prog.assoc_param_fn_bounds.is_empty() || !bound.contains('=') {
            return;
        }
        let root = self.find(source);
        let Some(Shape::Adt(_, start, len)) = self.shape[root as usize] else { return };
        let variables = self.adt_vars_of(start, len);
        if !variables.into_iter().any(|var| {
            let var = self.find(var);
            matches!(self.shape[var as usize], Some(Shape::Clo(..) | Shape::Fnp(..)))
        }) || self.known_in_full(root, 0) {
            return;
        }
        let Some(object @ Ty::Dyn(bound)) = self.resolve_object_binding_parameters(bound, target) else { return };
        let principal = crate::traits::trait_name(bound);
        for (member, _) in crate::ast_summary::assoc_bindings(bound) {
            let Some(owner) = prog.object_binding_owner(principal, &member) else { continue };
            let Ok(Some((arguments, bindings))) = prog.object_trait_reference(object, bound, owner) else { continue };
            let Some(expected) = bindings.into_iter().find_map(|(name, value)| {
                (name.as_deref() == Some(member.as_str()) && !prog.has_param(value)).then_some(value)
            }) else { continue };
            let arguments: Vec<_> = arguments.into_iter().map(|ty| self.known(ty)).collect();
            let mut candidate = None;
            for (index, def) in prog.assocs.iter().enumerate() {
                if def.trait_name != owner || def.name != member || def.ngat != 0 {
                    continue;
                }
                let mut fit = ImplFit::default();
                if !self.fits_in(root, def.self_ty, 0, &mut fit) {
                    continue;
                }
                let Some(patterns) = def.trait_args.as_ref() else {
                    candidate = None;
                    break;
                };
                if patterns.len() != arguments.len()
                    || !arguments.iter().zip(patterns).all(|(&var, &ty)| self.fits_in(var, ty, 0, &mut fit))
                {
                    continue;
                }
                if candidate.is_some() {
                    candidate = None;
                    break;
                }
                candidate = Some((index as u32, def, fit.params));
            }
            let Some((index, def, solution)) = candidate else { continue };
            let Ty::Param(output) = def.value else { continue };
            if !matches!(def.self_ty, Ty::Struct(_)) || solution.get(output as usize).is_some_and(|s| !s.is_empty()) {
                continue;
            }
            let Some(bounds) = prog.assoc_param_fn_bounds.get(&index) else { continue };
            for (input, params, result) in bounds {
                let (Some(params), Some([FitBind::Var(input)])) =
                    (params, solution.get(*input as usize).map(Vec::as_slice)) else { continue };
                if *result == def.value && let Some((_, output)) = self.callable(*input, params.len()) {
                    let expected = self.known(expected);
                    self.unify(output, expected);
                }
            }
        }
    }

    fn resolve_object_binding_parameters(&mut self, bound: &'static str, target: u32) -> Option<Ty> {
        let object = Ty::Dyn(crate::types::intern_str(bound));
        if !self.prog.has_param(object) {
            return Some(object);
        }
        let target = self.find(target);
        let index = (0..self.dyn_object_params.len()).find(|&i| {
            let (owner, written, _) = &self.dyn_object_params[i];
            let (owner, written) = (*owner, *written);
            crate::types::dyn_autos(written).0 == bound && self.find(owner) == target
        })?;
        let variables = self.dyn_object_params[index].2.clone();
        let mut types = Vec::new();
        for (index, variable) in variables {
            if !self.known_in_full(variable, 0) {
                return None;
            }
            let ty = self.resolve(variable)?;
            let index = index as usize;
            types.resize(types.len().max(index + 1), Ty::Param(crate::program::HOLE));
            types[index] = ty;
        }
        let object = self.prog.subst(object, &types);
        (!self.prog.has_param(object)).then_some(object)
    }

    pub(crate) fn unify_assigned(&mut self, target: u32, source: u32) {
        let (target, source) = (self.find(target), self.find(source));
        // Assignment of Some(&Box<T>) to an Option<&T> can coerce the
        // constructor argument. Linking the containers first would change
        // the inferred destination to Option<&Box<T>> at its earlier uses.
        if let (Some(Shape::Adt(a, left, count)), Some(Shape::Adt(b, right, n))) =
            (self.shape[target as usize], self.shape[source as usize])
            && a == b && count == n
        {
            for index in 0..count {
                let dest = self.find(self.adt_args[(left + index) as usize]);
                let src = self.find(self.adt_args[(right + index) as usize]);
                let (Some(Shape::Ref(false, to)), Some(Shape::Ref(_, from))) =
                    (self.shape[dest as usize], self.shape[src as usize]) else { continue };
                let from = self.find(from);
                if let Some(Shape::Bx(inner)) = self.shape[from as usize]
                    && let Some(expected) = self.resolve(to)
                    && self.resolve(inner) == Some(expected)
                {
                    // Keep constraints on the other parameters (e.g. Result's E).
                    for i in 0..count {
                        self.unify(self.adt_args[(left + i) as usize], self.adt_args[(right + i) as usize]);
                    }
                    return;
                }
            }
        }
        if !self.coerce_object_reference(target, source) {
            self.unify_roots(target, source);
        }
    }

    pub(crate) fn unify_argument(&mut self, source: u32, target: u32) {
        let (source, target) = (self.find(source), self.find(target));
        if !self.coerce_object_reference(target, source) {
            self.unify_roots(source, target);
        }
    }

    /// Preserve the type of a concrete reference at its other uses when it
    /// unsizes to a trait object. Both arguments are roots.
    fn coerce_object_reference(&mut self, destination: u32, value: u32) -> bool {
        if let (Some(Shape::Ref(_, to)), Some(Shape::Ref(_, from))) =
            (self.shape[destination as usize], self.shape[value as usize])
        {
            let to = self.find(to);
            let from = self.find(from);
            match (self.shape[to as usize], self.shape[from as usize]) {
                (Some(Shape::Known(Ty::Dyn(target))), Some(Shape::Known(Ty::Dyn(source)))) => {
                    // An elided lifetime on a trait argument does not replace
                    // the explicit lifetimes on the object supplied by the caller.
                    let (formal, target_send, target_sync) = crate::types::dyn_autos(target);
                    let (actual, send, sync) = crate::types::dyn_autos(source);
                    if (target_send, target_sync) == (send, sync)
                        && let Some(args) = actual.strip_prefix(formal)
                            .and_then(|s| s.trim().strip_prefix('<')?.strip_suffix('>'))
                        && args.split(',').all(|arg| {
                            arg.trim().strip_prefix('\'').is_some_and(|name| {
                                !name.is_empty() && name.chars().all(|c| c == '_' || c.is_alphanumeric())
                            })
                        })
                    {
                        return true;
                    }
                }
                (Some(Shape::Known(Ty::Dyn(bound))), Some(actual)) => {
                    if matches!(actual, Shape::Clo(..)) {
                        self.unify(to, from);
                    } else {
                        self.object_bindings(from, bound, to);
                    }
                    return true;
                }
                (Some(_), Some(Shape::Known(Ty::Dyn(_)))) => return true,
                _ => {}
            }
        }
        false
    }

    pub fn unify(&mut self, a: u32, b: u32) {
        let (a, b) = (self.find(a), self.find(b));
        self.unify_roots(a, b);
    }

    fn unify_roots(&mut self, a: u32, b: u32) {
        if a == b {
            return;
        }
        match (self.shape[a as usize], self.shape[b as usize]) {
            (Some(Shape::Known(Ty::Never)), _) | (_, Some(Shape::Known(Ty::Never))) => {}
            // (出現検査: `f = Box::new(f)` の f を `Box<f>` にはしない (無限の型)。決まらないまま残す)
            // (an integer literal's type and a float literal's: no one type, `let mut x = 2; x = 5.0;` is a mismatch
            // at the assignment)
            (None, None) if (self.int_lit[a as usize] && self.float_lit[b as usize]) || (self.float_lit[a as usize] && self.int_lit[b as usize]) => {}
            // A unit-valued branch cannot settle the type of a numeric literal
            // in another branch, including a literal flowing through a pattern.
            (None, other) | (other, None) => {
                let (var, ty) = if self.shape[a as usize].is_none() { (a, b) } else { (b, a) };
                if matches!(other, Some(Shape::Known(Ty::Unit))) && (self.int_lit[var as usize] || self.float_lit[var as usize]) {
                    return;
                }
                if self.occurs(var, ty, 0) {
                    self.recursive_assignment.get_or_insert((var, ty));
                } else {
                    self.link(var, ty);
                }
            }
            (Some(Shape::Ref(ma, x)), Some(Shape::Ref(mb, y))) => {
                // `&T` と `&dyn Trait`: 強制変換なので中身は単一化せず、dyn の方を代表にする
                let is_dyn = |s: &mut Self, v: u32| {
                    let r = s.find(v);
                    matches!(s.shape[r as usize], Some(Shape::Known(Ty::Dyn(_))))
                };
                let is_clo = |s: &mut Self, v: u32| {
                    let r = s.find(v);
                    matches!(s.shape[r as usize], Some(Shape::Clo(..)))
                };
                let bound_of = |s: &mut Self, v: u32| {
                    let r = s.find(v);
                    match s.shape[r as usize] {
                        Some(Shape::Known(Ty::Dyn(bound))) => Some(bound),
                        _ => None,
                    }
                };
                match (is_dyn(self, x), is_dyn(self, y)) {
                    (true, false) => {
                        self.link(b, a);
                        // `&|x| ..` を `&dyn Fn(A) -> B` に: クロージャの引数・戻り値は決まる
                        if is_clo(self, y) {
                            self.unify(x, y);
                        } else if let Some(bound) = bound_of(self, x) {
                            self.object_bindings(y, bound, x);
                        }
                    }
                    (false, true) => {
                        self.link(a, b);
                        if is_clo(self, x) {
                            self.unify(x, y);
                        } else if let Some(bound) = bound_of(self, y) {
                            self.object_bindings(x, bound, y);
                        }
                    }
                    _ => {
                        // (`&Vec<T>` / `&[T; N]` と `&[T]` は強制変換で渡すだけ: 参照どうしは同じ型にしない。
                        //  つなぐとクロージャがキャプチャした `v: &Vec<T>` が `&[T]` になってしまう)
                        let slc = |s: &mut Self, v: u32| {
                            let r = s.find(v);
                            matches!(s.shape[r as usize], Some(Shape::Slc(_)))
                        };
                        let seqish = |s: &mut Self, v: u32| {
                            let r = s.find(v);
                            match s.shape[r as usize] {
                                Some(Shape::Arr(..)) => true,
                                Some(Shape::Adt(b, _, 1)) => s.is_vec(b),
                                Some(Shape::Known(Ty::Struct(sid))) => s.is_vec(s.prog.base_of(sid)),
                                _ => false,
                            }
                        };
                        // (`&String` を `&str` に渡すのも同じ)
                        let is_str = |s: &mut Self, v: u32| {
                            let r = s.find(v);
                            matches!(s.shape[r as usize], Some(Shape::Known(Ty::Str)))
                        };
                        let is_string = |s: &mut Self, v: u32| {
                            let r = s.find(v);
                            matches!(s.shape[r as usize], Some(Shape::Known(Ty::Struct(sid)))
                                if s.prog.structs[sid as usize].base.is_none() && s.prog.structs[sid as usize].name == "String")
                        };
                        let coerce = self.unsize_pair(x, y)
                            || (slc(self, x) && seqish(self, y))
                            || (slc(self, y) && seqish(self, x))
                            || (is_str(self, x) && is_string(self, y))
                            || (is_str(self, y) && is_string(self, x));
                        // (`&Box<T>` を `&T` に: 中身の T どうしを単一化する。参照どうしはつながない)
                        let bx = |s: &mut Self, v: u32| {
                            let r = s.find(v);
                            match s.shape[r as usize] {
                                Some(Shape::Bx(i)) => Some(i),
                                _ => None,
                            }
                        };
                        let known_non_box = |s: &mut Self, v: u32| {
                            let r = s.find(v);
                            matches!(s.shape[r as usize], Some(Shape::Adt(..)))
                                || matches!(s.shape[r as usize], Some(Shape::Known(t)) if !matches!(t, Ty::Box(_)))
                        };
                        if let (Some(i), true) = (bx(self, x), known_non_box(self, y)) {
                            self.unify(i, y);
                            return;
                        }
                        if let (Some(i), true) = (bx(self, y), known_non_box(self, x)) {
                            self.unify(x, i);
                            return;
                        }
                        // (`&&T` を `&T` に、`&&&u8` を `&&u8` に (deref の強制変換): 参照の深さが違えば参照どうしは
                        //  つながず、最も内側の T どうしを単一化する。つなぐと、`let c = &v[0]; c` (v: Vec<&str>、
                        //  `&str` を返す) の c が `&str` になる。深さは、参照でない分かった形で終わるときだけ数える)
                        let depth = |s: &mut Self, v: u32| -> Option<(u32, u32)> {
                            let (mut v, mut d) = (v, 0u32);
                            loop {
                                let r = s.find(v);
                                match s.shape[r as usize] {
                                    Some(Shape::Ref(_, i)) if d < 16 => {
                                        v = i;
                                        d += 1;
                                    }
                                    Some(Shape::Ref(..)) | None => return None,
                                    Some(_) => return Some((d, v)),
                                }
                            }
                        };
                        if !coerce {
                            if let (Some((dx, ix)), Some((dy, iy))) = (depth(self, x), depth(self, y)) {
                                if dx != dy {
                                    self.unify(ix, iy);
                                    return;
                                }
                            }
                        }
                        // (`&Arc<T>` to `&T`, a struct's `&W` to what it derefs to: a deref coercion between two different
                        //  structs (or a mismatch, which the lowering reports), not one type. Linked, a local passed to both
                        //  takes the type of the last call's parameter: `let h = &a; take(h); use_h(h);` with a: Arc<Handle>,
                        //  `take(&Arc<Handle>)` and `use_h(&Handle)` gave h `&Handle` (tokio's `CurrentThread::shutdown`, #743))
                        let base = |s: &mut Self, v: u32| -> Option<u32> {
                            let r = s.find(v);
                            match s.shape[r as usize] {
                                Some(Shape::Adt(b, _, _)) => Some(b),
                                Some(Shape::Known(Ty::Struct(sid))) => Some(s.prog.base_of(sid)),
                                _ => None,
                            }
                        };
                        if !coerce && let (Some(bx), Some(by)) = (base(self, x), base(self, y)) && bx != by {
                            return;
                        }
                        // (a struct's `&W` to the sequence it derefs to, `take(source)` with `source: &BigDigits` and
                        //  `take(&[u64])` (num-bigint): the same deref coercion; linked, `source.clone()` elsewhere in the
                        //  fn is the slice reference's clone. Not an array: `&[] > &vec` is a comparison of one type, an error)
                        let seq = |s: &mut Self, v: u32| {
                            let r = s.find(v);
                            matches!(s.shape[r as usize], Some(Shape::Slc(_) | Shape::Known(Ty::Str)))
                        };
                        if !coerce && ((base(self, x).is_some() && seq(self, y)) || (base(self, y).is_some() && seq(self, x))) {
                            // The references stay distinct, but a known Deref
                            // target [T] can determine the callee's slice element.
                            let (wrapper, slice) = if seq(self, y) { (x, y) } else { (y, x) };
                            let slice = self.find(slice);
                            if let Some(Shape::Slc(element)) = self.shape[slice as usize]
                                && !self.known_in_full(element, 0)
                                && let Some(ty) = self.resolve(wrapper)
                                && let Some(Ty::Slice(target)) = self.prog.own_deref_target(ty)
                                && !self.prog.has_param(*target)
                            {
                                let item = self.known(*target);
                                self.unify(element, item);
                            }
                            return;
                        }
                        // (`&RefCell<Max>` and `&RefCell<Sum>`, each coerced to a `&RefCell<dyn Obs>`: not one type)
                        if !coerce && self.tail_clash(x, y, 0) {
                            return;
                        }
                        // (`&mut T` を `&T` に渡すのも強制変換: つなぐと、`let x = &mut v; f(x);` (f が `&T` を取る) の
                        //  x が `&T` になり、後の `*x = ..` を `&` 越しの書き込みとしてしまう)
                        if !coerce && ma == mb {
                            self.link(a, b);
                        }
                        self.unify(x, y);
                    }
                }
            }
            // An array of callback objects equates their result holes.
            // Each closure can determine different parameters of the result.
            (Some(Shape::Known(Ty::Dyn(x))), Some(Shape::Known(Ty::Dyn(y))))
                if x == y && Self::open_callable_result(x) => {
                if let Some((st, n)) = self.dyn_signature_vars(a) {
                    self.dyn_fn_unify(b, st, n);
                }
                self.link(a, b);
            }
            (Some(Shape::Known(x)), Some(Shape::Known(y))) if x == y => {
                self.link(a, b);
            }
            // A generic callback used before a later assignment can still
            // acquire its signature from the concrete destination.
            (Some(Shape::Known(Ty::Dyn(x))), Some(Shape::Known(Ty::Dyn(y))))
                if !self.dyn_fn_args.is_empty()
                    && matches!(x.split_once('(').map(|p| p.0.trim()), Some("Fn" | "FnMut" | "FnOnce"))
                    && x.split_once('(').map(|p| p.0.trim()) == y.split_once('(').map(|p| p.0.trim()) =>
            {
                let (generic, concrete, name) = if self.prog.has_param(Ty::Dyn(x)) { (a, b, y) } else { (b, a, x) };
                let (_, send_x, sync_x) = crate::types::dyn_autos(x);
                let (_, send_y, sync_y) = crate::types::dyn_autos(y);
                if (send_x, sync_x) == (send_y, sync_y) && !self.prog.has_param(Ty::Dyn(name))
                    && let Some((start, n)) = self.dyn_signature_vars(generic)
                    && let Some((params, ret)) = self.closure_sig(Ty::Dyn(name))
                    && params.len() == n as usize
                    && params.iter().chain([&ret]).enumerate().all(|(i, &ty)| {
                        self.fit_compat(FitBind::Var(self.adt_args[start as usize + i]), FitBind::Ty(ty), 0)
                    })
                {
                    for (i, ty) in params.into_iter().chain([ret]).enumerate() {
                        let known = self.known(ty);
                        self.unify(self.adt_args[start as usize + i], known);
                    }
                    self.link(generic, concrete);
                }
            }
            // (a callee's `dyn clam<A>` given a `dyn clam<isize>`: A is isize, `f(d, c.x)` with `fn f<A>(x: Box<dyn
            // clam<A>>, a: A)` then types the literal of c.x)
            (Some(Shape::Known(Ty::Dyn(_))), Some(Shape::Known(Ty::Dyn(_)))) if !self.dyn_args.is_empty() => self.dyn_args_unify(a, b),
            // (an array whose length is a callee's const parameter (len_vars): the other's length is that parameter's)
            // (not an untyped closure's array, as below: `[|s| s.len()]` for `[F; N]` gives E0282)
            (Some(Shape::Arr(x, n)), Some(Shape::Arr(y, m)))
                if !self.len_vars.is_empty() && (self.len_vars.contains_key(&a) || self.len_vars.contains_key(&b)) && !self.is_closure_var(x) && !self.is_closure_var(y) =>
            {
                let (la, lb) = (self.len_vars.get(&a).copied(), self.len_vars.get(&b).copied());
                match (la, lb) {
                    (Some(p), Some(q)) => {
                        self.link(a, b);
                        self.unify(p, q);
                    }
                    (Some(p), None) => {
                        self.link(a, b);
                        let k = self.known(Ty::Array(intern(Ty::Unit), m));
                        self.unify(p, k);
                    }
                    (None, Some(q)) => {
                        self.link(b, a);
                        let k = self.known(Ty::Array(intern(Ty::Unit), n));
                        self.unify(q, k);
                    }
                    (None, None) => unreachable!(),
                }
                self.unify(x, y);
            }
            (Some(Shape::Arr(x, n)), Some(Shape::Arr(y, m))) if n == m => {
                self.link(a, b);
                self.unify(x, y);
            }
            // `[T; N]` can take the length of a concrete array whose unsuffixed numeric elements get their type from
            // a later argument (libc's `replace_array_items([0; N], values, start)`). An untyped closure still cannot
            // get its signature through `[F; N]` (`[|s| s.len()]` for `F: FnOnce(&str) -> usize` gives E0282).
            (Some(Shape::Arr(x, n)), Some(Shape::Arr(y, m)))
                if (n >= crate::types::CONST_LEN_BASE && m < crate::types::CONST_LEN_BASE && self.can_infer_array_length(x, y))
                    || (m >= crate::types::CONST_LEN_BASE && n < crate::types::CONST_LEN_BASE && self.can_infer_array_length(y, x)) =>
            {
                if n >= crate::types::CONST_LEN_BASE {
                    self.link(a, b);
                } else {
                    self.link(b, a);
                }
                self.unify(x, y);
            }
            // (`*mut T` meeting `*const T`: a coercion, not one type (`ptr: begin` with `let begin = v.as_mut_ptr()` and
            // a field `*const T`, allocator-api2's `Vec::into_iter`, then `NonNull::new_unchecked(begin)`): their
            // pointees are one)
            (Some(Shape::Ptr(m1, x)), Some(Shape::Ptr(m2, y))) if m1 != m2 => self.unify(x, y),
            (Some(Shape::Bx(x)), Some(Shape::Bx(y))) if self.box_object_target(x, y).is_some() => {}
            // (`Box<RefCell<Max>>` and `Box<RefCell<Sum>>`, the branches of an `if` whose value is a `Box<RefCell<dyn
            // Obs>>`, each coerced: not one type)
            // Different concrete boxes may coerce separately to one trait
            // object. Linking them would also change the return types of
            // closures that allocated those boxes.
            (Some(Shape::Bx(x)), Some(Shape::Bx(y))) if self.box_payload_clash(x, y) => {}
            (Some(Shape::Slc(x)), Some(Shape::Slc(y)))
            | (Some(Shape::Bx(x)), Some(Shape::Bx(y)))
            | (Some(Shape::Ptr(_, x)), Some(Shape::Ptr(_, y))) => {
                // (`Box<S<[T; N]>>` to `Box<S<[T]>>`: a coercion, not one type)
                if !self.unsize_pair(x, y) {
                    self.link(a, b);
                }
                self.unify(x, y);
            }
            // (two instances of one struct that may have an unsized tail, with arguments known to differ
            // (`[&Foo<u8>, &Foo<u64>]` as `[&Foo<dyn Tr>; 2]`, each coerced): not one type, nothing to unify)
            // (or with an argument known to differ, whatever the struct (`let foo = Foo(1u8); takes_foo(foo);` with
            // `fn takes_foo(_: Foo<i32>)`): the value keeps the type it was made with, and the mismatch is the use's,
            // where rustc reports it)
            (Some(Shape::Adt(x, s1, l1)), Some(Shape::Adt(y, s2, l2))) if x == y => {
                // (two instances of one struct that may have an unsized tail, with arguments known to differ
                // (`[&Foo<u8>, &Foo<u64>]` as `[&Foo<dyn Tr>; 2]`, each coerced): not one type, nothing to unify. Or
                // of any struct, with an argument certainly another type (`let foo = Foo(1u8); takes_foo(foo);` with
                // `fn takes_foo(_: Foo<i32>)`): the value keeps the type it was made with, and the mismatch is the
                // use's, where rustc reports it)
                if self.adt_args_clash(x, s1, s2, l1.min(l2)) {
                    return;
                }
                // (`S<[T; N]>` passed as `S<[T]>` (a coercion, a struct with an unsized tail): not one type, only
                // the arguments are unified (an array's element with the slice's))
                if !self.unsize_pair(a, b) {
                    self.link(a, b);
                }
                for (p, q) in self
                    .adt_vars_of(s1, l1)
                    .into_iter()
                    .zip(self.adt_vars_of(s2, l2))
                {
                    self.unify(p, q);
                }
            }
            (Some(Shape::Adt(x, st, l)), Some(Shape::Known(Ty::Struct(i))))
            | (Some(Shape::Known(Ty::Struct(i))), Some(Shape::Adt(x, st, l)))
                if self.prog.base_of(i) == x =>
            {
                // (an argument already known to be another type (`let foo = Foo(1u8); takes_foo(foo);` with
                // `fn takes_foo(_: Foo<i32>)`): no one type. The value keeps the type it was made with, and the
                // mismatch is the use's, where rustc reports it)
                if !Ty::Struct(i).is_dst_struct() && self.written == 0 {
                    let prog = self.prog;
                    for (j, &t) in prog.structs[i as usize].args.iter().enumerate().take(l as usize) {
                        let r = self.find(self.adt_args[st as usize + j]);
                        if self.arg_clash((self.shape[r as usize], self.int_lit[r as usize]), (Some(Shape::Known(t)), false)) {
                            return;
                        }
                    }
                }
                // (`Rc::new(W { n: 1, t: A(5) })` where an `Rc<W<dyn Tr>>` is expected: a pointer to the sized W, which
                // coerces to one to the W with the unsized tail (CoerceUnsized), not one type. The value keeps the type
                // it was made with, and the coercion is the use's)
                if !Ty::Struct(i).is_dst_struct() && let Some(may) = self.prog.unsized_params.get(&x) {
                    let prog = self.prog;
                    let mut coerced = None;
                    // (std's Rc and Arc, pointers to the value: not a program's struct holding it, which does not coerce
                    // to one of an object, wasm-bindgen's `OwnedClosure::<T, U>(data.unsize())` of a
                    // `struct OwnedClosure<T: ?Sized, const U: bool>(Box<T>)`)
                    let pointer = prog.struct_item.get(x as usize).is_some_and(|&item| item >= prog.prelude_from)
                        && matches!(crate::prelude::unrenamed(&prog.structs[x as usize].name), "Rc" | "Arc");
                    for (j, &t) in prog.structs[i as usize].args.iter().enumerate().take(l as usize) {
                        // (and to an object, `Arc<A>` where an `Arc<dyn Tr>` is expected, as a Box's (box_object_target):
                        // the value keeps its type, opentelemetry_sdk's `Self { measure: inst.clone(), collect: inst }`
                        // of an `Arc<A>` that two objects take. Not an argument nothing has typed yet, a signature's
                        // `&Arc<T>` given an `Arc<dyn Tr>`, whose T is the object)
                        if pointer && matches!(t, Ty::Dyn(_)) && may.contains(&j) {
                            let k = self.known(t);
                            let arg = self.adt_args[st as usize + j];
                            let r = self.find(arg) as usize;
                            if (self.shape[r].is_some() || self.int_lit[r] || self.float_lit[r]) && self.box_object_target(arg, k).is_some() {
                                coerced = Some(j);
                                break;
                            }
                            continue;
                        }
                        if t.is_dst_struct() && may.contains(&j) {
                            let k = self.known(t);
                            let arg = self.adt_args[st as usize + j];
                            if self.unsize_pair(arg, k) {
                                // (the pointee's own arguments as for a coercion: a slice tail's element is the
                                // array's (`Rc::new(RefCell::new([1, 2]))` as an `Rc<RefCell<[u32]>>`), an object
                                // tail any type)
                                self.unify(arg, k);
                                coerced = Some(j);
                                break;
                            }
                        }
                    }
                    if let Some(c) = coerced {
                        // (the other arguments are one type's, as a coercion needs: `P<A, W<u16, S>>` to
                        // `P<u8, W<u16, dyn Obs>>` gives A)
                        for (j, &t) in prog.structs[i as usize].args.iter().enumerate().take(l as usize) {
                            if j != c {
                                let k = self.known(t);
                                let arg = self.adt_args[st as usize + j];
                                self.unify(arg, k);
                            }
                        }
                        return;
                    }
                }
                // 具体型の方を代表にする
                let (adt_root, known_root) =
                    if matches!(self.shape[a as usize], Some(Shape::Adt(..))) {
                        (a, b)
                    } else {
                        (b, a)
                    };
                // (`&S<[T; N]>` を `&S<[T]>` に渡す (強制変換): 同じ型ではないので引数だけ単一化する)
                if !Ty::Struct(i).is_dst_struct() {
                    self.link(adt_root, known_root);
                }
                let dst = Ty::Struct(i).is_dst_struct();
                let args = self.prog.structs[i as usize].args.clone();
                for (p, t) in self.adt_vars_of(st, l).into_iter().zip(args) {
                    if let (true, Ty::Slice(e)) = (dst, t) {
                        let k = self.known(*e);
                        self.unsize_elem(p, k);
                        continue;
                    }
                    // (`S<T>` to `S<dyn Tr>`: T is any type implementing Tr)
                    if let (true, Ty::Dyn(_)) = (dst, t) {
                        continue;
                    }
                    let k = self.known(t);
                    self.unify(p, k);
                }
            }
            // `&Vec<T>` を `&[T]` に渡す (強制変換): 要素の型だけ単一化する
            (Some(Shape::Slc(x)), Some(Shape::Adt(vb, st, 1)))
            | (Some(Shape::Adt(vb, st, 1)), Some(Shape::Slc(x)))
                if self.is_vec(vb) =>
            {
                let y = self.adt_args[st as usize];
                self.unify(x, y)
            }
            (Some(Shape::Slc(x)), Some(Shape::Known(Ty::Struct(sid))))
            | (Some(Shape::Known(Ty::Struct(sid))), Some(Shape::Slc(x)))
                if self.is_vec(self.prog.base_of(sid)) =>
            {
                if let Some(&a) = self.prog.structs[sid as usize].args.first() {
                    let k = self.known(a);
                    self.unify(x, k);
                }
            }
            // (`&T` to `*const T` (a coercion): the pointees are one type, the reference and the pointer are not)
            (Some(Shape::Ref(_, x)), Some(Shape::Ptr(_, y))) | (Some(Shape::Ptr(_, y)), Some(Shape::Ref(_, x))) => self.unify(x, y),
            // `&[T; N]` を `&[T]` に渡す (強制変換): 要素の型だけ単一化する
            (Some(Shape::Slc(x)), Some(Shape::Arr(y, _)))
            | (Some(Shape::Arr(y, _)), Some(Shape::Slc(x))) => self.unify(x, y),
            // (a fn pointer type with holes: one type with another such type or a fn pointer type of its arity, its
            // parameters and result each the other's; a closure coerced to it gives them too)
            (Some(Shape::Fnp(s1, n1, a1)), Some(Shape::Fnp(s2, n2, a2))) if n1 == n2 && a1 == a2 => {
                self.link(a, b);
                for i in 0..=n1 {
                    let (p, q) = (self.adt_args[(s1 + i) as usize], self.adt_args[(s2 + i) as usize]);
                    self.unify(p, q);
                }
            }
            (Some(Shape::Fnp(st, n, abi)), Some(Shape::Known(Ty::Fn(f)))) | (Some(Shape::Known(Ty::Fn(f))), Some(Shape::Fnp(st, n, abi))) if f.params.len() == n as usize && abi == f.qualifiers() => {
                let (fr, kr) = if matches!(self.shape[a as usize], Some(Shape::Fnp(..))) { (a, b) } else { (b, a) };
                self.link(fr, kr);
                for (i, &t) in f.params.iter().chain([&f.ret]).enumerate() {
                    let k = self.known(t);
                    let p = self.adt_args[st as usize + i];
                    self.unify(p, k);
                }
            }
            (Some(Shape::Fnp(s1, n1, crate::types::FnQualifiers { foreign_abi: false, .. })), Some(Shape::Clo(s2, n2))) | (Some(Shape::Clo(s2, n2)), Some(Shape::Fnp(s1, n1, crate::types::FnQualifiers { foreign_abi: false, .. }))) if n1 == n2 => {
                for i in 0..=n1 {
                    let (p, q) = (self.adt_args[(s1 + i) as usize], self.adt_args[(s2 + i) as usize]);
                    self.unify(p, q);
                }
            }
            (Some(Shape::Clo(s1, n1)), Some(Shape::Clo(s2, n2))) if n1 == n2 => {
                self.link(a, b);
                for i in 0..=n1 {
                    let (p, q) = (self.adt_args[(s1 + i) as usize], self.adt_args[(s2 + i) as usize]);
                    self.unify(p, q);
                }
            }
            (Some(Shape::Clo(st, n)), Some(Shape::Known(t)))
            | (Some(Shape::Known(t)), Some(Shape::Clo(st, n))) => {
                let (ca, ka) = if matches!(self.shape[a as usize], Some(Shape::Clo(..))) {
                    (a, b)
                } else {
                    (b, a)
                };
                if matches!(t, Ty::Dyn(_)) && !self.dyn_fn_args.is_empty() && self.dyn_fn_unify(ka, st, n) {
                    return;
                }
                // (or an object's of the program's trait for callables, not for a closure that rustc's check of its body
                // needs the parameter's type for: E0282 there)
                if let Some((ps, r)) = self.closure_sig(t).or_else(|| (!self.probing_closures.contains(&st)).then(|| self.object_closure_sig(t)).flatten()) {
                    if ps.len() == n as usize {
                        // `dyn Fn` とは同じ型ではない (強制変換されるだけ) ので要素だけ単一化する
                        // (nor a type with holes, `let g: fn(_, _) -> _ = |x, y| y;`: linked, the closure would be
                        // that type, and its parameters would not learn what a later use (`g` returned) gives)
                        if !matches!(t, Ty::Dyn(_)) && !self.prog.has_param(t) {
                            self.link(ca, ka);
                        }
                        for (i, t) in ps.into_iter().chain([r]).enumerate() {
                            let k = self.known(t);
                            let p = self.adt_args[st as usize + i];
                            self.unify(p, k);
                        }
                    }
                }
            }
            _ => {} // 矛盾は codegen で報告
        }
    }
    /// 具体型のクロージャ (struct のインスタンス / `&dyn Fn`) の引数と戻り値の型
    pub fn closure_sig(&self, t: Ty) -> Option<(Vec<Ty>, Ty)> {
        match t {
            Ty::Fn(f) => Some((f.params.clone(), f.ret)),
            Ty::Struct(sid) => {
                // (`AssertUnwindSafe<F>`: called as F, without arguments)
                if let Some(inner) = self.prog.unwind_safe_inner(t) {
                    return self.closure_sig(inner).filter(|(ps, _)| ps.is_empty());
                }
                let Some(&cid) = self.prog.closure_of_struct.get(&self.prog.base_of(sid)) else {
                    // (a type parameter's placeholder bounded by `Fn(usize) -> String` (the check of a generic fn):
                    // called as its bound, so `(0..3).map(|i| f(i))` makes the range's literals usize, as rustc's)
                    if !self.prog.is_placeholder(sid) {
                        return None;
                    }
                    let bounds = self.prog.structs[sid as usize].placeholder.as_ref()?;
                    let (_, ps, r) = bounds
                        .iter()
                        .find_map(|b| crate::ast_summary::parse_fn_bound(b))
                        .or_else(|| bounds.iter().find_map(|b| self.prog.callable_super_text(b)).and_then(|b| crate::ast_summary::parse_fn_bound(&b)))?;
                    return self.bound_sig(&ps, &r);
                };
                let args = &self.prog.structs[sid as usize].args;
                let s0 = &self.prog.sigs[cid as usize];
                Some((
                    s0.params[1..].iter().map(|&p| self.prog.subst(p, args)).collect(),
                    self.prog.subst(s0.ret, args),
                ))
            }
            Ty::Dyn(s) => {
                // (`dyn Op` of `trait Op: Fn(i64) -> i64 {}` too: a closure coerced to one takes an i64)
                let object = crate::types::dyn_autos(s).0;
                let (_, ps, r) = crate::ast_summary::parse_fn_bound(object).or_else(|| self.prog.callable_super_text(object).and_then(|b| crate::ast_summary::parse_fn_bound(&b)))?;
                self.bound_sig(&ps, &r)
            }
            _ => None,
        }
    }
    /// The (parameters, result) types a closure coerced to an object of one of the program's traits takes (from the
    /// trait's one blanket impl for callables: Program::object_closure_sig)
    #[cold]
    #[inline(never)]
    fn object_closure_sig(&self, t: Ty) -> Option<(Vec<Ty>, Ty)> {
        let Ty::Dyn(s) = t else { return None };
        self.prog.object_closure_sig(s, &|a| self.prog.resolve_env(a, self.env).ok())
    }
    /// The (parameters, result) types of an `Fn(A) -> R` bound's texts, here
    fn bound_sig(&self, ps: &[crate::types::TySyn], r: &crate::types::TySyn) -> Option<(Vec<Ty>, Ty)> {
        let ps = ps
            .iter()
            .map(|t| self.prog.resolve_env(t, self.env).ok())
            .collect::<Option<Vec<Ty>>>()?;
        let r = self.prog.resolve_env(r, self.env).ok()?;
        // (a callee's `dyn Fn(T) -> T` whose T is not given: its parameter's mark (Program::dyn_canon) is
        // the callee's, not a type here)
        if ps.iter().chain([&r]).any(|&t| self.prog.has_param(t)) {
            return None;
        }
        Some((ps, r))
    }
    /// 呼び出せる値の (引数, 戻り値) の型変数。参照は剥がす
    pub fn callable(&mut self, f: u32, n: usize) -> Option<(Vec<u32>, u32)> {
        let mut f = f;
        loop {
            let r = self.find(f);
            // (an `impl Fn(A) -> R` result whose hidden type waits for the call's type arguments: its bound's,
            // `take(2usize)(i)` of nom 7's `fn take<C, Input, Error>(count: C) -> impl Fn(Input) -> IResult<..>`)
            if self.shape[r as usize].is_none() && self.deferred_opaque.is_some() && let Some(callable) = self.opaque_callable(r, n) {
                return Some(callable);
            }
            match self.shape[r as usize] {
                Some(Shape::Ref(_, i)) | Some(Shape::Bx(i)) => f = i,
                Some(Shape::Clo(st, k) | Shape::Fnp(st, k, _)) if k as usize == n => {
                    let vs = self.adt_args[st as usize..=(st + k) as usize].to_vec();
                    return Some((vs[..n].to_vec(), vs[n]));
                }
                Some(Shape::Known(mut t)) => {
                    // (a field's `dyn Fn(T) -> T` of an instance whose T is a variable (dyn_fn_args): those variables,
                    // `(h.f)(y)` of `H { f: Box::new(|x: i64| x - 1) }` makes y an i64)
                    if matches!(t, Ty::Dyn(_)) && !self.dyn_fn_args.is_empty()
                        && let Some((st, k)) = (0..self.dyn_fn_args.len()).find_map(|i| {
                            let (o, st, k) = self.dyn_fn_args[i];
                            (self.find(o) == r).then_some((st, k))
                        })
                    {
                        if k as usize != n {
                            return None;
                        }
                        let vs = self.adt_args[st as usize..=(st + k) as usize].to_vec();
                        return Some((vs[..n].to_vec(), vs[n]));
                    }
                    // Follow the same built-in pointer dereferences as a value call.
                    for _ in 0..16 {
                        t = match t {
                            Ty::Ref(_, inner) | Ty::Box(inner) => *inner,
                            t => match self.prog.rc_receiver(t) {
                                Some((_, inner)) => inner,
                                None => break,
                            },
                        };
                    }
                    let (ps, r) = self.closure_sig(t)?;
                    let ps = ps.into_iter().map(|t| self.known(t)).collect();
                    return Some((ps, self.known(r)));
                }
                // (a generic fn's closure, its type parameters still variables: what `fn equivalent_key<Q, K, V>(k: &Q)
                // -> impl Fn(&(K, V)) -> bool` gives, passed to `impl FnMut(&T) -> bool` (hashbrown), whose bound
                // then gives K and V)
                // The pointer's argument can itself still be an inference variable.
                Some(Shape::Adt(b, st, 1)) if self.prog.is_prelude_rc(b) || n == 0 && self.prog.unwind_safe == Some(b) => {
                    f = self.adt_args[st as usize];
                }
                Some(Shape::Adt(b, st, l)) => {
                    let Some(&cid) = self.prog.closure_of_struct.get(&b) else {
                        // A call through Deref<Target = dyn Fn(T)> constrains the
                        // receiver's T even before its initializer has a concrete type.
                        let d = self.prog.std_method(b, "deref")?;
                        let sig = &self.prog.sigs[d as usize];
                        let Ty::Ref(false, target @ Ty::Dyn(_)) = sig.ret else { return None };
                        if sig.impl_trait.as_deref()?.rsplit("::").next()? != "Deref" { return None; }
                        let vars = self.adt_vars_of(st, l);
                        let mut pv = Vec::with_capacity(sig.generics.len());
                        for i in 0..sig.generics.len() {
                            pv.push(Some(*vars.get(self.deref_arg(d, i as u8)?)?));
                        }
                        f = self.known_g(*target, &mut pv);
                        continue;
                    };
                    let s0 = &self.prog.sigs[cid as usize];
                    if s0.params.len() != n + 1 {
                        return None;
                    }
                    let (ps0, r0) = (s0.params[1..].to_vec(), s0.ret);
                    let mut pv: Vec<Option<u32>> = self.adt_vars_of(st, l).into_iter().map(Some).collect();
                    let ps = ps0.iter().map(|&p| self.known_g(p, &mut pv)).collect();
                    let r = self.known_g(r0, &mut pv);
                    return Some((ps, r));
                }
                None if !self.gen_fns.is_empty() => return self.gen_fn_sig(r, n),
                _ => return None,
            }
        }
    }
    /// callable of a generic fn's value (gen_fns, r its variable's root): its signature with a new variable for each
    /// type parameter, the same ones for each call through it
    #[cold]
    fn gen_fn_sig(&mut self, r: u32, n: usize) -> Option<(Vec<u32>, u32)> {
        let k = (0..self.gen_fns.len()).find(|&k| {
            let v = self.gen_fns[k].0;
            self.find(v) == r
        })?;
        if let Some((ps, rv)) = &self.gen_fns[k].2 {
            return (ps.len() == n).then(|| (ps.clone(), *rv));
        }
        let sig = &self.prog.sigs[self.gen_fns[k].1 as usize];
        if sig.params.len() != n {
            return None;
        }
        let (params, ret) = (sig.params.clone(), sig.ret);
        let mut pv = vec![None; sig.generics.len()];
        let ps: Vec<u32> = params.into_iter().map(|p| self.known_g(p, &mut pv)).collect();
        let rv = self.known_g(ret, &mut pv);
        self.gen_fns[k].2 = Some((ps.clone(), rv));
        Some((ps, rv))
    }
    /// The generic fns' values that calls through them gave all their types: the instance's fn pointer
    pub fn finish_gen_fns(&mut self) {
        self.finish_gen_fns_from(0);
    }
    pub(crate) fn finish_gen_fns_from(&mut self, start: usize) {
        let iv = self.intrinsic_vals.clone();
        let intrinsic: Vec<u32> = iv.into_iter().map(|v| self.find(v)).collect();
        for k in start..self.gen_fns.len() {
            let (v, _, Some((ps, rv))) = self.gen_fns[k].clone() else { continue };
            let r = self.find(v);
            if self.shape[r as usize].is_some() || intrinsic.contains(&r) {
                continue;
            }
            let Some(mut params) = ps.iter().map(|&p| self.resolve(p)).collect::<Option<Vec<Ty>>>() else { continue };
            let Some(ret) = self.resolve(rv) else { continue };
            // (a From fn's value, `T::from` (Infer::fn_path_value): the impl whose parameter the argument is, or the
            // reflexive one; else the fn the path names, which takes it by a coercion (`&String` as `&str`))
            let id = self.gen_fns[k].1;
            let sig = &self.prog.sigs[id as usize];
            if !sig.is_generic() && params.len() == 1 && params[0] != ret {
                let name = &self.prog.names[id as usize];
                let group = self.prog.overloads.get(name).or_else(|| self.prog.overloads.get(crate::program::overload_key(name)));
                if !group.map_or(&[id][..], Vec::as_slice).iter().any(|&c| self.prog.sigs[c as usize].params == params) {
                    params = sig.params.clone();
                }
            }
            let f = self.known(Ty::Fn(crate::types::intern_fn(crate::types::FnTy { variadic: sig.variadic, static_adt_output: sig.static_adt_output(), foreign_abi: sig.foreign_abi, is_unsafe: sig.pointer_is_unsafe(), params, ret })));
            self.unify(v, f);
        }
    }
    // An impl for a callback wrapper can expose one component of its
    // callback's future, e.g. ServiceFn<F> where F: FnMut(Request) -> Fut
    // and Fut: Future<Output = Result<Response, Error>>. Preserve the open
    // variables so the caller's Error binding reaches an async block's Ok.
    fn callback_future_projection(&mut self, base: u32, start: u32, tr: &str, args: &[Ty], name: &str) -> Option<u32> {
        let p = self.prog;
        let mut defs = p.assocs.iter().filter(|a| a.name == name && a.trait_name == tr
            && matches!(a.self_ty, Ty::Struct(s) if p.base_of(s) == base));
        let (Some(def), None) = (defs.next(), defs.next()) else {return None};
        let Ty::Struct(sid) = def.self_ty else {return None};
        let [Ty::Param(cb)] = p.structs[sid as usize].args.as_slice() else {return None};
        let Ty::Param(slot) = def.value else {return None};
        let bounds = p.assoc_callable_bounds(def);
        let (_, Some(parameters), Ty::Param(fut)) = bounds.iter().find(|(k, params, _)| k == cb && params.is_some())? else {return None};
        let (_, _, Ty::Struct(output_id)) = bounds.iter().find(|(k, params, _)| k == fut && params.is_none())? else {return None};
        let output = &p.structs[*output_id as usize];
        let index = output.args.iter().position(|&ty| ty == Ty::Param(slot))?;
        let formals = def.trait_args.as_ref()?;
        let mut sol = vec![None;def.ngen];
        if args.len() != formals.len() || !formals.iter().zip(args).all(|(&a,&b)| p.match_ty_exact(a,b,&mut sol)) {
            return None;
        }
        let callback = self.adt_args[start as usize];
        let (inputs, future) = self.callable(callback, parameters.len())?;
        let value = self.future_output_var(future)?;
        let root = self.find(value);
        let Some(Shape::Adt(actual, first, len)) = self.shape[root as usize] else {return None};
        if actual != p.base_of(*output_id) || len as usize != output.args.len() {return None;}
        let mut vars: Vec<_> = sol.into_iter().map(|ty|ty.map(|ty|self.known(ty))).collect();
        for (&parameter, input) in parameters.iter().zip(inputs) {
            let expected = self.known_g(parameter, &mut vars);
            self.unify(expected,input);
        }
        Some(self.adt_args[first as usize + index])
    }

    // A blanket impl can forward a wrapper projection through a quantified
    // reference, e.g. Service<&Target, Response = S> => MakeService<Target,
    // Service = S>. Reuse the callback projection with that reference as its
    // argument. This is an inference hint, never proof of either obligation.
    #[cold]
    fn forwarded_callback(&mut self, base: u32, start: u32, tr: &str, args: &[Ty], name: &str) -> Option<u32> {
        let p = self.prog;
        let (source, arg, member, None) = p.tdb.forwarded_reference(tr, args, name)? else { return None };
        self.callback_future_projection(base, start, source, &[arg], member)
    }

    /// The member of tr a callable has by the trait's blanket impl for them while its types are still open: the error
    /// of nom's `char('-').parse(input)`, `<F as Parser<I>>::Error` of an `impl FnMut(I) -> IResult<I, char, E>`, is
    /// that E
    #[cold]
    fn callable_projection(&mut self, receiver: u32, tr: &str, args: &[u32], member: &str) -> Option<u32> {
        let prog = self.prog;
        let (signature, formals, value) = prog.tdb.callable_member(tr, args.len(), member)?;
        let root = self.find(receiver);
        match self.shape[root as usize] {
            None | Some(Shape::Clo(..) | Shape::Fnp(..)) => {}
            Some(Shape::Adt(base, ..)) if prog.is_closure(base) => {}
            _ => return None,
        }
        let (inputs, output) = self.callable(receiver, signature.params.len())?;
        let mut vars = vec![];
        let formals = formals.iter().chain(&signature.params).chain([&signature.ret]);
        for (&formal, actual) in formals.zip(args.iter().copied().chain(inputs).chain([output])) {
            let formal = self.known_g(formal, &mut vars);
            self.unify(formal, actual);
        }
        Some(self.known_g(value, &mut vars))
    }

    // For an unambiguous impl of the form Trait<A> for Wrapper<B>, the
    // untyped closure inside A need not be materialized as a concrete Ty.
    #[cold]
    fn open_trait_projection(&mut self, receiver: u32, tr: &str, args: &[u32], name: &str) -> Option<u32> {
        let p = self.prog;
        let root = self.find(receiver);
        let Shape::Adt(base, start, len) = self.shape[root as usize]? else { return None };
        let [clause] = p.tdb.clauses.get(tr)?.as_slice() else { return None };
        let Ty::Struct(sid) = clause.self_ty? else { return None };
        if p.base_of(sid) != base || !clause.body.is_empty() { return None }
        let outer = &p.structs[sid as usize].args;
        let inner = clause.args.as_deref()?;
        if len as usize != outer.len() || inner.len() != args.len() { return None }
        let mut vars = vec![None; clause.n];
        let actual = self.adt_vars_of(start, len);
        for (formal, &var) in outer.iter().chain(inner).zip(actual.iter().chain(args)) {
            let Ty::Param(k) = formal else { return None };
            if vars.get_mut(*k as usize)?.replace(var).is_some() { return None; }
        }
        let (_, value) = clause.assocs.iter().find(|(n, _)| n == name)?;
        if vars.contains(&None) { return None; }
        Some(self.known_g(*value, &mut vars))
    }

    /// Keep unresolved receiver arguments rigid while matching the impl, then
    /// reconnect the selected associated type to their inference variables.
    pub(crate) fn projection_var(&mut self, var: u32, tr: &str, trait_args: &[Ty], name: &str) -> Option<u32> {
        let root = self.find(var);
        // Keep the interior variables of a partially inferred receiver.
        // Lowering its arguments to opaque parameters would sever the link
        // through a forwarded projection such as Chain<L, R>::Input.
        if trait_args.is_empty() && (self.prog.user_traits.contains(tr) || tr == "Iterator" && name == "Item")
            && let Some(Shape::Adt(base, ..)) = self.shape[root as usize]
            && !self.known_in_full(root, 0)
        {
            let mut defs = self.prog.assocs.iter().filter(|a| a.trait_name == tr && a.name == name
                && matches!(a.self_ty, Ty::Struct(sid) if self.prog.base_of(sid) == base));
            if let Some(def) = defs.next() && defs.next().is_none() && def.ngat == 0 && matches!(def.value, Ty::Assoc(_))
                && let Some(out) = self.assoc_var(var, &format!("{}{tr}:{name}", crate::ast_types::TRAIT_ASSOC))
            {
                return Some(out);
            }
        }
        if tr == "Deref" && trait_args.is_empty() && name == "Target" && !self.prog.user_traits.contains(tr) {
            match self.shape[root as usize] {
                Some(Shape::Ref(_, target) | Shape::Bx(target)) => return Some(target),
                Some(Shape::Known(Ty::Ref(_, target) | Ty::Box(target))) => return Some(self.known(*target)),
                Some(Shape::Adt(base, ..) | Shape::Known(Ty::Struct(base))) if self.is_vec(self.prog.base_of(base)) => {
                    let element = self.elem_of(var)?;
                    return Some(self.with(Shape::Slc(element)));
                }
                _ => {}
            }
        }
        if let Some(Shape::Adt(base, start, 1)) = self.shape[root as usize]
            && !self.known_in_full(root, 0)
            && let Some(projected) = self.callback_future_projection(base, start, tr, trait_args, name)
                .or_else(|| self.forwarded_callback(base, start, tr, trait_args, name))
        {
            return Some(projected);
        }
        let closure = match self.shape[root as usize] {
            Some(Shape::Clo(..)) => true,
            Some(Shape::Adt(base, ..)) => self.prog.is_closure(base),
            _ => false,
        };
        if closure && self.prog.tdb.projects_callable_output(tr, trait_args.len(), name)
            && let Some((inputs, output)) = self.callable(var, trait_args.len())
            && inputs.iter().zip(trait_args).all(|(&input, &arg)| self.fit_compat(FitBind::Var(input), FitBind::Ty(arg), 0))
        {
            for (input, &arg) in inputs.into_iter().zip(trait_args) {
                let expected = self.known(arg);
                self.unify(input, expected);
            }
            return Some(output);
        }
        let mut params = Vec::new();
        let receiver = match self.shape[root as usize]? {
            Shape::Adt(base, start, len) => {
                // Keep the temporary parameters distinct from parameters in the impl
                // patterns. An identical symbolic type would bypass pattern binding.
                let impl_params = self.prog.assocs.iter()
                    .filter(|a| a.trait_name == tr && a.name == name)
                    .map(|a| a.ngen)
                    .max()
                    .unwrap_or_default();
                params.resize(impl_params, None);
                let mut args = Vec::new();
                for arg in self.adt_vars_of(start, len) {
                    if self.known_in_full(arg, 0) {
                        args.push(self.resolve(arg)?);
                    } else {
                        let arg = self.find(arg);
                        let id = params.iter().position(|slot| *slot == Some(arg)).unwrap_or_else(|| {
                            params.push(Some(arg));
                            params.len() - 1
                        });
                        let id = u8::try_from(id).ok().filter(|&i| i < crate::program::HOLE)?;
                        args.push(Ty::Param(id));
                    }
                }
                Ty::Struct(self.prog.instantiate(base, args).ok()?)
            }
            _ if self.known_in_full(var, 0) => self.resolve(var)?,
            Shape::Arr(..) if trait_args.is_empty() => {
                let qualified = format!("{}{tr}:{name}", crate::ast_types::TRAIT_ASSOC);
                return self.assoc_var(var, &qualified);
            }
            // (an array whose element is not known yet, `result([0])` with `C: Tr<u8>`: the one array impl of
            // the trait whose arguments match gives the associated type over the element's variable)
            Shape::Arr(element, length) => {
                let prog = self.prog;
                let mut defs = prog.assocs.iter().filter(|a| {
                    a.name == name && a.ngat == 0 && a.trait_name == tr
                        && matches!(a.self_ty, Ty::Array(Ty::Param(_), m) if m == length || m >= crate::types::CONST_LEN_BASE)
                });
                let def = defs.next()?;
                if defs.next().is_some() {
                    return None;
                }
                let Ty::Array(Ty::Param(slot), written_length) = def.self_ty else { return None };
                let written = def.trait_args.as_deref()?;
                let mut solution = vec![None; def.ngen];
                if written.len() != trait_args.len()
                    || !written.iter().zip(trait_args).all(|(&pattern, &arg)| crate::traits::mtch(prog, pattern, arg, &mut solution, false, 0))
                {
                    return None;
                }
                // (the impl's length parameter is the receiver's length, `[T; N]` of a `[_; 3]`)
                if written_length >= crate::types::CONST_LEN_BASE {
                    let length = Ty::Array(crate::types::intern(Ty::Unit), length);
                    match solution.get_mut((written_length - crate::types::CONST_LEN_BASE) as usize)? {
                        Some(bound) if *bound != length => return None,
                        bound => *bound = Some(length),
                    }
                }
                let mut pv: Vec<Option<u32>> = solution.into_iter().map(|ty| ty.map(|ty| self.known(ty))).collect();
                match pv.get_mut(*slot as usize)? {
                    Some(bound) => {
                        let bound = *bound;
                        self.unify(bound, element);
                    }
                    empty => *empty = Some(element),
                }
                return Some(self.known_g(def.value, &mut pv));
            }
            _ => return None,
        };
        let Some(assoc) = self.prog.unique_assoc_of_targs(receiver, tr, trait_args, name) else {
            return params.iter().any(Option::is_some).then(|| self.callable_impl_projection(receiver, tr, trait_args, name, &mut params)).flatten();
        };
        Some(self.known_g(assoc, &mut params))
    }

    /// A projection of the one impl that fits a type left open by a callable it holds, whose where clause bounds that
    /// callable: tower's `impl<F, S, Out> Layer<S> for LayerFn<F> where F: Fn(S) -> Out { type Service = Out; }`, of
    /// a `LayerFn` of a closure whose body is not typed yet (tonic's `ServiceBuilder::new().layer_fn(|s| ..)`). The
    /// bound's parameters are the callable's, and its result what the callable returns, as rustc's selection of that
    /// impl makes them. params: the variables of the receiver's open parameters
    #[cold]
    #[inline(never)]
    fn callable_impl_projection(&mut self, receiver: Ty, tr: &str, trait_args: &[Ty], name: &str, params: &mut Vec<Option<u32>>) -> Option<u32> {
        let prog = self.prog;
        if prog.assoc_param_fn_bounds.is_empty() {
            return None;
        }
        let tr = tr.path_tail().unwrap_or(tr);
        let mut found = None;
        for a in &prog.assocs {
            if a.name != name || a.trait_name != tr || a.ngat != 0 {
                continue;
            }
            let Some(written) = &a.trait_args else { continue };
            if written.len() != trait_args.len() {
                continue;
            }
            let mut sol = vec![None; a.ngen];
            if !crate::traits::mtch(prog, a.self_ty, receiver, &mut sol, false, 0)
                || !written.iter().zip(trait_args).all(|(&pattern, &arg)| crate::traits::mtch(prog, pattern, arg, &mut sol, false, 0))
            {
                continue;
            }
            if found.is_some() {
                return None;
            }
            found = Some((a, sol));
        }
        let (a, sol) = found?;
        let bounds = prog.assoc_callable_bounds(a);
        if !bounds.iter().any(|(k, inputs, _)| inputs.is_some() && sol.get(*k as usize).copied().flatten().is_some()) {
            return None;
        }
        let mut pv: Vec<Option<u32>> = sol.iter().map(|ty| ty.map(|ty| self.known_g(ty, params))).collect();
        for (k, inputs, result) in bounds {
            let Some(inputs) = inputs else { continue };
            let Some(Some(callback)) = pv.get(*k as usize).copied() else { continue };
            let Some((actual_inputs, output)) = self.callable(callback, inputs.len()) else { continue };
            for (actual, &input) in actual_inputs.into_iter().zip(inputs) {
                let input = self.known_g(input, &mut pv);
                self.unify(actual, input);
            }
            match *result {
                Ty::Param(m) if pv.get(m as usize).is_some_and(Option::is_none) => pv[m as usize] = Some(output),
                result => {
                    let result = self.known_g(result, &mut pv);
                    self.unify(output, result);
                }
            }
        }
        Some(self.known_g(a.value, &mut pv))
    }

    /// Preserve inference variables in the standard IntoIterator projection for an open ADT.
    #[cold]
    #[inline(never)]
    fn open_into_iter_var(&mut self, v: u32, base: u32, start: u32, len: u32) -> Option<u32> {
        let prog = self.prog;
        if prog.user_traits.contains("IntoIterator") {
            return None;
        }
        // Use parameter slots to keep the iterator's arguments open for callback inference.
        let count = u8::try_from(len).ok().filter(|&count| count < crate::program::HOLE)?;
        let parameters = (0..count).map(Ty::Param).collect();
        let receiver = Ty::Struct(prog.instantiate(base, parameters).ok()?);
        let iter = prog.std_into_iter_assoc(receiver, "IntoIter")?;
        if iter == receiver {
            let next = &prog.sigs[prog.std_method(base, "next")? as usize];
            let blanket_iterator = next.impl_trait.as_deref() == Some("Iterator")
                && !prog.user_traits.contains("Iterator")
                && next.self_ty.is_some_and(|ty| {
                    prog.match_ty_exact(ty, receiver, &mut vec![None; next.generics.len()])
                });
            return blanket_iterator.then_some(v);
        }
        if prog.struct_item.get(base as usize).is_none_or(|&item| item < prog.std_items_from) {
            return None;
        }
        let mut vars = self.adt_vars_of(start, len).into_iter().map(Some).collect();
        Some(self.known_g(iter, &mut vars))
    }

    /// 型変数 v の関連型 name の型変数 (`Range<?T>` の Item → ?T、`Filter<I, P>` の Item → I の Item)
    pub fn assoc_var(&mut self, v: u32, name: &str) -> Option<u32> {
        self.assoc_var_at(v, name, 0)
    }

    /// `<&C as __Flat>::__FlatItem` of a reference to one of std's collections, an Option or a Result whose element is
    /// not known in full yet (`vec![Some(1), None]`'s `iter().flatten()`): the item of std's `IntoIterator for &C` /
    /// `&mut C`, over the element's variable, before a later use (`.sum::<i32>()`) takes the item for the element
    fn flat_ref_item(&mut self, mutable: bool, inner: u32, name: &str) -> Option<u32> {
        let (member, tr) = crate::ast_types::split_trait_assoc(name);
        if member != "__FlatItem" || tr.is_some_and(|tr| tr != "__Flat") {
            return None;
        }
        let r = self.find(inner);
        let Some(Shape::Adt(base, start, count)) = self.shape[r as usize] else { return None };
        let prog = self.prog;
        if prog.struct_item.get(base as usize).is_none_or(|&item| item < prog.std_items_from) {
            return None;
        }
        let vars = self.adt_vars_of(start, count);
        match prog.structs[base as usize].name.as_str() {
            "Option" | "Result" | "Vec" | "VecDeque" | "LinkedList" => {
                let &element = vars.first()?;
                Some(self.with(Shape::Ref(mutable, element)))
            }
            "HashSet" | "BTreeSet" | "BinaryHeap" if !mutable => {
                let &element = vars.first()?;
                Some(self.with(Shape::Ref(false, element)))
            }
            "HashMap" | "BTreeMap" => {
                let (&key, &value) = (vars.first()?, vars.get(1)?);
                let key = self.with(Shape::Ref(false, key));
                let value = self.with(Shape::Ref(mutable, value));
                Some(self.adt(prog.tuple_base(2), vec![key, value]))
            }
            _ => None,
        }
    }

    /// `<S as Tr>::X<T>` of a generic associated type while its own arguments may be open: the value of the one impl the
    /// receiver and the trait's arguments select, over the arguments' variables (`Emit`'s `type Output<T> = T;`)
    fn gat_var(&mut self, v: u32, name: &str) -> Option<u32> {
        let (name, tr) = crate::ast_types::split_trait_assoc(name);
        let (member, count) = crate::ast_types::gat_name(name)?;
        let prog = self.prog;
        let root = self.find(v);
        let base = match self.shape[root as usize]? {
            Shape::Adt(base, ..) => base,
            Shape::Known(Ty::Struct(sid)) if self.keep_gat_args => prog.base_of(sid),
            _ => return None,
        };
        if !prog.is_tuple(base) {
            return None;
        }
        let vars = self.adt_view(root, base);
        let (&receiver, args) = vars.split_first()?;
        if args.len() < count || !self.known_in_full(receiver, 0) {
            return None;
        }
        let (trait_args, own) = args.split_at(count);
        let receiver = self.resolve(receiver)?;
        let trait_args: Vec<Ty> = trait_args.iter().map(|&x| if self.known_in_full(x, 0) { self.resolve(x) } else { None }).collect::<Option<_>>()?;
        let mut defs = prog.gat_defs(receiver, member, tr, &trait_args, own.len());
        let Some((def, args)) = defs.next() else {
            // (a type parameter's in the generic fn's own check, `M::Output<T>`: a projection of its own, equal to
            // another only with equal arguments)
            if self.keep_gat_args && matches!(receiver, Ty::Struct(sid) if prog.is_placeholder(sid)) {
                self.open_gat = Some(own.to_vec());
            }
            return None;
        };
        if defs.next().is_some() {
            return None;
        }
        let mut pv: Vec<Option<u32>> = args.into_iter().map(|t| Some(self.known(t))).collect();
        pv.push(None); // the GAT marker
        pv.extend(own.iter().map(|&x| Some(x)));
        let value = self.known_g(def.value, &mut pv);
        if self.keep_gat_args && prog.gat_dropped(def) && matches!(self.shape[value as usize], Some(Shape::Known(_))) {
            self.gat_args.insert(value, own.to_vec());
        }
        Some(value)
    }

    // A prelude guard has an inherent deref helper and no explicit
    // associated type declaration. Reuse its element variable, including
    // when the element will only be determined later.
    fn builtin_deref_var(&mut self, v: u32) -> Option<u32> {
        let r = self.find(v);
        let base = match self.shape[r as usize]? {
            Shape::Ref(_, target) | Shape::Bx(target) => return Some(target),
            Shape::Known(Ty::Ref(_, target) | Ty::Box(target)) => return Some(self.known(*target)),
            Shape::Known(Ty::Struct(id)) => self.prog.base_of(id),
            Shape::Adt(base, _, 1) => base,
            _ => return None,
        };
        if self.is_guard(base) && self.prog.struct_item.get(base as usize).is_some_and(|&i| i >= self.prog.prelude_from)
            && let [target] = self.adt_view(v, base).as_slice()
        {
            return Some(*target);
        }
        None
    }

    fn assoc_var_at(&mut self, v: u32, name: &str, depth: u8) -> Option<u32> {
        if depth >= 16 {
            return None;
        }
        let r = self.find(v);
        if let (member, Some(tr)) = crate::ast_types::split_trait_assoc(name)
            && let Some(component) = self.result_projection_component(v, tr, member, depth)
        {
            return Some(component);
        }
        match self.shape[r as usize] {
            Some(Shape::Known(t)) => {
                let a = self.prog.assoc_of(t, name)?;
                Some(self.known(a))
            }
            Some(Shape::Adt(b, st, l)) => {
                let prog = self.prog;
                let standard_future = name == FUTURE_OUTPUT
                    && !prog.user_traits.contains("Future");
                if standard_future && l == 1 {
                    if prog.is_std_ready(b) || prog.is_async_fut(b) {
                        return Some(self.adt_args[st as usize]);
                    }
                    if prog.is_prelude_pin(b) {
                        let pointer = self.find(self.adt_args[st as usize]);
                        if let Some(Shape::Bx(pointee) | Shape::Ref(true, pointee)) = self.shape[pointer as usize] {
                            return self.assoc_var_at(pointee, name, depth + 1);
                        }
                    }
                }
                if let Some(qualified) = name.strip_prefix(crate::ast_types::TARGS_PREFIX)
                    && let Some((tr, member)) = qualified.split_once('#')
                    && prog.is_tuple(b)
                {
                    let vars = self.adt_vars_of(st, l);
                    let (&receiver, args) = vars.split_first()?;
                    let member = member.strip_prefix(crate::ast_types::NO_STD_ASSOC).unwrap_or(member);
                    if self.deferred_opaque.is_some() && let Some(bound) = self.opaque_binding(receiver, Some(tr), member) {
                        return Some(bound);
                    }
                    if prog.tdb.has_callable_signatures() && !self.known_in_full(receiver, 0)
                        && let Some(value) = self.callable_projection(receiver, tr, args, member)
                    {
                        return Some(value);
                    }
                    let Some(args) = args.iter().map(|&arg| {
                        if !self.known_in_full(arg, 0) { return None; }
                        self.resolve(arg)
                    }).collect::<Option<Vec<_>>>() else {
                        // (an open array with trait arguments still open, `pick([4_000_000_000_000], 0)`: the one
                        // array impl of the trait gives the element, as an unqualified projection does)
                        let root = self.find(receiver);
                        if matches!(self.shape[root as usize], Some(Shape::Arr(..))) && !self.known_in_full(receiver, 0) {
                            let qualified = format!("{}{tr}:{member}", crate::ast_types::TRAIT_ASSOC);
                            return self.assoc_var_at(receiver, &qualified, depth + 1);
                        }
                        return self.open_trait_projection(receiver, tr, args, member);
                    };
                    return self.projection_var(receiver, tr, &args, member);
                }
                let qualified = name;
                let (name, tr) = crate::ast_types::split_trait_assoc(qualified);
                // A GAT's subject is the tuple of its receiver, trait arguments
                // and GAT arguments. Only resolve the projection when all of
                // them are known, using the same impl selection as substitution.
                if prog.is_tuple(b) && crate::ast_types::gat_name(name).is_some() {
                    if !self.known_in_full(v, 0) { return None; }
                    let tuple = self.resolve(v)?;
                    let result = prog.assoc_of(tuple, qualified)?;
                    return Some(self.known(result));
                }
                if name == "__FlatStorage" && tr.is_none_or(|tr| tr == "__Flat") {
                    // Prelude adapters store themselves even if their closure type is still open.
                    if prog.struct_item.get(b as usize).is_some_and(|&item| item >= prog.prelude_from) {
                        return Some(v);
                    }
                    if self.known_in_full(v, 0) {
                        let t = self.resolve(v)?;
                        let storage = prog.assoc_of(t, qualified)?;
                        return Some(self.known(storage));
                    }
                    return None;
                }
                let (name, tr) = if name == "__FlatItem" && tr.is_none_or(|tr| tr == "__Flat") {
                    if prog.is_flat_collection(b) {
                        return self.adt_vars_of(st, l).first().copied();
                    }
                    if self.known_in_full(v, 0) {
                        let t = self.resolve(v)?;
                        let item = prog.assoc_of(t, qualified)?;
                        return Some(self.known(item));
                    }
                    ("Item", Some("Iterator"))
                } else {
                    (name, tr)
                };
                let mut defs = prog.assocs.iter().filter(|a| {
                    a.name == name
                        && tr.is_none_or(|tr| a.trait_name.is_empty() || a.trait_name == tr)
                        && matches!(a.self_ty, Ty::Struct(sid) if prog.base_of(sid) == b)
                });
                let Some(def) = defs.next() else {
                    // The prelude's blanket IntoIterator for Iterator has no
                    // associated type definition specific to this ADT.
                    if name == "IntoIter" && tr.is_none_or(|tr| tr == "IntoIterator") {
                        if self.known_in_full(v, 0) {
                            let receiver = self.resolve(v)?;
                            let iter = self.prog.assoc_of(receiver, name)?;
                            return Some(self.known(iter));
                        }
                        if depth == 0 {
                            return self.open_into_iter_var(v, b, st, l);
                        }
                    }
                    return None;
                };
                // Several impls can share an ADT head but have different
                // concrete arguments. Do not bake the first impl's output
                // into a closure capture while the receiver is still open.
                if def.ngen == 0 && defs.clone().any(|other| other.trait_name == def.trait_name && other.self_ty != def.self_ty) {
                    if !self.known_in_full(v, 0) { return None; }
                    let receiver = self.resolve(v)?;
                    let value = prog.assoc_of(receiver, qualified)?;
                    return Some(self.known(value));
                }
                // (of generic impls for several instances of the type, the one the type fits: exr's `IntoNonRecursive for
                // Recursive<NoneMore, A>`, `for Recursive<Recursive<NoneMore, A>, B>`, .. of a list of three)
                let several = def.ngen != 0 && defs.clone().any(|other| other.trait_name == def.trait_name && other.self_ty != def.self_ty);
                let def = if several {
                    let mut fitting = std::iter::once(def).chain(defs.clone())
                        .filter(|other| other.trait_name == def.trait_name && self.fits(v, other.self_ty, 0));
                    let first = fitting.next()?;
                    if fitting.any(|other| other.self_ty != first.self_ty) {
                        return None;
                    }
                    first
                } else {
                    def
                };
                let Ty::Struct(ssid) = def.self_ty else { return None };
                let sargs = prog.structs[ssid as usize].args.clone();
                let vars = self.adt_vars_of(st, l);
                let mut pv: Vec<Option<u32>> = vec![None; def.ngen];
                // (an impl's parameter within an argument, `A` of `Recursive<NoneMore, A>`'s list one deeper)
                if sargs.iter().any(|&a| !matches!(a, Ty::Param(_)) && prog.has_param(a)) {
                    self.unify_pat(v, def.self_ty, &mut pv, 0);
                }
                for (a, &vv) in sargs.iter().zip(&vars) {
                    if let Ty::Param(i) = a {
                        if let Some(slot) = pv.get_mut(*i as usize) {
                            *slot = Some(vv);
                        }
                    }
                }
                let value = def.value;
                // When an impl forwards a projection from one argument
                // and equates a sibling's projection to it, keep both
                // inference variables connected until the input is known.
                if let Ty::Assoc(forward) = value
                    && let Ty::Param(source) = forward.base
                    && let Some(Some(left)) = pv.get(source as usize).copied()
                    && (prog.user_traits.contains(&def.trait_name) || def.trait_name == "Iterator" && name == "Item")
                    && defs.clone().next().is_none()
                    && let Some(clauses) = prog.tdb.clauses.get(&def.trait_name)
                    && let Some(clause) = clauses.iter().find(|c| c.self_ty == Some(def.self_ty) && c.args == def.trait_args && c.n == def.ngen)
                {
                    let result = self.known_g(value, &mut pv);
                    for pred in &clause.body {
                        let Ty::Param(target) = pred.ty else { continue };
                        let Some(Some(right)) = pv.get(target as usize).copied() else { continue };
                        if right == left || !pred.eqs_read || !matches!(pred.args.as_deref(), Some([])) { continue; }
                        for (member, rhs) in &pred.eqs {
                            // The impl can spell the same projection as A::Item
                            // and <A as Iterator>::Item in its where clause.
                            if *rhs != value && !(def.trait_name == "Iterator" && forward.name == "Item"
                                && matches!(rhs, Ty::Assoc(a) if a.base == forward.base
                                    && crate::ast_types::split_trait_assoc(&a.name) == ("Item", Some("Iterator"))))
                            {
                                continue;
                            }
                            let qualified = format!("{}{}:{member}", crate::ast_types::TRAIT_ASSOC, pred.tr);
                            if let Some(other) = self.assoc_var_at(right, &qualified, depth + 1) {
                                self.unify(result, other);
                            }
                        }
                    }
                    return Some(result);
                }
                // A free output parameter may be determined by the result
                // of a future stored by the adapter, e.g. Fut: Future<Output = Option<T>>.
                if let Ty::Param(output) = value
                    && pv.get(output as usize) == Some(&None)
                    && !prog.user_traits.contains("Future")
                    && defs.clone().next().is_none()
                    && let Some(clauses) = prog.tdb.clauses.get(&def.trait_name)
                    && let Some(clause) = clauses.iter().find(|c| c.self_ty == Some(def.self_ty) && c.args == def.trait_args && c.n == def.ngen)
                {
                    for pred in &clause.body {
                        if pred.tr != "Future" || !pred.eqs_read { continue; }
                        let Ty::Param(index) = pred.ty else { continue };
                        let Some(Some(input)) = pv.get(index as usize).copied() else { continue };
                        for (member, pattern) in &pred.eqs {
                            if member == "Output" && prog.names_param(*pattern, output)
                                && let Some(actual) = self.assoc_var_at(input, FUTURE_OUTPUT, depth + 1)
                            {
                                let expected = self.known_g(*pattern, &mut pv);
                                self.unify(actual, expected);
                            }
                        }
                    }
                }
                // Match the input iterator's Item against its bound, which can wrap T in another type.
                if let Ty::Param(output) = value
                    && pv.get(output as usize) == Some(&None)
                {
                    for &(input, pattern) in prog.iterator_item_bounds(def) {
                        if let Some(&Some(input)) = pv.get(input as usize)
                            && let Some(actual) = self.assoc_var_at(input, crate::program::ITERATOR_ITEM, depth + 1)
                        {
                            let expected = self.known_g(pattern, &mut pv);
                            self.unify(expected, actual);
                        }
                    }
                }
                // The associated type can be the still-open result of an adapter's callback.
                if let Ty::Param(output) = value
                    && pv.get(output as usize) == Some(&None)
                    && let [(input, Some(parameters), pattern)] = prog.assoc_callable_bounds(def)
                    && (*pattern == value || standard_future && matches!(pattern, Ty::Struct(sid)
                        if prog.structs[*sid as usize].args.as_slice() == [value]))
                    && defs.next().is_none()
                    && vars.len() == sargs.len()
                    && sargs.iter().enumerate().all(|(i, ty)| matches!(ty, Ty::Param(_)) && !sargs[..i].contains(ty))
                    && let Some(Some(callback)) = pv.get(*input as usize).copied()
                    && let Some((args, result)) = self.callable(callback, parameters.len())
                    && parameters.iter().zip(args).all(|(&param, arg)| {
                        // The impl may introduce an input parameter through
                        // an equality on its source (S: Source<Item = A>).
                        if let Ty::Param(i) = param && i != output && let Some(slot @ None) = pv.get_mut(i as usize) {
                            *slot = Some(arg);
                            return true;
                        }
                        let expected = self.known_g(param, &mut pv);
                        self.find(expected) == self.find(arg)
                            || self.known_in_full(expected, 0) && self.known_in_full(arg, 0)
                                && self.resolve(expected).zip(self.resolve(arg)).is_some_and(|(expected, arg)| expected == arg)
                    })
                {
                    // A polling callback returns Poll<T> while its Future's Output is T.
                    let expected = self.known_g(*pattern, &mut pv);
                    self.unify(expected, result);
                }
                if standard_future || tr.is_none() && name == "Output" && def.trait_name == "Future"
                    && !prog.user_traits.contains("Future")
                {
                    let (source, inputs) = prog.future_output_bounds(def);
                    if !inputs.is_empty() && defs.next().is_none() && vars.len() == sargs.len()
                        && sargs.iter().enumerate().all(|(i, ty)| matches!(ty, Ty::Param(_)) && !sargs[..i].contains(ty))
                    {
                        let output = source.and_then(|index| pv[index as usize])
                            .and_then(|source| self.assoc_var_at(source, FUTURE_OUTPUT, depth + 1))
                            .unwrap_or_else(|| self.known_g(value, &mut pv));
                        let mut outputs = Vec::with_capacity(inputs.len());
                        for &input in inputs {
                            let Some(other) = pv[input as usize].and_then(|v| self.assoc_var_at(v, FUTURE_OUTPUT, depth + 1)) else { continue };
                            if !self.fit_compat(FitBind::Var(output), FitBind::Var(other), 0)
                                || outputs.iter().any(|&out| !self.fit_compat(FitBind::Var(out), FitBind::Var(other), 0))
                            {
                                return None;
                            }
                            outputs.push(other);
                        }
                        for other in outputs {
                            self.unify(output, other);
                        }
                        return Some(output);
                    }
                }
                Some(self.known_g(value, &mut pv))
            }
            // (参照の型への impl の関連型: `impl IntoIterator for &Coll` の IntoIter)
            // (`F::Output` of a closure or a fn, `type Item = F::Output;` of rayon's `impl<I, F: Fn(I::Item) -> R, R>
            // ParallelIterator for Map<I, F>`: its result)
            Some(Shape::Clo(st, count) | Shape::Fnp(st, count, _)) => {
                (name == crate::ast_types::FN_OUTPUT).then(|| self.adt_args[(st + count) as usize])
            }
            // (and of an impl for arrays, slices, pointers or Boxes, once the type is known: `A::Item` with `A = [u32;
            // 4]` and `impl<T, const N: usize> Array for [T; N]` (smallvec))
            Some(sh @ (Shape::Ref(..) | Shape::Arr(..) | Shape::Slc(..) | Shape::Ptr(..) | Shape::Bx(..))) => {
                // (not of a type a literal's default would complete, `[1, 2]` as `[i32; 2]`: its element is still
                // the bound's to say (`A: Array<Item = u64>`))
                if self.known_in_full(v, 0) {
                    let t = self.resolve(v)?;
                    let a = self.prog.assoc_of(t, name)?;
                    return Some(self.known(a));
                }
                if let Shape::Ref(mutable, inner) = sh
                    && let Some(item) = self.flat_ref_item(mutable, inner, name)
                {
                    return Some(item);
                }
                // (an array whose element is not known yet, `[1, 2, 3]` or `SmallVec::<[_; 8]>::new()`: the one impl
                // for arrays of that length over any element, `impl<T, const N: usize> Array for [T; N]` or
                // `impl<T> Array for [T; 8]`, gives the associated type over the element's variable, which a bound
                // or a later `push(x)` settles)
                let Shape::Arr(el, n) = sh else { return None };
                let prog = self.prog;
                let (name, tr) = crate::ast_types::split_trait_assoc(name);
                // (the item a flat_map / flatten takes from an array, `flat_map(|i| [i, i, i])` of literals: its
                // element, as of a Vec (is_flat_collection), std's `IntoIterator for [T; N]` being by value)
                if name == "__FlatItem" && tr.is_none_or(|tr| tr == "__Flat") {
                    return Some(el);
                }
                let mut defs = prog.assocs.iter().filter(|a| {
                    a.name == name
                        && a.ngat == 0
                        && tr.is_none_or(|tr| a.trait_name.is_empty() || a.trait_name == tr)
                        && matches!(a.self_ty, Ty::Array(Ty::Param(_), m) if m == n || m >= crate::types::CONST_LEN_BASE)
                });
                let def = defs.next()?;
                if defs.next().is_some() {
                    return None;
                }
                let Ty::Array(Ty::Param(i), _) = def.self_ty else { return None };
                let mut pv: Vec<Option<u32>> = vec![None; def.ngen];
                *pv.get_mut(*i as usize)? = Some(el);
                let value = def.value;
                Some(self.known_g(value, &mut pv))
            }
            // (`Self::Output` of the trait's own method, called on a result whose `impl Trait` is still open: nom's
            // `preceded(space0, tag("film")).parse(input)`)
            None if self.deferred_opaque.is_some() => {
                let (member, tr) = crate::ast_types::split_trait_assoc(name);
                self.opaque_binding(v, tr, member.strip_prefix(crate::ast_types::NO_STD_ASSOC).unwrap_or(member))
            }
            _ => None,
        }
    }

    /// What the bound of a call's `impl Trait` result, still open, binds the trait's member to: O for the `Output` of
    /// nom's `-> impl Parser<I, Output = O, Error = E>`
    #[cold]
    fn opaque_binding(&mut self, value: u32, tr: Option<&str>, member: &str) -> Option<u32> {
        let witness = self.opaque_witness(value)?;
        if tr.is_some_and(|tr| tr != witness.trait_name) {
            return None;
        }
        witness.bindings.iter().find(|(name, _)| name == member).map(|&(_, bound)| bound)
    }

    /// A unique blanket impl exposes a component of the Result its receiver projects.
    fn result_projection_component(&mut self, subject: u32, tr: &str, member: &str, depth: u8) -> Option<u32> {
        let crate::traits::ResultProjection { parameters, receiver, pattern, component, source_trait, source_member } =
            self.prog.tdb.result_projection_pattern(tr, member)?;
        let Ty::Struct(pattern_id) = pattern else { return None };
        let pattern_base = self.prog.base_of(pattern_id);
        let [Ty::Param(ok), Ty::Param(error)] = self.prog.structs[pattern_id as usize].args.as_slice() else { return None };
        if !matches!(self.prog.structs[pattern_base as usize].name.as_str(), "Result" | "__p_Result")
            || self.prog.struct_item.get(pattern_base as usize).is_none_or(|&item| item < self.prog.std_items_from)
            || ok == error || *ok == receiver || *error == receiver || component != *ok && component != *error
        {
            return None;
        }
        let member = format!("{}{source_trait}:{source_member}", crate::ast_types::TRAIT_ASSOC);
        let normalized = if source_trait == "Future" {
            let root = self.find(subject);
            let shape = self.shape[root as usize];
            // Resolve a future with known captures without defaulting literals.
            let concrete = match shape {
                Some(Shape::Known(t)) => Some(t),
                Some(Shape::Adt(..)) if self.known_in_full_m::<true>(subject, 0, &mut Default::default()) => self.resolve(subject),
                _ => None,
            };
            concrete.and_then(|t| self.prog.future_output(t)).map(|ty| self.known(ty))
        } else {
            None
        };
        let output = normalized.or_else(|| self.assoc_var_at(subject, &member, depth + 1))?;
        let root = self.find(output);
        let base = match self.shape[root as usize]? {
            Shape::Adt(base, ..) => base,
            Shape::Known(Ty::Struct(id)) => self.prog.base_of(id),
            _ => return None,
        };
        if base != pattern_base {
            return None;
        }
        let mut vars = vec![None; parameters];
        vars[receiver as usize] = Some(subject);
        let expected = self.known_g(pattern, &mut vars);
        self.unify(expected, output);
        vars[component as usize]
    }

    /// The output of the standard iterator's `map` adapter, even before its type is known.
    pub fn map_item(&mut self, adapter: u32) -> Option<u32> {
        let root = self.find(adapter);
        let Some(Shape::Adt(base, ..)) = self.shape[root as usize] else { return None };
        (crate::prelude::unrenamed(&self.prog.structs[base as usize].name) == "Map"
            && self.prog.struct_item.get(base as usize).is_some_and(|&i| i >= self.prog.prelude_from))
            .then(|| self.assoc_var(adapter, "Item")).flatten()
    }

    /// A known `extend` element also constrains a `map` callback's output.
    pub fn extend_map_item(&mut self, item: u32, element: u32) {
        let Some(ty) = self.resolve(element) else { return };
        let root = self.find(item);
        let item = match self.shape[root as usize] {
            Some(Shape::Ref(false, inner)) if !matches!(ty, Ty::Ref(..)) => inner,
            _ => item,
        };
        if !self.known_in_full(item, 0) {
            self.unify(item, element);
        }
    }

    /// `v.extend(arg)` with v's element known (ev): where the argument's items (an iterator's Item, a collection's,
    /// an array's or a `&[..]`'s elements, also by reference: std's `Extend<&T>`) still have a literal's type in
    /// them, that is the element's there. Nothing else is learned here: an item of another kind is the call's to
    /// check.
    pub fn extend_literal_items(&mut self, av: u32, ev: u32) {
        let Some(et) = self.resolve(ev) else { return };
        let Some(item) = self.extend_item_var(av) else { return };
        let mut item = self.find(item);
        // (the element is a literal's type still too, `d.extend([1]); d.extend(&[2]); d.push(3u16)`: one type)
        let element = self.find(ev) as usize;
        if self.shape[element].is_none() && (self.int_lit[element] || self.float_lit[element]) {
            if let Some(Shape::Ref(false, i)) = self.shape[item as usize] {
                item = self.find(i);
            }
            let i = item as usize;
            if self.shape[i].is_none() && (self.int_lit[i] || self.float_lit[i])
                || matches!(self.shape[i], Some(Shape::Known(t)) if t.is_int() || t.is_float())
            {
                self.unify(item, element as u32);
            }
            return;
        }
        // (items by reference, `a.iter()` of an array of literals: the element is what they point to)
        if let Some(Shape::Ref(_, i)) = self.shape[item as usize]
            && !matches!(et, Ty::Ref(..))
        {
            item = self.find(i);
        }
        self.literals_as(item, et, 0);
    }

    /// The item of `v.extend(av)`'s argument where it is a number literal's type still, or what the item points to
    /// (`Extend<&T>`, and the items of a `&mut Vec`)
    pub fn literal_item(&mut self, av: u32) -> Option<u32> {
        let item = self.extend_item_var(av)?;
        let mut item = self.find(item);
        if let Some(Shape::Ref(_, i)) = self.shape[item as usize] {
            item = self.find(i);
        }
        let i = item as usize;
        (self.shape[i].is_none() && (self.int_lit[i] || self.float_lit[i])).then_some(item)
    }

    /// The item of an `extend` argument: an iterator's Item, a collection's, an array's or a `&[..]`'s elements
    fn extend_item_var(&mut self, av: u32) -> Option<u32> {
        let r = self.find(av) as usize;
        let elems_of = |s: &mut Self, r: usize| match s.shape[r] {
            Some(Shape::Arr(el, _)) | Some(Shape::Slc(el)) => Some(el),
            Some(Shape::Adt(b, st, l)) if s.is_vec(b) || s.prog.structs[b as usize].name == "Option" => s.adt_vars_of(st, l).first().copied(),
            _ => None,
        };
        match self.shape[r] {
            Some(Shape::Ref(_, i)) => {
                let i = self.find(i) as usize;
                elems_of(self, i)
            }
            Some(Shape::Adt(..)) => elems_of(self, r).or_else(|| self.assoc_var(av, "Item")),
            Some(Shape::Arr(..)) => elems_of(self, r),
            _ => None,
        }
    }

    /// `Box::from(source)` of a slice or collection into the boxed `slice`: their elements are one type,
    /// `Box::<[u8]>::from(vec![0; n])` (font-kit's freetype.rs). False where one of them has none
    pub fn boxed_elements(&mut self, source: u32, slice: u32) -> bool {
        let root = self.find(slice);
        let element = match self.shape[root as usize] {
            Some(Shape::Slc(element)) => element,
            Some(Shape::Known(Ty::Slice(element))) => self.known(*element),
            _ => return false,
        };
        let Some(given) = self.elem_of(source) else { return false };
        self.unify(given, element);
        true
    }

    /// The literals' types in v, where v has the shape of the known type t: the types t has there (`(?int, ?int)`
    /// as `(u8, u16)`). A part of another shape is left as it is.
    fn literals_as(&mut self, v: u32, t: Ty, depth: u32) {
        if depth > 8 {
            return;
        }
        let r = self.find(v) as usize;
        match (self.shape[r], t) {
            (None, t) if (self.int_lit[r] && t.is_int()) || (self.float_lit[r] && t.is_float()) => {
                let k = self.known(t);
                self.unify(r as u32, k);
            }
            (Some(Shape::Ref(_, i)), Ty::Ref(_, inner)) => self.literals_as(i, *inner, depth + 1),
            (Some(Shape::Adt(b, st, l)), Ty::Struct(sid)) if self.prog.base_of(sid) == b => {
                let vars = self.adt_vars_of(st, l);
                let args = self.prog.structs[sid as usize].args.clone();
                for (v, a) in vars.into_iter().zip(args) {
                    self.literals_as(v, a, depth + 1);
                }
            }
            _ => {}
        }
    }

    /// 型パラメータの関連型の制約 (`Self: Iterator<Item = S>`) で単一化する
    /// The parameters (a bit for each) whose bindings on a trait of the program's are still to read: the caller keeps
    /// them, with the variables its result adds, for finish_open_bindings (keep_open_bindings)
    pub fn unify_assoc_bounds(&mut self, generics: &[(String, Vec<String>)], pv: &mut Vec<Option<u32>>) -> u64 {
        self.unify_assoc_bounds_for(generics, pv, false)
    }

    /// The bindings unify_assoc_bounds left open, for finish_open_bindings
    pub fn keep_open_bindings(&mut self, generics: &'p [(String, Vec<String>)], pv: &[Option<u32>], open: u64) {
        if open != 0 && self.open_bindings.len() < 4096 {
            self.open_bindings.push((generics, pv.to_vec(), open));
        }
    }

    /// The parameters (a bit for each) whose bindings are still to read, of the ones unify_assoc_bounds_pass left open
    fn unify_assoc_bounds_for(&mut self, generics: &[(String, Vec<String>)], pv: &mut Vec<Option<u32>>, future_projections_only: bool) -> u64 {
        let open = self.unify_assoc_bounds_pass(generics, pv, future_projections_only, u64::MAX);
        if open == 0 { 0 } else { self.reread_open_bindings(generics, pv, future_projections_only, open) }
    }

    /// The bounds of the parameters in `open` that are known in full now, read again (`A: Arbitrary<Parameters = P>`
    /// read before `S: Strategy<Value = A>` gave A, from the expected result of proptest's arbitrary_with), while that
    /// tells another: those still open
    fn reread_open_bindings(&mut self, generics: &[(String, Vec<String>)], pv: &mut Vec<Option<u32>>, future_projections_only: bool, mut open: u64) -> u64 {
        for _ in 0..4 {
            let mut again = 0;
            for g in 0..generics.len().min(64) {
                if open >> g & 1 == 1 && pv.get(g).copied().flatten().is_some_and(|v| self.known_in_full(v, 0)) {
                    again |= 1 << g;
                }
            }
            if again == 0 {
                break;
            }
            open &= !again;
            open |= self.unify_assoc_bounds_pass(generics, pv, future_projections_only, again) & !again;
        }
        open
    }

    /// The calls' bindings left open (open_bindings), read again for the parameters known by now: the ones the result
    /// told, `let s: Just<usize> = arbitrary_with(Default::default())`'s S, and so A and P
    pub fn finish_open_bindings(&mut self) {
        for (generics, mut pv, open) in std::mem::take(&mut self.open_bindings) {
            self.reread_open_bindings(generics, &mut pv, false, open);
        }
    }

    /// unify_assoc_bounds_for of the parameters in `only` (a bit for each, all of them at u64::MAX), and those of them
    /// whose bindings on a trait of the program's were read while the parameter was not known in full
    fn unify_assoc_bounds_pass(&mut self, generics: &[(String, Vec<String>)], pv: &mut Vec<Option<u32>>, future_projections_only: bool, only: u64) -> u64 {
        let names: Vec<&str> = generics.iter().map(|g| g.0.as_str()).collect();
        let mut open = 0u64;
        for (g, (_, bounds)) in generics.iter().enumerate() {
            if only != u64::MAX && (g >= 64 || only >> g & 1 == 0) {
                continue;
            }
            let Some(v) = pv.get(g).copied().flatten() else {
                // (a parameter with no variable yet, the result's S of `fn arbitrary_with<A, S, P>(args: P) -> S`)
                if g < 64 && bounds.iter().any(|b| b.contains('=') && {
                    let tr = b.split('<').next().unwrap_or(b).trim();
                    self.prog.tdb.user.contains(tr.path_tail().unwrap_or(tr))
                }) {
                    open |= 1 << g;
                }
                continue;
            };
            for b in bounds {
                if future_projections_only && !self.is_future_projection_bound(b) {
                    continue;
                }
                // (`B: Into<Vec<u8>>` given a Vec whose element is not known yet, `vec![]` (regex-syntax's
                // `Literal::exact(vec![])`): std's `From<T> for T`, so that Vec)
                if let Some(x) = b.trim_start().strip_prefix("Into").and_then(|r| r.trim().strip_prefix('<')).and_then(|r| r.strip_suffix('>')) {
                    let r = self.find(v);
                    let want = crate::ast_summary::ty_of_text(x.trim(), None).map(|ts| self.prog.resolve_g(&ts, &names));
                    // A number converts to Option<N> through From<N>; a
                    // Some(number) uses the identity conversion instead.
                    if let Some(Ok(target @ Ty::Struct(sid))) = want
                        && self.prog.struct_index.get("Option") == Some(&self.prog.base_of(sid))
                        && !self.prog.user_traits.contains("Into") && !self.prog.user_traits.contains("From")
                        && let [inner] = self.prog.structs[sid as usize].args.as_slice()
                        && (inner.is_int() || inner.is_float())
                    {
                        self.literals_as(v, if self.shape[r as usize].is_none() { *inner } else { target }, 0);
                    } else if let Some(Shape::Adt(bs, _, _)) = self.shape[r as usize]
                        && let Some(Ok(want @ Ty::Struct(ws))) = want
                        && bs == self.prog.base_of(ws)
                        // (or a type of the program's own that it converts no instance of to another: exr's
                        // `IntegerBounds::from_dimensions(Vec2(0, 0))` with `size: impl Into<Vec2<usize>>`, whose only
                        // impl is the same `From<T> for T`, so the literals are usize. Not std's Option, whose
                        // `From<T> for Option<T>` makes `None` an `Option<Option<Id>>` or an `Option<Id>`, nor a type with
                        // a `From` of a type parameter's)
                        && (self.is_vec(bs) || !self.prog.is_prelude_struct(bs)
                            && !self.prog.user_traits.contains("Into") && !self.prog.user_traits.contains("From")
                            && !["From", "Into"].iter().any(|tr| self.prog.impl_targs.get(*tr).into_iter().flatten().any(|(self_ty, args, _)| {
                                let same = |t: &Ty| matches!(t, Ty::Struct(s) if self.prog.base_of(*s) == bs);
                                same(self_ty) && args.first().is_some_and(|a| same(a) || matches!(a, Ty::Param(_)))
                            })))
                    {
                        let w = self.known_g(want, pv);
                        self.unify(v, w);
                    } else if let Some(Shape::Arr(element, _)) = self.shape[r as usize]
                        && !self.prog.user_traits.contains("Into") && !self.prog.user_traits.contains("From")
                        && let Some(Ok(Ty::Struct(ws))) = want
                        && self.is_vec(self.prog.base_of(ws))
                        && let Some(&item) = self.prog.structs[ws as usize].args.first()
                    {
                        // (and an array of literals, `f([200, 1])`: std's `From<[T; N]> for Vec<T>`, so the literals
                        // are the Vec's elements)
                        self.literals_as(element, item, 0);
                    }
                    continue;
                }
                // (`B: AsRef<[u8]>` given a Vec, an array or a slice of literals, through references too,
                // `hex::encode([0xde, 0xad])`: std's one AsRef / AsMut / Borrow / BorrowMut of those to a slice is
                // `[T]`'s, so the literals are X)
                if let Some((tr, x)) = ["AsRef", "AsMut", "Borrow", "BorrowMut"].iter().find_map(|&tr| {
                    let rest = b.trim_start().strip_prefix(tr)?.trim_start().strip_prefix('<')?.strip_suffix('>')?.trim();
                    Some((tr, rest.strip_prefix('[')?.strip_suffix(']')?.trim()))
                }) && !self.prog.user_traits.contains(tr)
                    && let Some(Ok(item)) = crate::ast_summary::ty_of_text(x, None).map(|ts| self.prog.resolve_g(&ts, &names))
                    && (item.is_int() || item.is_float())
                {
                    let mut r = self.find(v);
                    for _ in 0..4 {
                        let Some(Shape::Ref(_, i)) = self.shape[r as usize] else { break };
                        r = self.find(i);
                    }
                    let element = match self.shape[r as usize] {
                        Some(Shape::Arr(element, _) | Shape::Slc(element)) => Some(element),
                        Some(Shape::Adt(bs, st, 1)) if self.is_vec(bs) => Some(self.adt_args[st as usize]),
                        _ => None,
                    };
                    if let Some(element) = element {
                        self.literals_as(element, item, 0);
                    }
                    continue;
                }
                // (and `F: Future<Output = R>`, an `async` block's `__AsyncFut<?T>` given: R is its T)
                let future = is_future_bound(b);
                if !b.contains('=') {
                    continue;
                }
                if !self.prog.callable_impl_bounds.is_empty() {
                    let root = self.find(v);
                    if matches!(self.shape[root as usize], Some(Shape::Known(Ty::Fn(_)) | Shape::Fnp(..)))
                        && self.known_in_full(v, 0)
                        && let Some(callback @ Ty::Fn(_)) = self.resolve(v)
                    {
                        let inferred: Vec<_> = pv.iter().map(|slot| {
                            let slot = (*slot)?;
                            self.known_in_full(slot, 0).then(|| self.resolve(slot)).flatten()
                        }).collect();
                        if let Some(answer) = self.prog.infer_callable_assoc_bound(callback, b, &names, &inferred) {
                            for ((slot, previous), ty) in pv.iter_mut().zip(inferred).zip(answer) {
                                let Some(ty) = ty.filter(|_| previous.is_none()) else { continue };
                                let value = self.known(ty);
                                if let Some(existing) = *slot {
                                    self.unify(existing, value);
                                } else {
                                    *slot = Some(value);
                                }
                            }
                        }
                    }
                }
                let tr = b.split('<').next().unwrap_or(b).trim().path_tail().unwrap_or(b);
                if self.prog.tdb.user.contains(tr) {
                    let complete = self.known_in_full(v, 0);
                    if !complete && g < 64 {
                        open |= 1 << g;
                    }
                    let subject = complete.then(|| self.resolve(v)).flatten().filter(|&ty| {
                        !self.prog.holds_placeholder(ty, 0) && !matches!(ty, Ty::Dyn(_))
                            && (matches!(ty, Ty::Fn(_)) || self.prog.callable_sig(ty).is_none())
                    });
                    if !complete || subject.is_some() {
                        let Some((_, arguments)) = crate::ast_summary::bound_args(b) else { continue };
                        let Some(args) = arguments.iter().map(|argument| {
                            let written = self.prog.resolve_g(argument, &names).ok()?;
                            let variable = self.known_g(written, pv);
                            self.known_in_full(variable, 0).then(|| self.resolve(variable)).flatten()
                        }).collect::<Option<Vec<_>>>() else { continue };
                        for (member, wanted) in crate::ast_summary::assoc_bindings(b) {
                            // (a binding of a supertrait's associated type, `X: Sub<Out = u16>` with `trait Sub: Base`
                            // and Out Base's: the value's projection on Base)
                            let tr: &str = if args.is_empty() {
                                self.prog.object_binding_owner(tr, &member)
                                    .filter(|o| *o != tr && self.prog.trait_ngen.get(*o) == Some(&1)).unwrap_or(tr)
                            } else {
                                tr
                            };
                            let project_result = args.is_empty() && self.prog.tdb.result_projection_pattern(tr, &member).is_some();
                            let wanted = if project_result {
                                self.prog.resolve_callable_bound_type(&wanted, &names, generics, None)
                            } else {
                                self.prog.resolve_g(&wanted, &names)
                            };
                            let Ok(wanted) = wanted else { continue };
                            let actual = project_result.then(|| self.result_projection_component(v, tr, &member, 0)).flatten().or_else(|| {
                                match subject {
                                    Some(ty @ Ty::Fn(_)) => self.prog.tdb.infer_closed_fn_binding(self.prog, ty, tr, &member, &args).map(|ty| self.known(ty)),
                                    Some(ty) => self.prog.tdb.infer_binding(self.prog, ty, tr, &member, &args).map(|ty| self.known(ty)),
                                    None => self.projection_var(v, tr, &args, &member),
                                }
                            });
                            if let Some(actual) = actual {
                                let bound = self.known_g(wanted, pv);
                                self.unify(bound, actual);
                            }
                        }
                        continue;
                    }
                }
                // (a number's own arithmetic, `T: Add<Output = U>` given f32: its Output is the number, which the
                // program writes no impl of (taffy's `Rect::horizontal_axis_sum`))
                if b.split('<').next().is_some_and(|tr| matches!(tr.trim().path_tail(), Some("Add" | "Sub" | "Mul" | "Div" | "Rem")))
                    && crate::ast_summary::bound_args(b).is_some_and(|(tr, args)| args.is_empty() && !self.prog.user_traits.contains(&tr))
                    && self.resolve(v).is_some_and(|t| t.is_int() || t.is_float())
                {
                    for (an, ts) in crate::ast_summary::assoc_bindings(b) {
                        if an != "Output" {
                            continue;
                        }
                        let Ok(want) = self.prog.resolve_g(&ts, &names) else { continue };
                        let w = self.known_g(want, pv);
                        self.unify(v, w);
                    }
                    continue;
                }
                // (std's `Deref for &T`, `&mut T`, Box<T> and Vec<T>: `C: Deref<Target = [P::Subpixel]>` given a `&[u8]`
                // makes P's Subpixel a u8, and so the `_` of a P that is a `Luma<_>` (image's `let i:
                // ImageBuffer<Luma<_>, _> = ImageBuffer::from_raw(w, h, bytes)`); a guard's by its element's variable)
                if b.contains("Target") && matches!(b.split('<').next().and_then(|tr| tr.trim().path_tail()), Some("Deref" | "DerefMut"))
                    && !self.prog.user_traits.contains("Deref")
                    && let Some((_, target)) = crate::ast_summary::assoc_bindings(b).into_iter().find(|(an, _)| an == "Target")
                    && let Some(actual) = self.builtin_deref_var(v).or_else(|| self.projection_var(v, "Deref", &[], "Target"))
                    && let Ok(want) = self.prog.resolve_g(&target, &names)
                {
                    let w = self.known_g(want, pv);
                    self.unify(w, actual);
                    continue;
                }
                let tuple_trait = if b.contains("Item") || future {
                    None
                } else {
                    let root = self.find(v);
                    let Some(Shape::Adt(base, _, _)) = self.shape[root as usize] else { continue };
                    let Some((tr, arguments)) = crate::ast_summary::bound_args(b) else { continue };
                    if self.prog.is_tuple(base) {
                        if !arguments.is_empty() || self.prog.trait_ngen.get(&tr) != Some(&1) {
                            continue;
                        }
                        Some(tr)
                    } else {
                        // (a struct of one impl of the trait that defines each associated type bound, `B: Body<Data =
                        // Bytes>` given `Empty::new()` (axum-core's `Body::empty`): `Empty<D>`'s `type Data = D`)
                        let prog = self.prog;
                        let names = crate::ast_summary::assoc_bindings(b);
                        let one = |an: &str| {
                            prog.assocs.iter().filter(|a| a.name == an && a.trait_name == tr && a.ngat == 0
                                && matches!(a.self_ty, Ty::Struct(sid) if prog.base_of(sid) == base)).count() == 1
                        };
                        if names.is_empty() || !names.iter().all(|(an, _)| one(an)) {
                            continue;
                        }
                        None
                    }
                };
                for (an, ts) in crate::ast_summary::assoc_bindings(b) {
                    let Ok(want) = self.prog.resolve_g(&ts, &names) else { continue };
                    let w = self.known_g(want, pv);
                    // (std's `IntoIterator for Vec<T>` / `[T; N]` by value: its Item is T, `I: IntoIterator<Item = R>`
                    // given `vec![]` (regex-syntax's `ClassUnicode::new(vec![])`); not a reference's, whose Item is &T)
                    let into_iter_item = an == "Item" && b.split('<').next().is_some_and(|tr| tr.trim().path_tail() == Some("IntoIterator"));
                    let r = self.find(v);
                    let array_item = into_iter_item && matches!(self.shape[r as usize], Some(Shape::Arr(..)));
                    let actual = match if array_item {
                        self.elem_of(v)
                    } else if future && an == "Output" {
                        self.future_output_var(v)
                    } else if let Some(tr) = &tuple_trait {
                        self.tuple_assoc_variable(v, tr, &an)
                    } else {
                        self.assoc_var(v, &an)
                    } {
                        Some(a) => Some(a),
                        None if into_iter_item => {
                            let r = self.find(v);
                            let by_value = match self.shape[r as usize] {
                                Some(Shape::Arr(..)) => true,
                                Some(Shape::Adt(bs, _, 1)) => self.is_vec(bs),
                                Some(Shape::Known(Ty::Struct(sid))) => self.is_vec(self.prog.base_of(sid)),
                                _ => false,
                            };
                            if by_value { self.elem_of(v) } else { None }
                        }
                        None => None,
                    };
                    if let Some(actual) = actual {
                        self.unify(w, actual);
                        if an == "Item" && let Ty::Param(index) = want
                            && let Some((_, bounds)) = generics.get(index as usize)
                            && bounds.iter().any(|b| b.contains("Borrow"))
                        {
                            self.unify_borrowed_item(w, bounds, &names, pv);
                        }
                    }
                }
            }
        }
        open
    }

    /// In S: IntoIterator<Item = R>, R: Borrow<E>, the item can still
    /// have open type arguments. If only reflexive Borrow applies, bounds
    /// on E can determine those arguments before R is fully known.
    fn unify_borrowed_item(&mut self, item: u32, bounds: &[String], names: &[&str], pv: &mut Vec<Option<u32>>) {
        let root = self.find(item);
        let Some(Shape::Adt(base, _, _)) = self.shape[root as usize] else { return };
        let p = self.prog;
        // Keep standard containers with borrowed views, and any user
        // type with a potentially competing Borrow impl, independent.
        if p.user_traits.contains("Borrow") || p.is_placeholder(base)
            || p.struct_item.get(base as usize).is_none_or(|&i| i >= p.prelude_from)
            || p.impl_targs.get("Borrow").into_iter().flatten().any(|&(subject, _, _)|
                matches!(subject, Ty::Param(_) | Ty::Assoc(_))
                || matches!(subject, Ty::Struct(s) if p.base_of(s) == base))
        {
            return;
        }
        for bound in bounds {
            if !bound.contains("Borrow") { continue; }
            let Some((tr, args)) = crate::ast_summary::bound_args(bound) else { continue };
            if tr == "Borrow" && let [query] = args.as_slice()
                && let Ok(pattern) = p.resolve_g(query, names)
            {
                let target = self.known_g(pattern, pv);
                self.unify(item, target);
            }
        }
    }

    /// A blanket tuple impl can expose an open tuple element through an
    /// associated type. Use its variable so an equality can fill the element.
    fn tuple_assoc_variable(&mut self, tuple: u32, trait_name: &str, name: &str) -> Option<u32> {
        let root = self.find(tuple);
        let Some(Shape::Adt(base, start, len)) = self.shape[root as usize] else { return None };
        let prog = self.prog;
        let mut defs = prog.assocs.iter().filter(|def| {
            def.name == name && def.trait_name == trait_name && def.ngat == 0
                && matches!(def.self_ty, Ty::Struct(sid) if prog.base_of(sid) == base)
        });
        let def = defs.next()?;
        if defs.next().is_some() {
            return None;
        }
        let Ty::Struct(sid) = def.self_ty else { return None };
        let args = &prog.structs[sid as usize].args;
        let variables = self.adt_vars_of(start, len);
        if args.len() != variables.len() || args.len() != def.ngen {
            return None;
        }
        let mut bindings = vec![None; def.ngen];
        for (&arg, variable) in args.iter().zip(variables) {
            let Ty::Param(parameter) = arg else { return None };
            let value = bindings.get_mut(parameter as usize)?;
            if value.replace(variable).is_some() {
                return None;
            }
        }
        Some(self.known_g(def.value, &mut bindings))
    }

    /// 型パラメータに `Fn(A) -> B` の境界があり、渡したのがクロージャなら A / B と単一化する
    pub fn unify_fn_bounds(&mut self, generics: &[(String, Vec<String>)], self_ty: Option<Ty>, pv: &mut Vec<Option<u32>>) {
        self.unify_range_bound_endpoints(generics, pv);
        self.int_lit_by_bounds(generics, pv);
        self.int_lit_by_borrow(generics, pv);
        let mut waiting = vec![];
        let prog = self.prog;
        for (g, (_, bounds)) in generics.iter().enumerate() {
            // (a bound of a program's trait with a callable supertrait is one too: `C: Callback` of `trait Callback:
            // Fn(i64) -> i64 {}` makes `|x| x + k` take an i64, and k with it)
            let implied = if bounds.iter().any(|b| b.starts_with("Fn")) { None } else { bounds.iter().find_map(|b| prog.callable_super_text(b)) };
            if implied.is_none() && !bounds.iter().any(|b| b.starts_with("Fn")) {
                if bounds.iter().any(|b| b.starts_with("AsyncFn")) {
                    self.unify_async_fn_bound(generics, self_ty, pv, g);
                }
                // (or a bound of a trait that a blanket impl gives the callables of a signature, nom's `F: Parser<I,
                // O, E>` of `impl<I, O, E, F: FnMut(I) -> IResult<I, O, E>> Parser<I, O, E> for F`: that signature with
                // the bound's arguments, so a combinator's result passed for F (`opt(char('-'))`) takes I from it)
                if let Some((signature, count)) = self.blanket_callable_bound(generics, self_ty, &bounds[..], pv.len()) {
                    let own = pv.len();
                    pv.resize(count.max(own), None);
                    let ks: Vec<u32> = signature.params.iter().map(|&t| self.known_g(t, pv)).collect();
                    let kr = self.known_g(signature.ret, pv);
                    pv.truncate(own);
                    match pv.get(g).copied().flatten() {
                        Some(v) => match self.callable(v, ks.len()) {
                            Some((cps, cr)) => {
                                for (c, k) in cps.into_iter().zip(ks) {
                                    self.unify(c, k);
                                }
                                self.unify(cr, kr);
                            }
                            None if self.defer > 0 && self.fn_bound_waits.len() < 64 => self.fn_bound_waits.push((v, ks, kr)),
                            None => {}
                        },
                        None => {}
                    }
                }
                continue;
            }
            let Some((_, ps, r)) = implied.map_or_else(|| bounds.iter().find_map(|b| crate::ast_summary::parse_fn_bound(b)), |b| crate::ast_summary::parse_fn_bound(&b)) else {
                continue;
            };
            let Some((cps, cr)) = pv.get(g).copied().flatten().and_then(|v| self.callable(v, ps.len())) else {
                waiting.push((g, ps, r));
                continue;
            };
            self.unify_fn_bound(generics, self_ty, pv, &ps, &r, cps, cr);
        }
        // (a parameter that another's bound made a callable after its turn (`fn mk<U, B: Fn(u8) -> U, F: Fn() -> B>`:
        // B is what F returns), or that the body of a closure argument, inferred after the call, makes one (`mk(|| |x|
        // x + 1)`: B is the inner closure only then, finish_fn_bound_waits): its bound once it is)
        for (g, ps, r) in waiting {
            let Some(v) = pv.get(g).copied().flatten() else { continue };
            if let Some((cps, cr)) = self.callable(v, ps.len()) {
                self.unify_fn_bound(generics, self_ty, pv, &ps, &r, cps, cr);
            } else if self.defer > 0 && self.fn_bound_waits.len() < 64 {
                let names: Vec<&str> = generics.iter().map(|g| g.0.as_str()).collect();
                let Some(ks) = ps.iter().map(|t| self.prog.resolve_callable_bound_type(t, &names, generics, self_ty).ok().map(|t| self.known_g(t, pv))).collect::<Option<Vec<u32>>>() else { continue };
                let Ok(rt) = self.prog.resolve_callable_bound_type(&r, &names, generics, self_ty) else { continue };
                let kr = self.known_g(rt, pv);
                self.fn_bound_waits.push((v, ks, kr));
            }
        }
    }
    /// The closures among the arguments of an ADT's value v, whose parameters the ADT bounds by a signature (`struct
    /// Guard<T, D, F: FnMut(&D, &mut T)>`): what they take and return, by the other arguments
    #[cold]
    pub fn unify_adt_closure_bounds(&mut self, v: u32, bounds: &[(usize, String)]) {
        let root = self.find(v);
        let Some(Shape::Adt(base, start, len)) = self.shape[root as usize] else { return };
        let prog = self.prog;
        let generics: Vec<(String, Vec<String>)> = prog.structs[base as usize].generics.iter().map(|g| (g.clone(), vec![])).collect();
        let mut arguments: Vec<Option<u32>> = self.adt_vars_of(start, len).into_iter().map(Some).collect();
        for (k, bound) in bounds {
            let Some(value) = arguments.get(*k).copied().flatten() else { continue };
            let closure = self.find(value);
            if !matches!(self.shape[closure as usize], Some(Shape::Clo(..))) {
                continue;
            }
            let Some((_, params, result)) = crate::ast_summary::parse_fn_bound(bound) else { continue };
            if let Some((taken, returned)) = self.callable(value, params.len()) {
                self.unify_fn_bound(&generics, None, &mut arguments, &params, &result, taken, returned);
            }
        }
    }
    /// The signature of the callables a blanket impl gives one of bounds' traits (`Parser<I, O, E>` of nom's `impl<I, O,
    /// E, F: FnMut(I) -> IResult<I, O, E>> Parser<I, O, E> for F`), in the type parameters of generics: the impl's
    /// with the bound's arguments and bindings. What it leaves open are the type parameters from `open` on, up to the
    /// number returned
    fn blanket_callable_bound(&self, generics: &[(String, Vec<String>)], self_ty: Option<Ty>, bounds: &[String], open: usize) -> Option<(crate::types::FnTy, usize)> {
        let prog = self.prog;
        if !prog.tdb.has_callable_signatures() {
            return None;
        }
        let names: Vec<&str> = generics.iter().map(|g| g.0.as_str()).collect();
        let mut found = None;
        for bound in bounds {
            let name = bound.split('<').next().unwrap_or(bound).trim();
            if !prog.blanket_traits.contains(name) || !bound.contains('<') {
                continue;
            }
            let Some((tr, arguments)) = crate::ast_summary::bound_args(bound) else { continue };
            let Some(arguments) = arguments.iter().map(|a| prog.resolve_callable_bound_type(a, &names, generics, self_ty).ok()).collect::<Option<Vec<Ty>>>() else { continue };
            let bindings: Vec<(String, Ty)> = if bound.contains('=') {
                crate::ast_summary::assoc_bindings(bound).into_iter()
                    .filter_map(|(name, t)| Some((name, prog.resolve_callable_bound_type(&t, &names, generics, self_ty).ok()?))).collect()
            } else {
                vec![]
            };
            let Some((signature, end)) = prog.tdb.bound_closure_signature(prog, &tr, &arguments, &bindings, Some(open)) else { continue };
            if found.is_some() {
                return None;
            }
            found = Some((signature.clone(), end));
        }
        found
    }
    /// The Fn bound (parameters ps, result r) of a type parameter whose value is a callable with parameters cps and
    /// result cr: one with the other
    #[allow(clippy::too_many_arguments)]
    fn unify_fn_bound(&mut self, generics: &[(String, Vec<String>)], self_ty: Option<Ty>, pv: &mut Vec<Option<u32>>, ps: &[crate::types::TySyn], r: &crate::types::TySyn, cps: Vec<u32>, cr: u32) {
        let names: Vec<&str> = generics.iter().map(|g| g.0.as_str()).collect();
        for (t, c) in ps.iter().zip(cps) {
            if let Ok(t) = self.prog.resolve_callable_bound_type(t, &names, generics, self_ty) {
                let k = self.known_g(t, pv);
                self.unify(c, k);
            }
        }
        if let Ok(t) = self.prog.resolve_callable_bound_type(r, &names, generics, self_ty) {
            let k = self.known_g(t, pv);
            self.unify(cr, k);
        }
    }
    /// An `AsyncFn(A) -> R` bound (`AsyncFnMut`, `AsyncFnOnce`) of a type parameter whose value is a callable: its
    /// parameters are A, and the output of the `__AsyncFut<T>` it returns (an async closure's) is R, once its body is
    /// inferred (finish_fn_bound_waits): `need(async || 1)` of `F: AsyncFn() -> u8` gives a u8, as rustc's
    fn unify_async_fn_bound(&mut self, generics: &[(String, Vec<String>)], self_ty: Option<Ty>, pv: &mut Vec<Option<u32>>, g: usize) {
        let Some((_, ps, r)) = generics[g].1.iter().filter(|b| b.starts_with("AsyncFn")).find_map(|b| crate::ast_summary::parse_async_fn_bound(b)) else { return };
        let Some((cps, cr)) = pv.get(g).copied().flatten().and_then(|v| self.callable(v, ps.len())) else { return };
        let names: Vec<&str> = generics.iter().map(|g| g.0.as_str()).collect();
        for (t, c) in ps.iter().zip(cps) {
            if let Ok(t) = self.prog.resolve_callable_bound_type(t, &names, generics, self_ty) {
                let k = self.known_g(t, pv);
                self.unify(c, k);
            }
        }
        let Ok(t) = self.prog.resolve_callable_bound_type(&r, &names, generics, self_ty) else { return };
        let k = self.known_g(t, pv);
        if !self.async_output(cr, k) && self.defer > 0 && self.async_out_waits.len() < 64 {
            self.async_out_waits.push((cr, k));
        }
    }
    /// The output T of `__AsyncFut<T>`, the value of variable f, with variable k: false while f is not known yet
    fn async_output(&mut self, f: u32, k: u32) -> bool {
        let root = self.find(f);
        match self.shape[root as usize] {
            None => false,
            Some(Shape::Adt(b, st, 1)) if self.prog.is_async_fut(b) => {
                let t = self.adt_args[st as usize];
                self.unify(t, k);
                true
            }
            _ => true,
        }
    }
    /// The Fn bounds that wait for their value to be a callable (unify_fn_bounds), once the closures of a call's
    /// arguments are inferred: those whose value is one now
    pub fn finish_fn_bound_waits(&mut self) {
        let mut k = 0;
        while k < self.async_out_waits.len() {
            let (f, t) = self.async_out_waits[k];
            if self.async_output(f, t) {
                self.async_out_waits.swap_remove(k);
            } else {
                k += 1;
            }
        }
        let mut k = 0;
        while k < self.fn_bound_waits.len() {
            let (v, n) = (self.fn_bound_waits[k].0, self.fn_bound_waits[k].1.len());
            let Some((cps, cr)) = self.callable(v, n) else {
                k += 1;
                continue;
            };
            let (_, ks, kr) = self.fn_bound_waits.swap_remove(k);
            for (c, t) in cps.into_iter().zip(ks) {
                self.unify(c, t);
            }
            self.unify(cr, kr);
        }
    }
    /// A range's endpoints meet its bound before integer fallback.
    fn unify_range_bound_endpoints(&mut self, generics: &[(String, Vec<String>)], pv: &mut [Option<u32>]) {
        use crate::types::TySyn;
        let trait_arg = |bound: &str, trait_name: &str| {
            let (name, _) = bound.split_once('<')?;
            let name = name.trim().path_tail()?;
            if name.strip_prefix("__p_").unwrap_or(name) != trait_name {
                return None;
            }
            let (_, mut args) = crate::ast_summary::bound_args(bound)?;
            (args.len() == 1).then(|| args.pop()).flatten()
        };
        for (index, (_, bounds)) in generics.iter().enumerate() {
            let Some(range) = pv.get(index).copied().flatten() else { continue };
            let root = self.find(range);
            let Some(Shape::Adt(base, start, len)) = self.shape[root as usize] else { continue };
            let range_name = self.prog.structs[base as usize].name.as_str();
            let endpoint = match (range_name.strip_prefix("__p_").unwrap_or(range_name), len) {
                ("Range" | "RangeInclusive" | "RangeFrom" | "RangeTo" | "RangeToInclusive", 1) => self.adt_args[start as usize],
                ("#tuple2", 2) => {
                    if !bounds.iter().any(|bound| trait_arg(bound, "RangeBounds").is_some()) {
                        continue;
                    }
                    let Some(payloads) = self.range_bound_pair_payloads(start) else { continue };
                    self.unify(payloads[0], payloads[1]);
                    payloads[0]
                }
                _ => continue,
            };
            // A range passed to a concrete Into target can determine an
            // unsuffixed endpoint from a unique From implementation.
            if len == 1 && let Some(bound) = bounds.iter().find(|b| trait_arg(b, "Into").is_some()) {
                self.hint_into(root, bound);
            }
            let query = match bounds.iter().find_map(|bound| trait_arg(bound, "RangeBounds")) {
                Some(TySyn::Prim(ty)) => Some(self.known(ty)),
                Some(TySyn::Named(name)) => {
                    let Some(query) = generics.iter().take(pv.len()).position(|(param, _)| param == &name) else { continue };
                    if pv[query].is_none() {
                        pv[query] = generics.iter().zip(&*pv).find_map(|((_, bounds), &key)| {
                            let key = key?;
                            let tied = bounds.iter().any(|bound| {
                                matches!(trait_arg(bound, "Borrow"), Some(TySyn::Named(arg)) if arg == name)
                            });
                            (tied && self.resolve(key).is_some_and(|ty| crate::traits::unique_reflexive_borrow(self.prog, ty))).then_some(key)
                        });
                    }
                    pv[query]
                }
                _ => None,
            };
            if let Some(query) = query {
                let root = self.find(endpoint);
                let endpoint = match self.shape[root as usize] {
                    Some(Shape::Ref(_, referent)) => referent,
                    _ => endpoint,
                };
                self.unify_endpoint_lits(endpoint, query, 0);
            }
        }
    }

    /// The integer literals of a range's endpoint take the query's types: the endpoint itself (`2..` of a
    /// `BTreeSet<u16>`), or one in a tuple of it (`(0, "x")..` of a `BTreeMap<(usize, &str), _>`), at the same place in
    /// the query's tuple. Nothing else of the endpoint is unified, so a mismatch is left to the bound's check
    fn unify_endpoint_lits(&mut self, endpoint: u32, query: u32, depth: u32) {
        if depth > 8 {
            return;
        }
        let root = self.find(endpoint);
        match self.shape[root as usize] {
            None if self.int_lit[root as usize] => self.unify(endpoint, query),
            Some(Shape::Adt(base, start, len)) if self.prog.is_tuple(base) => {
                let q = self.find(query);
                let parts: Vec<u32> = match self.shape[q as usize] {
                    Some(Shape::Adt(qb, qs, ql)) if qb == base && ql == len => (qs..qs + ql).map(|i| self.adt_args[i as usize]).collect(),
                    Some(Shape::Known(Ty::Struct(sid))) if self.prog.base_of(sid) == base && self.prog.structs[sid as usize].args.len() == len as usize => {
                        let args = self.prog.structs[sid as usize].args.clone();
                        args.into_iter().map(|t| self.known(t)).collect()
                    }
                    _ => return,
                };
                for (i, part) in parts.into_iter().enumerate() {
                    let e = self.adt_args[start as usize + i];
                    self.unify_endpoint_lits(e, part, depth + 1);
                }
            }
            _ => {}
        }
    }

    fn range_bound_pair_payloads(&mut self, start: u32) -> Option<[u32; 2]> {
        let mut payloads = [0; 2];
        for (index, payload) in payloads.iter_mut().enumerate() {
            let bound = self.find(self.adt_args[start as usize + index]);
            let Some(Shape::Adt(base, argument, 1)) = self.shape[bound as usize] else { return None };
            if !self.prog.is_std_bound(base) {
                return None;
            }
            *payload = self.adt_args[argument as usize];
        }
        Some(payloads)
    }

    /// `K: Borrow<Q>` with K an integer and Q an integer literal's variable: Q is K, an integer's one Borrow impl being
    /// its own (hashbrown's `map.get(&49)` of a `HashMap<u64, _>`, `fn get<Q: ?Sized + Hash + Equivalent<K>>(&self, k:
    /// &Q)` with `K: Borrow<Q>` through Equivalent's blanket impl), as rustc selects it, not the i32 default
    fn int_lit_by_borrow(&mut self, generics: &[(String, Vec<String>)], pv: &[Option<u32>]) {
        // (only where a parameter is an integer literal's variable still: most calls have none, and the bounds'
        // texts are not read for them)
        let lit = |this: &mut Self, v: Option<u32>| {
            v.is_some_and(|v| {
                let r = this.find(v);
                this.shape[r as usize].is_none() && this.int_lit.get(r as usize).copied().unwrap_or(false)
            })
        };
        if !pv.iter().any(|&v| lit(self, v)) {
            return;
        }
        for (g, (_, bounds)) in generics.iter().enumerate() {
            let Some(q) = bounds.iter().find_map(|b| {
                let b: String = b.chars().filter(|c| !c.is_whitespace()).collect();
                let q = b.strip_prefix("Borrow<").or_else(|| b.rsplit_once("::Borrow<").map(|x| x.1))?.strip_suffix('>')?.to_string();
                generics.iter().position(|x| x.0 == q)
            }) else {
                continue;
            };
            let (Some(kv), Some(qv)) = (pv.get(g).copied().flatten(), pv.get(q).copied().flatten()) else { continue };
            let qr = self.find(qv);
            if self.shape[qr as usize].is_some() || !self.int_lit.get(qr as usize).copied().unwrap_or(false) {
                continue;
            }
            if self.resolve(kv).is_some_and(|t| t.is_int()) {
                self.unify(qv, kv);
            }
        }
        // (and Q's own bound of a program's trait whose argument is that integer, `Q: Equivalent<K>` with K = u64:
        // equivalent's blanket impl asks `K: Borrow<Q>` of it, which only Q = u64 meets)
        let user = |tr: &str| self.prog.traits.get(tr).is_some_and(|ds| ds.iter().all(|&d| self.prog.item_of.get(d as usize).copied().flatten().is_some_and(|x| x < self.prog.prelude_from)));
        for (g, (_, bounds)) in generics.iter().enumerate() {
            let Some(qv) = pv.get(g).copied().flatten() else { continue };
            let qr = self.find(qv);
            if self.shape[qr as usize].is_some() || !self.int_lit.get(qr as usize).copied().unwrap_or(false) {
                continue;
            }
            let arg = bounds.iter().find_map(|b| {
                let b: String = b.chars().filter(|c| !c.is_whitespace()).collect();
                let (tr, rest) = b.split_once('<')?;
                if !user(tr.path_tail().unwrap_or(tr)) {
                    return None;
                }
                let a = rest.strip_suffix('>')?;
                generics.iter().position(|x| x.0 == a)
            });
            let Some(kv) = arg.and_then(|k| pv.get(k).copied().flatten()) else { continue };
            if self.resolve(kv).is_some_and(|t| t.is_int()) {
                self.unify(qv, kv);
            }
        }
    }

    /// An integer literal's variable passed as a type parameter that a where clause of the fn's bounds through a
    /// reference to it (`fn foo1<T>(x: &T) where for<'a, 'b> &'a T: Bar<'b>` and `impl<'a, 'b> Bar<'b> for &'a u32`
    /// only, called as `foo1(&42)`): the one integer type whose reference implements those traits, as rustc selects
    /// `&{integer}: Bar<'b>`, not the i32 default
    #[inline]
    pub fn int_lit_by_preds(&mut self, id: u32, pv: &[Option<u32>]) {
        let prog = self.prog;
        let any = *prog.ref_preds.get_or_init(|| prog.fn_preds.values().flatten().any(|p| matches!(p.0, crate::types::TySyn::Ref(..))));
        if any {
            self.int_lit_by_ref_preds(id, pv);
        }
    }

    #[cold]
    #[inline(never)]
    fn int_lit_by_ref_preds(&mut self, id: u32, pv: &[Option<u32>]) {
        let prog = self.prog;
        let Some(preds) = prog.fn_preds.get(&id) else { return };
        let generics = &prog.sigs[id as usize].generics;
        for (t, q, bounds) in preds {
            let crate::types::TySyn::Ref(m, inner) = t else { continue };
            let crate::types::TySyn::Named(n) = &**inner else { continue };
            if !q.is_empty() || bounds.is_empty() {
                continue;
            }
            let Some(v) = generics.iter().position(|g| &g.0 == n).and_then(|g| pv.get(g).copied().flatten()) else { continue };
            let root = self.find(v);
            if self.shape[root as usize].is_some() || !self.int_lit.get(root as usize).copied().unwrap_or(false) {
                continue;
            }
            self.int_by_traits(v, bounds, Some(*m));
        }
    }

    /// An integer literal's variable passed as a type parameter bounded by traits of the program's (`foo2(42)` with
    /// `fn foo2<I: Foo>` and `impl Foo for isize` only): the one integer type that implements them, as rustc selects
    /// `{integer}: Foo`, not the i32 default
    fn int_lit_by_bounds(&mut self, generics: &[(String, Vec<String>)], pv: &[Option<u32>]) {
        for (g, (_, bounds)) in generics.iter().enumerate() {
            if bounds.is_empty() {
                continue;
            }
            let Some(v) = pv.get(g).copied().flatten() else { continue };
            let root = self.find(v);
            // (or a reference to one, `load(&0)` with `fn load<T: LoadQuery<'a>>` and `impl<'a> LoadQuery<'a> for &'a u8`
            // only: the integer type whose reference implements them (borrowck/implementation-not-general-enough-ice-133252))
            if let Some(Shape::Ref(m, inner)) = self.shape[root as usize] {
                let ir = self.find(inner);
                if self.shape[ir as usize].is_none() && self.int_lit.get(ir as usize).copied().unwrap_or(false) {
                    self.int_by_traits(inner, bounds, Some(m));
                } else if let Some(Shape::Arr(element, len)) = self.shape[ir as usize] {
                    self.int_array_by_traits(element, len, bounds, Some(m));
                }
                continue;
            }
            // (or an array of them, `f([1, 2])` / `f(&[1, 2, 3])` with `fn f(x: impl AsSendBody)` and `impl<const N:
            // usize> AsSendBody for [u8; N]` and `.. for &[u8; N]` only: the integer type whose array (or a reference to
            // it) implements them, as rustc selects `[{integer}; 2]: AsSendBody`)
            if let Some(Shape::Arr(element, len)) = self.shape[root as usize] {
                self.int_array_by_traits(element, len, bounds, None);
                continue;
            }
            // (or an instance of an ADT with one among its arguments, `indirect(vec![10, 20])` with `fn indirect<T:
            // to_str>` and `impl<T: to_str> to_str for Vec<T>`: the impl of the bound's trait for it asks its own
            // parameters' bounds, as rustc selects `Vec<{integer}>: to_str` (traits/to-str))
            if let Some(Shape::Adt(_, _, len)) = self.shape[root as usize] {
                if len > 0 {
                    for b in bounds {
                        self.int_lit_by_impl(v, crate::traits::trait_name(b), 0);
                    }
                }
                continue;
            }
            if self.shape[root as usize].is_some() || !self.int_lit.get(root as usize).copied().unwrap_or(false) {
                continue;
            }
            self.int_by_traits(v, bounds, None);
        }
    }

    /// int_by_traits for the integer literals of an array of length len (or a reference to it)
    #[cold]
    #[inline(never)]
    fn int_array_by_traits(&mut self, element: u32, len: u32, bounds: &[String], by_ref: Option<bool>) {
        let root = self.find(element);
        if self.shape[root as usize].is_some() || !self.int_lit.get(root as usize).copied().unwrap_or(false)
            || len >= crate::types::CONST_LEN_BASE
        {
            return;
        }
        self.int_by_traits_of(element, bounds, by_ref, &|t| Ty::Array(intern(t), len));
    }

    #[cold]
    #[inline(never)]
    fn int_by_traits(&mut self, v: u32, bounds: &[String], by_ref: Option<bool>) {
        self.int_by_traits_of(v, bounds, by_ref, &|t| t);
    }

    /// The one integer type t whose `of(t)` (or a reference to it) meets bounds of traits of the program's
    fn int_by_traits_of(&mut self, v: u32, bounds: &[String], by_ref: Option<bool>, of: &dyn Fn(Ty) -> Ty) {
        use crate::traits::Ans;
        let prog = self.prog;
        let mut own = vec![];
        for b in bounds {
            let head = b.split('<').next().unwrap_or(b).trim();
            if prog.tdb.user.contains(head.path_tail().unwrap_or(head)) {
                own.push(b);
            } else if by_ref.is_some() {
                return;
            }
        }
        if own.is_empty() {
            return;
        }
        let mut hit = None;
        for t in [Ty::I8, Ty::I16, Ty::I32, Ty::I64, Ty::I128, Ty::Isize, Ty::U8, Ty::U16, Ty::U32, Ty::U64, Ty::U128, Ty::Usize] {
            let ty = by_ref.map_or(of(t), |m| Ty::Ref(m, intern(of(t))));
            let mut answer = Ans::Yes;
            for b in &own {
                answer = answer.and(prog.tdb.holds_exact(prog, ty, b));
                if answer == Ans::No {
                    break;
                }
            }
            match answer {
                Ans::No => {}
                Ans::Yes if hit.is_none() => hit = Some(t),
                _ => return,
            }
        }
        if let Some(t) = hit {
            let k = self.known(t);
            self.unify(v, k);
        }
    }

    /// int_lit_by_impl for a trait's default method called on recv, by the trait as the sig writes it (`Tr<T>`, a
    /// path): the name is cut out only for a receiver with type arguments, the one that can have a literal in them
    pub fn int_lit_by_trait_of(&mut self, recv: u32, trait_of: &str) {
        let mut root = self.find(recv);
        while let Some(Shape::Ref(_, inner)) = self.shape[root as usize] {
            root = self.find(inner);
        }
        let Some(Shape::Adt(_, st, len)) = self.shape[root as usize] else { return };
        // (a literal or an ADT, which can hold one, among the type arguments)
        let mut open = false;
        for i in st..st + len {
            let r = self.find(self.adt_args[i as usize]);
            open = match self.shape[r as usize] {
                None => self.int_lit.get(r as usize).copied().unwrap_or(false),
                Some(Shape::Adt(..)) => true,
                _ => false,
            };
            if open {
                break;
            }
        }
        if open {
            let tr = trait_of.split('<').next().unwrap_or(trait_of).trim();
            self.int_lit_by_impl(recv, tr.path_tail().unwrap_or(tr), 0);
        }
    }

    /// An integer literal's variable among the type arguments of the receiver of a trait's default method (`Some(3).hi()`
    /// with `impl<T: Speak> Speak for Option<T>` and `impl Speak for isize` only): the one impl of the trait for the
    /// receiver's type asks its parameters' bounds of them, which take the one integer type that meets them, as rustc
    /// selects `Option<{integer}>: Speak` (traits/bug-7183-generics), not the i32 default. An instance among the
    /// arguments goes on through its own impl (`Some(Some(3))`)
    #[inline]
    pub fn int_lit_by_impl(&mut self, recv: u32, tr: &str, depth: u32) {
        let mut root = self.find(recv);
        while let Some(Shape::Ref(_, inner)) = self.shape[root as usize] {
            root = self.find(inner);
        }
        if let Some(Shape::Adt(base, st, len)) = self.shape[root as usize]
            && len > 0
            && depth < 4
            && self.prog.tdb.user.contains(tr)
        {
            self.int_lit_by_impl_cold(root, base, st, len, tr, depth);
        }
    }

    /// Whether variable v is an instance, or a reference to one, with an integer literal's variable among its type
    /// arguments, at most 4 levels in
    pub(crate) fn holds_int_lit(&mut self, v: u32, depth: u32) -> bool {
        let r = self.find(v);
        match self.shape[r as usize] {
            None => depth > 0 && self.int_lit.get(r as usize).copied().unwrap_or(false),
            Some(Shape::Ref(_, inner)) if depth < 4 => self.holds_int_lit(inner, depth + 1),
            Some(Shape::Adt(_, st, len)) if depth < 4 => {
                for i in st..st + len {
                    let a = self.adt_args[i as usize];
                    if self.holds_int_lit(a, depth + 1) {
                        return true;
                    }
                }
                false
            }
            _ => false,
        }
    }

    #[cold]
    #[inline(never)]
    fn int_lit_by_impl_cold(&mut self, recv: u32, base: u32, st: u32, len: u32, tr: &str, depth: u32) {
        let prog = self.prog;
        let vars = self.adt_vars_of(st, len);
        let open = |s: &mut Self, v: u32| {
            let r = s.find(v);
            match s.shape[r as usize] {
                None => s.int_lit.get(r as usize).copied().unwrap_or(false),
                Some(Shape::Adt(..)) => true,
                _ => false,
            }
        };
        if !vars.iter().any(|&v| open(self, v)) {
            return;
        }
        let Some(clauses) = prog.tdb.clauses.get(tr) else { return };
        let of_base: Vec<&crate::traits::Clause> = clauses.iter().filter(|c| matches!(c.self_ty, Some(Ty::Struct(s)) if prog.base_of(s) == base)).collect();
        if of_base.is_empty() {
            self.int_lit_by_blanket_impl(recv, clauses);
            return;
        }
        // (the one of them whose self type the receiver's fits, of an impl for each length of a tuple among its
        // arguments (proptest's `TupleUnion<(WA<A>, WA<B>)>` and longer): the literals it puts at an integer type of
        // its own are of that type, the weights of `TupleUnion::new(((1, Arc::new(a)), (2, Arc::new(b))))` u32 as
        // `type WA<T> = (u32, Arc<T>)` has them, as rustc selects the impl)
        let mut fitting = vec![];
        for &c in &of_base {
            let Some(pattern) = c.self_ty else { continue };
            let mut fit = ImplFit { concrete: Some(Default::default()), ..ImplFit::default() };
            if self.fits_in(recv, pattern, 0, &mut fit) {
                fitting.push((c, fit));
            }
        }
        let mut params = vec![];
        let c = match (fitting.len(), of_base.as_slice()) {
            (1, _) => {
                let (c, fit) = fitting.pop().unwrap();
                params = fit.params;
                let concrete = fit.concrete.unwrap_or_default();
                for (var, ty) in concrete {
                    let r = self.find(var);
                    if self.shape[r as usize].is_none() && self.int_lit.get(r as usize).copied().unwrap_or(false) && ty.is_int() {
                        let k = self.known(ty);
                        self.unify(r, k);
                    }
                }
                c
            }
            (_, &[c]) => c,
            _ => return,
        };
        let Some(Ty::Struct(s)) = c.self_ty else { return };
        let args = &prog.structs[s as usize].args;
        if args.len() != vars.len() {
            return;
        }
        let blanket = clauses.iter().any(|c| matches!(c.self_ty, None | Some(Ty::Param(_))));
        // (and what the impl's type parameters are within an argument, a union's `A` in `TupleUnion<(WA<A>, WA<B>)>`:
        // the literals of a union in it, by the parameter's own bounds)
        let within: Vec<(Ty, u32)> = params.iter().enumerate()
            .filter_map(|(g, binds)| match binds.first() {
                Some(&FitBind::Var(v)) => Some((Ty::Param(g as u8), v)),
                _ => None,
            })
            .filter(|(g, _)| !args.contains(g)).collect();
        for (a, v) in args.iter().copied().zip(vars).chain(within) {
            let Ty::Param(_) = a else {
                // (a type without parameters the impl writes, `impl Sink for W<u16>` or `.. for W<Option<u16>>`: an
                // argument with a literal in it is that type, as rustc selects the one impl for `W<{integer}>`, not
                // the i32 default)
                if !blanket && !prog.has_param(a) && self.open_int_literal(v, 0) {
                    let t = self.known(a);
                    self.unify(v, t);
                }
                continue;
            };
            let bounds: Vec<&crate::traits::Pred> = c.body.iter().filter(|p| p.ty == a).collect();
            if bounds.is_empty() {
                continue;
            }
            let r = self.find(v);
            match self.shape[r as usize] {
                None if self.int_lit.get(r as usize).copied().unwrap_or(false) => {
                    let raw: Vec<String> = bounds.iter().map(|p| p.raw.clone()).collect();
                    self.int_by_traits(v, &raw, None);
                }
                Some(Shape::Adt(..)) => {
                    for p in bounds {
                        self.int_lit_by_impl(v, &p.tr, depth + 1);
                    }
                }
                _ => {}
            }
        }
    }

    /// int_lit_by_impl where no impl of the trait is for the receiver's type, only one blanket impl (`impl<I> Sum8 for
    /// I where I: Iterator<Item = u8>`): its where clauses' bindings on the receiver hold, `vec![1, 2].into_iter()`'s
    /// `<IntoIter<{integer}> as Iterator>::Item == u8`, as rustc selects the impl (assoc-type-projection-in-default-
    /// method), not the i32 default
    fn int_lit_by_blanket_impl(&mut self, recv: u32, clauses: &[crate::traits::Clause]) {
        let prog = self.prog;
        let mut blanket = clauses.iter().filter(|c| matches!(c.self_ty, None | Some(Ty::Param(_))));
        let (Some(c), None) = (blanket.next(), blanket.next()) else { return };
        let Some(own @ Ty::Param(_)) = c.self_ty else { return };
        for p in c.body.iter().filter(|p| p.ty == own && !p.eqs.is_empty()) {
            for (name, want) in &p.eqs {
                if prog.has_param(*want) {
                    continue;
                }
                let qualified = format!("{}{}:{name}", crate::ast_types::TRAIT_ASSOC, p.tr);
                let Some(actual) = self.assoc_var(recv, &qualified) else { continue };
                if !self.known_in_full(actual, 0) {
                    let w = self.known(*want);
                    self.unify(actual, w);
                }
            }
        }
    }

    /// v's type is known in full, before any default: no variable is left in it, not even an integer literal's that
    /// resolve would make an i32 (depth stops a cycle of shapes)
    pub fn known_in_full(&mut self, v: u32, depth: u32) -> bool {
        let mut memo = crate::fxhash::FxMap::default();
        self.known_in_full_m::<false>(v, depth, &mut memo)
    }

    /// known_in_full, each type variable once per question: shapes share their parts (`pair(pair(..))` gives both
    /// arguments one variable), which a walk without it would go through as a tree, in steps exponential in the
    /// nesting. A part is kept known in full, or not, only where the depth cut off nothing below it: a true, or the
    /// answer of its own shape
    fn known_in_full_m<const CALLABLES: bool>(&mut self, v: u32, depth: u32, memo: &mut crate::fxhash::FxMap<u32, bool>) -> bool {
        if depth > 64 {
            return false;
        }
        let r = self.find(v);
        if let Some(&k) = memo.get(&r) {
            return k;
        }
        let (k, own) = match self.shape[r as usize] {
            Some(Shape::Known(t)) => (!self.prog.has_param(t), true),
            Some(Shape::Ref(_, i) | Shape::Bx(i) | Shape::Arr(i, _) | Shape::Slc(i) | Shape::Ptr(_, i)) => (self.known_in_full_m::<CALLABLES>(i, depth + 1, memo), false),
            Some(Shape::Adt(_, st, l)) => (
                (st..st + l).all(|k| {
                    let a = self.adt_args[k as usize];
                    self.known_in_full_m::<CALLABLES>(a, depth + 1, memo)
                }),
                false,
            ),
            Some(Shape::Clo(start, count)) if CALLABLES => {
                let Some((id, captures, _, _)) = self.clo_info.get(&start) else { return false };
                let parents = self.prog.closures[id].n_parent;
                let variables: Vec<_> = captures.iter().copied()
                    .chain(self.adt_args[start as usize..(start + count + 1) as usize].iter().copied()).collect();
                (self.env.params.iter().take(parents).all(|(_, ty)| !self.prog.has_param(*ty))
                    && variables.into_iter().all(|var| self.known_in_full_m::<CALLABLES>(var, depth + 1, memo)), false)
            }
            Some(Shape::Fnp(start, count, _)) if CALLABLES => (
                (start..start + count + 1).all(|index| {
                    let var = self.adt_args[index as usize];
                    self.known_in_full_m::<CALLABLES>(var, depth + 1, memo)
                }),
                false,
            ),
            _ => (false, true),
        };
        if k || own {
            memo.insert(r, k);
        }
        k
    }
    /// 型変数 v の型 (まだ分からなければ None)。形の循環 (無限の型) があっても止まるように、深さを数える
    pub fn resolve(&mut self, v: u32) -> Option<Ty> {
        if self.resolve_depth > 256 {
            return None;
        }
        // (同じ型変数を何度も解かない: 入れ子のクロージャの型 (`dup(dup(..))`) は同じ部分を共有していて、記憶しないと
        // 段の数の指数になる。型変数の形が変わったら (link) 消す)
        let r = self.find(v);
        if self.rcache_ver != self.rver {
            self.rcache.clear();
            self.rcache_ver = self.rver;
        }
        if let Some(t) = self.rcache.get(&r) {
            return *t;
        }
        self.resolve_depth += 1;
        let t = self.resolve0(v);
        self.resolve_depth -= 1;
        if self.rcache_ver == self.rver {
            self.rcache.insert(r, t);
        }
        t
    }

    pub fn array_with_len_var(&mut self, elem: u32, encoded_len: u32, length: u32) -> u32 {
        let array = self.with(Shape::Arr(elem, encoded_len));
        self.len_vars.insert(array, length);
        array
    }

    fn open_callable_result(s: &str) -> bool {
        s.contains('_') && s.split_once("->").is_some_and(|(_, output)|
            output.split(|c: char| !c.is_alphanumeric() && c != '_').any(|word| word == "_"))
    }

    fn dyn_signature_vars(&mut self, object: u32) -> Option<(u32, u32)> {
        let root = self.find(object);
        (0..self.dyn_fn_args.len()).find_map(|i| {
            let (o, st, n) = self.dyn_fn_args[i];
            (self.find(o) == root).then_some((st, n))
        })
    }

    /// A trait object type `s` with its type parameters in the trait's arguments (dyn_args), with what the variables of
    /// those became, once each is known
    #[cold]
    fn resolve_dyn_args(&mut self, r: u32, s: &'static String) -> Option<Ty> {
        let (start, n) = (0..self.dyn_args.len()).find_map(|i| {
            let (object, start, n) = self.dyn_args[i];
            (self.find(object) == r).then_some((start, n))
        })?;
        let (_, args) = crate::ast_summary::bound_args(crate::types::dyn_autos(s).0)?;
        if args.len() != n as usize {
            return None;
        }
        let mut sol = vec![None; 256];
        for (j, arg) in args.iter().enumerate() {
            let pattern = self.prog.resolve_g(arg, &[]).ok()?;
            if self.prog.has_param(pattern) {
                let actual = self.resolve(self.adt_args[start as usize + j])?;
                if self.prog.has_param(actual) || !self.prog.match_ty(pattern, actual, &mut sol) {
                    return None;
                }
            }
        }
        let object = self.prog.partial_subst(Ty::Dyn(s), &sol);
        (!self.prog.has_param(object)).then_some(object)
    }

    fn resolve0(&mut self, v: u32) -> Option<Ty> {
        let r = self.find(v);
        match self.shape[r as usize] {
            Some(Shape::Known(Ty::Dyn(s))) if Self::open_callable_result(s) => {
                let principal = crate::types::dyn_autos(s).0;
                let (inputs, _) = principal.split_once("->")?;
                let (st, n) = self.dyn_signature_vars(r)?;
                let ret = self.resolve(self.adt_args[(st + n) as usize])?;
                let output = self.prog.dyn_src(ret, "")?;
                Some(Ty::Dyn(crate::types::intern_str(&format!("{inputs}-> {output}{}", &s[principal.len()..]))))
            }
            Some(Shape::Known(t @ Ty::Dyn(s))) if !self.dyn_args.is_empty() && self.prog.has_param(t) => Some(self.resolve_dyn_args(r, s).unwrap_or(t)),
            Some(Shape::Known(t)) => Some(t),
            Some(Shape::Ref(m, i)) => Some(Ty::Ref(m, intern(self.resolve(i)?))),
            Some(Shape::Bx(i)) => Some(Ty::Box(intern(self.resolve(i)?))),
            Some(Shape::Arr(e, n)) => {
                // (a callee's const parameter's length: what its variable became, see len_vars)
                let n = match self.len_vars.get(&r).copied() {
                    Some(lv) => match self.resolve(lv)? {
                        Ty::Array(_, l) => l,
                        _ => return None,
                    },
                    None => n,
                };
                Some(Ty::Array(intern(self.resolve(e)?), n))
            }
            Some(Shape::Slc(e)) => Some(Ty::Slice(intern(self.resolve(e)?))),
            Some(Shape::Ptr(m, e)) => Some(Ty::Ptr(m, intern(self.resolve(e)?))),
            Some(Shape::Adt(b, st, l)) => {
                let mut args = vec![];
                for v in self.adt_vars_of(st, l) {
                    args.push(self.resolve(v)?);
                }
                self.prog.instantiate(b, args).ok().map(Ty::Struct)
            }
            Some(Shape::Fnp(st, n, abi)) => {
                let mut ps = vec![];
                for i in 0..n {
                    ps.push(self.resolve(self.adt_args[(st + i) as usize])?);
                }
                let ret = self.resolve(self.adt_args[(st + n) as usize])?;
                Some(Ty::Fn(crate::types::intern_fn(crate::types::FnTy { variadic: abi.variadic, static_adt_output: abi.static_adt_output, foreign_abi: abi.foreign_abi, is_unsafe: abi.is_unsafe, params: ps, ret })))
            }
            Some(Shape::Clo(st, n)) => {
                // クロージャの struct: 親の型引数 + キャプチャ + 注釈のない引数 + 戻り値
                let (fid, caps, free, cexpr) = self.clo_info.get(&st)?.clone();
                let cd = self.prog.closures.get(&fid)?;
                let (n_parent, sid) = (cd.n_parent, cd.sid);
                let moved = cd.moved.clone();
                let mut args = vec![];
                for i in 0..n_parent {
                    args.push(self.env.params.get(i)?.1);
                }
                let mut fields = cd.owning_fields.iter().peekable();
                let mut markers = Vec::with_capacity(cd.owning_fields.len());
                // SAFETY: cexpr points into the body the inference runs over.
                let closure = unsafe { &*cexpr };
                let edition = self.prog.edition_of_fn(cd.parent);
                let explicit_move = matches!(closure, crate::parse::Expr::Closure(true, ..));
                let receiver_call = (!explicit_move).then(|| crate::ast_closure::direct_self_field_call(closure)).flatten();
                let consumes_receiver = receiver_call.is_some_and(|(field, method)|
                    self.prog.consumes_generic_receiver_field(cd.parent, field, method));
                for (i, cv) in caps.into_iter().enumerate() {
                    let t = self.resolve(cv)?;
                    if fields.peek().is_some_and(|(index, _)| *index == i) {
                        let (_, field) = fields.next().unwrap();
                        let field_call = cd.captures[i] == "self" && receiver_call.is_some_and(|(receiver, _)| receiver == field);
                        if (!field_call || consumes_receiver)
                            && let Some(projected) = self.prog.closure_capture_field(closure, &cd.captures[i], t, field, explicit_move || consumes_receiver && field_call, edition)
                        {
                            markers.push(Ty::Bool);
                            args.push(projected);
                            continue;
                        }
                        markers.push(Ty::Unit);
                    }
                    // (one the body gives away by its name, moved for its type: held by value, as the lowering
                    // decides it (Program::moved_by_name))
                    let by_value = moved.get(i).copied().unwrap_or(false)
                        || consumes_receiver && cd.captures[i] == "self"
                        || cd.captures.get(i).is_some_and(|n| self.prog.capture_moves_by_value(closure, n, t, edition));
                    args.push(if by_value { t } else { Ty::Ptr(true, intern(t)) });
                }
                for i in free {
                    let pv = self.adt_args[st as usize + i];
                    args.push(self.resolve(pv)?);
                }
                args.extend(markers);
                let rv = self.adt_args[(st + n) as usize];
                args.push(self.resolve(rv)?);
                self.prog.instantiate(sid, args).ok().map(Ty::Struct)
            }
            None if self.float_lit[r as usize] => Some(Ty::F64),
            None if self.int_lit[r as usize] => Some(Ty::I32),
            None => None,
        }
    }
    pub fn deref_var(&mut self, v: u32) -> u32 {
        self.deref_var_at(v, 0)
    }

    fn deref_var_at(&mut self, v: u32, depth: u8) -> u32 {
        let r = self.find(v);
        let sid = match self.shape[r as usize] {
            Some(Shape::Ref(_, i)) | Some(Shape::Ptr(_, i)) | Some(Shape::Bx(i)) => return i,
            Some(Shape::Known(Ty::Struct(sid))) => sid,
            Some(Shape::Adt(b, _, _)) => b,
            _ => return self.var(),
        };
        // Dereferencing a Pin borrows the target of its pointer. The prelude's
        // helper exposes the pointer itself so lowering can preserve its metadata.
        if self.prog.is_prelude_pin(sid) {
            if let [pointer] = self.adt_view(v, self.prog.base_of(sid)).as_slice() {
                let root = self.find(*pointer);
                if let Some(Shape::Ref(_, target) | Shape::Bx(target)) = self.shape[root as usize] {
                    return target;
                }
            }
        }
        let base = self.prog.base_of(sid);
        if self.is_vec(base)
            && self.prog.struct_item.get(base as usize).is_some_and(|&item| item >= self.prog.std_items_from)
            && let [element] = self.adt_view(v, base).as_slice()
        {
            return self.with(Shape::Slc(*element));
        }
        // (a type with a Deref impl, `*b` of a `Ref<T>`: its target, as field_at takes it (`let p; p = &*b;`))
        let d = self.prog.std_method(sid, "deref");
        match d.map(|d| self.prog.sigs[d as usize].ret) {
            Some(Ty::Ref(_, t)) if !self.prog.has_param(*t) && *t != Ty::Struct(sid) => self.known(*t),
            // (a target that names the impl's parameters, `impl<A: Array> Deref for SmallVec<A> { type Target =
            // [A::Item]; }`, of a known instance: with the instance's arguments)
            Some(Ty::Ref(_, t)) if !matches!(t, Ty::Param(_)) && matches!(self.shape[r as usize], Some(Shape::Known(_))) && !self.prog.has_param(Ty::Struct(sid)) => {
                let sig = &self.prog.sigs[d.unwrap() as usize];
                let mut sol = vec![None; sig.generics.len()];
                let full = sig
                    .self_ty
                    .filter(|&st| crate::traits::mtch(self.prog, st, Ty::Struct(sid), &mut sol, false, 0))
                    .and_then(|_| sol.iter().copied().collect::<Option<Vec<Ty>>>());
                match full.map(|f| self.prog.subst(*t, &f)) {
                    Some(x) if !self.prog.has_param(x) && x != Ty::Struct(sid) => self.known(x),
                    _ => self.var(),
                }
            }
            Some(Ty::Ref(_, Ty::Param(i))) => {
                let vars = self.adt_view(v, self.prog.base_of(sid));
                let method = d.unwrap();
                if let Some(&var) = self.deref_arg(method, *i).and_then(|k| vars.get(k)) {
                    return var;
                }
                // An explicit *wrapper uses the same associated bound as
                // the implicit deref in wrapper.clone().
                let generics = &self.prog.sigs[method as usize].generics;
                if let Some((name, _)) = generics.get(*i as usize) && !self.prog.user_traits.contains("Deref") {
                    for (g, (_, bounds)) in generics.iter().enumerate() {
                        if let Some(&var) = self.deref_arg(method, g as u8).and_then(|k| vars.get(k))
                            && bounds.iter().any(|b| b.split('<').next().is_some_and(|tr| tr.trim().path_tail() == Some("Deref"))
                                && crate::ast_summary::assoc_bindings(b).iter().any(|(n, ty)| n == "Target" && matches!(ty, crate::types::TySyn::Named(t) if t == name)))
                        {
                            if let Some(t) = self.builtin_deref_var(var) {
                                return t;
                            }
                            if depth < 16 && self.find(var) != r {
                                return self.deref_var_at(var, depth + 1);
                            }
                        }
                    }
                }
                self.var()
            }
            // (String and Vec, whose derefs the compiler knows: `str`, `[T]`)
            None => {
                let b = self.prog.base_of(sid);
                match (self.prog.structs[b as usize].name.as_str(), self.prog.structs[b as usize].generics.len()) {
                    ("String", 0) => self.known(Ty::Str),
                    ("Vec", 1) => {
                        let vars = self.adt_view(v, b);
                        self.with(Shape::Slc(vars[0]))
                    }
                    _ => self.var(),
                }
            }
            _ => self.var(),
        }
    }
    /// Of a Deref impl's `deref` (d) whose target is its parameter i, the place of the type's argument that is that
    /// parameter: `impl<B, A> Deref for Wrap<A, B> { type Target = A }` gives Wrap's first, not its second
    fn deref_arg(&self, d: u32, i: u8) -> Option<usize> {
        let Some(Ty::Struct(st)) = self.prog.sigs[d as usize].self_ty else { return None };
        self.prog.structs[st as usize].args.iter().position(|&a| a == Ty::Param(i))
    }
    /// The target of a Deref impl's `deref` (d) that is a struct naming the impl's parameters, for the receiver's type
    /// arguments vars: `Ctx<'a, W>` of `impl<'a, W> Deref for Guard<'a, '_, W>` (cpp_demangle), also behind a reference
    /// (`type Target = &'a Unit<R>` of gimli's UnitRef)
    fn deref_struct_target(&mut self, d: u32, mut target: Ty, vars: &[u32]) -> Option<u32> {
        while let Ty::Ref(_, inner) = target {
            target = *inner;
        }
        let sig = &self.prog.sigs[d as usize];
        let (Some(Ty::Struct(st)), Ty::Struct(_)) = (sig.self_ty, target) else { return None };
        if self.prog.mentions_assoc(target) {
            return None;
        }
        let mut params = vec![None; sig.generics.len()];
        for (arg, &v) in self.prog.structs[st as usize].args.iter().zip(vars) {
            if let Ty::Param(i) = arg && let Some(slot) = params.get_mut(*i as usize) {
                slot.get_or_insert(v);
            }
        }
        Some(self.known_g(target, &mut params))
    }

    /// 自動 deref しながらフィールドの型を引く
    pub(crate) fn field(&mut self, base: u32, name: &str) -> (u32, Option<crate::program::PathNesting>) {
        self.field_at(base, name, 0)
    }
    /// (depth: the derefs followed. As far as rustc's recursion limit (128): a cycle through other types (`A` to `B` to
    /// `A`) ends, and lowering reports it (E0055))
    fn field_at(&mut self, base: u32, name: &str, depth: u32) -> (u32, Option<crate::program::PathNesting>) {
        let v = self.deref_expr(base);
        let r = self.find(v);
        let sid = match self.shape[r as usize] {
            Some(Shape::Known(Ty::Struct(sid))) => sid,
            Some(Shape::Adt(b, _, _)) => b,
            _ => return (self.var(), None),
        };
        let b = self.prog.base_of(sid);
        let vars = self.adt_view(v, b);
        match self.prog.field(b, name).filter(|_| self.prog.inaccessible_field(b, name, None).is_none()) {
            Some((ft, _)) => (self.field_var(ft, &vars), self.prog.field_path(b, name)),
            // (フィールドがなく Deref を実装した型 (`self.prog` で self: &Inf → Solver): deref の先のフィールド)
            None => match self.prog.std_method(sid, "deref").map(|d| (d, self.prog.sigs[d as usize].ret)) {
                // (not to itself: `impl Deref for Foo { type Target = Foo }` would never end)
                Some((_, Ty::Ref(_, t))) if depth < 128 && !self.prog.has_param(*t) && !matches!(t, Ty::Str | Ty::Slice(_) | Ty::Dyn(_)) && *t != Ty::Struct(sid) => {
                    let k = self.known(*t);
                    self.field_at(k, name, depth + 1)
                }
                // The target may come from a bound on another parameter,
                // as in impl<T, R: Deref<Target = T>> Deref for View<R>.
                Some((_, Ty::Ref(_, Ty::Param(_)))) if depth < 128 => {
                    let k = self.deref_var(v);
                    self.field_at(k, name, depth + 1)
                }
                Some((d, Ty::Ref(_, t))) if depth < 128 && *t != Ty::Struct(sid) => match self.deref_struct_target(d, *t, &vars) {
                    Some(k) => self.field_at(k, name, depth + 1),
                    None => (self.var(), None),
                },
                _ => (self.var(), None),
            },
        }
    }

    /// struct (vi = None) / バリアント (vi = Some) の値を作る式: 実引数をフィールド型と単一化する
    pub fn adt_ctor(&mut self, sid: u32, vi: Option<usize>, args: Vec<(String, u32)>) -> u32 {
        let base = self.prog.base_of(sid);
        let n = self.prog.structs[base as usize].generics.len();
        let vars: Vec<u32> = (0..n).map(|_| self.var()).collect();
        let fields: Vec<(String, Ty)> = {
            let sd = &self.prog.structs[base as usize];
            let f = match vi {
                Some(vi) => &sd.variants[vi].fields,
                None => &sd.fields,
            };
            f.iter().map(|x| (x.0.clone(), x.1)).collect()
        };
        for (name, a) in args {
            if let Some((_, ft)) = fields.iter().find(|f| f.0 == name) {
                let k = self.field_var(*ft, &vars);
                self.unify(a, k);
            }
        }
        if n == 0 {
            self.known(Ty::Struct(base))
        } else {
            // (an integer literal for a parameter that the struct bounds by a trait of the program's, `Thing { a: 1, b:
            // 2 }` with `struct Thing<F: Foo>` and `impl Foo for isize` only: the one integer type that implements it,
            // as rustc selects `{integer}: Foo` for the type's well-formedness (associated-types-ref-in-struct-literal))
            if !self.prog.adt_trait_bounds.is_empty() {
                self.int_lit_by_adt_bounds(base, &vars);
            }
            self.adt(base, vars)
        }
    }

    #[cold]
    #[inline(never)]
    fn int_lit_by_adt_bounds(&mut self, base: u32, vars: &[u32]) {
        let prog = self.prog;
        let Some(bounds) = prog.adt_trait_bounds.get(&base) else { return };
        for (k, tr) in bounds {
            let Some(&v) = vars.get(*k) else { continue };
            let root = self.find(v);
            match self.shape[root as usize] {
                None if self.int_lit.get(root as usize).copied().unwrap_or(false) => {
                    self.int_by_traits(v, std::slice::from_ref(tr), None);
                }
                // (or an instance of an ADT with one among its arguments, by the impl of the trait for it, as
                // int_lit_by_bounds)
                Some(Shape::Adt(_, _, len)) if len > 0 => {
                    self.int_lit_by_impl(v, tr, 0);
                }
                _ => {}
            }
        }
    }

    /// 配列 / スライス (参照越しも) の要素の型変数
    pub fn elem_of(&mut self, v: u32) -> Option<u32> {
        let v = self.deref_expr(v);
        let r = self.find(v);
        match self.shape[r as usize] {
            Some(Shape::Arr(e, _)) | Some(Shape::Slc(e)) => Some(e),
            // Vec<T> も添字・for で T を取り出せる
            Some(Shape::Known(Ty::Struct(sid))) if self.is_vec(self.prog.base_of(sid)) => {
                let a = *self.prog.structs[sid as usize].args.first()?;
                Some(self.known(a))
            }
            Some(Shape::Adt(b, st, l)) if self.is_vec(b) && l == 1 => {
                Some(self.adt_args[st as usize])
            }
            // (a RefCell's Ref / RefMut or a MutexGuard: the elements of what it guards, `for x in c.borrow().iter()`)
            Some(Shape::Known(Ty::Struct(sid))) if self.is_guard(self.prog.base_of(sid)) => {
                let a = *self.prog.structs[sid as usize].args.first()?;
                let k = self.known(a);
                self.elem_of(k)
            }
            Some(Shape::Adt(b, st, l)) if self.is_guard(b) && l == 1 => {
                let a = self.adt_args[st as usize];
                self.elem_of(a)
            }
            _ => None,
        }
    }

    /// The element of std's `Cow<[T]>` (the prelude's `Cow<T>`), through references: what a range of it, `c[a..b]`,
    /// is a slice of, by its Deref
    pub fn cow_elem(&mut self, v: u32) -> Option<u32> {
        let v = self.deref_expr(v);
        let r = self.find(v);
        let cow = |s: &Self, base: u32| s.prog.struct_index.get("Cow") == Some(&base) && s.prog.struct_item.get(base as usize).is_none_or(|&i| i >= s.prog.prelude_from);
        match self.shape[r as usize] {
            Some(Shape::Known(Ty::Struct(sid))) if cow(self, self.prog.base_of(sid)) => {
                let a = *self.prog.structs[sid as usize].args.first()?;
                Some(self.known(a))
            }
            Some(Shape::Adt(b, st, 1)) if cow(self, b) => Some(self.adt_args[st as usize]),
            _ => None,
        }
    }

    /// What std's Rc or Arc (the prelude's), through references, points to: `t[i]` / `t[a..]` of one indexes that, as
    /// neither has an Index of its own (`tokens[i..]` of a `&mut Arc<Vec<T>>`)
    pub fn rc_pointee(&mut self, v: u32) -> Option<u32> {
        let v = self.deref_expr(v);
        let r = self.find(v);
        match self.shape[r as usize] {
            Some(Shape::Known(t @ Ty::Struct(_))) => {
                let (_, inner) = self.prog.rc_receiver(t)?;
                Some(self.known(inner))
            }
            Some(Shape::Adt(b, st, 1)) if self.prog.is_prelude_rc(b) => Some(self.adt_args[st as usize]),
            _ => None,
        }
    }

    /// RefCell's Ref / RefMut, or MutexGuard: a guard that derefs to its one type argument
    pub fn is_guard(&self, base: u32) -> bool {
        matches!(self.prog.structs[base as usize].name.as_str(), "Ref" | "RefMut" | "MutexGuard" | "PeekMut")
    }

    pub fn is_vec(&self, base: u32) -> bool {
        self.prog.struct_index.get("Vec") == Some(&base)
    }

    /// Whether base is std's Option (the prelude's, not a program's type of the name)
    fn is_std_option(&self, base: u32) -> bool {
        self.prog.struct_index.get("Option") == Some(&base)
            && self.prog.struct_item.get(base as usize).is_some_and(|&item| item >= self.prog.prelude_from)
    }

    /// Whether base is std's VecDeque (the prelude's, not a program's type of the name)
    fn is_std_deque(&self, base: u32) -> bool {
        self.prog.struct_index.get("VecDeque") == Some(&base)
            && self.prog.struct_item.get(base as usize).is_some_and(|&item| item >= self.prog.prelude_from)
    }

    /// Option<t> の型変数
    pub fn option_of(&mut self, t: u32) -> u32 {
        match self.prog.struct_index.get("Option") {
            Some(&ob) => self.adt(ob, vec![t]),
            None => self.var(),
        }
    }

    /// パターンのフィールド: v (auto-deref 済み) を base のインスタンスとして見て、フィールド型の型変数を返す
    pub fn pat_fields(&mut self, v: u32, sid: u32, vi: Option<usize>) -> Vec<(String, u32)> {
        let base = self.prog.base_of(sid);
        let vars = self.adt_view(v, base);
        if vars.is_empty() {
            let k = self.known(Ty::Struct(base));
            self.unify(v, k);
        }
        let fields: Vec<(String, Ty)> = {
            let sd = &self.prog.structs[base as usize];
            let f = match vi {
                Some(vi) => &sd.variants[vi].fields,
                None => &sd.fields,
            };
            f.iter().map(|x| (x.0.clone(), x.1)).collect()
        };
        fields
            .into_iter()
            .map(|(n, t)| (n, self.field_var(t, &vars)))
            .collect()
    }
    /// 呼び出し: 実引数を仮引数型と単一化して戻り値型を返す。skip はレシーバの分
    /// 型パラメータを含む型を、呼び出しごとの新しい型変数 (pv) で置き換えて作る
    pub fn known_g(&mut self, t: Ty, pv: &mut Vec<Option<u32>>) -> u32 {
        match t {
            // (each `_` written in a type is a variable of its own: `Result<_, Result<_, _>>`)
            Ty::Param(crate::program::HOLE) => self.var(),
            Ty::Param(i) => match pv.get(i as usize).copied().flatten() {
                Some(v) => v,
                None => {
                    let v = self.var();
                    if pv.len() <= i as usize {
                        pv.resize(i as usize + 1, None);
                    }
                    pv[i as usize] = Some(v);
                    v
                }
            },
            Ty::Ref(m, inner) => {
                let i = self.known_g(*inner, pv);
                self.with(Shape::Ref(m, i))
            }
            Ty::Box(Ty::Param(crate::program::HOLE)) => self.known(t),
            Ty::Box(inner) => {
                let i = self.known_g(*inner, pv);
                self.with(Shape::Bx(i))
            }
            Ty::Array(e, n) => {
                let i = self.known_g(*e, pv);
                // (a length that is a const parameter of what is instantiated: its variable, see len_vars)
                if n >= crate::types::CONST_LEN_BASE && !pv.is_empty() {
                    let k = (n - crate::types::CONST_LEN_BASE) as usize;
                    let lv = match pv.get(k).copied().flatten() {
                        Some(v) => v,
                        None => {
                            let v = self.var();
                            if pv.len() <= k {
                                pv.resize(k + 1, None);
                            }
                            pv[k] = Some(v);
                            v
                        }
                    };
                    if let Some(Ty::Array(_, l)) = self.resolve(lv) {
                        return self.with(Shape::Arr(i, l));
                    }
                    return self.array_with_len_var(i, n, lv);
                }
                self.with(Shape::Arr(i, n))
            }
            Ty::Ptr(m, e) => {
                let i = self.known_g(*e, pv);
                self.with(Shape::Ptr(m, i))
            }
            Ty::Slice(e) => {
                let i = self.known_g(*e, pv);
                self.with(Shape::Slc(i))
            }
            Ty::Struct(sid) if self.prog.has_param(t) => {
                let sd = &self.prog.structs[sid as usize];
                let (base, args) = (sd.base.unwrap(), sd.args.clone());
                let vars: Vec<u32> = args.into_iter().map(|a| self.known_g(a, pv)).collect();
                self.adt(base, vars)
            }
            // (a fn pointer type that names the parameters, a constructor's field `fn(u8) -> O` or a callee's parameter:
            // its parameters and result as variables, so a closure coerced to it decides them, `D(|_| 3)`, as a
            // written `fn(u8) -> _` does)
            Ty::Fn(f) if self.prog.has_param(t) => {
                let (ps, r) = (f.params.clone(), f.ret);
                let n = ps.len() as u32;
                let vs: Vec<u32> = ps.into_iter().chain([r]).map(|x| self.known_g(x, pv)).collect();
                let st = self.adt_args.len() as u32;
                self.adt_args.extend(vs);
                self.with(Shape::Fnp(st, n, f.qualifiers()))
            }
            Ty::Assoc(a) => {
                let b = self.known_g(a.base, pv);
                let goal = (self.find(b), a.name.as_str());
                // An associated definition can call known_g with the same
                // projection, or keep expanding it with fresh receiver variables.
                if self.active_projections.len() < 16 && !self.active_projections.contains(&goal) {
                    self.active_projections.push(goal);
                    let resolved = self.gat_var(b, goal.1).or_else(|| self.assoc_var(b, goal.1));
                    self.active_projections.pop();
                    if let Some(v) = resolved {
                        self.open_gat = None;
                        return v;
                    }
                }
                // Retry after more of the receiver and its bounds are known.
                let v = self.var();
                if let Some(own) = self.open_gat.take() {
                    self.gat_args.insert(v, own);
                }
                self.assoc_later.push((b, a.name.clone(), v));
                v
            }
            Ty::Dyn(s) if self.prog.has_param(t) => {
                // The receiver can already determine a callback type in
                // a later call, e.g. Promise<E>::catch(&Callback<dyn FnMut(E)>), or a
                // field's object, `Vec<&'a dyn Inner<'a, W>>` read from a `Ctx<'a, String>`.
                if pv.iter().any(Option::is_some) {
                    let args: Vec<_> = pv.iter().map(|v| v.and_then(|i| self.resolve(i))).collect();
                    let concrete = self.prog.partial_subst(t, &args);
                    if !self.prog.has_param(concrete) {
                        return self.with(Shape::Known(concrete));
                    }
                }
                let v = self.with(Shape::Known(t));
                self.dyn_param_args(v, s, pv);
                v
            }
            t => self.with(Shape::Known(t)),
        }
    }

    /// The variables of a callee's trait object's type arguments that name its type parameters (`dyn clam<A>`'s A),
    /// for dyn_args_unify
    #[cold]
    #[inline(never)]
    fn dyn_param_args(&mut self, v: u32, s: &'static str, pv: &mut Vec<Option<u32>>) {
        let principal = crate::types::dyn_autos(s).0;
        if principal.contains('=') && !self.prog.assoc_param_fn_bounds.is_empty() {
            let mut indices: Vec<_> = crate::program::dyn_marks(principal)
                .filter(|&i| i < crate::program::HOLE).collect();
            indices.sort_unstable();
            indices.dedup();
            let params = indices.into_iter().map(|i| (i, self.known_g(Ty::Param(i), pv))).collect();
            self.dyn_object_params.push((v, s, params));
        }
        // (`dyn Fn(T) -> T`, or `dyn Cb<T>` of `trait Cb<T>: Fn(T) -> T`: the variables of its signature (dyn_fn_args))
        let sig = crate::ast_summary::parse_fn_bound(principal)
            .or_else(|| self.prog.callable_super_text(principal).and_then(|b| crate::ast_summary::parse_fn_bound(&b)));
        if let Some((_, ps, r)) = sig
            && let Some(tys) = ps.iter().chain([&r]).map(|a| self.prog.resolve_g(a, &[]).ok()).collect::<Option<Vec<Ty>>>()
        {
            let vars: Vec<u32> = tys.into_iter().map(|t| self.known_g(t, pv)).collect();
            let st = self.adt_args.len() as u32;
            self.adt_args.extend(&vars);
            self.dyn_fn_args.push((v, st, ps.len() as u32));
        }
        let Some((_, args)) = crate::ast_summary::bound_args(principal) else { return };
        if args.is_empty() {
            return;
        }
        let Some(tys) = args.iter().map(|a| self.prog.resolve_g(a, &[]).ok()).collect::<Option<Vec<Ty>>>() else { return };
        let vars: Vec<u32> = tys.into_iter().map(|t| self.known_g(t, pv)).collect();
        let st = self.adt_args.len() as u32;
        self.adt_args.extend(&vars);
        self.dyn_args.push((v, st, vars.len() as u32));
    }

    /// A closure (its signature's variables from `st`, `n` parameters) coerced to a trait object of dyn_fn_args: the
    /// closure's parameters and result are the object's signature's, so its annotations decide the type parameters
    /// there. Whether the object is one of those
    #[cold]
    #[inline(never)]
    fn dyn_fn_unify(&mut self, object: u32, st: u32, n: u32) -> bool {
        let Some((ost, on)) = self.dyn_signature_vars(object) else { return false };
        if on == n {
            for i in 0..=n {
                let (p, q) = (self.adt_args[(st + i) as usize], self.adt_args[(ost + i) as usize]);
                self.unify(p, q);
            }
        }
        true
    }

    /// Two trait objects of one trait, one a callee's with its type parameters in the trait's arguments (dyn_args):
    /// those are the other's arguments. Not one type (an object's auto traits and lifetime may differ, a coercion)
    #[cold]
    #[inline(never)]
    fn dyn_args_unify(&mut self, a: u32, b: u32) {
        for i in 0..self.dyn_args.len() {
            let (v, st, n) = self.dyn_args[i];
            let r = self.find(v);
            let (generic, other) = if r == a { (a, b) } else if r == b { (b, a) } else { continue };
            let (Some(Shape::Known(Ty::Dyn(gs))), Some(Shape::Known(Ty::Dyn(os)))) = (self.shape[generic as usize], self.shape[other as usize]) else { return };
            let (Some((gtr, _)), Some((otr, oargs))) =
                (crate::ast_summary::bound_args(crate::types::dyn_autos(gs).0), crate::ast_summary::bound_args(crate::types::dyn_autos(os).0))
            else {
                return;
            };
            if gtr != otr {
                // (an object coerced to its supertrait's, `&dyn Sub` of `trait Sub: Get<i32>` for a `&dyn Get<T>`: T is
                // the argument the supertrait is written with)
                let known = self.prog.object_trait_reference(Ty::Dyn(os), os, &gtr);
                if let Ok(Some((args, _))) = known && args.len() == n as usize {
                    for (j, t) in args.into_iter().enumerate().filter(|&(_, t)| !self.prog.has_param(t)) {
                        let k = self.known(t);
                        let p = self.adt_args[st as usize + j];
                        self.unify(p, k);
                    }
                }
                return;
            }
            if oargs.len() != n as usize {
                return;
            }
            for (j, arg) in oargs.iter().enumerate() {
                // (an argument of the caller's own parameters, or one not resolved: left to the lowering)
                let Some(t) = self.prog.resolve_g(arg, &[]).ok().filter(|&t| !self.prog.has_param(t)) else { continue };
                let k = self.known(t);
                let p = self.adt_args[(st + j as u32) as usize];
                self.unify(p, k);
            }
            return;
        }
    }

    /// 呼び出し: 実引数を仮引数型と単一化して戻り値型を返す。skip はレシーバの分、
    /// self_ty はレシーバの型 (trait のデフォルトメソッドの Self を決める)
    pub fn apply(&mut self, callee: Option<u32>, args: Vec<u32>, skip: usize) -> u32 {
        self.apply_self(callee, args, skip, None)
    }

    /// A projection can itself be callable. Link its signature to the
    /// call's other projections before defaulting integer literals.
    #[cold]
    fn projected_fn_bounds(&mut self, id: u32, predicates: &[(crate::types::TySyn, String, Vec<String>)], pv: &mut Vec<Option<u32>>) {
        use crate::types::TySyn;
        let prog = self.prog;
        let sig = &prog.sigs[id as usize];
        for (subject, _, bounds) in predicates {
            if !matches!(subject, TySyn::Assoc(..)) { continue; }
            // A predicate on a projection can relate two outputs of the
            // receiver, e.g. Self::Item: Stream<Error = Self::Error>.
            if let TySyn::Assoc(root, member) = subject
                && let TySyn::Named(param) = &**root
                && let Some(slot) = sig.generics.iter().position(|(n, _)| n == param)
                && let Some(Some(receiver)) = pv.get(slot).copied()
                && !self.known_in_full(receiver, 0)
            {
                for bound in bounds.iter().filter(|b| b.contains('=')) {
                    let tr = crate::traits::trait_name(bound);
                    if !prog.user_traits.contains(tr)
                        || !crate::ast_summary::bound_args(bound).is_some_and(|(_, args)| args.is_empty())
                    {
                        continue;
                    }
                    for (field, rhs) in crate::ast_summary::assoc_bindings(bound) {
                        let TySyn::Assoc(ref base, ref other) = rhs else { continue };
                        if base != root { continue; }
                        let Some(item) = self.assoc_var(receiver, member) else { continue };
                        let qualified = format!("{}{tr}:{field}", crate::ast_types::TRAIT_ASSOC);
                        if let Some(actual) = self.assoc_var(item, &qualified)
                            && let Some(expected) = self.assoc_var(receiver, other)
                        {
                            self.unify(actual, expected);
                        }
                    }
                }
            }
            let Some((kind, inputs, result)) = bounds.iter().find_map(|b| crate::ast_summary::parse_fn_bound(b)) else { continue };
            if prog.user_traits.contains(&kind) { continue; }
            let names: Vec<_> = sig.generics.iter().map(|g| g.0.as_str()).collect();
            let resolve = |t| prog.resolve_callable_bound_type(t, &names, &sig.generics, sig.self_ty).ok();
            let Some(target) = resolve(subject) else { continue };
            let Some(args) = inputs.iter().map(resolve).collect::<Option<Vec<_>>>() else { continue };
            let Some(output) = resolve(&result) else { continue };
            let v = self.known_g(target, pv);
            let args = args.into_iter().map(|ty| self.known_g(ty, pv)).collect();
            let ret = self.known_g(output, pv);
            if self.fn_bound_waits.len() < 64 {
                self.fn_bound_waits.push((v, args, ret));
                self.finish_fn_bound_waits();
            }
        }
    }

    /// 関連型の境界 (`U: __Flat<Item = B>`) は、クロージャの本体を推論した後でもう一度見る
    pub fn late_bounds(&mut self, id: u32, mut pv: Vec<Option<u32>>) {
        if let Some(predicates) = self.prog.fn_preds.get(&id) {
            self.projected_fn_bounds(id, predicates, &mut pv);
        }
        let gs = &self.prog.sigs[id as usize].generics;
        // Extension methods can collect an iterator through a bound on
        // their result. Link the item while inferring enclosing closures,
        // before codegen needs a concrete return type.
        if let Ty::Param(slot) = self.prog.sigs[id as usize].ret
            && let Some(result) = pv.get(slot as usize).copied().flatten()
            && let Some((_, bounds)) = gs.get(slot as usize)
            && let Some(bound) = bounds.iter().find(|b| b.contains("FromIterator"))
            && !bounds.iter().any(|other| other != bound && other.contains("FromIterator"))
            && !self.prog.user_traits.contains("FromIterator")
            && let Some((name, args)) = crate::ast_summary::bound_args(bound)
            && name == "FromIterator"
            && let [crate::types::TySyn::Assoc(root, member)] = args.as_slice()
            && member == "Item"
            && let crate::types::TySyn::Named(param) = &**root
            && let Some(index) = gs.iter().position(|g| &g.0 == param)
            && let Some(iter) = pv.get(index).copied().flatten()
            && (gs[index].1.iter().any(|b| self.prog.bound_implies(b, &["Iterator"], false, 0))
                || param == "Self" && self.prog.sigs[id as usize].trait_of.as_ref()
                    .is_some_and(|tr| self.prog.bound_implies(tr, &["Iterator"], false, 0)))
        {
            self.queue_collect(iter, result, true);
        }
        let general = gs.iter().any(|g| g.1.iter().any(|b| (b.contains("Item") || is_future_bound(b)) && b.contains('=')));
        if general || self.prog.has_future_output_equalities()
            && gs.iter().any(|g| g.1.iter().any(|b| self.is_future_projection_bound(b)))
        {
            self.late.push((id, pv, !general));
        }
    }

    fn is_future_projection_bound(&self, bound: &str) -> bool {
        bound.contains('=') && self.prog.tdb.has_future_projection(crate::traits::trait_name(bound))
    }

    /// `<v as Future>::Output`: of Future's impl only, not another trait's `Output` the type has too
    pub(crate) fn future_output_var(&mut self, v: u32) -> Option<u32> {
        let mut future = self.find(v);
        for _ in 0..8 {
            let Some(Shape::Adt(base, start, 1)) = self.shape[future as usize] else { break };
            if !self.prog.is_prelude_pin(base) {
                break;
            }
            // Pin<Box<F>> and Pin<&mut F> forward F's Future::Output.
            // Follow the variables so the output can constrain an open F.
            let pointer = self.find(self.adt_args[start as usize]);
            let Some(Shape::Bx(pointee) | Shape::Ref(true, pointee)) = self.shape[pointer as usize] else { break };
            future = self.find(pointee);
        }
        match self.shape[future as usize] {
            Some(Shape::Known(t)) => {
                let o = self.prog.future_output(t)?;
                Some(self.known(o))
            }
            _ => self.assoc_var(future, &format!("{}Future:Output", crate::ast_types::TRAIT_ASSOC)),
        }
    }

    /// メソッド呼び出し: recv はレシーバ (auto-deref 済み) の型変数。`Self` (impl の self 型 / trait の Self) と単一化する
    pub fn apply_self(
        &mut self,
        callee: Option<u32>,
        args: Vec<u32>,
        skip: usize,
        self_ty: Option<Ty>,
    ) -> u32 {
        self.apply_with(callee, args, skip, self_ty, vec![])
    }

    /// Infer a generic function's opaque return after its instance arguments are known.
    #[cold]
    pub(crate) fn opaque_call_return(&mut self, id: u32, args: &[Option<u32>]) -> Option<Ty> {
        let prog = self.prog;
        let body = prog.opaque_generic.get(&id).filter(|_| OPAQUE_DEPTH.with(|d| d.get() < 4))?;
        let original = &prog.sigs[id as usize];
        // Returning a parameter directly does not require resolving the other arguments.
        if prog.opaque_return_bounds.contains_key(&id)
            && let Some(param) = forwarded_opaque_parameter(&body.0, &body.1)
            && let Some(Ty::Param(index)) = original.params.get(param + usize::from(body.2))
            && let Some(var) = args.get(*index as usize).copied().flatten()
            && let Some(ty) = self.resolve(var).filter(|&ty| !prog.has_param(ty))
        {
            return Some(ty);
        }
        let types: Vec<Ty> = args.iter().map(|arg| arg.and_then(|var| self.resolve(var))).collect::<Option<_>>()?;
        if types.iter().any(|&ty| prog.has_param(ty)) {
            return None;
        }
        let self_ty = original.self_ty.map(|ty| prog.subst(ty, &types));
        let self_sid = match self_ty {
            Some(Ty::Struct(sid)) => Some(sid),
            _ => original.impl_of,
        };
        let sig = crate::program::FnSig {
            params: original.params.iter().map(|&ty| prog.subst(ty, &types)).collect(),
            self_ty,
            impl_of: self_sid,
            ..original.clone()
        };
        let env = crate::program::TyEnv {
            self_sid,
            self_ty,
            params: original.generics.iter().map(|g| g.0.clone()).zip(types).collect(),
        };
        let written = body.3.as_ref();
        // Generic opaque functions can call other opaque functions, including each other.
        OPAQUE_DEPTH.with(|d| d.set(d.get() + 1));
        let result = crate::ast_infer::infer_opaque_return(prog, (body.2, &body.0, written), &body.1, &sig, &env, None, id);
        OPAQUE_DEPTH.with(|d| d.set(d.get() - 1));
        result.filter(|&ty| !prog.has_param(ty))
    }

    /// The arguments that a generic associated type drops (gat_args) where the impl's fn id writes its value, `fn bind<T,
    /// F: FnOnce() -> T>(_: F) -> Self::Output<T> {}` of a `type Output<T> = ();`: the trait's declaration names them,
    /// over the same parameters of the fn's own
    #[cold]
    fn declared_gat_args(&mut self, id: u32, declared: u32, args: &[u32], skip: usize, ret: u32, given: &[Option<u32>]) {
        let prog = self.prog;
        let (sig, decl) = (&prog.sigs[id as usize], &prog.sigs[declared as usize]);
        let own = decl.generics.len() - 1;
        let (Some(self_ty), Some(first)) = (sig.self_ty, given.len().checked_sub(own)) else { return };
        let mut pv = given.to_vec();
        let mut vars = vec![Some(self.known_g(self_ty, &mut pv))];
        vars.extend_from_slice(&given[first..]);
        let params = decl.params.iter().skip(skip).copied().zip(args.iter().copied());
        for (ty, var) in params.chain([(decl.ret, ret)]) {
            if prog.names_gat(ty, 0) {
                let written = self.known_g(ty, &mut vars);
                self.unify(var, written);
            }
        }
    }

    /// apply_self, with the type variables of some of the callee's generics given (a turbofish's: `id::<u32>(c)`)
    pub fn apply_with(
        &mut self,
        callee: Option<u32>,
        args: Vec<u32>,
        skip: usize,
        self_ty: Option<Ty>,
        pre: Vec<Option<u32>>,
    ) -> u32 {
        match callee {
            Some(id) => {
                let sig = &self.prog.sigs[id as usize];
                let (params, ret) = (sig.params[skip.min(sig.params.len())..].to_vec(), sig.ret);
                let mut pv: Vec<Option<u32>> = vec![None; sig.generics.len()];
                for (i, v) in pre.into_iter().enumerate() {
                    if i < pv.len() {
                        pv[i] = v;
                    }
                }
                for (k, v) in std::mem::take(&mut self.pre_pv) {
                    if let Some(slot) = pv.get_mut(k) {
                        *slot = Some(v);
                    }
                }
                if let (Some(t), true) = (self_ty, sig.trait_of.is_some()) {
                    pv[0] = Some(self.known(t));
                }
                let declared = if self.keep_gat_args { self.prog.gat_declaration(id) } else { None };
                let given = declared.map(|_| args.clone());
                for (a, p) in args.into_iter().zip(params) {
                    let k = self.known_g(p, &mut pv);
                    self.unify_argument(a, k);
                }
                let prog = self.prog;
                if sig.trait_of.is_some() {
                    self.callable_default_args(id, &mut pv);
                }
                self.unify_fn_bounds(&prog.sigs[id as usize].generics, prog.sigs[id as usize].self_ty, &mut pv);
                self.int_lit_by_preds(id, &pv);
                let open = self.unify_assoc_bounds(&prog.sigs[id as usize].generics, &mut pv);
                if ret == Ty::Param(crate::program::HOLE)
                    && (self.conversion_callee != Some(id) || self.defer == 0 || !self.opaque_waits_for_literals(id, &pv))
                    && let Some(ty) = self.opaque_call_return(id, &pv)
                {
                    if prog.opaque_return_bounds.contains_key(&id) {
                        self.last_opaque_call = Some((id, pv.clone()));
                    }
                    self.late_bounds(id, pv);
                    return self.known(ty);
                }
                let r = self.known_g(ret, &mut pv);
                if let (Some(declared), Some(args)) = (declared, given) {
                    self.declared_gat_args(id, declared, &args, skip, r, &pv);
                }
                self.keep_open_bindings(&prog.sigs[id as usize].generics, &pv, open);
                if ret == Ty::Param(crate::program::HOLE) && self.defer != 0 {
                    self.queue_opaque_call(id, r, &mut pv);
                }
                if ret == Ty::Param(crate::program::HOLE) && prog.opaque_return_bounds.contains_key(&id) {
                    self.last_opaque_call = Some((id, pv.clone()));
                }
                if prog.sigs[id as usize].generics.iter().any(|g| !g.1.is_empty()) || prog.fn_preds.contains_key(&id) {
                    self.bound_hints.push((id, pv.clone()));
                }
                self.late_bounds(id, pv);
                r
            }
            None => self.var(),
        }
    }

    // A default method can return a wrapper over the receiver and all of
    // the trait parameters, even when no argument names them. Infer those
    // parameters from the concrete callable before resolving an opaque tail.
    pub(crate) fn callable_default_args(&mut self, id: u32, vars: &mut [Option<u32>]) {
        let prog = self.prog;
        let sig = &prog.sigs[id as usize];
        if !sig.has_self || !sig.has_body || sig.self_ty.is_some() || !prog.tdb.has_callable_signatures() {
            return;
        }
        let Some(tr) = sig.trait_of.as_deref() else { return };
        let Some(&count) = prog.trait_ngen.get(tr) else { return };
        if count <= 1 || vars.len() < count {
            return;
        }
        let Some(recv) = vars[0] else { return };
        let root = self.find(recv);
        // A tuple's impl relates its output to the parsers it contains.
        // An unresolved function item can still learn its type from
        // the callback of a default method like (key, value).map(...).
        if matches!(self.shape[root as usize], Some(Shape::Adt(base, ..)) if prog.is_tuple(base))
            && prog.tdb.callable_signature_template(tr, count - 1).is_some()
        {
            let args = vars[1..count].iter_mut().map(|x| *x.get_or_insert_with(|| self.var())).collect::<Vec<_>>();
            self.hint_impl_args(root, tr, &args, None, 0);
            return;
        }
        if let Some(ty) = self.resolve(recv)
            && (matches!(ty, Ty::Fn(_)) && !prog.fnptr_impls.iter().any(|(_, t)| t == tr)
                || matches!(ty, Ty::Struct(s) if prog.is_closure(prog.base_of(s))))
            && let Some(args) = prog.tdb.callable_receiver_trait_args(prog, ty, tr, &vec![None; count - 1])
        {
            for (slot, arg) in vars.iter_mut().skip(1).zip(args) {
                let value = self.known(arg);
                if let Some(old) = *slot { self.unify(old, value); } else { *slot = Some(value); }
            }
        }
    }

    /// Whether the call of generic fn id, a `.into()` / `.as_ref()` receiver (conversion_callee), waits for its
    /// arguments' literals: its `impl Trait` result's one bound is `Into<X>` / `AsRef<X>`, and an argument is a literal
    /// of no type yet. rustc types it by what the conversion's X is expected to be (`let a: [u8; 1] = foo(7).into()`
    /// of a `foo<T>(t: T) -> impl Into<[T; 1]>`), not as an i32 (waiting_opaque, finished at the end of the body)
    pub(crate) fn opaque_waits_for_literals(&mut self, id: u32, args: &[Option<u32>]) -> bool {
        let prog = self.prog;
        let Some(bounds) = prog.opaque_return_bounds.get(&id) else { return false };
        let mut bounds = bounds.iter()
            .filter(|bound| !matches!(bound.as_str(), "Sized" | "Send" | "Sync" | "Unpin" | "UnwindSafe" | "RefUnwindSafe"));
        let (Some(bound), None) = (bounds.next(), bounds.next()) else { return false };
        if !crate::ast_summary::bound_args(bound).is_some_and(|(name, arguments)| matches!(name.as_str(), "Into" | "AsRef") && arguments.len() == 1) {
            return false;
        }
        args.iter().flatten().any(|&var| {
            let root = self.find(var) as usize;
            self.shape[root].is_none() && (self.int_lit[root] || self.float_lit[root])
        })
    }

    pub(crate) fn queue_opaque_call(&mut self, id: u32, result: u32, arguments: &mut [Option<u32>]) {
        let prog = self.prog;
        if !prog.opaque_generic.contains_key(&id) {
            return;
        }
        if arguments.contains(&None) && prog.opaque_return_bounds.get(&id).is_some_and(|bounds| bounds.iter().any(|bound| {
            let name = bound.split('<').next().unwrap_or(bound).trim();
            prog.trait_ngen.get(name).is_some_and(|&count| count > 1) || crate::ast_summary::parse_fn_bound(bound).is_some()
        })) {
            // The later trait obligations and the opaque result must use the same
            // variables for parameters that neither the arguments nor the result fixed.
            for slot in arguments.iter_mut().filter(|slot| slot.is_none()) {
                *slot = Some(self.var());
            }
        }
        self.pending_opaque.push((id, arguments.to_vec(), result));
    }

    /// 参照型の変数を辿って中身へ。参照を通ったら束縛モードを Ref にする
    /// FromIterator の代わり: collect の結果が Vec<T> なら Item = T、HashMap<K, V> なら Item = (K, V)
    /// `extend` の引数の要素の型 (Vec / BinaryHeap は要素、参照・配列は要素の参照、イテレータは Item)
    pub fn extend_item(&self, t: Ty) -> Option<Ty> {
        let elem_of = |t: Ty| -> Option<Ty> {
            match t {
                Ty::Array(e, _) | Ty::Slice(e) => Some(*e),
                Ty::Struct(s)
                    if matches!(
                        self.prog.structs[self.prog.base_of(s) as usize].name.as_str(),
                        "Vec" | "BinaryHeap"
                    ) =>
                {
                    self.prog.structs[s as usize].args.first().copied()
                }
                _ => None,
            }
        };
        match t {
            Ty::Ref(true, i) if self.prog.implements(*i, "Iterator") => self.prog.assoc_of(*i, "Item"),
            Ty::Ref(m, i) => elem_of(*i).map(|e| Ty::Ref(m, intern(e))),
            Ty::Array(e, _) => Some(Ty::Ref(false, e)),
            t => elem_of(t).or_else(|| self.prog.assoc_of(t, "Item")),
        }
    }

    /// x and y have shapes that are certainly different types (a scalar and another scalar or a compound type, two
    /// different structs): what a coercion may join (`&Foo<u8>` and `&Foo<(u16, u32)>`, both to `&Foo<dyn Tr>`)
    fn clash(&mut self, x: u32, y: u32) -> bool {
        let (x, y) = (self.find(x), self.find(y));
        if self.tail_clash(x, y, 0) {
            return true;
        }
        match (self.shape[x as usize], self.shape[y as usize]) {
            (Some(Shape::Known(a)), Some(Shape::Known(b))) => a != b && (scalar_ty(a) || scalar_ty(b)),
            (Some(Shape::Known(a)), Some(_)) | (Some(_), Some(Shape::Known(a))) => scalar_ty(a),
            (Some(Shape::Adt(a, ..)), Some(Shape::Adt(b, ..))) => a != b,
            _ => false,
        }
    }

    fn adt_base_at(&self, root: u32) -> Option<u32> {
        match self.shape[root as usize] {
            Some(Shape::Known(Ty::Struct(i))) => Some(self.prog.base_of(i)),
            Some(Shape::Adt(base, ..)) => Some(base),
            _ => None,
        }
    }

    fn box_payload_clash(&mut self, x: u32, y: u32) -> bool {
        let (x, y) = (self.find(x), self.find(y));
        matches!((self.adt_base_at(x), self.adt_base_at(y)), (Some(a), Some(b)) if a != b)
            || self.tail_clash(x, y, 0)
    }

    /// x and y are two instances of one struct that may have an unsized tail (`RefCell<T: ?Sized>`) with an argument
    /// known to be another type in each (`RefCell<Max>` and `RefCell<Sum>`, or a struct holding those): pointers to
    /// them are not one type, but each coerces to one to the struct with the tail unsized (`Rc<RefCell<dyn Obs>>`).
    /// Not an object and a type that may coerce to it, which inference links as before
    fn tail_clash(&mut self, x: u32, y: u32, depth: u32) -> bool {
        let (x, y) = (self.find(x), self.find(y));
        if x == y || depth > 4 {
            return false;
        }
        let (Some(b), Some(c)) = (self.adt_base_at(x), self.adt_base_at(y)) else { return false };
        if b != c || !self.prog.unsized_params.contains_key(&b) {
            return false;
        }
        // (both known: another instance, none of whose arguments is an object or a slice the other's may coerce to)
        if let (Some(Shape::Known(t @ Ty::Struct(i))), Some(Shape::Known(u @ Ty::Struct(j)))) = (self.shape[x as usize], self.shape[y as usize]) {
            let unsized_arg = |a: &Ty| matches!(a, Ty::Dyn(_) | Ty::Str | Ty::Slice(_));
            let (ta, ua) = (&self.prog.structs[i as usize].args, &self.prog.structs[j as usize].args);
            return t != u && !self.prog.has_param(t) && !self.prog.has_param(u) && !ta.iter().chain(ua).any(unsized_arg);
        }
        let (ax, ay) = (self.adt_view(x, b), self.adt_view(y, b));
        ax.into_iter().zip(ay).any(|(p, q)| {
            let (p, q) = (self.find(p), self.find(q));
            match (self.shape[p as usize], self.shape[q as usize]) {
                (Some(Shape::Known(t)), Some(Shape::Known(u))) if t != u => self.known_clash(t, u, depth),
                _ => self.tail_clash(p, q, depth + 1),
            }
        })
    }

    /// Two known types of tail_clash's arguments are not one type, nor one the other coerces to: not an object or a
    /// slice, and not two instances of a struct with an unsized tail whose other arguments are one (`W<u16, S>` and
    /// `W<u16, dyn Obs>`, the second the first's coercion)
    fn known_clash(&self, t: Ty, u: Ty, depth: u32) -> bool {
        let unsized_ty = |a: Ty| matches!(a, Ty::Dyn(_) | Ty::Str | Ty::Slice(_));
        if t == u || depth > 4 || unsized_ty(t) || unsized_ty(u) || self.prog.has_param(t) || self.prog.has_param(u) {
            return false;
        }
        if let (Ty::Struct(i), Ty::Struct(j)) = (t, u) {
            let b = self.prog.base_of(i);
            if b == self.prog.base_of(j) && self.prog.unsized_params.contains_key(&b) {
                let (ta, ua) = (&self.prog.structs[i as usize].args, &self.prog.structs[j as usize].args);
                return ta.iter().zip(ua).any(|(&a, &c)| self.known_clash(a, c, depth + 1));
            }
        }
        true
    }

    /// The arguments s1.. and s2.. (n of them) of two instances of struct x are not one type's: see unify
    fn adt_args_clash(&mut self, x: u32, s1: u32, s2: u32, n: u32) -> bool {
        let uns = self.prog.unsized_params.contains_key(&x);
        if !uns && self.written > 0 {
            return false;
        }
        for j in 0..n {
            let (p, q) = (self.find(self.adt_args[(s1 + j) as usize]), self.find(self.adt_args[(s2 + j) as usize]));
            let c = if uns { self.clash(p, q) } else { self.arg_clash((self.shape[p as usize], self.int_lit[p as usize]), (self.shape[q as usize], self.int_lit[q as usize])) };
            if c {
                return true;
            }
        }
        false
    }

    /// Two type arguments of one generic type that are certainly not one type: two scalars (`Foo<u8>` and
    /// `Foo<i32>`), a scalar and a struct, structs of two definitions, an integer literal's and a scalar that is no
    /// integer or a struct (`Foo<{integer}>` and `Foo<()>`). References clash with numeric scalars.
    /// Leave references to structs, boxes and pointers open:
    /// inference guesses those (`v.clone()` of a `&Vec<T>` that is not Clone is the reference, `(*p).clone()` of a
    /// `Box<i32>` the box), and a later use corrects the guess. Each is a representative's shape and whether it is
    /// an integer literal's
    fn arg_clash(&self, (x, xi): (Option<Shape>, bool), (y, yi): (Option<Shape>, bool)) -> bool {
        let scalar = |s: Option<Shape>| matches!(s, Some(Shape::Known(t)) if t != Ty::Never && scalar_ty(t));
        let is_struct = |s: Option<Shape>| matches!(s, Some(Shape::Known(Ty::Struct(_)) | Shape::Adt(..)));
        // (an integer literal's type not known yet, and a scalar that is no integer or a struct)
        let reference = |s: Option<Shape>| matches!(s, Some(Shape::Ref(..) | Shape::Known(Ty::Ref(..))));
        let no_int = |s: Option<Shape>| reference(s) || is_struct(s) || matches!(s, Some(Shape::Known(t)) if t != Ty::Never && scalar_ty(t) && !t.is_int());
        match (x, y) {
            (None, None) => false,
            (None, _) => xi && no_int(y),
            (_, None) => yi && no_int(x),
            (Some(Shape::Known(a)), Some(Shape::Known(b))) if a == b => false,
            _ if scalar(x) => scalar(y) || is_struct(y) || reference(y),
            _ if scalar(y) => is_struct(x) || reference(x),
            // (structs of two definitions)
            (Some(Shape::Adt(a, ..)), Some(Shape::Adt(b, ..))) => a != b,
            (Some(Shape::Adt(a, ..)), Some(Shape::Known(Ty::Struct(i)))) | (Some(Shape::Known(Ty::Struct(i))), Some(Shape::Adt(a, ..))) => self.prog.base_of(i) != a,
            (Some(Shape::Known(Ty::Struct(i))), Some(Shape::Known(Ty::Struct(j)))) => self.prog.base_of(i) != self.prog.base_of(j),
            _ => false,
        }
    }

    /// x and y are a struct with an array tail and the same struct with a slice tail (`S<[T; N]>` and `S<[T]>`,
    /// in either order), or objects of two traits: what a reference or a box to one coerces to one to the other
    pub fn unsize_pair(&mut self, x: u32, y: u32) -> bool {
        self.unsize_pair_d(x, y, 0)
    }

    fn unsize_pair_d(&mut self, x: u32, y: u32, depth: u32) -> bool {
        let (x, y) = (self.find(x), self.find(y));
        // (one type is no coercion; and the walk is bounded (shared children are not visited twice per level))
        if x == y || depth > 16 {
            return false;
        }
        let base = |s: &Self, v: u32| match s.shape[v as usize] {
            Some(Shape::Adt(b, ..)) => Some((b, false)),
            Some(Shape::Known(t @ Ty::Struct(i))) => Some((s.prog.base_of(i), t.is_dst_struct())),
            _ => None,
        };
        match (base(self, x), base(self, y)) {
            (Some((b1, d1)), Some((b2, d2))) if b1 == b2 => {
                let may_unsize = self.prog.unsized_params.contains_key(&b1);
                if d1 != d2 {
                    return true;
                }
                // (two generic shapes: an argument that is an array on one side and a slice on the other)
                let args = |s: &mut Self, v: u32| -> Vec<u32> {
                    match s.shape[v as usize] {
                        Some(Shape::Adt(_, st, l)) => s.adt_vars_of(st, l),
                        _ => vec![],
                    }
                };
                let (p, q) = (args(self, x), args(self, y));
                let mut seen: Vec<(u32, u32)> = vec![];
                p.into_iter().zip(q).any(|(p, q)| {
                    let (p, q) = (self.find(p), self.find(q));
                    if p == q || seen.contains(&(p, q)) {
                        return false;
                    }
                    seen.push((p, q));
                    // (two array tails of different lengths (`vec![Box::new(W { t: [1, 2] }), Box::new(W { t: [3] })]`
                    // as `Vec<Box<W<[u8]>>>`): both coerce to the slice tail)
                    matches!(
                        (&self.shape[p as usize], &self.shape[q as usize]),
                        (Some(Shape::Slc(_)), Some(Shape::Arr(..))) | (Some(Shape::Arr(..)), Some(Shape::Slc(_)))
                    ) || (may_unsize && matches!((&self.shape[p as usize], &self.shape[q as usize]), (Some(Shape::Arr(_, n)), Some(Shape::Arr(_, m))) if n != m))
                        || self.unsize_pair_d(p, q, depth + 1)
                })
            }
            // (two traits' objects: an object coerced to its supertrait's, `read(view)` of a `view: &dyn NumberView` for
            // a `&dyn ReadValue<u32>`, leaves view's type)
            _ => {
                let principal = |object: &'static String| crate::types::dyn_autos(object).0.split('<').next().map(str::trim_end);
                matches!((self.shape[x as usize], self.shape[y as usize]), (Some(Shape::Known(Ty::Dyn(a))), Some(Shape::Known(Ty::Dyn(b))))
                    if a != b && principal(a) != principal(b))
            }
        }
    }

    /// the element of an array argument where a slice one is expected (`S<[u8; 3]>` to `S<[u8]>`); later, if the
    /// argument is not known yet
    fn unsize_elem(&mut self, p: u32, k: u32) {
        let r = self.find(p);
        match self.shape[r as usize] {
            Some(Shape::Arr(x, _) | Shape::Slc(x)) => self.unify(x, k),
            Some(Shape::Known(Ty::Array(e, _) | Ty::Slice(e))) => {
                let x = self.known(*e);
                self.unify(x, k)
            }
            None => self.unsize_later.push((p, k)),
            _ => {}
        }
    }

    pub fn finish_unsize(&mut self) {
        for _ in 0..2 {
            let ls = std::mem::take(&mut self.unsize_later);
            for (p, k) in ls {
                self.unsize_elem(p, k);
            }
        }
        // (an argument nothing else told: the slice itself (`&Wrap<[u8]>` passed where `&Wrap<T>` is taken))
        for (p, k) in std::mem::take(&mut self.unsize_later) {
            let r = self.find(p);
            if self.shape[r as usize].is_none() {
                let s = self.with(Shape::Slc(k));
                self.unify(p, s);
            }
        }
    }

    /// A single concrete Copy impl can fix the type arguments of a
    /// generic ADT. A blanket or a second candidate leaves them open.
    pub(crate) fn copy_hint(&mut self, v: u32) {
        let root = self.find(v);
        let Some(Shape::Adt(base, _, _)) = self.shape[root as usize] else { return };
        if self.known_in_full(root, 0) { return; }
        let Some([(ty, _, _)]) = self.prog.impl_selfs.get(&(base, "Copy".to_owned())).map(Vec::as_slice) else { return };
        if !self.prog.has_param(*ty) {
            let known = self.known(*ty);
            self.unify(v, known);
        }
    }

    fn bound_hint_args(
        &mut self, bound: &str, tr: &str, subject: Ty, generics: &[(String, Vec<String>)], pv: &mut Vec<Option<u32>>,
    ) -> Option<Vec<u32>> {
        let prog = self.prog;
        if !bound.contains('<') || !prog.user_traits.contains(tr) || !prog.impl_targs.contains_key(tr) {
            return None;
        }
        let (_, args) = crate::ast_summary::bound_args(bound)?;
        let count = *prog.trait_ngen.get(tr)?;
        if args.is_empty() || count < args.len() + 1 || count > args.len() + 1 && !prog.has_trait_type_defaults(tr) {
            return None;
        }
        let names: Vec<&str> = generics.iter().map(|g| g.0.as_str()).collect();
        // Resolve projections using the surrounding bounds, e.g. tower's
        // Inner: Layer<S>, Outer: Layer<Inner::Service>.
        let written = args.iter().map(|arg| prog.resolve_callable_bound_type(arg, &names, generics, None).ok());
        if count == args.len() + 1 {
            return written.map(|ty| ty.map(|t| self.known_g(t, pv))).collect();
        }
        // The impl header includes the defaults, including any use of Self.
        let mut types = written.collect::<Option<Vec<_>>>()?;
        prog.fill_trait_type_defaults(tr, subject, &mut types).ok()?;
        (types.len() + 1 == count).then(|| types.into_iter().map(|t| self.known_g(t, pv)).collect())
    }

    /// The trait bounds of the calls' generics on a type not known yet: where one impl of the trait alone fits it, its
    /// self type, as rustc selects it (`L: Read` of an `Either<Cursor<[_; 0]>, ..>`: the `Cursor<[u8; N]>` impl, so
    /// the empty array is a `[u8; 0]`), and that impl's own bounds after it
    pub fn finish_bound_hints(&mut self, root: Option<u32>) {
        // (each bound on a type not known yet, retried while a pass picks some impl: one bound's pick can make
        // another's type fit one impl alone, whichever comes first)
        let prog = self.prog;
        let mut pending: Vec<(u32, &str, Option<Vec<u32>>)> = vec![];
        if !self.dyn_hints.is_empty() {
            self.dyn_hint_bounds(&mut pending);
        }
        let mut goals: Vec<(&[(String, Vec<String>)], Vec<Option<u32>>)> = vec![];
        for (id, mut pv) in std::mem::take(&mut self.bound_hints) {
            let signature = &prog.sigs[id as usize];
            let generics = &signature.generics;
            // A bound on &T constrains T through the impl for &Wrapper<C>.
            // Keep the reference in the subject so impls for T cannot match it.
            if let Some(preds) = prog.fn_preds.get(&id) {
                for (ty, projection, bounds) in preds {
                    let crate::types::TySyn::Ref(m, inner) = ty else { continue };
                    let crate::types::TySyn::Named(n) = &**inner else { continue };
                    if !projection.is_empty() { continue; }
                    let Some(g) = generics.iter().position(|g| &g.0 == n) else { continue };
                    let Some(Some(v)) = pv.get(g).copied() else { continue };
                    for b in bounds {
                        let Some((tr, _)) = b.split_once('<') else { continue };
                        let tr = tr.trim();
                        let subject = Ty::Ref(*m, intern(Ty::Param(g as u8)));
                        let Some(args) = self.bound_hint_args(b, tr, subject, generics, &mut pv) else { continue };
                        pending.push((self.with(Shape::Ref(*m, v)), tr, Some(args)));
                    }
                }
            }
            for (g, (_, bounds)) in generics.iter().enumerate() {
                let Some(Some(v)) = pv.get(g).copied() else { continue };
                for b in bounds {
                    if b == "Copy" { self.copy_hint(v); }
                    if !self.hint_as_ref_slice(v, b) {
                        let tr = b.split('<').next().unwrap_or(b).trim();
                        let args = if g == 0 && b == tr && signature.trait_of.as_deref() == Some(tr)
                            && let Some(&count) = prog.trait_ngen.get(tr)
                            && count > 1 && prog.impl_targs.contains_key(tr)
                            && let root = self.find(v)
                            && matches!(self.shape[root as usize], Some(Shape::Adt(..))) && !self.known_in_full(root, 0)
                        {
                            // The declaration's synthetic `Self: Trait` uses the call's own trait arguments.
                            pv.get(1..count).and_then(|args| args.iter().copied().collect::<Option<Vec<_>>>())
                        } else if matches!(tr, "Into" | "TryInto") {
                            self.conversion_target(v, b, tr, generics, &mut pv).map(|target| vec![target])
                        } else {
                            self.bound_hint_args(b, tr, Ty::Param(g as u8), generics, &mut pv)
                        };
                        pending.push((v, tr, args));
                    }
                }
            }
            if generics.iter().any(|(_, bounds)| bounds.iter().any(|bound| bound.contains('=') && prog.binds_user_trait(bound))) {
                goals.push((generics, pv));
            }
        }
        // (a literal in the type that a closure's body gave a parameter after the call: the weights of the union
        // `prop_flat_map(|x| (Just(x), TupleUnion::new(((1, Arc::new(a)), (1, Arc::new(b))))))` returns for its S:
        // Strategy (proptest) take the integer type of the impl the type fits, as at a call that knows it
        // (int_lit_by_bounds), not the i32 default that no impl is for)
        for k in 0..pending.len() {
            let (v, tr) = (pending[k].0, pending[k].1);
            if self.holds_int_lit(v, 0) {
                self.int_lit_by_impl(v, tr.path_tail().unwrap_or(tr), 0);
            }
        }
        // (and again once the bounds with bindings gave more: `FromA: ParallelExtend<A>` of rayon's `unzip`, whose A is
        // of `Self: ParallelIterator<Item = (A, B)>`)
        let mut goals = Some(goals).filter(|goals| !goals.is_empty());
        loop {
            // (until a pass picks none: each pass that picks one drops it, so at most as many passes as bounds)
            loop {
                let before = pending.len();
                pending.retain(|(v, tr, args)| match args {
                    Some(args) if matches!(*tr, "Into" | "TryInto") && !prog.user_traits.contains(*tr) => {
                        !self.hint_conversion(*v, args[0], *tr == "TryInto") && !self.hint_impl(*v, tr, 0)
                    }
                    Some(args) => !self.hint_impl_args(*v, tr, args, root, 0),
                    None => !self.hint_impl(*v, tr, 0),
                });
                if pending.len() == before {
                    break;
                }
            }
            if !self.gen_fns.is_empty() && prog.tdb.has_callable_signatures() {
                self.hint_trait_bounded_fn_items(&pending, root);
            }
            let Some(goals) = goals.take() else { break };
            for (generics, pv) in goals {
                self.unify_bound_goals(generics, pv);
            }
        }
    }

    /// The bounds with bindings, `G: Parser<I, Output = O, Error = E>`, of a call that leaves a type parameter open: each
    /// by the impl that is the parameter's (unify_impl_goal)
    #[cold]
    fn unify_bound_goals(&mut self, generics: &[(String, Vec<String>)], mut pv: Vec<Option<u32>>) {
        let prog = self.prog;
        if pv.iter().all(|slot| slot.is_some_and(|v| self.known_in_full(v, 0))) {
            return;
        }
        let names: Vec<&str> = generics.iter().map(|g| g.0.as_str()).collect();
        for (g, (_, bounds)) in generics.iter().enumerate() {
            let Some(value) = pv.get(g).copied().flatten() else { continue };
            for bound in bounds.iter().filter(|bound| bound.contains('=') && prog.binds_user_trait(bound)) {
                let Some((tr, args)) = crate::ast_summary::bound_args(bound) else { continue };
                let mut read = |s: &mut Self, ty: &crate::types::TySyn| {
                    let ty = prog.resolve_callable_bound_type(ty, &names, generics, None).ok()?;
                    Some(s.known_g(ty, &mut pv))
                };
                let Some(args) = args.iter().map(|arg| read(self, arg)).collect::<Option<Vec<_>>>() else { continue };
                let bindings: Vec<_> = crate::ast_summary::assoc_bindings(bound).into_iter()
                    .filter_map(|(name, ty)| Some((name, read(self, &ty)?))).collect();
                self.unify_impl_goal(value, &tr, &args, &bindings, 0);
            }
        }
    }

    /// `value: tr<args.., Name = bound..>` of a trait of the program's, whose types are not all known, by the one impl
    /// that can be the value's: its head, and what its where clauses say of the types the value holds. nom's
    /// `terminated(tag("x"), line_ending): Parser<I, Output = O, Error = E>` with `impl<I, E, F: Parser<I, Error = E>,
    /// G: Parser<I, Error = E>> Parser<I> for Terminated<F, G> { type Output = F::Output; .. }`: I and E are those of
    /// tag's closure, a parser by the impl for `FnMut(I) -> IResult<I, O, E>`, and O its O
    #[cold]
    fn unify_impl_goal(&mut self, value: u32, tr: &str, args: &[u32], bindings: &[(String, u32)], depth: u32) {
        let prog = self.prog;
        let root = self.find(value);
        if depth > 8 || [root].iter().chain(args).chain(bindings.iter().map(|(_, bound)| bound)).all(|&v| self.known_in_full(v, 0)) {
            return;
        }
        if self.deferred_opaque.is_some() && let Some(actual) = self.opaque_trait_args(root, tr, args.len()) {
            for (&arg, actual) in args.iter().zip(actual) {
                self.unify(arg, actual);
            }
            for (name, bound) in bindings {
                if let Some(actual) = self.opaque_binding(root, Some(tr), name) {
                    self.unify(*bound, actual);
                }
            }
            return;
        }
        let base = match self.shape[root as usize] {
            Some(Shape::Known(Ty::Struct(sid))) if prog.is_placeholder(sid) => {
                return self.unify_placeholder_goal(root, tr, args, bindings);
            }
            Some(Shape::Known(Ty::Struct(sid))) => Some(prog.base_of(sid)),
            Some(Shape::Adt(base, ..)) => Some(base),
            Some(Shape::Clo(..) | Shape::Fnp(..) | Shape::Known(Ty::Fn(_))) | None => None,
            Some(_) => return,
        };
        // (a struct or a tuple that cannot be called, by an impl for it; a closure or a fn, by the blanket impl for them)
        let nominal = base.filter(|&base| prog.never_callable(Ty::Struct(base), 0));
        let mut found = None;
        for clause in prog.tdb.clauses.get(tr).map(Vec::as_slice).unwrap_or(&[]) {
            let callable = prog.tdb.callable_signature(clause);
            match (clause.self_ty, nominal) {
                (Some(Ty::Param(_)), None) if callable.is_some() => {}
                (Some(Ty::Struct(sid)), Some(base)) if prog.base_of(sid) == base => {}
                (Some(Ty::Param(_)), Some(_)) if callable.is_some() => continue,
                (Some(Ty::Param(_) | Ty::Assoc(_)) | None, _) | (Some(Ty::Fn(_)), None) => return,
                _ => continue,
            }
            let Some(formals) = &clause.args else { return };
            let mut fit = ImplFit::default();
            if formals.len() != args.len() || nominal.is_some() && !self.fits_in(root, clause.self_ty.unwrap(), 0, &mut fit)
                || !args.iter().zip(formals).all(|(&arg, &formal)| self.fits_in(arg, formal, 0, &mut fit))
            {
                continue;
            }
            if found.replace((clause, callable)).is_some() {
                return;
            }
        }
        let Some((clause, callable)) = found else { return };
        let mut vars = vec![None; clause.n];
        match (clause.self_ty, nominal) {
            (Some(Ty::Struct(pattern)), Some(base)) => {
                for (part, &formal) in self.adt_view(root, base).into_iter().zip(&prog.structs[pattern as usize].args) {
                    self.unify_known_pat(part, formal, &mut vars);
                }
            }
            (Some(Ty::Param(index)), _) => vars[index as usize] = Some(root),
            _ => return,
        }
        for (&arg, &formal) in args.iter().zip(clause.args.iter().flatten()) {
            let formal = self.known_g(formal, &mut vars);
            self.unify(arg, formal);
        }
        if let Some(signature) = callable {
            let written = self.callable(root, signature.params.len()).or_else(|| {
                let ty = self.resolve(root).filter(|_| self.shape[root as usize].is_some())?;
                let (inputs, output) = prog.callable_sig(ty).filter(|(inputs, _)| inputs.len() == signature.params.len())?;
                Some((inputs.into_iter().map(|input| self.known(input)).collect(), self.known(output)))
            });
            let Some((inputs, output)) = written else { return };
            for (var, ty) in inputs.into_iter().zip(signature.params.iter().copied()).chain([(output, signature.ret)]) {
                let formal = self.known_g(ty, &mut vars);
                self.unify(var, formal);
            }
        }
        for pred in &clause.body {
            let (Ty::Param(index), Some(formals)) = (pred.ty, &pred.args) else { continue };
            if pred.hr.is_some() || !pred.eqs_read || formals.is_empty() && pred.eqs.is_empty() || !prog.user_traits.contains(&pred.tr) {
                continue;
            }
            let Some(subject) = vars[index as usize] else { continue };
            let args: Vec<_> = formals.iter().map(|&formal| self.known_g(formal, &mut vars)).collect();
            let eqs: Vec<_> = pred.eqs.iter().map(|(name, formal)| (name.clone(), self.known_g(*formal, &mut vars))).collect();
            self.unify_impl_goal(subject, &pred.tr, &args, &eqs, depth + 1);
        }
        for (name, bound) in bindings {
            let Some(&(_, value)) = clause.assocs.iter().find(|(member, _)| member == name) else { continue };
            // (`<F as Parser<I>>::Output`: the goal of F's own impl)
            if let Some((Ty::Param(index), tr, args, member)) = prog.projection_goal(value, &clause.body)
                && let Some(subject) = vars[index as usize]
            {
                let args: Vec<_> = args.iter().map(|&arg| self.known_g(arg, &mut vars)).collect();
                self.unify_impl_goal(subject, &tr, &args, &[(member, *bound)], depth + 1);
            } else {
                let value = self.known_g(value, &mut vars);
                self.unify(*bound, value);
            }
        }
    }

    /// unify_impl_goal of a type parameter in a generic fn's own check: its bound's arguments and bindings
    #[cold]
    fn unify_placeholder_goal(&mut self, value: u32, tr: &str, args: &[u32], bindings: &[(String, u32)]) {
        let prog = self.prog;
        let Some(subject) = self.resolve(value) else { return };
        let known: Vec<_> = args.iter().map(|&arg| {
            self.known_in_full(arg, 0).then(|| self.resolve(arg)).flatten().unwrap_or(Ty::Param(crate::program::HOLE))
        }).collect();
        let actual = if known.contains(&Ty::Param(crate::program::HOLE)) || known.iter().any(|&ty| prog.has_param(ty)) {
            let Some(actual) = prog.tdb.infer_bound_args_in(prog, subject, tr, &known, None) else { return };
            if !args.iter().zip(&actual).all(|(&arg, &ty)| self.fits_in(arg, ty, 0, &mut ImplFit::default())) {
                return;
            }
            for (&arg, &ty) in args.iter().zip(&actual) {
                let ty = self.known(ty);
                self.unify(arg, ty);
            }
            actual
        } else {
            known
        };
        for (name, bound) in bindings {
            if let Some(ty) = prog.trait_projection(subject, tr, &actual, name) {
                let ty = self.known(ty);
                self.unify(*bound, ty);
            }
        }
    }

    /// The target of a call's bound `Into<X>` / `TryInto<X>` (std's) on v, where v or X is not known in full
    #[cold]
    fn conversion_target(&mut self, v: u32, bound: &str, tr: &str, generics: &[(String, Vec<String>)], pv: &mut Vec<Option<u32>>) -> Option<u32> {
        let prog = self.prog;
        if prog.user_traits.contains(tr) {
            return self.bound_hint_args(bound, tr, Ty::Param(0), generics, pv).and_then(|args| args.first().copied());
        }
        let (_, args) = crate::ast_summary::bound_args(bound)?;
        let [arg] = args.as_slice() else { return None };
        let names: Vec<&str> = generics.iter().map(|g| g.0.as_str()).collect();
        let target = prog.resolve_callable_bound_type(arg, &names, generics, None).ok()?;
        (matches!(target, Ty::Struct(_) | Ty::Array(..)) && (prog.has_param(target) || !self.known_in_full(v, 0))).then(|| self.known_g(target, pv))
    }

    /// `source: Into<target>` of a tuple and an array of its length, std's only conversion between them (1 to 12
    /// elements): the untyped literals of one take the type of the other's elements (`(1u8, 2, 3).into()` as an `[u8;
    /// 3]`)
    #[cold]
    pub fn unify_tuple_array(&mut self, source: u32, target: u32) -> bool {
        let (source, target) = (self.find(source), self.find(target));
        let (tuple, array) = if matches!(self.shape[source as usize], Some(Shape::Arr(..) | Shape::Known(Ty::Array(..)))) {
            (target, source)
        } else {
            (source, target)
        };
        let (element, len) = match self.shape[array as usize] {
            Some(Shape::Arr(element, len)) => (element, len),
            Some(Shape::Known(Ty::Array(element, len))) => (self.known(*element), len),
            _ => return false,
        };
        let fields = match self.shape[tuple as usize] {
            Some(Shape::Adt(base, start, count)) if self.prog.is_tuple(base) => self.adt_vars_of(start, count),
            Some(Shape::Known(Ty::Struct(sid))) if self.prog.is_tuple(sid) => {
                self.prog.structs[sid as usize].args.clone().into_iter().map(|field| self.known(field)).collect()
            }
            _ => return false,
        };
        if fields.len() != len as usize || !(1..=12).contains(&len) {
            return false;
        }
        // (a program's own `impl From<(A, B)> for [u8; 2]`: its fields are no array's)
        let mut known: Vec<Ty> = vec![];
        for field in fields.iter().copied().chain([element]) {
            let root = self.find(field) as usize;
            if self.shape[root].is_some() && let Some(ty) = self.resolve(field) {
                known.push(ty);
            }
        }
        if known.windows(2).any(|pair| pair[0] != pair[1]) {
            return false;
        }
        for field in fields {
            self.unify(field, element);
        }
        true
    }

    /// `source: Into<target>` (or TryInto, `fallible`) of types not both known: the one conversion they fit, as rustc
    /// selects it, tells them. An impl of the program's (bitstream-io's `impl<const MAX: u32> TryFrom<BitCount<MAX>> for
    /// SignedBitCount<MAX>` gives `write_signed_counted(BitCount::unknown(n), v)` its BITS), or std's `From<T> for T`
    #[cold]
    fn hint_conversion(&mut self, source: u32, target: u32, fallible: bool) -> bool {
        let prog = self.prog;
        let (source, target) = (self.find(source), self.find(target));
        if source == target || self.known_in_full(source, 0) && self.known_in_full(target, 0) {
            return false;
        }
        if self.unify_tuple_array(source, target) {
            return true;
        }
        let nominal = |shape: Option<Shape>| match shape {
            Some(Shape::Adt(base, ..)) => Some(base),
            Some(Shape::Known(Ty::Struct(sid))) => Some(prog.base_of(sid)),
            _ => None,
        };
        let from = self.shape[source as usize];
        let Some(base) = nominal(self.shape[target as usize]) else { return false };
        if from.is_none() && !self.int_lit[source as usize]
            || prog.struct_item.get(base as usize).is_none_or(|&item| item >= prog.prelude_from)
            || prog.is_placeholder(base) || nominal(from).is_some_and(|base| prog.is_placeholder(base))
        {
            return false;
        }
        let mut conversions: Vec<(Ty, Ty, usize)> = vec![];
        for (tr, reversed) in [("From", false), ("Into", true), ("TryFrom", false), ("TryInto", true)].into_iter().take(if fallible { 4 } else { 2 }) {
            for &(subject, ref arguments, n) in prog.impl_targs.get(tr).into_iter().flatten() {
                let [argument] = arguments[..] else { continue };
                let (to, input) = if reversed { (argument, subject) } else { (subject, argument) };
                let mut fit = ImplFit::default();
                if to != input && self.fits_in(target, to, 0, &mut fit) && self.fits_in(source, input, 0, &mut fit) {
                    conversions.push((to, input, n));
                }
            }
        }
        match (conversions.as_slice(), nominal(from) == Some(base)) {
            ([], true) => self.unify(source, target),
            (&[(to, input, n)], false) => {
                let mut variables = vec![None; n.max(1)];
                self.unify_known_pat(target, to, &mut variables);
                self.unify_known_pat(source, input, &mut variables);
            }
            _ => return false,
        }
        true
    }

    /// unify_pat, of a type known as a whole too: its parts are the pattern's parameters
    fn unify_known_pat(&mut self, v: u32, pat: Ty, variables: &mut Vec<Option<u32>>) {
        let root = self.find(v);
        let Some(Shape::Known(ty)) = self.shape[root as usize] else { return self.unify_pat(root, pat, variables, 0) };
        let mut parts = vec![None; variables.len()];
        if self.prog.match_ty(pat, ty, &mut parts) {
            for (slot, part) in variables.iter_mut().zip(parts) {
                let Some(part) = part else { continue };
                let part = self.known(part);
                match *slot {
                    Some(variable) => self.unify(variable, part),
                    None => *slot = Some(part),
                }
            }
        }
    }

    /// The values coerced to trait objects (dyn_hints) as the bounds finish_bound_hints tries: an integer literal's
    /// type takes the one integer type that implements a trait without arguments at once (int_by_traits); an ADT
    /// not known in full, or a literal for a trait with arguments, the one impl that fits it and the object's
    /// arguments (`Box::new(c)` of a `c: Foo<{integer}>` to `Box<dyn clam<i64>>` with `impl<A> clam<A> for Foo<A>`)
    #[cold]
    #[inline(never)]
    fn dyn_hint_bounds(&mut self, pending: &mut Vec<(u32, &'p str, Option<Vec<u32>>)>) {
        let prog = self.prog;
        for (v, bound, object) in std::mem::take(&mut self.dyn_hints) {
            let principal = crate::types::dyn_autos(bound).0;
            let tr = principal.split('<').next().unwrap_or(principal).trim();
            if principal.contains('=') {
                self.hint_object_callable(v, principal, object);
                continue;
            }
            if !prog.user_traits.contains(tr) {
                // (a std trait without arguments, of an ADT not known in full: the one impl that fits it, as rustc
                // selects it. `Box::new(Vec::new())` to a `Box<dyn Write>` or a `&mut v` of a `let mut v =
                // Vec::new()` to a `&mut dyn Write`: `impl Write for Vec<u8>` makes it a `Vec<u8>`)
                let root = self.find(v);
                if !principal.contains('<') && let Some(Shape::Adt(_, st, len)) = self.shape[root as usize] {
                    let tr = tr.path_tail().unwrap_or(tr);
                    // (or one whose integer literal among its arguments the impl's type decides, `let mut v =
                    // Vec::new(); v.push(1)` to a `&mut dyn Write`: `Vec<u8>`; not where an impl for any type could
                    // be the one)
                    let open_literal = self.adt_vars_of(st, len).into_iter().any(|a| self.open_int_literal(a, 0));
                    if open_literal {
                        let blanket = prog.sigs.iter().any(|sig| sig.impl_trait.as_deref()
                            .is_some_and(|it| it.split('<').next().unwrap_or(it).trim() == tr)
                            && matches!(sig.self_ty, Some(Ty::Param(_))));
                        if !blanket {
                            self.hint_impl_of(v, tr, 0);
                        }
                    } else {
                        pending.push((v, tr, None));
                    }
                }
                continue;
            }
            let root = self.find(v);
            let literal = self.shape[root as usize].is_none() && self.int_lit[root as usize];
            if !literal && !matches!(self.shape[root as usize], Some(Shape::Adt(..))) {
                continue;
            }
            let Some((_, args)) = crate::ast_summary::bound_args(principal) else { continue };
            if args.is_empty() {
                if literal {
                    self.int_by_traits(v, &[principal.to_string()], None);
                } else {
                    // (an integer literal among the ADT's arguments, `&W(3)` to a `&dyn Sink`: the one impl's)
                    self.int_lit_by_impl(v, tr.path_tail().unwrap_or(tr), 0);
                    pending.push((v, tr, None));
                }
                continue;
            }
            if !prog.impl_targs.contains_key(tr) || prog.trait_ngen.get(tr) != Some(&(args.len() + 1)) {
                continue;
            }
            let Some(tys) = args.iter().map(|a| prog.resolve_g(a, &[]).ok().filter(|&t| !prog.has_param(t))).collect::<Option<Vec<Ty>>>() else {
                // (a callee's object whose trait's arguments are its type parameters, `fn c<T>(x: Box<dyn Foo2<T>>)`:
                // the variables of those, which the impl that fits the value decides (`c(Box::new(S(1)), 2u16)` with
                // `impl<T> Foo2<T> for S<T>`: T and the literal are u16))
                let r = self.find(object);
                let Some((st, n)) = (0..self.dyn_args.len()).find_map(|i| {
                    let (o, st, n) = self.dyn_args[i];
                    (n as usize == args.len() && self.find(o) == r).then_some((st as usize, n as usize))
                }) else {
                    continue;
                };
                pending.push((v, tr, Some(self.adt_args[st..st + n].to_vec())));
                continue;
            };
            let vars = tys.into_iter().map(|t| self.known(t)).collect();
            pending.push((v, tr, Some(vars)));
        }
    }

    pub(crate) fn default_trait_arguments(&self, root: u32) -> Option<(&'p str, Vec<Ty>)> {
        let sig = &self.prog.sigs[root as usize];
        let tr = sig.trait_of.as_deref()?;
        let count = *self.prog.trait_ngen.get(tr)?;
        let types = sig.generics.get(..count)?.iter().map(|(name, _)| {
            self.env.params.iter().find(|(parameter, _)| parameter == name).map(|&(_, ty)| ty)
        }).collect::<Option<Vec<_>>>()?;
        Some((tr, types))
    }

    /// A bound on a function item can constrain its signature through a callable blanket impl.
    #[cold]
    fn hint_trait_bounded_fn_items(&mut self, bounds: &[(u32, &str, Option<Vec<u32>>)], caller: Option<u32>) {
        let prog = self.prog;
        let enclosing = std::cell::OnceCell::new();
        let mut hints = crate::fxhash::FxMap::<u32, Option<(&crate::types::FnTy, Vec<(u8, u32)>)>>::default();
        for (var, tr, args) in bounds {
            let Some(args) = args else { continue };
            let root = self.find(*var);
            if self.shape[root as usize].is_some() || !(0..self.gen_fns.len()).any(|index| {
                let item = self.gen_fns[index].0;
                self.find(item) == root
            }) {
                continue;
            }
            let candidate = if let Some((signature, template)) = prog.tdb.callable_signature_template(tr, args.len()) {
                let bindings = template.iter().zip(args).filter_map(|(&ty, &var)| {
                    let Ty::Param(index) = ty else { return None };
                    Some((index, self.find(var)))
                }).collect();
                (signature, bindings)
            } else {
                let actual = args.iter().map(|&arg| {
                    self.known_in_full(arg, 0).then(|| self.resolve(arg)).flatten()
                }).collect::<Option<Vec<_>>>();
                let Some(Ty::Fn(signature)) = actual.and_then(|args| prog.tdb.closure_signature(prog, tr, &args)) else { continue };
                (signature, vec![])
            };
            hints.entry(root).and_modify(|hint| {
                if hint.as_ref() != Some(&candidate) {
                    *hint = None;
                }
            }).or_insert(Some(candidate));
        }
        for (root, hint) in hints {
            let Some((signature, bindings)) = hint else { continue };
            for (subject, tr, args) in bounds.iter().filter(|_| !bindings.is_empty()) {
                let Some(args) = args else { continue };
                if !args.iter().any(|&arg| {
                    let arg = self.find(arg);
                    bindings.iter().any(|&(_, v)| v == arg) && !self.known_in_full(arg, 0)
                }) || !self.known_in_full(*subject, 0) {
                    continue;
                }
                let Some(subject) = self.resolve(*subject) else { continue };
                let partial: Vec<_> = args.iter().map(|&arg| self.known_in_full(arg, 0)
                    .then(|| self.resolve(arg)).flatten().unwrap_or(Ty::Param(crate::program::HOLE))).collect();
                let enclosing = enclosing.get_or_init(|| caller.and_then(|caller| self.default_trait_arguments(caller)));
                let assumed = enclosing.as_ref()
                    .and_then(|(tr, types)| types.split_first().map(|(&subject, args)| (subject, *tr, args)));
                let inferred = prog.tdb.infer_bound_args_in(prog, subject, tr, &partial, assumed);
                let Some(inferred) = inferred else { continue };
                for (&arg, ty) in args.iter().zip(inferred) {
                    let known = self.known(ty);
                    self.unify(arg, known);
                }
            }
            let Some((params, result)) = self.gen_fn_sig(root, signature.params.len()) else { continue };
            let mut variables = vec![];
            for (index, var) in bindings {
                let len = variables.len().max(index as usize + 1);
                variables.resize(len, None);
                variables[index as usize] = Some(var);
            }
            for (var, ty) in params.into_iter().zip(signature.params.iter().copied()).chain([(result, signature.ret)]) {
                let ty = self.known_g(ty, &mut variables);
                self.unify(var, ty);
            }
        }
    }

    /// A known subject can determine other parameters of a bound, such as `V: IntoPointer<P>`
    /// when a constructor's input type gives V and its result depends on P.
    fn hint_known_subject_args(&mut self, subject: u32, tr: &str, args: &[u32], caller: Option<u32>) -> bool {
        if self.shape[subject as usize].is_none()
            || args.iter().all(|&arg| self.known_in_full(arg, 0))
            || !self.known_in_full_m::<true>(subject, 0, &mut Default::default())
        {
            return false;
        }
        let Some(subject) = self.resolve(subject) else { return false };
        let partial: Vec<_> = args.iter().map(|&arg| {
            self.known_in_full(arg, 0).then(|| self.resolve(arg)).flatten().unwrap_or(Ty::Param(crate::program::HOLE))
        }).collect();
        let enclosing = caller.and_then(|caller| self.default_trait_arguments(caller));
        let assumed = enclosing.as_ref()
            .and_then(|(name, types)| types.split_first().map(|(&subject, args)| (subject, *name, args)));
        let Some(inferred) = self.prog.tdb.infer_bound_args_in(self.prog, subject, tr, &partial, assumed) else { return false };
        if !args.iter().zip(&inferred).all(|(&arg, &ty)| self.fits_in(arg, ty, 0, &mut ImplFit::default())) {
            return false;
        }
        for (&arg, ty) in args.iter().zip(inferred) {
            let known = self.known(ty);
            self.unify(arg, known);
        }
        true
    }

    fn has_open_callable(&mut self, v: u32, depth: u32) -> bool {
        if depth >= 6 {
            return false;
        }
        let v = self.find(v);
        match self.shape[v as usize] {
            Some(Shape::Clo(..) | Shape::Fnp(..)) => !self.known_in_full(v, 0),
            Some(Shape::Adt(_, start, len)) => (start..start + len).any(|i| {
                self.has_open_callable(self.adt_args[i as usize], depth + 1)
            }),
            Some(Shape::Ref(_, inner) | Shape::Bx(inner)) => self.has_open_callable(inner, depth + 1),
            _ => false,
        }
    }

    /// Infer the subject or trait arguments from the only impl that can satisfy the bound.
    pub(crate) fn hint_impl_args(&mut self, v: u32, tr: &str, args: &[u32], caller: Option<u32>, depth: u32) -> bool {
        if depth >= 4 {
            return false;
        }
        if self.deferred_opaque.is_some() && let Some(actual) = self.opaque_trait_args(v, tr, args.len()) {
            for (&formal, actual) in args.iter().zip(actual) {
                self.unify(formal, actual);
            }
            return true;
        }
        let root = self.find(v);
        let literal = self.int_lit[root as usize] && self.shape[root as usize].is_none();
        // (a callable whose types are not all known yet, of the trait's one callable blanket impl, nom's `impl<I, O, E,
        // F: FnMut(I) -> IResult<I, O, E>> Parser<I, O, E> for F`: the impl's signature at the bound's arguments, the
        // only impl a closure can be of. What a call of an adapter gives the parsers it wraps, `preceded(char('\\'),
        // alt((map(one_of(..), ..), ..)))(i)` of cexpr: their I, as rustc infers it)
        // (also an `impl Fn(I) -> IResult<I, O, E>` result whose hidden type waits for its call's type arguments, which
        // this gives: `map_res(take(3usize), f)(i)` of nom 7, whose `take` captures a `let c = count.to_usize()`)
        let open_opaque = self.shape[root as usize].is_none() && self.deferred_opaque.is_some();
        if !literal && (matches!(self.shape[root as usize], Some(Shape::Clo(..) | Shape::Fnp(..) | Shape::Adt(..))) || open_opaque)
            && let Some((signature, template)) = self.prog.tdb.callable_signature_template(tr, args.len())
            && (open_opaque || !self.known_in_full_m::<true>(root, 0, &mut Default::default()))
            && let Some((params, result)) = self.callable(root, signature.params.len())
        {
            let mut variables = vec![];
            for (&ty, &var) in template.iter().zip(args) {
                let Ty::Param(index) = ty else { continue };
                if variables.len() <= index as usize {
                    variables.resize(index as usize + 1, None);
                }
                variables[index as usize] = Some(var);
            }
            for (var, ty) in params.into_iter().zip(signature.params.iter().copied()).chain([(result, signature.ret)]) {
                let ty = self.known_g(ty, &mut variables);
                self.unify(var, ty);
            }
            return true;
        }
        // (a closure's type, its body inferred by now, is known with its captures: nom's `many0(|i| self.string(i))`
        // of `F: Parser<I, O, E>`)
        let known_subject = !literal && (!matches!(self.shape[root as usize], Some(Shape::Adt(..) | Shape::Ptr(..) | Shape::Ref(..)))
            || self.known_in_full_m::<true>(root, 0, &mut Default::default()));
        // A parser adapter can be the argument itself. Use its impl
        // bounds to relate it to the inner parser, whether the inner
        // callable is still open (eof.void()) or only the adapter's
        // input and error parameters are open (a byte's .void()).
        let components = match self.shape[root as usize] {
            Some(Shape::Adt(base, ..)) => self.prog.is_tuple(base)
                || !self.prog.is_closure(base)
                    && self.prog.structs[base as usize].placeholder.is_none()
                    && self.prog.struct_item.get(base as usize).is_some_and(|&i| i < self.prog.prelude_from)
                    && (depth > 0 || !known_subject || self.prog.tdb.has_callable_signatures() && self.has_open_callable(root, 0)),
            Some(Shape::Known(Ty::Char)) => depth > 0,
            Some(Shape::Ref(..)) => matches!(self.resolve(root), Some(Ty::Ref(_, Ty::Str | Ty::Slice(_) | Ty::Array(..)))),
            _ => false,
        } && self.prog.tdb.callable_signature_template(tr, args.len()).is_some();
        let open_pointer = matches!(self.shape[root as usize], Some(Shape::Adt(base, ..)) if self.prog.is_tuple(base))
            && args.iter().any(|&arg| {
                let r = self.find(arg);
                matches!(self.shape[r as usize], Some(Shape::Fnp(..))) && !self.known_in_full(r, 0)
            });
        if known_subject {
            let inferred = self.hint_known_subject_args(root, tr, args, caller);
            if inferred || !open_pointer && !components {
                return inferred;
            }
        }
        if literal && !args.iter().all(|&arg| self.known_in_full(arg, 0)) {
            return false;
        }
        let prog = self.prog;
        let mut candidates = prog.impl_targs[tr].iter().enumerate().filter(|(_, (st, params, _))| {
            // callable_signature_template requires a single blanket impl of this arity.
            if components && matches!(st, Ty::Param(_)) { return false; }
            let mut fit = ImplFit { concrete: Some(Default::default()), ..ImplFit::default() };
            if args.len() != params.len() || !self.fits_in(root, *st, 0, &mut fit)
                || !args.iter().zip(params).all(|(&arg, &param)| self.fits_in(arg, param, 0, &mut fit))
            {
                return false;
            }
            let concrete = fit.concrete.unwrap();
            for mut bindings in fit.params {
                if bindings.len() < 2 { continue; }
                for binding in &mut bindings {
                    if let FitBind::Var(var) = *binding && let Some(&ty) = concrete.get(&var) {
                        *binding = FitBind::Ty(ty);
                    }
                }
                for (i, &binding) in bindings.iter().enumerate() {
                    if !bindings[..i].iter().all(|&previous| self.fit_compat(previous, binding, 0)) {
                        return false;
                    }
                }
            }
            true
        });
        let candidates: Vec<_> = candidates.collect();
        // (a blanket impl, `impl<I: Into<StyledStr>> IntoResettable<StyledStr> for I`, whose `Into` bound the type
        // cannot meet (no `From<Option<_>> for StyledStr`): not a candidate, as rustc's winnowing drops it. clap's
        // `.long_help(None)` is then `Option<&'static str>`'s impl alone)
        let candidates: Vec<_> = if literal || candidates.len() < 2 {
            candidates
        } else {
            let bounds = prog.impl_targ_bounds.get(tr);
            candidates.into_iter().filter(|&(index, (st, _, _))| {
                let Ty::Param(g) = *st else { return true };
                let Some(bs) = bounds.and_then(|all| all.get(index)).and_then(|b| b.get(g as usize)) else { return true };
                bs.iter().all(|b| self.into_bound_may_hold(root, b))
            }).collect()
        };
        let [(index, (st, params, n))] = candidates[..] else { return false };
        // (a blanket impl alone, `impl<I: Into<ValueRange>> IntoResettable<ValueRange> for I`: its `Into` bound tells
        // the type, the one `From` impl for ValueRange that the type fits (clap's `.num_args(1..)`: `RangeFrom<usize>`)
        if let Ty::Param(g) = *st {
            let bounds = prog.impl_targ_bounds.get(tr).and_then(|all| all.get(index)).and_then(|b| b.get(g as usize));
            if bounds.is_some_and(|bs| bs.iter().any(|b| self.hint_into(root, b))) {
                return true;
            }
            // (no `Into` bound to read: a literal is still the impl's Self, `Uniform::new(42)` of `impl<X: Sample>
            // SampleBorrow<X> for X`)
            if !literal {
                let Some(Shape::Adt(base, ..)) = self.shape[root as usize] else { return false };
                let actual = args.iter().map(|&arg| self.known_in_full(arg, 0).then(|| self.resolve(arg)).flatten())
                    .collect::<Option<Vec<_>>>();
                let Some(ty) = actual.and_then(|args| prog.tdb.infer_nominal_bound_subject(prog, base, tr, &args)) else { return false };
                if !self.fits_in(root, ty, 0, &mut ImplFit::default()) {
                    return false;
                }
                let known = self.known(ty);
                self.unify(root, known);
                return true;
            }
        }
        if !literal && !matches!(st, Ty::Struct(_) | Ty::Ptr(..) | Ty::Ref(..)) {
            return false;
        }
        let mut vars = vec![None; *n];
        self.unify_pat(root, *st, &mut vars, 0);
        for (&arg, &param) in args.iter().zip(params) {
            self.unify_pat(arg, param, &mut vars, 0);
        }
        if components {
            // An output such as (A, B) or I::Slice can contain
            // variables that only the impl's predicates will decide.
            for (&arg, &param) in args.iter().zip(params) {
                // Reuse Self, including the instantiated array length.
                let formal = if param == *st { root } else { self.known_g(param, &mut vars) };
                self.unify(formal, arg);
            }
        }
        let open_callable = prog.tdb.has_nominal_callable_bounds() && self.has_open_callable(root, 0);
        // (an impl whose where clause puts a part of its type under a trait with a callable blanket impl: nom's `impl<I,
        // O, E, A: Parser<I, O, E>, B: Parser<I, O, E>> Alt<I, O, E> for (A, B)`, whose parts are parsers still open)
        let tuple = matches!(*st, Ty::Struct(sid) if prog.is_tuple(sid));
        let callable_parts = prog.tdb.has_callable_signatures() && matches!(*st, Ty::Struct(_)) && (components || tuple);
        if (self.deferred_opaque.is_some() || open_callable || callable_parts || open_pointer)
            && let Some((predicates, callables)) = prog.tdb.impl_head_bounds(tr, *st, params, *n)
        {
            if open_callable {
                for &(index, signature) in callables {
                    let Some(Some(callback)) = vars.get(index as usize).copied() else { continue };
                    let Some((inputs, output)) = self.callable(callback, signature.params.len()) else { continue };
                    for (var, ty) in inputs.into_iter().zip(signature.params.iter().copied()).chain([(output, signature.ret)]) {
                        let ty = self.known_g(ty, &mut vars);
                        self.unify(var, ty);
                    }
                }
            }
            for predicate in predicates {
                let (Ty::Param(index), Some(args)) = (predicate.ty, predicate.args.as_ref()) else { continue };
                let Some(Some(subject)) = vars.get(index as usize).copied() else { continue };
                if open_pointer && predicate.eqs_read && predicate.hr.is_none() && args.is_empty()
                    && !predicate.eqs.is_empty()
                {
                    self.hint_pointer_bindings(subject, predicate, &vars);
                }
                if !predicate.eqs_read || !predicate.eqs.is_empty() || predicate.hr.is_some() {
                    continue;
                }
                if let Some(actual) = self.opaque_trait_args(subject, &predicate.tr, args.len()) {
                    for (&arg, actual) in args.iter().zip(actual) {
                        let formal = self.known_g(arg, &mut vars);
                        self.unify(formal, actual);
                    }
                } else if components && !self.gen_fns.is_empty()
                    && let root = self.find(subject)
                    && self.shape[root as usize].is_none()
                    && prog.tdb.callable_signature_template(&predicate.tr, args.len()).is_some()
                {
                    let arguments = args.iter().map(|&arg| self.known_g(arg, &mut vars)).collect();
                    self.hint_trait_bounded_fn_items(&[(subject, &predicate.tr, Some(arguments))], caller);
                // A tuple can implement a different trait from its elements
                // (Alt<I, O, E> for two Parser<I, O, E> values). A known
                // callable can supply missing arguments to its siblings.
                } else if (components && predicate.tr == tr
                        || callable_parts && tuple)
                    && let Some(ty) = self.resolve(subject)
                    && (matches!(ty, Ty::Struct(s) if prog.is_closure(prog.base_of(s)))
                        || matches!(ty, Ty::Fn(_)) && !prog.fnptr_impls.iter().any(|(_, t)| *t == predicate.tr))
                    && let Some(actual) = prog.tdb.callable_receiver_trait_args(prog, ty, &predicate.tr, &vec![None; args.len()])
                {
                    for (&arg, ty) in args.iter().zip(actual) {
                        let formal = self.known_g(arg, &mut vars);
                        let actual = self.known(ty);
                        self.unify(formal, actual);
                    }
                } else if open_callable && !args.is_empty() && prog.impl_targs.contains_key(&predicate.tr)
                    && self.has_open_callable(subject, 0)
                {
                    let arguments: Vec<_> = args.iter().map(|&arg| self.known_g(arg, &mut vars)).collect();
                    self.hint_impl_args(subject, &predicate.tr, &arguments, caller, depth + 1);
                } else if callable_parts && !args.is_empty()
                    && prog.tdb.callable_signature_template(&predicate.tr, args.len()).is_some()
                    && let root = self.find(subject)
                    && (matches!(self.shape[root as usize], Some(Shape::Clo(..) | Shape::Fnp(..) | Shape::Adt(..)))
                        || components && matches!(self.shape[root as usize], Some(Shape::Ref(..) | Shape::Known(_))))
                {
                    let arguments: Vec<_> = args.iter().map(|&arg| self.known_g(arg, &mut vars)).collect();
                    self.hint_impl_args(subject, &predicate.tr, &arguments, caller, depth + 1);
                }
            }
        }
        if let Some(bounds) = prog.impl_targ_bounds.get(tr).and_then(|all| all.get(index)) {
            for (var, bounds) in vars.into_iter().zip(bounds) {
                let Some(var) = var else { continue };
                for bound in bounds {
                    if !self.hint_as_ref_slice(var, bound) {
                        self.hint_impl(var, bound.split('<').next().unwrap_or(bound).trim(), depth + 1);
                    }
                }
            }
        }
        true
    }

    // In `impl<A, F: Unary<Input=A>> Args<F> for (&A,)`, the tuple supplies A.
    // A unique function pointer impl can link that type to an unresolved input of F.
    fn hint_pointer_bindings(&mut self, subject: u32, bound: &crate::traits::Pred, vars: &[Option<u32>]) {
        let r = self.find(subject);
        let Some(Shape::Fnp(start, count, _)) = self.shape[r as usize] else { return };
        let Some(clauses) = self.prog.tdb.clauses.get(&bound.tr) else { return };
        let mut matching = clauses.iter().filter(|c| c.self_ty.is_none_or(|ty| self.fits(r, ty, 0)));
        let (Some(clause), None) = (matching.next(), matching.next()) else { return };
        let Some(Ty::Fn(signature)) = clause.self_ty else { return };
        if !clause.exact || !clause.where_ok || clause.args.as_deref() != Some(&[]) { return }
        let slots = start..start + count + 1;
        for (name, rhs) in &bound.eqs {
            let Ty::Param(g) = *rhs else { continue };
            let Some(Some(actual)) = vars.get(g as usize) else { continue };
            let Some((_, formal @ Ty::Param(_))) = clause.assocs.iter().find(|(key, _)| key == name) else { continue };
            for (ty, slot) in signature.params.iter().chain([&signature.ret]).zip(slots.clone()) {
                if ty == formal {
                    self.unify(self.adt_args[slot as usize], *actual);
                }
            }
        }
    }

    pub(crate) fn opaque_witness(&mut self, value: u32) -> Option<&DeferredOpaque> {
        let count = self.deferred_opaque.as_ref()?.len();
        let root = self.find(value);
        let index = (0..count).find(|&index| {
            let result = self.deferred_opaque.as_ref().unwrap()[index].result;
            self.find(result) == root
        })?;
        self.deferred_opaque.as_ref()?.get(index)
    }

    fn opaque_trait_args(&mut self, value: u32, name: &str, count: usize) -> Option<Vec<u32>> {
        let witness = self.opaque_witness(value)?;
        (!witness.callable && witness.trait_name == name && witness.trait_args.len() == count).then(|| witness.trait_args.clone())
    }

    /// The inputs and the output of the `impl Fn(A, ..) -> R` result that a value is, of a call whose type arguments
    /// are not all known yet (DeferredOpaque::callable), for a call of it with n arguments
    pub(crate) fn opaque_callable(&mut self, value: u32, n: usize) -> Option<(Vec<u32>, u32)> {
        let witness = self.opaque_witness(value).filter(|witness| witness.callable && witness.trait_args.len() == n + 1)?;
        let (output, inputs) = witness.trait_args.split_last()?;
        Some((inputs.to_vec(), *output))
    }

    /// Whether it picked an impl (and unified v with its self type)
    /// The one impl of tr whose self type the reference r fits, as it is known in part, that impl's self type:
    /// `send(&[])` of a `data: impl AsSendBody` with `impl<const N: usize> AsSendBody for &[u8; N]` beside impls for
    /// `&[u8]` and `&str`, a `&[u8; 0]` (ureq). None picked where two impls' self types fit it, or none does
    #[cold]
    #[inline(never)]
    fn hint_ref_impl(&mut self, r: u32, tr: &str) -> bool {
        let prog = self.prog;
        let mut fit: Option<(usize, Ty)> = None;
        for (i, sig) in prog.sigs.iter().enumerate() {
            let (Some(it), Some(st)) = (sig.impl_trait.as_deref(), sig.self_ty) else { continue };
            if it.split('<').next().unwrap_or(it).trim() != tr || fit.is_some_and(|(_, t)| t == st) || !self.fits(r, st, 0) {
                continue;
            }
            if fit.is_some() {
                return false;
            }
            fit = Some((i, st));
        }
        let Some((id, st)) = fit else { return false };
        if !matches!(st, Ty::Ref(..)) {
            return false;
        }
        let mut variables = vec![None; prog.sigs[id].generics.len()];
        self.unify_pat(r, st, &mut variables, 0);
        true
    }

    fn hint_impl(&mut self, v: u32, tr: &str, depth: u32) -> bool {
        if depth > 4 || self.resolve(v).is_some() {
            return false;
        }
        self.hint_impl_of(v, tr, depth)
    }

    /// Whether an integer literal of no known type yet is v or among its parts (`Cursor<Vec<{integer}>>`)
    fn open_int_literal(&mut self, v: u32, depth: u32) -> bool {
        let r = self.find(v);
        match self.shape[r as usize] {
            None => self.int_lit[r as usize],
            _ if depth > 4 => false,
            Some(Shape::Ref(_, i) | Shape::Bx(i) | Shape::Arr(i, _) | Shape::Slc(i)) => self.open_int_literal(i, depth + 1),
            Some(Shape::Adt(_, st, len)) => self.adt_vars_of(st, len).into_iter().any(|a| self.open_int_literal(a, depth + 1)),
            _ => false,
        }
    }

    /// hint_impl of a value whose type is not known yet, or of an ADT with an integer literal among its arguments
    fn hint_impl_of(&mut self, v: u32, tr: &str, depth: u32) -> bool {
        let r = self.find(v);
        let prog = self.prog;
        // An impl `impl<T: Bound> Adapter for T` forwards the same
        // variable, including references like &mut Vec<_>. Only follow
        // it if every other impl has an incompatible self type.
        if matches!(self.shape[r as usize], Some(Shape::Ref(..) | Shape::Adt(..)))
            && prog.tdb.user.contains(tr)
            && let Some(clauses) = prog.tdb.clauses.get(tr)
            && let Some(clause) = clauses.iter().find(|c| c.self_ty == Some(Ty::Param(0)))
            && clause.exact && clause.where_ok && clause.n == 1 && clause.args.as_deref() == Some(&[])
            && let [bound] = clause.body.as_slice()
            && bound.ty == Ty::Param(0) && bound.tr != tr && bound.args.as_deref() == Some(&[])
            && bound.eqs_read && bound.eqs.is_empty()
            && clauses.iter().all(|c| c.item == clause.item || c.self_ty.is_some_and(|ty| !self.fits(v, ty, 0)))
        {
            return self.hint_impl(v, &bound.tr, depth + 1);
        }
        // (`copy_all(src, &mut out)` of a `let mut out = Vec::new()` for a `W: Write`: std's `impl<W: Write + ?Sized>
        // Write for &mut W` passes the bound on to what the reference points at, where `impl Write for Vec<u8>` is
        // the one impl that fits)
        if let Some(Shape::Ref(m, inner)) = self.shape[r as usize] {
            let passes_on = prog.sigs.iter().any(|sig| {
                sig.impl_trait.as_deref().is_some_and(|it| it.split('<').next().unwrap_or(it).trim() == tr)
                    && matches!(sig.self_ty, Some(Ty::Ref(mm, Ty::Param(_))) if mm == m)
                    && matches!(&sig.generics[..], [(_, bounds)] if bounds.iter().any(|b| b.split('<').next().unwrap_or(b).trim() == tr))
            });
            if passes_on {
                return self.hint_impl(inner, tr, depth + 1);
            }
            return self.hint_ref_impl(r, tr);
        }
        let Some(Shape::Adt(base, ..)) = self.shape[r as usize] else { return false };
        let callable_impl = prog.tdb.nominal_callable_impl(tr, |ty| match ty {
            Ty::Struct(sid) => prog.base_of(sid) == base && self.fits(r, ty, 0),
            Ty::Param(_) | Ty::Assoc(_) => true,
            _ => false,
        });
        let mut callable_hint = false;
        if let Some((self_ty, generics, signatures)) = callable_impl {
            let mut variables = vec![None; generics];
            self.unify_pat(r, self_ty, &mut variables, 0);
            // The output of one callable can provide the type of another callable in the same impl.
            let mut pending = signatures.to_vec();
            while !pending.is_empty() {
                let before = pending.len();
                pending.retain(|&(index, signature)| {
                    let Some(Some(callback)) = variables.get(index as usize).copied() else { return true };
                    let Some((params, result)) = self.callable(callback, signature.params.len()) else { return true };
                    for (var, ty) in params.into_iter().zip(signature.params.iter().copied()).chain([(result, signature.ret)]) {
                        let ty = self.known_g(ty, &mut variables);
                        self.unify(var, ty);
                    }
                    false
                });
                if pending.len() == before {
                    break;
                }
                callable_hint = true;
            }
            if callable_hint && self.known_in_full(r, 0) {
                return true;
            }
        }
        // (the impls of tr for that type: their self types, each once, with the impl's generics and bounds)
        let mut cands: Vec<(Ty, usize)> = vec![];
        for (i, sig) in prog.sigs.iter().enumerate() {
            let (Some(it), Some(st @ Ty::Struct(sid))) = (sig.impl_trait.as_deref(), sig.self_ty) else { continue };
            if prog.base_of(sid) != base || it.split('<').next().unwrap_or(it).trim() != tr || cands.iter().any(|c| c.0 == st) {
                continue;
            }
            if self.fits(r, st, 0) {
                cands.push((st, i));
            }
        }
        // Marker impls and impls using only default methods have no
        // method signature. A single concrete head can still fix the ADT.
        if cands.is_empty() && prog.tdb.user.contains(tr)
            && let Some([clause]) = prog.tdb.clauses.get(tr).map(Vec::as_slice)
            && clause.n == 0 && clause.exact && clause.body.is_empty()
            && let Some(st @ Ty::Struct(sid)) = clause.self_ty
            && prog.base_of(sid) == base && self.fits(r, st, 0)
        {
            self.unify_pat(r, st, &mut Vec::new(), 0);
            return true;
        }
        let [(st, i)] = cands[..] else { return callable_hint };
        let gs = &prog.sigs[i].generics;
        let mut pv: Vec<Option<u32>> = vec![None; gs.len()];
        self.unify_pat(r, st, &mut pv, 0);
        for (g, (_, bounds)) in gs.iter().enumerate() {
            let Some(Some(gv)) = pv.get(g).copied() else { continue };
            for b in bounds {
                if self.hint_as_ref_slice(gv, b) {
                    continue;
                }
                let tr = b.split('<').next().unwrap_or(b).trim();
                // Keep the arguments of the chosen impl's bound. For example, `Cur<V>: Src`
                // may require `V: View<[u8]>`, fixing the element of a still-open Vec.
                if prog.user_traits.contains(tr) && prog.impl_targs.contains_key(tr)
                    && let Some((_, args)) = crate::ast_summary::bound_args(b)
                    && !args.is_empty() && prog.trait_ngen.get(tr) == Some(&(args.len() + 1))
                    && let Some(types) = args.iter().map(|t| prog.resolve_g(t, &[]).ok()).collect::<Option<Vec<_>>>()
                {
                    let vars: Vec<_> = types.into_iter().map(|t| self.known(t)).collect();
                    self.hint_impl_args(gv, tr, &vars, None, depth + 1);
                } else {
                    self.hint_impl(gv, tr, depth + 1);
                }
            }
        }
        true
    }

    /// `v: Into<X>` (X written concretely) of v, an ADT not known in full: the one `From` impl for X whose source v fits
    /// makes v that source (false: none, or more than one)
    fn hint_into(&mut self, v: u32, b: &str) -> bool {
        let Some((tr, args)) = crate::ast_summary::bound_args(b) else { return false };
        let [arg] = &args[..] else { return false };
        if tr != "Into" {
            return false;
        }
        let prog = self.prog;
        let Ok(target @ Ty::Struct(_)) = prog.resolve_g(arg, &[]) else { return false };
        let r = self.find(v);
        // (or an integer literal's, `.num_args(3)`: the one integer type among the impls' sources)
        let literal = self.int_lit[r as usize] && self.shape[r as usize].is_none();
        if !literal && (!matches!(self.shape[r as usize], Some(Shape::Adt(..))) || self.known_in_full(r, 0)) {
            return false;
        }
        let mut fitting = prog.impl_targs.get("From").into_iter().flatten().filter(|&&(st, ref inputs, n)| {
            let [input] = inputs[..] else { return false };
            prog.match_ty(st, target, &mut vec![None; n.max(1)]) && if literal { input.is_int() } else { self.fits(r, input, 0) }
        });
        let Some(&(_, ref inputs, n)) = fitting.next() else { return false };
        if fitting.next().is_some() || prog.has_param(inputs[0]) {
            return false;
        }
        let input = inputs[0];
        if literal {
            let k = self.known(input);
            self.unify(r, k);
            return true;
        }
        let mut vars = vec![None; n.max(1)];
        self.unify_pat(r, input, &mut vars, 0);
        true
    }

    /// Whether `v: Into<X>` (X written concretely) may hold for v, an ADT not known in full: X is v's type, or some
    /// `From` impl for X takes a type v may be. Any other bound may hold
    fn into_bound_may_hold(&mut self, v: u32, b: &str) -> bool {
        let Some((tr, args)) = crate::ast_summary::bound_args(b) else { return true };
        let [arg] = &args[..] else { return true };
        if tr != "Into" {
            return true;
        }
        let prog = self.prog;
        let Ok(target @ Ty::Struct(tsid)) = prog.resolve_g(arg, &[]) else { return true };
        let r = self.find(v);
        let Some(Shape::Adt(base, ..)) = self.shape[r as usize] else { return true };
        if prog.base_of(tsid) == base {
            return true;
        }
        prog.impl_targs.get("From").into_iter().flatten().any(|&(st, ref inputs, n)| {
            let [input] = inputs[..] else { return false };
            prog.match_ty(st, target, &mut vec![None; n.max(1)]) && self.fits(r, input, 0)
        })
    }

    /// An `AsRef<[E]>` bound (E a primitive) on an array or slice whose element is not known: std's `impl<T, const N:
    /// usize> AsRef<[T]> for [T; N]` (and `[T]`'s) alone fit it, so the element is E (`Cursor::new([])` read through
    /// `impl<T: AsRef<[u8]>> Read for Cursor<T>`: a `[u8; 0]`)
    /// Likewise a Vec, by std's `impl<T> AsRef<[T]> for Vec<T>` (`Cursor::new(Vec::new())` given to an `R: Read`, zstd's
    /// `Decoder::new(Cursor::new(Vec::new()))`, #2179), and a `Borrow<[E]>` bound, by std's `Borrow<[T]>` impls for
    /// the same types
    fn hint_as_ref_slice(&mut self, v: u32, b: &str) -> bool {
        let t: String = b.chars().filter(|c| !c.is_whitespace()).collect();
        let Some((tr, e)) = ["AsRef", "Borrow"].into_iter().find_map(|tr| {
            let e = t.strip_prefix(tr)?.strip_prefix("<[")?.strip_suffix("]>").and_then(Ty::from_suffix)?;
            Some((tr, e))
        }) else {
            return false;
        };
        if tr == "Borrow" && self.prog.user_traits.contains(tr) {
            return false;
        }
        let r = self.find(v);
        let x = match self.shape[r as usize] {
            Some(Shape::Arr(x, _) | Shape::Slc(x)) => x,
            Some(Shape::Adt(base, start, 1)) if self.is_vec(base) && !self.prog.user_traits.contains(tr) => self.adt_args[start as usize],
            _ => return false,
        };
        if self.resolve(x).is_some() {
            return false;
        }
        let k = self.known(e);
        self.unify(x, k);
        true
    }

    /// v made the instance of pat that it fits (fits): pat's concrete parts unified, its type parameters bound to what
    /// v has there (into pv), a const length left as v's
    fn unify_pat(&mut self, v: u32, pat: Ty, pv: &mut Vec<Option<u32>>, depth: u32) {
        if depth > 8 {
            return;
        }
        let r = self.find(v);
        match (self.shape[r as usize], pat) {
            (_, Ty::Param(g)) => match pv.get(g as usize).copied() {
                Some(Some(x)) => self.unify(x, r),
                Some(None) => pv[g as usize] = Some(r),
                None => {}
            },
            (Some(Shape::Adt(_, st, l)), Ty::Struct(sid)) => {
                let args = self.prog.structs[sid as usize].args.clone();
                for (x, a) in self.adt_vars_of(st, l).into_iter().zip(args) {
                    self.unify_pat(x, a, pv, depth + 1);
                }
            }
            (Some(Shape::Arr(x, _)), Ty::Array(e, _)) | (Some(Shape::Slc(x)), Ty::Slice(e)) | (Some(Shape::Bx(x)), Ty::Box(e)) | (Some(Shape::Ref(_, x)), Ty::Ref(_, e)) | (Some(Shape::Ptr(_, x)), Ty::Ptr(_, e)) => {
                self.unify_pat(x, *e, pv, depth + 1)
            }
            (None, t) if !self.prog.has_param(t) && !matches!(t, Ty::Array(_, n) if n >= crate::types::CONST_LEN_BASE) => {
                let k = self.known(t);
                self.unify(r, k);
            }
            _ => {}
        }
    }

    /// Whether type variable v may be an instance of pat (its type parameters and const lengths any, each parameter
    /// one type throughout: `W<T, T>` fits `W<u8, u8>`, not `W<u8, u16>` nor `W<_, u8, u16>` of `W<T, T, T>`): what is
    /// not known yet fits
    pub fn fits(&mut self, v: u32, pat: Ty, depth: u32) -> bool {
        self.fits_in(v, pat, depth, &mut ImplFit::default())
    }

    /// Bind parameter g to b, and whether every known type it is bound to is one type
    fn fit_bind(&mut self, g: u8, b: FitBind, sol: &mut Vec<Vec<FitBind>>) -> bool {
        let g = g as usize;
        if sol.len() <= g {
            sol.resize(g + 1, vec![]);
        }
        // (each earlier binding against the new one, part by part where both are known: `Vec<(u8, _)>` is no
        // `Vec<(u16, _)>`, `Vec<_>` no `u8`)
        for &p in &sol[g] {
            if !self.fit_compat(p, b, 0) {
                return false;
            }
        }
        sol[g].push(b);
        true
    }

    /// Whether a binding is a numeric literal of no known type yet: Some(true) for a float, Some(false) an integer
    fn fit_lit(&mut self, b: FitBind) -> Option<bool> {
        let FitBind::Var(x) = b else { return None };
        let r = self.find(x) as usize;
        if self.shape[r].is_some() {
            return None;
        }
        if self.float_lit[r] {
            Some(true)
        } else if self.int_lit[r] {
            Some(false)
        } else {
            None
        }
    }

    /// A binding's type where it is known all through (a literal not known yet is not)
    fn fit_known(&mut self, b: FitBind) -> Option<Ty> {
        match b {
            FitBind::Ty(t) => Some(t),
            FitBind::Var(x) => {
                let r = self.find(x);
                self.shape[r as usize]?;
                self.resolve(x)
            }
        }
    }

    /// Whether two bindings may be one type: what is not known yet may be anything
    fn fit_compat(&mut self, a: FitBind, b: FitBind, depth: u32) -> bool {
        if depth > 8 {
            // (past the depth the parts are not followed: two bindings that are known all through still have to
            // be one type)
            return match (self.fit_known(a), self.fit_known(b)) {
                (Some(t), Some(u)) => t == u,
                _ => true,
            };
        }
        // (a numeric literal not known yet is an integer or a float: `1.0` is no `u8`, `1` no `f64` nor a `Vec<_>`)
        let (la, lb) = (self.fit_lit(a), self.fit_lit(b));
        if la.is_some() || lb.is_some() {
            return match (la, lb, a, b) {
                (Some(x), Some(y), ..) => x == y,
                (Some(f), None, _, o) | (None, Some(f), o, _) => match self.fit_known(o) {
                    Some(t) => if f { t.is_float() } else { t.is_int() },
                    None => match o {
                        FitBind::Var(x) => {
                            let r = self.find(x);
                            self.shape[r as usize].is_none()
                        }
                        FitBind::Ty(_) => false,
                    },
                },
                _ => true,
            };
        }
        let prog = self.prog;
        let sh = |s: &mut Self, x: u32| {
            let r = s.find(x);
            s.shape[r as usize]
        };
        match (a, b) {
            (FitBind::Ty(t), FitBind::Ty(u)) => {
                if t == u {
                    return true;
                }
                match (t, u) {
                    (Ty::Struct(x), Ty::Struct(y)) => {
                        if prog.base_of(x) != prog.base_of(y) {
                            return false;
                        }
                        let (xs, ys) = (prog.structs[x as usize].args.clone(), prog.structs[y as usize].args.clone());
                        xs.len() == ys.len() && xs.into_iter().zip(ys).all(|(x, y)| self.fit_compat(FitBind::Ty(x), FitBind::Ty(y), depth + 1))
                    }
                    (Ty::Array(x, n), Ty::Array(y, m)) => {
                        (n == m || n >= crate::types::CONST_LEN_BASE || m >= crate::types::CONST_LEN_BASE)
                            && self.fit_compat(FitBind::Ty(*x), FitBind::Ty(*y), depth + 1)
                    }
                    (Ty::Slice(x), Ty::Slice(y)) | (Ty::Box(x), Ty::Box(y)) => self.fit_compat(FitBind::Ty(*x), FitBind::Ty(*y), depth + 1),
                    (Ty::Ref(m, x), Ty::Ref(n, y)) | (Ty::Ptr(m, x), Ty::Ptr(n, y)) => m == n && self.fit_compat(FitBind::Ty(*x), FitBind::Ty(*y), depth + 1),
                    _ => false,
                }
            }
            (FitBind::Ty(t), FitBind::Var(x)) | (FitBind::Var(x), FitBind::Ty(t)) => match (sh(self, x), t) {
                (None, _) | (Some(Shape::Clo(..) | Shape::Fnp(..)), _) => true,
                (Some(Shape::Known(u)), t) => self.fit_compat(FitBind::Ty(u), FitBind::Ty(t), depth),
                (Some(Shape::Adt(bs, st, l)), Ty::Struct(sid)) => {
                    if prog.base_of(sid) != bs {
                        return false;
                    }
                    let args = prog.structs[sid as usize].args.clone();
                    let vars = self.adt_vars_of(st, l);
                    args.len() == vars.len() && vars.into_iter().zip(args).all(|(x, a)| self.fit_compat(FitBind::Var(x), FitBind::Ty(a), depth + 1))
                }
                (Some(Shape::Arr(x, n)), Ty::Array(e, m)) => {
                    (n == m || n >= crate::types::CONST_LEN_BASE || m >= crate::types::CONST_LEN_BASE) && self.fit_compat(FitBind::Var(x), FitBind::Ty(*e), depth + 1)
                }
                (Some(Shape::Slc(x)), Ty::Slice(e)) | (Some(Shape::Bx(x)), Ty::Box(e)) => self.fit_compat(FitBind::Var(x), FitBind::Ty(*e), depth + 1),
                (Some(Shape::Ref(m, x)), Ty::Ref(n, e)) | (Some(Shape::Ptr(m, x)), Ty::Ptr(n, e)) => m == n && self.fit_compat(FitBind::Var(x), FitBind::Ty(*e), depth + 1),
                _ => false,
            },
            (FitBind::Var(x), FitBind::Var(y)) => {
                if self.find(x) == self.find(y) {
                    return true;
                }
                match (sh(self, x), sh(self, y)) {
                    (None, _) | (_, None) | (Some(Shape::Clo(..) | Shape::Fnp(..)), _) | (_, Some(Shape::Clo(..) | Shape::Fnp(..))) => true,
                    (Some(Shape::Known(t)), _) => self.fit_compat(FitBind::Ty(t), FitBind::Var(y), depth),
                    (_, Some(Shape::Known(t))) => self.fit_compat(FitBind::Var(x), FitBind::Ty(t), depth),
                    (Some(Shape::Adt(b1, s1, l1)), Some(Shape::Adt(b2, s2, l2))) => {
                        if b1 != b2 || l1 != l2 {
                            return false;
                        }
                        let (xs, ys) = (self.adt_vars_of(s1, l1), self.adt_vars_of(s2, l2));
                        xs.into_iter().zip(ys).all(|(x, y)| self.fit_compat(FitBind::Var(x), FitBind::Var(y), depth + 1))
                    }
                    (Some(Shape::Arr(x, n)), Some(Shape::Arr(y, m))) => {
                        (n == m || n >= crate::types::CONST_LEN_BASE || m >= crate::types::CONST_LEN_BASE) && self.fit_compat(FitBind::Var(x), FitBind::Var(y), depth + 1)
                    }
                    (Some(Shape::Slc(x)), Some(Shape::Slc(y))) | (Some(Shape::Bx(x)), Some(Shape::Bx(y))) => self.fit_compat(FitBind::Var(x), FitBind::Var(y), depth + 1),
                    (Some(Shape::Ref(m, x)), Some(Shape::Ref(n, y))) | (Some(Shape::Ptr(m, x)), Some(Shape::Ptr(n, y))) => {
                        m == n && self.fit_compat(FitBind::Var(x), FitBind::Var(y), depth + 1)
                    }
                    _ => false,
                }
            }
        }
    }

    fn fits_in(&mut self, v: u32, pat: Ty, depth: u32, fit: &mut ImplFit) -> bool {
        if depth > 8 {
            return true;
        }
        let r = self.find(v);
        let prog = self.prog;
        if let Ty::Param(g) = pat {
            return self.fit_bind(g, FitBind::Var(r), &mut fit.params);
        }
        match (self.shape[r as usize], pat) {
            // (a numeric literal not known yet fits an integer type, or a float type, only)
            (None, p) => {
                if self.float_lit[r as usize] && !p.is_float() || self.int_lit[r as usize] && !p.is_int() {
                    return false;
                }
                if let Some(concrete) = &mut fit.concrete && !prog.has_param(p) {
                    if let Some(previous) = concrete.insert(r, p) {
                        return self.fit_compat(FitBind::Ty(previous), FitBind::Ty(p), 0);
                    }
                }
                true
            }
            (Some(Shape::Known(t)), p) => self.fits_ty(t, p, depth, fit),
            // A partly inferred function pointer can occur inside an
            // adapter argument. Match the entire signature before unifying.
            (Some(Shape::Fnp(start, count, abi)), Ty::Fn(f)) => {
                count as usize == f.params.len() && abi == f.qualifiers()
                    && f.params.iter().chain([&f.ret]).enumerate().all(|(i, &ty)| {
                        self.fits_in(self.adt_args[start as usize + i], ty, depth + 1, fit)
                    })
            }
            (Some(Shape::Adt(b, st, l)), Ty::Struct(sid)) => {
                if prog.base_of(sid) != b {
                    return false;
                }
                let args = prog.structs[sid as usize].args.clone();
                let vars = self.adt_vars_of(st, l);
                args.len() == vars.len() && vars.into_iter().zip(args).all(|(x, a)| self.fits_in(x, a, depth + 1, fit))
            }
            (Some(Shape::Arr(x, n)), Ty::Array(e, m)) => (m >= crate::types::CONST_LEN_BASE || n == m) && self.fits_in(x, *e, depth + 1, fit),
            (Some(Shape::Slc(x)), Ty::Slice(e)) | (Some(Shape::Bx(x)), Ty::Box(e)) => self.fits_in(x, *e, depth + 1, fit),
            (Some(Shape::Ref(m, x)), Ty::Ref(n, e)) | (Some(Shape::Ptr(m, x)), Ty::Ptr(n, e)) => m == n && self.fits_in(x, *e, depth + 1, fit),
            _ => false,
        }
    }

    /// fits_in of a known type t: its parts against pat's, with the same bindings
    fn fits_ty(&mut self, t: Ty, pat: Ty, depth: u32, fit: &mut ImplFit) -> bool {
        if depth > 8 {
            return true;
        }
        let prog = self.prog;
        match (t, pat) {
            (t, Ty::Param(g)) => self.fit_bind(g, FitBind::Ty(t), &mut fit.params),
            (Ty::Struct(a), Ty::Struct(b)) => {
                if prog.base_of(a) != prog.base_of(b) {
                    return false;
                }
                let (xs, ys) = (prog.structs[a as usize].args.clone(), prog.structs[b as usize].args.clone());
                xs.len() == ys.len() && xs.into_iter().zip(ys).all(|(x, y)| self.fits_ty(x, y, depth + 1, fit))
            }
            (Ty::Array(x, n), Ty::Array(y, m)) => (m >= crate::types::CONST_LEN_BASE || n == m) && self.fits_ty(*x, *y, depth + 1, fit),
            (Ty::Slice(x), Ty::Slice(y)) | (Ty::Box(x), Ty::Box(y)) => self.fits_ty(*x, *y, depth + 1, fit),
            (Ty::Ref(m, x), Ty::Ref(n, y)) | (Ty::Ptr(m, x), Ty::Ptr(n, y)) => m == n && self.fits_ty(*x, *y, depth + 1, fit),
            (t, p) if !prog.has_param(p) => t == p,
            (t, p) => prog.match_ty(p, t, &mut vec![None; 64]),
        }
    }

    /// The late bounds of the calls from `from` on, seen again (a call whose closure bodies were inferred after it);
    /// they are kept for finish_late_bounds
    pub fn retry_late_bounds(&mut self, from: usize) {
        let prog = self.prog;
        for i in from..self.late.len() {
            let (id, mut pv, future_projections_only) = self.late[i].clone();
            self.unify_assoc_bounds_for(&prog.sigs[id as usize].generics, &mut pv, future_projections_only);
            if let Some(slot) = self.late.get_mut(i) {
                slot.1 = pv;
            }
        }
    }

    pub fn finish_late_bounds(&mut self) {
        let ls = std::mem::take(&mut self.late);
        for (id, mut pv, future_projections_only) in ls {
            let prog = self.prog;
            self.unify_assoc_bounds_for(&prog.sigs[id as usize].generics, &mut pv, future_projections_only);
        }
    }

    pub fn finish_assocs(&mut self) {
        for _ in 0..2 {
            let ls = std::mem::take(&mut self.assoc_later);
            for (b, name, v) in ls {
                match self.assoc_var(b, &name) {
                    Some(a) => self.unify(a, v),
                    None => self.assoc_later.push((b, name, v)),
                }
            }
        }
    }

    pub fn finish_collects(&mut self) {
        let cs = std::mem::take(&mut self.collects);
        for (recv, r) in cs {
            self.collect_into(recv, r);
        }
        self.ready_partitions();
        self.partitions.clear();
    }

    /// The `partition`s whose iterator's item is known now: their Vecs' element from it (partition_into). The others
    /// wait for the next `let` of a partition, or finish_collects
    pub fn ready_partitions(&mut self) {
        let ps = std::mem::take(&mut self.partitions);
        for (recv, element) in ps {
            if !self.partition_into(recv, element) {
                self.partitions.push((recv, element));
            }
        }
    }

    /// A `partition`'s element from its iterator's item (false: not known yet). std's Vec<T> extends from T, and
    /// from &T for a T: Copy. So an item that is not a reference is the element, and so is a reference to a type that
    /// is never Copy (`&str`, `&String`): rustc selects the impl at the call, and a later push that coerces
    /// (`s.push(&dummy)` of a String, string_cache_codegen) or a literal (`s.push(9)` of u8 items) does not decide the
    /// element. A reference to a type that may be Copy waits for the element: a reference element is the item when the
    /// item's referent is not a reference (`s.push(&9)` of `&u8` items), and an element that is not a reference is
    /// the referent
    fn partition_into(&mut self, recv: u32, element: u32) -> bool {
        // (Iterator's Item: not another trait's of the name that the receiver's type implements too, `impl Other for
        // Numbers { type Item = u8; }` beside its `Iterator<Item = u64>`)
        let Some(item) = self.assoc_var(recv, crate::program::ITERATOR_ITEM) else { return false };
        let ir = self.find(item);
        let referent = match self.shape[ir as usize] {
            // (a numeric literal is not a reference: `(0..10).partition(..)`)
            None if self.int_lit[ir as usize] || self.float_lit[ir as usize] => {
                self.unify(element, item);
                return true;
            }
            None => return false,
            Some(Shape::Ref(_, inner)) => inner,
            Some(Shape::Known(Ty::Ref(_, inner))) => self.known(*inner),
            Some(_) => {
                self.unify(element, item);
                return true;
            }
        };
        let rr = self.find(referent);
        let er = self.find(element);
        match self.shape[er as usize] {
            None => {
                let never_copy = match self.shape[rr as usize] {
                    Some(Shape::Known(Ty::Str | Ty::Slice(_) | Ty::Dyn(_) | Ty::Box(_)) | Shape::Slc(_) | Shape::Bx(_)) => true,
                    Some(Shape::Known(Ty::Struct(sid))) => self.never_copy_std(self.prog.base_of(sid)),
                    Some(Shape::Adt(b, _, _)) => self.never_copy_std(b),
                    _ => false,
                };
                if !never_copy {
                    return false;
                }
                self.unify(element, item);
            }
            Some(Shape::Ref(..) | Shape::Known(Ty::Ref(..))) => {
                if matches!(self.shape[rr as usize], Some(sh) if !matches!(sh, Shape::Ref(..) | Shape::Known(Ty::Ref(..)))) {
                    self.unify(element, item);
                }
            }
            Some(_) => self.unify(element, referent),
        }
        true
    }

    /// std's owning types, which are never Copy (not a program's type of the name)
    fn never_copy_std(&self, base: u32) -> bool {
        !self.prog.struct_item.get(base as usize).is_some_and(|&i| i < self.prog.prelude_from)
            && matches!(crate::prelude::unrenamed(&self.prog.structs[base as usize].name),
                "String" | "Vec" | "VecDeque" | "HashMap" | "HashSet" | "BTreeMap" | "BTreeSet" | "Rc" | "Arc" | "PathBuf" | "OsString")
    }

    /// The `collect`s whose iterator's item and result's type are known now (a `let` with `Vec<_>` written): their
    /// elements are taken from the item, as rustc selects the `FromIterator` impl before the statements after it.
    /// The others wait for finish_collects
    pub fn ready_collects(&mut self) {
        let cs = std::mem::take(&mut self.collects);
        for (recv, r) in cs {
            self.queue_collect(recv, r, true);
        }
    }

    /// Resolve an explicit collection shape before its consumer can coerce
    /// a borrowed item. Other pending collections may still need context.
    pub fn queue_collect(&mut self, recv: u32, r: u32, written: bool) {
        if written {
            let root = self.find(r);
            let known = matches!(self.shape[root as usize], Some(Shape::Adt(..) | Shape::Bx(_) | Shape::Known(Ty::Struct(_) | Ty::Box(_))));
            let rr = self.find(recv);
            if known && self.shape[rr as usize].is_some() && self.collect_into(recv, r) {
                return;
            }
        }
        self.collects.push((recv, r));
    }

    /// A `collect`'s elements from its iterator's item (false: not known yet)
    fn collect_into(&mut self, recv: u32, r: u32) -> bool {
        // (Iterator's Item, as for a partition: partition_into)
        let Some(item) = self.assoc_var(recv, crate::program::ITERATOR_ITEM) else { return false };
        self.collect_item_into(item, r)
    }

    /// Element expected by a standard collection, also inside Option/Result.
    /// A map takes a (key, value) pair. Its hasher is not part of the element.
    fn collected_element(&mut self, base: u32, args: &[u32]) -> Option<u32> {
        let name = self.prog.structs[base as usize].name.as_str();
        if !self.prog.struct_item.get(base as usize).is_some_and(|&i| i >= self.prog.prelude_from) {
            return None;
        }
        match (crate::prelude::unrenamed(name), args.len()) {
            ("BTreeMap" | "HashMap", 2) | ("HashMap", 3) => {
                Some(self.adt(self.prog.tuple_base(2), args[..2].to_vec()))
            }
            ("Rc" | "Arc", 1) => self.slice_element_var(args[0]),
            ("Vec" | "HashSet" | "BTreeSet" | "BinaryHeap" | "VecDeque" | "LinkedList", 1) | ("HashSet", 2) => Some(args[0]),
            _ => None,
        }
    }

    /// collect_into with the item's variable
    fn collect_item_into(&mut self, item: u32, r: u32) -> bool {
        let root = self.find(r);
        // (a tuple of collections, std's FromIterator of tuples: each one from its part of the item, `(Vec<_>,
        // String)` from `(i32, char)`)
        let tuple = match self.shape[root as usize] {
            Some(Shape::Adt(b, st, l)) if self.prog.is_tuple(b) => Some(self.adt_vars_of(st, l)),
            Some(Shape::Known(Ty::Struct(sid))) if self.prog.is_tuple(sid) => {
                let args = self.prog.structs[sid as usize].args.clone();
                Some(args.into_iter().map(|a| self.known(a)).collect())
            }
            _ => None,
        };
        if let Some(parts) = tuple {
            let items: Vec<u32> = parts.iter().map(|_| self.var()).collect();
            let tb = self.prog.tuple_base(parts.len());
            let t = self.adt(tb, items.clone());
            self.unify(item, t);
            let mut all = true;
            for (i, p) in items.into_iter().zip(parts) {
                all &= self.collect_item_into(i, p);
            }
            return all;
        }
        match self.shape[root as usize] {
            // (std's `impl FromIterator<()> for ()`: `it.collect::<Result<(), _>>()`)
            Some(Shape::Known(Ty::Unit)) => {
                let unit = self.known(Ty::Unit);
                self.unify(item, unit);
                return true;
            }
            Some(Shape::Bx(inner)) => {
                if let Some(element) = self.slice_element_var(inner) {
                    self.unify(item, element);
                    return true;
                }
                // (`collect::<Box<_>>()`: std's FromIterator impls for a Box are `Box<[I]>`'s and `Box<str>`'s (of
                // char, &str, String), so the item decides: tokio's `(0..N).map(Level::new).collect::<Box<_>>()`)
                let ir = self.find(inner);
                if self.shape[ir as usize].is_some() {
                    return false;
                }
                let it = self.find(item);
                let text = match self.shape[it as usize] {
                    None => return false,
                    Some(Shape::Known(Ty::Char | Ty::Ref(_, Ty::Str))) => true,
                    Some(Shape::Ref(_, i)) => {
                        let ri = self.find(i);
                        matches!(self.shape[ri as usize], Some(Shape::Known(Ty::Str)))
                    }
                    Some(Shape::Known(Ty::Struct(sid))) => self.prog.structs[self.prog.base_of(sid) as usize].name == "String",
                    Some(Shape::Adt(b, _, _)) => self.prog.structs[b as usize].name == "String",
                    _ => false,
                };
                let sh = if text { Shape::Known(Ty::Str) } else { Shape::Slc(item) };
                let v = self.with(sh);
                self.unify(inner, v);
                return true;
            }
            Some(Shape::Known(Ty::Box(Ty::Slice(el)))) => {
                let element = self.known(**el);
                self.unify(item, element);
                return true;
            }
            _ => {}
        }
        let (b, vars) = match self.shape[root as usize] {
            Some(Shape::Adt(b, st, l)) => (b, self.adt_vars_of(st, l)),
            Some(Shape::Known(Ty::Struct(sid))) => {
                let args = self.prog.structs[sid as usize].args.clone();
                (self.prog.base_of(sid), args.into_iter().map(|a| self.known(a)).collect())
            }
            _ => return false,
        };
        let name = self.prog.structs[b as usize].name.clone();
        if let Some(element) = self.collected_element(b, &vars) {
            self.unify(item, element);
        } else if matches!(name.as_str(), "Option" | "Result") && !vars.is_empty() {
            // Option and Result wrap the element of the inner collection, whichever it is, with the same error.
            let inner = self.find(vars[0]);
            if self.shape[inner as usize].is_none() {
                return false;
            }
            let element = self.var();
            let mut parts = vec![element];
            parts.extend(vars[1..].iter().copied());
            let wrapped = self.adt(b, parts);
            self.unify(item, wrapped);
            return self.collect_item_into(element, vars[0]);
        // (a map's or a set's hasher, the S after its keys and values, is not the item's)
        } else if name == "HashMap" && matches!(vars.len(), 2 | 3) {
            let tb = self.prog.tuple_base(2);
            let t = self.adt(tb, vec![vars[0], vars[1]]);
            self.unify(item, t);
        } else if self.prog.struct_item.get(b as usize).is_some_and(|&i| i >= self.prog.prelude_from) {
            // Leave unsupported standard collections to the remaining obligations.
            return !matches!(crate::prelude::unrenamed(&name), "Rc" | "Arc");
        } else if !self.known_in_full(r, 0) && let Some(impls) = self.prog.impl_targs.get("FromIterator") {
            // A single impl like FromIterator<T> for Container<T> links
            // the element even when neither side has a concrete type yet.
            let mut matches = impls.iter().filter(|(target, _, _)|
                matches!(target, Ty::Struct(sid) if self.prog.base_of(*sid) == b));
            let (Some((Ty::Struct(sid), arguments, _)), None) = (matches.next(), matches.next()) else { return false };
            let slots = &self.prog.structs[*sid as usize].args;
            let [element] = arguments.as_slice() else { return false };
            if slots.len() != vars.len() || slots.iter().enumerate().any(|(i, a)|
                !matches!(a, Ty::Param(_)) || slots[..i].contains(a)) { return false; }
            // A map-like collection can implement FromIterator<(K, V)>.
            // Use the impl's slot order and leave unrelated parameters alone.
            let variable = |part: &Ty| slots.iter().position(|a| a == part).map(|i| vars[i]);
            let element_var = if let Some(var) = variable(element) {
                var
            } else if let Ty::Struct(tuple) = *element && self.prog.is_tuple(tuple) {
                let Some(parts) = self.prog.structs[tuple as usize].args.iter().map(variable).collect::<Option<Vec<_>>>() else {
                    return false;
                };
                self.adt(self.prog.base_of(tuple), parts)
            } else {
                return false;
            };
            self.unify(item, element_var);
            self.finish_fn_bound_waits();
        } else if let Some(collection) = self.resolve(r) {
            let Some(element) = self.from_iter_element(collection, item) else { return false };
            let element = self.known(element);
            self.unify(item, element);
        }
        true
    }

    /// Use the item's shape to distinguish the collection's `FromIterator` impls.
    fn from_iter_element(&mut self, collection: Ty, item: u32) -> Option<Ty> {
        let prog = self.prog;
        if prog.has_param(collection) {
            return None;
        }
        let root = self.find(item) as usize;
        let item_shape = (self.shape[root], self.int_lit[root]);
        let mut inferred = None;
        for (target, arguments, generics) in prog.impl_targs.get("FromIterator")? {
            let mut solution = vec![None; *generics];
            if !prog.match_ty_exact(*target, collection, &mut solution) {
                continue;
            }
            let [element] = arguments.as_slice() else { return None };
            let element = prog.partial_subst(*element, &solution);
            let element_var = self.known(element) as usize;
            if self.arg_clash(item_shape, (self.shape[element_var], false)) {
                continue;
            }
            if prog.has_param(element) {
                return None;
            }
            if inferred.is_some_and(|previous| previous != element) {
                return None;
            }
            inferred = Some(element);
        }
        inferred
    }

    fn slice_element_var(&mut self, slice: u32) -> Option<u32> {
        let root = self.find(slice);
        match self.shape[root as usize] {
            Some(Shape::Slc(element)) => Some(element),
            Some(Shape::Known(Ty::Slice(element))) => Some(self.known(*element)),
            _ => None,
        }
    }

    /// 算術・比較の被演算子: 整数 (か未知) への参照なら中身
    pub fn num_operand(&mut self, v: u32) -> u32 {
        let r = self.find(v);
        match self.shape[r as usize] {
            Some(Shape::Ref(_, i)) => {
                let ri = self.find(i);
                match self.shape[ri as usize] {
                    None => i,
                    Some(Shape::Known(t)) if t.is_int() || t.is_float() || matches!(t, Ty::Char | Ty::Bool) => i,
                    _ => v,
                }
            }
            _ => v,
        }
    }

    /// 式の文脈 (フィールド・メソッド・添字) の自動 deref: 参照と Box を剥がす
    pub fn deref_expr(&mut self, mut v: u32) -> u32 {
        loop {
            let r = self.find(v);
            match self.shape[r as usize] {
                Some(Shape::Ref(_, i)) | Some(Shape::Bx(i)) => v = i,
                _ => return v,
            }
        }
    }

    pub fn auto_deref(&mut self, mut v: u32, mut mode: Option<bool>) -> (u32, Option<bool>) {
        loop {
            let r = self.find(v);
            match self.shape[r as usize] {
                Some(Shape::Ref(m, i)) => {
                    v = i;
                    mode = Some(if mode == Some(false) { false } else { m });
                }
                _ => return (v, mode),
            }
        }
    }

    /// As auto_deref, but only through a reference to a reference: it stops at the last reference (`&&str` -> `&str`,
    /// `&?T` stays)
    pub fn deref_refs_to_ref(&mut self, mut v: u32, mut mode: Option<bool>) -> (u32, Option<bool>) {
        loop {
            let r = self.find(v);
            let Some(Shape::Ref(m, i)) = self.shape[r as usize] else { return (v, mode) };
            let ri = self.find(i);
            if !matches!(self.shape[ri as usize], Some(Shape::Ref(..))) {
                return (v, mode);
            }
            v = i;
            mode = Some(if mode == Some(false) { false } else { m });
        }
    }

    pub fn bind_name(&mut self, name: String, v: u32, mode: Option<bool>) -> u32 {
        let v = match mode {
            Some(m) => self.with(Shape::Ref(m, v)),
            None => v,
        };
        self.scopes.last_mut().unwrap().push((name, v));
        v
    }

    /// (two plain loops: a `flat_map` over the reversed scopes was not inlined, and cost about 8M instructions of a
    /// check of the 1.6 MB program)
    pub fn lookup(&self, n: &str) -> Option<u32> {
        for s in self.scopes.iter().rev() {
            for (x, v) in s.iter().rev() {
                if x.len() == n.len() && x.as_bytes() == n.as_bytes() {
                    return Some(*v);
                }
            }
        }
        None
    }

}

/// 形の種類の番号 (`std::mem::discriminant` の代わり)
pub fn shape_tag(s: &Option<Shape>) -> u8 {
    match s {
        None => 0,
        Some(Shape::Known(_)) => 1,
        Some(Shape::Ref(..)) => 2,
        Some(Shape::Adt(..)) => 3,
        Some(Shape::Arr(..)) => 4,
        Some(Shape::Slc(_)) => 5,
        Some(Shape::Ptr(..)) => 6,
        Some(Shape::Clo(..)) => 7,
        Some(Shape::Bx(_)) => 8,
        Some(Shape::Fnp(..)) => 9,
    }
}

/// A type that is no other type whatever its parameters (an integer, `bool`, `()`): not a struct, reference, pointer
/// or other type that a coercion or a type parameter may stand for
fn scalar_ty(t: Ty) -> bool {
    !matches!(t, Ty::Struct(_) | Ty::Ref(..) | Ty::Ptr(..) | Ty::Box(_) | Ty::Array(..) | Ty::Slice(_) | Ty::Assoc(_) | Ty::Param(_) | Ty::Fn(_) | Ty::Dyn(_) | Ty::Never)
}

/// Whether a bound's text is `Future<..>` (`std::future::Future<Output = T>`)
fn is_future_bound(b: &str) -> bool {
    b.split('<').next().is_some_and(|tr| tr.trim().path_tail() == Some("Future"))
}
