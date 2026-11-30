// A value that needs dropping is not promoted to static data behind another reference either (#433): `&&D(7)` and
// `&(1u8, &D(9))` borrow temporaries that are dropped at the end of the block, as `&D(8)` does
struct D(u8);
impl Drop for D {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}
#[derive(Debug)]
struct Holder<'a> {
    n: u32,
    d: &'a D,
}

fn main() {
    {
        let r = &&D(7);
        println!("in {}", r.0);
    }
    {
        let r = &D(8);
        println!("in {}", r.0);
    }
    {
        let r = &(1u8, &D(9));
        println!("in {}", (r.1).0);
    }
    {
        let r = &[&D(10), &D(11)];
        println!("in {} {}", r[0].0, r[1].0);
    }
    {
        let h = &Holder { n: 2, d: &D(12) };
        println!("in {} {}", h.n, h.d.0);
    }
    println!("end");
}

impl std::fmt::Debug for D {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "D({})", self.0)
    }
}
