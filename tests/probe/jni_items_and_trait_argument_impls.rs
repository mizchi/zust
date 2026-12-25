// jni's items and the impls its descriptors' trait arguments select: each module is one of the programs the
// report describes, and main runs them in order.
#![allow(dead_code, unused_imports, unused_variables)]

// a GAT's where clause that the trait's declared bound `type Kind<'local>: .. + 'local` gives (E0276 before)
mod gat_where {
    use std::marker::PhantomData;
    unsafe trait Reference: Sized {
        type Kind<'local>: Reference + Default + 'local;
        type GlobalKind: Reference + 'static;
        fn raw(&self) -> usize;
    }
    #[derive(Default)]
    struct Obj<'a>(PhantomData<&'a ()>);
    unsafe impl<'a> Reference for Obj<'a> {
        type Kind<'env> = Obj<'env>;
        type GlobalKind = Obj<'static>;
        fn raw(&self) -> usize {
            1
        }
    }
    struct Arr<'a, E: Reference + 'a>(PhantomData<&'a E>);
    impl<'a, E: Reference + 'a> Default for Arr<'a, E> {
        fn default() -> Self {
            Arr(PhantomData)
        }
    }
    unsafe impl<'local, E: Reference + 'local> Reference for Arr<'local, E> {
        type Kind<'env>
            = Arr<'env, E::Kind<'env>>
        where
            <E as Reference>::Kind<'env>: 'env;
        type GlobalKind = Arr<'static, E::GlobalKind>;
        fn raw(&self) -> usize {
            2
        }
    }
    fn kind<R: Reference>(_: &R) -> usize {
        R::Kind::<'static>::default().raw()
    }
    pub fn run() {
        let a: Arr<Obj> = Arr::default();
        println!("{} {} {}", a.raw(), kind(&a), kind(&Obj::default()));
    }
}

// `impl<T: Into<JObject<'local>>> From<T>` beside `From<i32>` and `From<()>`: a type with lifetimes only, which no std type converts into (E0119 before)
mod into_lifetime_only {
    use std::marker::PhantomData;
    #[derive(Default)]
    struct JObject<'a>(PhantomData<&'a ()>);
    struct JString<'a>(JObject<'a>);
    impl<'a> From<JString<'a>> for JObject<'a> {
        fn from(s: JString<'a>) -> Self {
            s.0
        }
    }
    enum JValueOwned<'local> {
        Object(JObject<'local>),
        Int(i32),
        Void,
    }
    impl<'local, T: Into<JObject<'local>>> From<T> for JValueOwned<'local> {
        fn from(other: T) -> Self {
            Self::Object(other.into())
        }
    }
    impl From<i32> for JValueOwned<'_> {
        fn from(other: i32) -> Self {
            Self::Int(other)
        }
    }
    impl From<()> for JValueOwned<'_> {
        fn from(_: ()) -> Self {
            Self::Void
        }
    }
    fn tag(v: JValueOwned) -> u8 {
        match v {
            JValueOwned::Object(_) => 0,
            JValueOwned::Int(_) => 1,
            JValueOwned::Void => 2,
        }
    }
    pub fn run() {
        println!("{} {} {}", tag(JString(JObject::default()).into()), tag(3.into()), tag(().into()));
    }
}

// `impl<T> From<&Elements<T>> for *mut T`: a std trait for a raw pointer whose trait argument is the program's type (E0117 before)
mod raw_pointer_from {
    struct Elements<T> {
        ptr: *mut T,
    }
    impl<T> From<&Elements<T>> for *mut T {
        fn from(other: &Elements<T>) -> *mut T {
            other.ptr
        }
    }
    struct Holder<'a, T>(&'a [T]);
    impl<'a, T: Copy> From<&Holder<'a, T>> for *const T {
        fn from(other: &Holder<'a, T>) -> *const T {
            other.0.as_ptr()
        }
    }
    pub fn run() {
        let mut x = 7u8;
        let e = Elements { ptr: &mut x as *mut u8 };
        let p: *mut u8 = e.ptr;
        let v = [1u16, 2];
        let h = Holder(&v);
        let q: *const u16 = h.0.as_ptr();
        println!("{} {}", unsafe { *p }, unsafe { *q.add(1) });
    }
}

// `kind_from_raw` of an impl for `&T` beside a trait method `raw`: the method `__ref_kind_from_raw` is not `raw` (E0195 before)
mod ref_impl_method_name {
    use std::marker::PhantomData;
    unsafe trait Reference: Sized {
        type Kind<'local>: Reference + Default + 'local;
        fn raw(&self) -> usize;
        unsafe fn kind_from_raw<'env>(r: usize) -> Self::Kind<'env> {
            let _ = r;
            Self::Kind::default()
        }
    }
    #[derive(Default)]
    struct Obj<'a>(PhantomData<&'a ()>);
    unsafe impl<'a> Reference for Obj<'a> {
        type Kind<'env> = Obj<'env>;
        fn raw(&self) -> usize {
            1
        }
    }
    unsafe impl<T> Reference for &T
    where
        T: Reference,
    {
        type Kind<'local> = T::Kind<'local>;
        fn raw(&self) -> usize {
            (*self).raw() + 10
        }
        unsafe fn kind_from_raw<'env>(r: usize) -> Self::Kind<'env> {
            unsafe { T::kind_from_raw(r) }
        }
    }
    pub fn run() {
        let o = Obj::default();
        let k = unsafe { <&Obj as Reference>::kind_from_raw(3) };
        println!("{} {}", (&o).raw(), k.raw());
    }
}

// `|env| -> Result<_> { .. Ok(Api { .. }) }` whose `_` the enclosing fn's inference fills from `let created: Api<E> = ..?` (E0282 before)
mod closure_partial_result {
    #[derive(Debug)]
    enum Error {
        Bad,
    }
    type Result<T> = std::result::Result<T, Error>;
    struct Env {
        n: u32,
    }
    impl Env {
        fn with_local_frame<F, T, E>(&self, capacity: usize, f: F) -> std::result::Result<T, E>
        where
            F: FnOnce(&mut Env) -> std::result::Result<T, E>,
            E: From<Error>,
        {
            let mut inner = Env { n: self.n + capacity as u32 };
            f(&mut inner)
        }
        fn class(&mut self, ok: bool) -> Result<u32> {
            self.n += 1;
            if ok { Ok(self.n) } else { Err(Error::Bad) }
        }
    }
    trait Reference {}
    impl Reference for u8 {}
    struct Api<E: Reference> {
        class: u32,
        _marker: std::marker::PhantomData<E>,
    }
    impl<E: Reference> Api<E> {
        fn get(env: &Env, ok: bool) -> Result<Api<E>> {
            let created: Api<E> = {
                env.with_local_frame(4, |env| -> Result<_> {
                    let class = env.class(ok)?;
                    Ok(Api {
                        class,
                        _marker: std::marker::PhantomData,
                    })
                })?
            };
            Ok(created)
        }
    }
    fn make(env: &Env, ok: bool) -> Result<Api<u8>> {
        Api::get(env, ok)
    }
    pub fn run() {
        let env = Env { n: 1 };
        println!("{:?} {:?}", make(&env, true).map(|a| a.class), make(&env, false).map(|a| a.class));
    }
}

// `Desc::<Class>::lookup`, `<JString as Desc<Class>>::lookup` and a bound's `c.lookup(env)` with blanket impls `Desc<T> for T` and `Desc<Class> for T: AsRef<JStr>`: the impl the trait's arguments select (E0277 and "no field" before)
mod desc_by_trait_args {
    use std::marker::PhantomData;
    struct Env { n: u32 }
    struct Class<'a> { id: u32, _l: PhantomData<&'a ()> }
    struct JStr { s: String }
    struct JString { inner: JStr }
    struct Auto<'a, T> { obj: T, _l: PhantomData<&'a ()> }
    impl<'a> AsRef<Class<'a>> for Class<'a> {
        fn as_ref(&self) -> &Self { self }
    }
    impl AsRef<JStr> for JStr {
        fn as_ref(&self) -> &JStr { self }
    }
    impl AsRef<JStr> for JString {
        fn as_ref(&self) -> &JStr { &self.inner }
    }
    impl<'a, T, U> AsRef<U> for Auto<'a, T> where T: AsRef<U> {
        fn as_ref(&self) -> &U { self.obj.as_ref() }
    }
    unsafe trait Desc<'local, T> {
        type Output: AsRef<T>;
        fn lookup(self, env: &mut Env) -> Result<Self::Output, ()>;
    }
    unsafe impl<'local, T> Desc<'local, T> for T where T: AsRef<T> {
        type Output = Self;
        fn lookup(self, _: &mut Env) -> Result<T, ()> { Ok(self) }
    }
    unsafe impl<'local, T> Desc<'local, T> for &T where T: AsRef<T> {
        type Output = Self;
        fn lookup(self, _: &mut Env) -> Result<Self::Output, ()> { Ok(self) }
    }
    unsafe impl<'local, T> Desc<'local, Class<'local>> for T where T: AsRef<JStr> {
        type Output = Auto<'local, Class<'local>>;
        fn lookup(self, env: &mut Env) -> Result<Self::Output, ()> {
            env.n += 10;
            Ok(Auto { obj: Class { id: self.as_ref().s.len() as u32, _l: PhantomData }, _l: PhantomData })
        }
    }
    impl Env {
        fn new_object<'o, C>(&mut self, class: C) -> Result<u32, ()>
        where C: Desc<'static, Class<'o>>,
        {
            let class = class.lookup(self)?;
            let class = class.as_ref();
            Ok(class.id)
        }
    }
    fn get<'o, C: Desc<'static, Class<'o>>>(c: C, env: &mut Env) -> u32 {
        let class = c.lookup(env).unwrap();
        class.as_ref().id
    }
    pub fn run() {
        let mut env = Env { n: 0 };
        let js = JString { inner: JStr { s: "abcde".to_string() } };
        let o = <JString as Desc<Class>>::lookup(js, &mut env).unwrap();
        let a = o.as_ref().id;
        let b = get(JString { inner: JStr { s: "ab".to_string() } }, &mut env);
        println!("{a} {b} {}", env.n);
    }
}

// the same through a generic fn whose result's `as_ref()` gives the class
mod desc_in_generic_fn {
    use std::marker::PhantomData;
    struct Env { n: u32 }
    struct Class<'a> { id: u32, _l: PhantomData<&'a ()> }
    struct MethodId(u32);
    struct Sig<'s> { name: &'s str }
    struct JStr { s: String }
    struct JString { inner: JStr }
    struct Auto<'a, T> { obj: T, _l: PhantomData<&'a ()> }
    impl<'a> AsRef<Class<'a>> for Class<'a> {
        fn as_ref(&self) -> &Self { self }
    }
    impl<'s> AsRef<Sig<'s>> for Sig<'s> {
        fn as_ref(&self) -> &Self { self }
    }
    impl AsRef<JStr> for JStr {
        fn as_ref(&self) -> &JStr { self }
    }
    impl AsRef<JStr> for JString {
        fn as_ref(&self) -> &JStr { &self.inner }
    }
    impl<'a, T, U> AsRef<U> for Auto<'a, T> where T: AsRef<U> {
        fn as_ref(&self) -> &U { self.obj.as_ref() }
    }
    unsafe trait Desc<'local, T> {
        type Output: AsRef<T>;
        fn lookup(self, env: &mut Env) -> Result<Self::Output, ()>;
    }
    unsafe impl<'local, T> Desc<'local, T> for T where T: AsRef<T> {
        type Output = Self;
        fn lookup(self, _: &mut Env) -> Result<T, ()> { Ok(self) }
    }
    unsafe impl<'local, T> Desc<'local, T> for &T where T: AsRef<T> {
        type Output = Self;
        fn lookup(self, _: &mut Env) -> Result<Self::Output, ()> { Ok(self) }
    }
    unsafe impl<'local, T> Desc<'local, Class<'local>> for T where T: AsRef<JStr> {
        type Output = Auto<'local, Class<'local>>;
        fn lookup(self, env: &mut Env) -> Result<Self::Output, ()> {
            env.n += 10;
            Ok(Auto { obj: Class { id: self.as_ref().s.len() as u32, _l: PhantomData }, _l: PhantomData })
        }
    }
    impl AsRef<MethodId> for MethodId {
        fn as_ref(&self) -> &MethodId { self }
    }
    unsafe impl<'local, 'o, 's, T, S> Desc<'local, MethodId> for (T, S)
    where T: Desc<'local, Class<'o>>, S: AsRef<Sig<'s>>,
    {
        type Output = MethodId;
        fn lookup(self, env: &mut Env) -> Result<MethodId, ()> {
            let c = Desc::<Class>::lookup(self.0, env)?;
            env.n += 1;
            Ok(MethodId(c.as_ref().id + self.1.as_ref().name.len() as u32))
        }
    }
    impl Env {
        fn new_object<'o, 's, C, S>(&mut self, class: C, ctor_sig: S) -> Result<u32, ()>
        where C: Desc<'static, Class<'o>>, S: AsRef<Sig<'s>>,
        {
            let ctor_sig = ctor_sig.as_ref();
            let class = class.lookup(self)?;
            let class = class.as_ref();
            let method_id: MethodId = Desc::<MethodId>::lookup((class, ctor_sig), self)?;
            Ok(method_id.0)
        }
    }
    pub fn run() {
        let mut env = Env { n: 0 };
        let c = Class { id: 3, _l: PhantomData };
        let r = env.new_object(&c, Sig { name: "()V" });
        let r2 = env.new_object(JString { inner: JStr { s: "abcd".to_string() } }, Sig { name: "(I)V" });
        println!("{:?} {:?} {}", r, r2, env.n);
    }
}

// a `Cow<'_, Name>` whose owned type is `NameBuf`, given for an `impl AsRef<Name>` (std's `AsRef<T> for Cow<'_, T>`)
mod cow_owned_as_ref {
    use std::borrow::{Borrow, Cow};
    #[derive(Debug)]
    struct Name { s: &'static str }
    #[derive(Debug)]
    struct NameBuf { name: Name }
    impl Borrow<Name> for NameBuf {
        fn borrow(&self) -> &Name { &self.name }
    }
    impl ToOwned for Name {
        type Owned = NameBuf;
        fn to_owned(&self) -> NameBuf { NameBuf { name: Name { s: self.s } } }
    }
    impl AsRef<Name> for Name {
        fn as_ref(&self) -> &Name { self }
    }
    fn load(name: impl AsRef<Name>) -> usize {
        name.as_ref().s.len()
    }
    fn pick(dots: bool) -> Cow<'static, Name> {
        static N: Name = Name { s: "java/lang/String" };
        if dots { Cow::Owned(NameBuf { name: Name { s: "java.lang" } }) } else { Cow::Borrowed(&N) }
    }
    pub fn run() {
        let a = pick(true);
        let b = pick(false);
        let x = load(&a) + load(&b);
        let y = load(b);
        let r: &Name = a.as_ref();
        println!("{x} {y} {}", r.s);
    }
}

fn main() {
    gat_where::run();
    into_lifetime_only::run();
    raw_pointer_from::run();
    ref_impl_method_name::run();
    closure_partial_result::run();
    desc_by_trait_args::run();
    desc_in_generic_fn::run();
    cow_owned_as_ref::run();
}
