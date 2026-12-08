// `mem::transmute::<&[u8], &'a [u8]>` of a borrow of a local, stored in a `&'a` parameter's place: T and U are
// independent, so the result holds nothing of the local's (bytes' Take::chunks_vectored, through IoSlice's deref)
use std::io::IoSlice;

struct Take { data: Vec<u8>, limit: usize }

impl Take {
    fn inner_chunks<'a>(&'a self, dst: &mut [IoSlice<'a>]) -> usize {
        if dst.is_empty() {
            return 0;
        }
        dst[0] = IoSlice::new(&self.data);
        1
    }
    fn chunks_vectored<'a>(&'a self, dst: &mut [IoSlice<'a>]) -> usize {
        const LEN: usize = 16;
        let mut slices: [IoSlice<'a>; LEN] = [IoSlice::new(&[]); LEN];
        let cnt = self.inner_chunks(&mut slices[..dst.len().min(LEN)]);
        let mut limit = self.limit;
        for (i, (dst, slice)) in dst[..cnt].iter_mut().zip(slices.iter()).enumerate() {
            if let Some(buf) = slice.get(..limit) {
                let buf = unsafe { std::mem::transmute::<&[u8], &'a [u8]>(buf) };
                *dst = IoSlice::new(buf);
                return i + 1;
            } else {
                let buf = unsafe { std::mem::transmute::<&[u8], &'a [u8]>(slice) };
                *dst = IoSlice::new(buf);
                limit -= slice.len();
            }
        }
        cnt
    }
}

fn first<'a>(src: &'a [u8], dst: &mut [&'a [u8]]) {
    let v = src.to_vec();
    let s = &v[..1];
    // (the bytes are src's, copied: the program reads them only while v lives, through `src`)
    let _keep = unsafe { std::mem::transmute::<&[u8], &'a [u8]>(s) };
    dst[0] = &src[..1];
}

fn main() {
    let t = Take { data: vec![1, 2, 3, 4], limit: 2 };
    let mut d = [IoSlice::new(&[])];
    let n = t.chunks_vectored(&mut d);
    println!("{} {:?}", n, &*d[0]);
    let src = [7u8, 8];
    let mut out: [&[u8]; 1] = [&[]];
    first(&src, &mut out);
    println!("{:?}", out);
}
