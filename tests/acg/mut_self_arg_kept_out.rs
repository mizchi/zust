// `cb.out.new_buf(&mut p.local.b, ..)` with `fn new_buf<'b>(&'b mut self, local: &'b mut [u8]) -> Out<'b>` of a
// `CbOut<'a>`: the result holds both borrows, but `*self` holds none of `local` ('b is not one of its own), so `p` is
// free again once the result is gone (miniz_oxide's flush_block)
struct Out<'a> {
    inner: &'a mut [u8],
    pos: usize,
}
#[derive(Clone, Copy, Debug)]
struct Saved {
    pos: usize,
}
impl<'a> Out<'a> {
    const fn save(&self) -> Saved {
        Saved { pos: self.pos }
    }
}
struct CbBuf<'a> {
    out_buf: &'a mut [u8],
}
enum CbOut<'a> {
    Buf(CbBuf<'a>),
}
impl CbOut<'_> {
    fn new_buf<'b>(&'b mut self, local: &'b mut [u8], ofs: usize) -> Out<'b> {
        match *self {
            CbOut::Buf(ref mut cb) if cb.out_buf.len() > 100 => Out { inner: &mut cb.out_buf[..], pos: ofs },
            _ => Out { inner: local, pos: ofs },
        }
    }
}
struct Callback<'a> {
    out: CbOut<'a>,
}
impl Callback<'_> {
    fn flush(&mut self, s: Saved, p: &mut Params) -> usize {
        match self.out {
            CbOut::Buf(ref cb) => cb.out_buf.len() + s.pos + p.local.b[0] as usize,
        }
    }
}
struct Local {
    b: [u8; 4],
}
struct Params {
    local: Box<Local>,
    ofs: usize,
}
fn flush_block(p: &mut Params, cb: &mut Callback) -> usize {
    let saved;
    {
        let mut out = cb.out.new_buf(&mut p.local.b, p.ofs);
        out.inner[0] = 7;
        out.pos += 1;
        saved = out.save();
        p.ofs = saved.pos;
    }
    cb.flush(saved, p)
}
fn main() {
    let mut p = Params { local: Box::new(Local { b: [0; 4] }), ofs: 2 };
    let mut ob = [1u8, 2];
    let mut cb = Callback { out: CbOut::Buf(CbBuf { out_buf: &mut ob }) };
    println!("{}", flush_block(&mut p, &mut cb));
}
