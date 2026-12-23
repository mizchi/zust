// `&({ let t = f(); t })[..]` inside the block of another such range: the inner block's locals keep their types
// when the outer range is written as a `str` borrow (zustscript's string concatenation passed to a `&str` parameter).
fn made(s: &str) -> String {
    s.to_string()
}

fn show(s: &str) {
    println!("{s}");
}

struct Loud(&'static str);

impl Drop for Loud {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}

fn main() {
    show(&({
        let mut s = made("a");
        s.push_str(&({
            let mut t = made("b");
            t.push_str(&({
                let u = made("c");
                u
            })[..]);
            t
        })[..]);
        s
    })[..]);
    let n = (&({
        let mut v = made("wxyz");
        v.push_str(&{
            let t = made("é");
            t
        }[..]);
        v
    })[1..])
        .len();
    println!("{n}");
    // the blocks run once, and their temporaries are dropped once
    let kept = &({
        let _outer = Loud("outer");
        let s = made(&({
            let _inner = Loud("inner");
            let t = made("once");
            t
        })[1..]);
        s
    })[..2];
    show(kept);
}
