// `fn global<'a, O: Reference + AsRef<Object<'a>>>(&self, obj: O) -> Result<Global<O::Kind>>` with `type Kind: 'static`:
// the result holds nothing of `obj`, which may borrow a local of the closure that returns the result (jni's handlers of
// its `try` blocks).

use std::marker::PhantomData;

#[derive(Debug)]
struct Object<'l>(i64, PhantomData<&'l ()>);
#[derive(Debug)]
#[allow(dead_code)]
struct Global<T>(T);
#[derive(Debug)]
#[allow(dead_code)]
enum Error {
    Failed(String, Option<Global<Object<'static>>>),
}

trait Reference: Sized {
    type Kind: Reference + 'static;
    fn raw(&self) -> i64;
    fn of(raw: i64) -> Self::Kind;
}
impl<'x> Reference for Object<'x> {
    type Kind = Object<'static>;
    fn raw(&self) -> i64 {
        self.0
    }
    fn of(raw: i64) -> Object<'static> {
        Object(raw, PhantomData)
    }
}
impl<T: Reference> Reference for &T {
    type Kind = T::Kind;
    fn raw(&self) -> i64 {
        (**self).raw()
    }
    fn of(raw: i64) -> Self::Kind {
        T::of(raw)
    }
}
impl<'l> AsRef<Object<'l>> for Object<'l> {
    fn as_ref(&self) -> &Object<'l> {
        self
    }
}

struct Thrown<'l>(Object<'l>);
impl<'l> Thrown<'l> {
    fn as_object(&self) -> &Object<'l> {
        &self.0
    }
}

struct Env<'l>(i64, PhantomData<&'l ()>);
impl<'l> Env<'l> {
    fn thrown(&self) -> Thrown<'l> {
        Thrown(Object(self.0, PhantomData))
    }
    fn global<'a, O>(&self, obj: O) -> Result<Global<O::Kind>, Error>
    where
        O: Reference + AsRef<Object<'a>>,
    {
        Ok(Global(O::of(obj.raw() + obj.as_ref().0)))
    }
    fn frame<T>(&mut self, f: impl FnOnce(&mut Env) -> Result<T, Error>) -> Result<T, Error> {
        let mut inner = Env(self.0 + 1, PhantomData);
        f(&mut inner)
    }
}

fn load<'l>(env: &mut Env<'l>, name: &str) -> Result<Object<'l>, Error> {
    env.frame(|env| -> Result<Object<'l>, Error> {
        let e = env.thrown();
        let cause = e.as_object();
        let cause = env.global(cause).ok();
        Err(Error::Failed(name.to_string(), cause))
    })
}

fn main() {
    let mut env = Env(3, PhantomData);
    match load(&mut env, "a") {
        Err(Error::Failed(name, Some(Global(cause)))) => println!("{name} {}", cause.0),
        other => println!("{}", other.is_ok()),
    }
    let obj = Object(5, PhantomData);
    let global = env.global(&obj);
    drop(obj);
    println!("{}", global.unwrap().0.0);
}
