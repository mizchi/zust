// A method of two traits of one name (`call`), on a type parameter whose bound constrains an associated type
// (`impl DecClosure<Size = u8>`): the bound's trait's method, as rustc takes it, not the first impl's. The qualified
// path of the bound's trait leaves the constraint out (`<Ctx as DecClosure>::call`); cipher 0.5's BlockCtx, whose
// `call` aes 0.9's backends run as `f.call(&backend)` with `f: impl BlockCipherDecClosure<BlockSize = U16>`
use core::marker::PhantomData;

trait SizeUser {
    type Size;
}
trait EncBackend: SizeUser {
    fn enc(&self, x: u32) -> u32;
}
trait DecBackend: SizeUser {
    fn dec(&self, x: u32) -> u32;
}
trait EncClosure: SizeUser {
    fn call<B: EncBackend<Size = Self::Size>>(self, b: &B);
}
trait DecClosure: SizeUser {
    fn call<B: DecBackend<Size = Self::Size>>(self, b: &B);
}

struct Ctx<'a, S> {
    out: &'a mut u32,
    _s: PhantomData<S>,
}
impl<S> SizeUser for Ctx<'_, S> {
    type Size = S;
}
impl<S> EncClosure for Ctx<'_, S> {
    fn call<B: EncBackend<Size = S>>(self, b: &B) {
        *self.out = b.enc(*self.out);
    }
}
impl<S> DecClosure for Ctx<'_, S> {
    fn call<B: DecBackend<Size = S>>(self, b: &B) {
        *self.out = b.dec(*self.out);
    }
}

struct K<'a, const N: usize> {
    rk: &'a [u32; N],
}
impl<const N: usize> SizeUser for K<'_, N> {
    type Size = u8;
}
impl<const N: usize> EncBackend for K<'_, N> {
    fn enc(&self, x: u32) -> u32 {
        x + self.rk[0]
    }
}
impl<const N: usize> DecBackend for K<'_, N> {
    fn dec(&self, x: u32) -> u32 {
        x - self.rk[0]
    }
}

impl<'a, const N: usize> K<'a, N> {
    fn encrypt(rk: &'a [u32; N], f: impl EncClosure<Size = u8>) {
        f.call(&Self { rk })
    }
    fn decrypt(rk: &'a [u32; N], f: impl DecClosure<Size = u8>) {
        f.call(&Self { rk })
    }
}

// (the cipher's default methods, through one more generic layer)
trait Cipher: SizeUser {
    fn enc_with(&self, f: impl EncClosure<Size = Self::Size>);
    fn dec_with(&self, f: impl DecClosure<Size = Self::Size>);
    fn enc_one(&self, x: &mut u32) {
        self.enc_with(Ctx { out: x, _s: PhantomData })
    }
    fn dec_one(&self, x: &mut u32) {
        self.dec_with(Ctx { out: x, _s: PhantomData })
    }
}
struct Aes {
    rk: [u32; 3],
}
impl SizeUser for Aes {
    type Size = u8;
}
impl Cipher for Aes {
    fn enc_with(&self, f: impl EncClosure<Size = u8>) {
        K::encrypt(&self.rk, f)
    }
    fn dec_with(&self, f: impl DecClosure<Size = u8>) {
        K::decrypt(&self.rk, f)
    }
}

// (the bound as a type parameter's, and in a where clause)
fn dec_generic<F: DecClosure<Size = u8>>(f: F) {
    f.call(&K { rk: &[7] })
}
fn dec_where<F>(f: F)
where
    F: DecClosure<Size = u8>,
{
    f.call(&K { rk: &[9] })
}

fn main() {
    let a = Aes { rk: [5, 0, 0] };
    let mut x = 100;
    a.enc_one(&mut x);
    print!("{x} ");
    a.dec_one(&mut x);
    println!("{x}");
    dec_generic(Ctx::<u8> { out: &mut x, _s: PhantomData });
    print!("{x} ");
    dec_where(Ctx::<u8> { out: &mut x, _s: PhantomData });
    println!("{x}");
}
