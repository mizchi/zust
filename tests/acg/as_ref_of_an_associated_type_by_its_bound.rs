// `class.as_ref()` with no type expected, on a value of `C::Output` where `type Output: AsRef<T>` of `trait Desc<T>` and
// `C: Desc<Class>`: a `&Class`, whatever other `AsRef` impls the instance's type has. Beside it, an extension method of a
// blanket impl bounded by std's `Into`, on a type that also has a `Deref` (jni's `IntoAuto::auto`).

use std::marker::PhantomData;
use std::ops::Deref;

struct Object<'l>(i64, PhantomData<&'l ()>);
impl<'l> AsRef<Object<'l>> for Object<'l> {
    fn as_ref(&self) -> &Object<'l> {
        self
    }
}
impl Deref for Object<'_> {
    type Target = i64;
    fn deref(&self) -> &i64 {
        &self.0
    }
}
struct Class<'l>(Object<'l>);
impl<'l> AsRef<Class<'l>> for Class<'l> {
    fn as_ref(&self) -> &Class<'l> {
        self
    }
}
impl<'l> AsRef<Object<'l>> for Class<'l> {
    fn as_ref(&self) -> &Object<'l> {
        &self.0
    }
}
impl<'l> Deref for Class<'l> {
    type Target = Object<'l>;
    fn deref(&self) -> &Object<'l> {
        &self.0
    }
}
impl<'l> From<Class<'l>> for Object<'l> {
    fn from(c: Class<'l>) -> Object<'l> {
        c.0
    }
}
struct Str(i64);
impl AsRef<Str> for Str {
    fn as_ref(&self) -> &Str {
        self
    }
}

struct Auto<'l, T: Into<Object<'l>>>(T, PhantomData<Object<'l>>);
impl<'l, T: Into<Object<'l>>> Deref for Auto<'l, T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}
impl<'l, T: Into<Object<'l>> + AsRef<U>, U> AsRef<U> for Auto<'l, T> {
    fn as_ref(&self) -> &U {
        self.0.as_ref()
    }
}
trait IntoAuto<'l>: Sized + Into<Object<'l>> {
    fn auto(self) -> Auto<'l, Self> {
        Auto(self, PhantomData)
    }
}
impl<'l, T: Into<Object<'l>>> IntoAuto<'l> for T {}

#[derive(Debug, Clone, Copy)]
struct Method(i64);
impl AsRef<Method> for Method {
    fn as_ref(&self) -> &Method {
        self
    }
}

struct Env<'l>(i64, PhantomData<&'l mut ()>);
trait Desc<'l, T> {
    type Output: AsRef<T>;
    fn lookup(self, env: &mut Env<'l>) -> Result<Self::Output, String>;
}
impl<'l, T: AsRef<T>> Desc<'l, T> for T {
    type Output = Self;
    fn lookup(self, _: &mut Env<'l>) -> Result<T, String> {
        Ok(self)
    }
}
impl<'l, T: AsRef<T>> Desc<'l, T> for &T {
    type Output = Self;
    fn lookup(self, _: &mut Env<'l>) -> Result<Self::Output, String> {
        Ok(self)
    }
}
impl<'l, 'o, T: AsRef<T> + Into<Object<'o>>> Desc<'l, T> for &Auto<'o, T> {
    type Output = Self;
    fn lookup(self, _: &mut Env<'l>) -> Result<Self::Output, String> {
        Ok(self)
    }
}
impl<'l, T: AsRef<Str>> Desc<'l, Class<'l>> for T {
    type Output = Auto<'l, Class<'l>>;
    fn lookup(self, env: &mut Env<'l>) -> Result<Self::Output, String> {
        Ok(Auto(Class(Object(self.as_ref().0 + env.0, PhantomData)), PhantomData))
    }
}
impl<'l, 'o, C: Desc<'l, Class<'o>>, N: AsRef<Str>> Desc<'l, Method> for (C, N) {
    type Output = Method;
    fn lookup(self, env: &mut Env<'l>) -> Result<Method, String> {
        let class = self.0.lookup(env)?;
        let class: &Class = class.as_ref();
        Ok(Method(class.0.0 * 100 + self.1.as_ref().0))
    }
}

impl<'l> Env<'l> {
    fn by_class<'o, C: Desc<'l, Class<'o>>>(&mut self, class: C, name: Str) -> Result<Method, String> {
        let class = class.lookup(self)?;
        let class = class.as_ref();
        Desc::<Method>::lookup((class, name), self)
    }
    fn class_of(&self, o: &Object) -> Result<Class<'l>, String> {
        Ok(Class(Object(o.0 + 1, PhantomData)))
    }
    fn by_object<N: AsRef<Str>>(&mut self, obj: &Object, name: N) -> Result<Method, String> {
        let class = self.class_of(obj)?.auto();
        Desc::<Method>::lookup((&class, name), self)
    }
}

fn main() {
    let mut env = Env(1, PhantomData);
    println!("{:?}", env.by_class(Str(4), Str(5)));
    println!("{:?}", env.by_class(&Str(6), Str(5)));
    println!("{:?}", env.by_class(Class(Object(7, PhantomData)), Str(5)));
    println!("{:?}", env.by_class(&Class(Object(8, PhantomData)), Str(5)));
    println!("{:?}", env.by_object(&Object(8, PhantomData), Str(3)));
}
