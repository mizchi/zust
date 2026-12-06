mod map {
    pub enum Index {
        Head,
        Full,
    }

    pub fn check(index: Index) -> bool {
        matches!(index, Index::Head)
    }
}

mod method {
    use self::Inner::*;

    enum Inner {
        Get,
        Head,
        Put,
    }

    fn check(method: Inner) -> bool {
        matches!(method, Get | Head)
    }

    pub fn valid() -> bool {
        check(Head) && !check(Put) && check(Get)
    }
}

fn main() {
    println!("{} {} {}", method::valid(), map::check(map::Index::Head), map::check(map::Index::Full));
}
