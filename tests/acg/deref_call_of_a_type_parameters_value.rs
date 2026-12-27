// `self.image.deref()` of an `I: Deref`: `&I::Target`, also when I is a reference or a Box of a type that has a `Deref`
// of its own, whose target was taken before ("no method `n` on type `[u8]`"; image's SubImage::to_image)
use std::ops::{Deref, DerefMut};
use std::rc::Rc;

struct Buf(Vec<u8>, u32);

impl Deref for Buf {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        &self.0
    }
}

impl DerefMut for Buf {
    fn deref_mut(&mut self) -> &mut [u8] {
        &mut self.0
    }
}

trait View {
    type Pixel: Copy;
    fn pixel(&self, i: usize) -> Self::Pixel;
    fn tag(&self) -> u32;
    fn set(&mut self, n: u32);
}

impl View for Buf {
    type Pixel = u8;
    fn pixel(&self, i: usize) -> u8 {
        self.0[i]
    }
    fn tag(&self) -> u32 {
        self.1
    }
    fn set(&mut self, n: u32) {
        self.1 = n
    }
}

struct Inner<I> {
    image: I,
    from: usize,
}

struct Sub<I> {
    inner: Inner<I>,
}

impl<I> Sub<I> {
    fn to_image(&self) -> Vec<<I::Target as View>::Pixel>
    where
        I: Deref,
        I::Target: View + 'static,
    {
        let mut out = vec![];
        let borrowed = self.inner.image.deref();
        for i in self.inner.from..borrowed.tag() as usize {
            let p = borrowed.pixel(i);
            out.push(p);
        }
        out
    }

    fn set(&mut self, n: u32)
    where
        I: DerefMut,
        I::Target: View,
    {
        self.inner.image.deref_mut().set(n)
    }
}

fn by_value<I: Deref>(i: I) -> u32
where
    I::Target: View,
{
    i.deref().tag()
}

fn set<I: DerefMut>(mut i: I)
where
    I::Target: View,
{
    i.deref_mut().set(8)
}

fn target<I: Deref>(i: &I) -> &I::Target {
    i.deref()
}

fn main() {
    let mut b = Buf(vec![1, 2, 3], 3);
    println!(
        "{:?}",
        Sub {
            inner: Inner { image: &b, from: 1 }
        }
        .to_image()
    );
    println!(
        "{:?}",
        Sub {
            inner: Inner {
                image: Box::new(Buf(vec![4, 5], 2)),
                from: 0
            }
        }
        .to_image()
    );
    println!(
        "{} {} {}",
        by_value(&b),
        by_value(Box::new(Buf(vec![], 4))),
        by_value(Rc::new(Buf(vec![], 5)))
    );
    Sub {
        inner: Inner { image: &mut b, from: 0 },
    }
    .set(6);
    println!("{} {}", b.tag(), b.deref().len());
    set(&mut b);
    println!("{} {}", b.tag(), (&b).deref().len());
    println!("{} {} {}", target(&&b).1, target(&b).len(), target(&&3));
    let boxed = Box::new(b);
    println!("{} {}", target(&boxed).1, boxed.deref().1);
    let twice = &&*boxed;
    println!("{} {}", twice.deref().1, (*twice).deref().len());
}
