// An associated const of a generic impl whose type names a projection of Self inside it (ecdsa's
// `const SIGNATURE_ALGORITHM_IDENTIFIER: AlgorithmIdentifier<Self::Params>` of `impl<C> .. for SigningKey<C>`): the
// type is the impl's, read with its parameters, as a top-level `Self::Params` is.
trait Assoc {
    type Params;
    const ID: (u32, Self::Params);
}

struct Sig<C>(C);

impl<C: Copy> Assoc for Sig<C> {
    type Params = &'static str;
    const ID: (u32, &'static str) = (7, "sig");
}

struct Ident<P> {
    oid: u32,
    params: Option<P>,
}

struct Key<C>(C);

trait SigId {
    type Params;
    const SID: (u32, Self::Params);
    const IDENT: Ident<Self::Params>;
}

impl<C: Copy> SigId for Key<C>
where
    Sig<C>: Assoc<Params = &'static str>,
{
    type Params = &'static str;
    const SID: (u32, Self::Params) = Sig::<C>::ID;
    const IDENT: Ident<Self::Params> = Ident { oid: Sig::<C>::ID.0 + 1, params: Some(Sig::<C>::ID.1) };
}

fn main() {
    println!("{:?}", <Key<u8> as SigId>::SID);
    let ident = <Key<u16> as SigId>::IDENT;
    println!("{} {:?}", ident.oid, ident.params);
}
