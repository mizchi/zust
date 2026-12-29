// A closure called at once, or by `catch_unwind(AssertUnwindSafe(|| f(env)))`, holds its captures until that call ends:
// the guard the captured `&mut` came from can be dropped, or the `&mut` used, after it (jni's `with_local_frame` and
// `try` blocks).

use std::marker::PhantomData;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

#[derive(Debug)]
struct Error;
type Res<T> = Result<T, Error>;

struct Env<'l>(i32, PhantomData<&'l ()>);
impl Drop for Env<'_> {
    fn drop(&mut self) {}
}
struct Local<'l>(i32, PhantomData<&'l ()>);

struct Guard<'l> {
    env: Env<'l>,
}
impl<'l> Guard<'l> {
    fn borrow_env_mut(&mut self) -> &mut Env<'l> {
        &mut self.env
    }
}
impl Drop for Guard<'_> {
    fn drop(&mut self) {
        println!("drop {}", self.env.0);
    }
}

impl<'l> Env<'l> {
    fn frame<F, T, E>(&self, n: i32, f: F) -> Result<T, E>
    where
        F: FnOnce(&mut Env) -> Result<T, E>,
        E: From<Error>,
    {
        let mut guard = Guard {
            env: Env(n, PhantomData),
        };
        let env = guard.borrow_env_mut();
        self.push(n)?;
        let ret = catch_unwind(AssertUnwindSafe(|| f(env)));
        self.push(n)?;
        drop(guard);
        match ret {
            Ok(ret) => ret,
            Err(payload) => resume_unwind(payload),
        }
    }
    fn push(&self, n: i32) -> Res<()> {
        if n < 0 { Err(Error) } else { Ok(()) }
    }
    fn check(&self) -> bool {
        self.0 > 3
    }
    fn local(&mut self, k: i32) -> Res<Local<'l>> {
        self.0 += k;
        if self.0 == 9 {
            Err(Error)
        } else {
            Ok(Local(self.0, PhantomData))
        }
    }
}

fn framed<'a>(env: &Env<'a>, n: i32) -> Res<Local<'a>> {
    env.frame(n, |x| -> Result<_, Error> {
        let r = x.0 + n;
        Ok(Local(r, PhantomData))
    })
}

fn current<'a>(env: &mut Env<'a>) -> Res<Local<'a>> {
    env.local(1)
}

fn called_at_once<'a>(env: &mut Env<'a>) -> Res<Option<Local<'a>>> {
    let ret = (|| -> Res<Option<Local<'a>>> {
        let t = current(env)?;
        let u = env.local(t.0)?;
        Ok(Some(u))
    })();
    if env.check() {
        return Ok(None);
    }
    ret
}

fn main() {
    println!("{}", framed(&Env(1, PhantomData), 4).unwrap().0);
    let mut env = Env(0, PhantomData);
    println!("{:?}", called_at_once(&mut env).unwrap().map(|c| c.0));
    println!("{:?}", called_at_once(&mut env).unwrap().map(|c| c.0));
}
