// `Contains::contains(self, other)` of a type with impls of a generic trait for other arguments (`impl Contains<&Net>
// for Net`, `impl Contains<&u32> for Net`): the impl whose arguments are the call's, through a module (ipnet)
mod ipnet {
    trait Contains<T> {
        fn contains(&self, other: T) -> bool;
    }
    struct Net(u32, u32);
    impl<'a> Contains<&'a Net> for Net {
        fn contains(&self, other: &Net) -> bool {
            self.0 <= other.0 && other.1 <= self.1
        }
    }
    impl<'a> Contains<&'a u32> for Net {
        fn contains(&self, other: &u32) -> bool {
            self.0 <= *other && *other <= self.1
        }
    }
    impl Net {
        pub fn contains<T>(&self, other: T) -> bool
        where
            Self: Contains<T>,
        {
            Contains::contains(self, other)
        }
    }
    pub fn run() {
        let n = Net(1, 10);
        println!("{} {} {}", n.contains(&Net(2, 3)), n.contains(&5u32), n.contains(&11u32));
    }
}
fn main() { ipnet::run(); }
