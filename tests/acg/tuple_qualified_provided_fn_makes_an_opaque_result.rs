// `<(SectionKind, Vec<u8>)>::pem_slice_iter(pem)` as an `impl Iterator` function's result: a trait's provided fn
// through a qualified self type that is a tuple, whose Self the tuple is (rustls-pki-types' `PemObject` in ureq's
// `parse_pem`)
mod pem {
    use std::marker::PhantomData;

    #[derive(Debug, Clone, Copy, PartialEq)]
    pub enum SectionKind {
        Certificate,
        Key,
    }

    #[derive(Debug)]
    pub struct Error;

    pub trait PemObject: Sized {
        fn from_pem(kind: SectionKind, der: Vec<u8>) -> Option<Self>;

        fn pem_slice_iter(pem: &[u8]) -> SliceIter<'_, Self> {
            SliceIter { current: pem, _ty: PhantomData }
        }
    }

    pub struct SliceIter<'a, T> {
        current: &'a [u8],
        _ty: PhantomData<T>,
    }

    impl<T: PemObject> Iterator for SliceIter<'_, T> {
        type Item = Result<T, Error>;

        fn next(&mut self) -> Option<Self::Item> {
            let (&b, rest) = self.current.split_first()?;
            self.current = rest;
            let kind = match b {
                b'c' => SectionKind::Certificate,
                b'k' => SectionKind::Key,
                _ => return Some(Err(Error)),
            };
            Some(T::from_pem(kind, vec![b]).ok_or(Error))
        }
    }

    impl PemObject for (SectionKind, Vec<u8>) {
        fn from_pem(kind: SectionKind, der: Vec<u8>) -> Option<Self> {
            Some((kind, der))
        }
    }
}

#[derive(Debug)]
enum Item {
    Certificate(Vec<u8>),
    Key(Vec<u8>),
}

struct Items<I>(I)
where
    I: Iterator<Item = Result<(pem::SectionKind, Vec<u8>), pem::Error>>;

impl<I> Iterator for Items<I>
where
    I: Iterator<Item = Result<(pem::SectionKind, Vec<u8>), pem::Error>>,
{
    type Item = Result<Item, String>;

    fn next(&mut self) -> Option<Self::Item> {
        Some(match self.0.next()? {
            Ok((pem::SectionKind::Certificate, der)) => Ok(Item::Certificate(der)),
            Ok((pem::SectionKind::Key, der)) => Ok(Item::Key(der)),
            Err(e) => Err(format!("{e:?}")),
        })
    }
}

fn parse_pem(pem: &[u8]) -> impl Iterator<Item = Result<Item, String>> + '_ {
    use pem::PemObject;
    Items(<(pem::SectionKind, Vec<u8>)>::pem_slice_iter(pem))
}

fn sections(pem: &[u8]) -> impl Iterator<Item = Result<(pem::SectionKind, Vec<u8>), pem::Error>> + '_ {
    use pem::PemObject;
    <(pem::SectionKind, Vec<u8>)>::pem_slice_iter(pem)
}

fn main() {
    for item in parse_pem(b"ckx") {
        println!("{item:?}");
    }
    println!("{}", sections(b"kkc").filter(|s| s.is_ok()).count());
}
