// `fn lookup(..) -> Result<impl Tr, E>;` of a trait, called through a type parameter (`To::lookup(env)`): in an instance
// the result is that of the type's own impl, also of an impl for references, and of one that itself forwards.

use std::fmt::Debug;
use std::ops::Deref;

struct Env(i32);
struct Global<T>(T);

trait Reference: Sized {
    fn lookup<'c>(env: &Env) -> Result<impl Deref<Target = Global<i32>> + 'c, String>;
    fn shown(env: &Env) -> Result<impl Debug, String>;
    fn plain(env: &Env) -> impl Debug;
}

struct Object;
impl Reference for Object {
    fn lookup<'c>(env: &Env) -> Result<impl Deref<Target = Global<i32>> + 'c, String> {
        Ok(Box::new(Global(env.0)))
    }
    fn shown(env: &Env) -> Result<impl Debug, String> {
        if env.0 > 9 { Err("large".to_string()) } else { Ok(env.0) }
    }
    fn plain(env: &Env) -> impl Debug {
        (env.0, "plain")
    }
}

struct Array<T>(#[allow(dead_code)] T);
impl<T: Reference> Reference for Array<T> {
    fn lookup<'c>(env: &Env) -> Result<impl Deref<Target = Global<i32>> + 'c, String> {
        let g = T::lookup(env)?;
        Ok(Box::new(Global(g.0 + 1)))
    }
    fn shown(env: &Env) -> Result<impl Debug, String> {
        T::shown(env).map(|inner| vec![inner])
    }
    fn plain(env: &Env) -> impl Debug {
        [T::plain(env)]
    }
}

impl<T: Reference> Reference for &T {
    fn lookup<'c>(env: &Env) -> Result<impl Deref<Target = Global<i32>> + 'c, String> {
        T::lookup(env)
    }
    fn shown(env: &Env) -> Result<impl Debug, String> {
        T::shown(env)
    }
    fn plain(env: &Env) -> impl Debug {
        T::plain(env)
    }
}

struct Cast<To: Reference> {
    #[allow(dead_code)]
    to: To,
}
impl<To: Reference> Reference for Cast<To> {
    fn lookup<'c>(env: &Env) -> Result<impl Deref<Target = Global<i32>> + 'c, String> {
        To::lookup(env)
    }
    fn shown(env: &Env) -> Result<impl Debug, String> {
        To::shown(env)
    }
    fn plain(env: &Env) -> impl Debug {
        To::plain(env)
    }
}

fn look<T: Reference>(env: &Env) -> String {
    format!("{} {:?} {:?}", T::lookup(env).unwrap().0, T::shown(env), T::plain(env))
}

fn main() {
    let env = Env(4);
    println!("{} | {}", look::<Object>(&env), look::<Cast<Object>>(&env));
    println!(
        "{} | {}",
        look::<Array<Object>>(&env),
        look::<Cast<Array<Object>>>(&env)
    );
    println!("{} | {}", look::<&Object>(&env), look::<Cast<&Object>>(&env));
    println!("{}", look::<Cast<&Cast<Array<Object>>>>(&env));
    println!("{:?}", <Cast<Object>>::shown(&Env(10)).map(|_| ()));
}
