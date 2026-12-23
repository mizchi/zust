fn change(xs: &mut [String]) {
    let mut twice = || {
        if let [head, rest @ ..] = xs {
            std::mem::swap(head, &mut rest[0]);
        }
    };
    twice();
    twice();
    println!("{}", xs[0]);
}

fn main() {
    change(&mut [String::from("A"), String::from("B")]);
    fn take(x: &[String]) {
        println!("{}", x.len());
    }
    take(&<[_; 3]>::default());
}
