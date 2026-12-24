// A method of a type parameter's bound, `h.update([1])` with `CtxDigest: Digest`, beside another trait's method of the
// name that the instance's type has (sha2's Update::update, through the blanket impl that makes it a Digest): the
// bound's, which types the array's literal as its `impl AsRef<[u8]>` asks (ed25519-dalek's RCompute::new)
pub trait Update {
    fn update(&mut self, data: &[u8]);
}
pub trait OutputSizeUser {
    type OutputSize;
}
pub trait Digest: OutputSizeUser + Sized {
    fn new() -> Self;
    fn update(&mut self, data: impl AsRef<[u8]>);
}
impl<D: Update + Default + OutputSizeUser> Digest for D {
    fn new() -> Self {
        Self::default()
    }
    fn update(&mut self, data: impl AsRef<[u8]>) {
        Update::update(self, data.as_ref());
    }
}

pub struct U64;
#[derive(Default)]
pub struct Sha(u32);
impl Update for Sha {
    fn update(&mut self, data: &[u8]) {
        self.0 += data.iter().map(|b| *b as u32).sum::<u32>();
    }
}
impl OutputSizeUser for Sha {
    type OutputSize = U64;
}

pub struct RCompute<CtxDigest> {
    h: CtxDigest,
    n: usize,
}
impl<CtxDigest> RCompute<CtxDigest>
where
    CtxDigest: Digest<OutputSize = U64>,
{
    pub fn new(key: &[u8], prehash_ctx: Option<&[u8]>) -> Self {
        let mut h = CtxDigest::new();
        if let Some(c) = prehash_ctx {
            h.update(b"SigEd25519 no Ed25519 collisions");
            h.update([1]);
            h.update([c.len() as u8]);
            h.update(c);
        }
        h.update(key);
        Self { h, n: key.len() }
    }
}

fn by_parameter<D: Digest>(h: &mut D) {
    h.update([255]);
}

fn main() {
    let mut r = RCompute::<Sha>::new(b"k", Some(b"ab"));
    println!("{} {}", r.h.0, r.n);
    by_parameter(&mut r.h);
    println!("{}", r.h.0);
}
