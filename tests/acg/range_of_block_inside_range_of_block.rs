// `&({ let t = f(); t })[..]` inside the block of another such range, and in a `for`'s body: the block's locals
// have their types in the copies these are compiled from (zustscript's string concatenation passed to a `&str`
// parameter).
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

fn louds() -> Vec<Loud> {
    vec![Loud("third")]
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
    // in a loop's body, whose copy has no types of its own
    for word in ["ab", "cd"] {
        show(&({
            let _seen = Loud("seen");
            let mut s = made(word);
            s.push_str(&({
                let t = made("!");
                t
            })[..]);
            s
        })[..]);
        let held = &({
            let mut v = Vec::new();
            v.push(word.len());
            v.push(7);
            v
        })[1..];
        let first = &({
            let s = made(word);
            s
        })[..1];
        println!("{held:?} {first}");
        let borrowed = &({
            let s = word;
            s
        })[1..];
        show(borrowed);
        show(&({
            let b = Box::new(made(word));
            b
        })[1..]);
    }
    // (the elements are dropped with the statement's temporaries)
    println!("{}", (&({
        let v = vec![Loud("first"), Loud("second")];
        v
    })[1..]).len());
    println!("{}", (&louds()[..]).len());
    let kept = &({
        let v = louds();
        v
    })[..1];
    println!("{} kept", kept.len());
}
