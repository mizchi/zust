// `sp.iter().map(|begin| with(d, 1 - begin)).collect()`: what the closure returns holds nothing of `sp`, whose elements
// it only reads as numbers, nor of the numbers it captured ("cannot return a reference to a local variable" before;
// plotters-bitmap's `split`)
use std::marker::PhantomData;

enum Buffer<'a> {
    Borrowed(&'a mut [u8]),
    Owned(Vec<u8>),
}

struct Bitmap<'a, P> {
    buffer: Buffer<'a>,
    size: (u32, u32),
    _p: PhantomData<P>,
}

impl<'a, P> Bitmap<'a, P> {
    const PIXEL: usize = 3;

    fn with(buffer: &'a mut [u8], (w, h): (u32, u32)) -> Result<Self, String> {
        if buffer.len() < (w * h) as usize * Self::PIXEL {
            return Err("too small".to_string());
        }
        Ok(Bitmap {
            buffer: Buffer::Borrowed(buffer),
            size: (w, h),
            _p: PhantomData,
        })
    }

    fn raw(&mut self) -> &mut [u8] {
        match &mut self.buffer {
            Buffer::Borrowed(b) => *b,
            Buffer::Owned(v) => &mut v[..],
        }
    }

    fn split(&mut self, areas: &[u32]) -> Vec<Bitmap<'_, P>> {
        let (w, h) = self.size;
        let base = &mut self.raw()[0] as *mut u8;
        let mut at = vec![0];
        for a in areas {
            let next = at.last().unwrap() + a;
            if next >= h {
                break;
            }
            at.push(next);
        }
        at.push(h);
        at.iter()
            .zip(at.iter().skip(1))
            .map(|(begin, end)| {
                let part = unsafe {
                    std::slice::from_raw_parts_mut(
                        base.offset((begin * w) as isize * Self::PIXEL as isize),
                        ((end - begin) * w) as usize * Self::PIXEL,
                    )
                };
                Self::with(part, (w, end - begin)).unwrap()
            })
            .collect()
    }
}

struct Part<'a> {
    b: &'a [u8],
    n: u32,
}

fn part<'a>(b: &'a [u8], n: u32) -> Part<'a> {
    Part { b, n }
}

fn by_ref<'a>(d: &'a [u8]) -> Vec<Part<'a>> {
    let at = vec![0u32, 1];
    at.iter().map(|b| part(d, 1 - b)).collect()
}

fn by_pair<'a>(d: &'a [u8]) -> Vec<Part<'a>> {
    let at = vec![(0u32, 1u32), (1, 4)];
    at.iter().map(|(a, b)| part(d, a + b)).collect()
}

fn by_field<'a>(d: &'a [u8]) -> Vec<Part<'a>> {
    let at = vec![(0u32, 1u32), (1, 4)];
    at.iter().map(|p| part(d, p.0 + p.1)).collect()
}

struct Named<'a> {
    b: &'a mut [u8],
    n: usize,
}

fn named<'a>(p: *mut u8, w: u32, names: &Vec<String>) -> Vec<Named<'a>> {
    let at = vec![0u32, 1, 2];
    let own = names.clone();
    at.iter()
        .zip(at.iter().skip(1))
        .map(|(a, b)| {
            let b = unsafe { std::slice::from_raw_parts_mut(p.offset((a * w) as isize), ((b - a) * w) as usize) };
            Named { b, n: own.len() }
        })
        .collect()
}

fn main() {
    let mut v = vec![0u8; 24];
    let mut whole: Bitmap<u8> = Bitmap::with(&mut v, (2, 4)).unwrap();
    let mut parts = whole.split(&[1, 2]);
    println!("{:?}", parts.iter().map(|x| x.size).collect::<Vec<_>>());
    parts[1].raw()[0] = 5;
    println!("{:?}", v);
    let mut owned: Bitmap<u8> = Bitmap {
        buffer: Buffer::Owned(vec![1; 12]),
        size: (2, 2),
        _p: PhantomData,
    };
    println!(
        "{:?}",
        owned.split(&[1]).iter_mut().map(|x| x.raw().len()).collect::<Vec<_>>()
    );
    let d = [1u8, 2, 3];
    println!("{} {} {}", by_ref(&d)[1].n, by_pair(&d)[1].n, by_field(&d)[0].b.len());
    let mut at = vec![0u32, 1];
    let parts: Vec<Part> = at.iter().map(|b| part(&d, 1 - b)).collect();
    at.push(3);
    println!("{} {} {}", parts.len(), parts[0].n, at.len());
    let mut v = vec![1u8, 2, 3, 4];
    let mut r = named(v.as_mut_ptr(), 2, &vec!["a".to_string()]);
    r[1].b[0] = 9;
    println!("{} {} {}", r.len(), r[0].b.len(), r[1].n);
    println!("{:?}", v);
}
