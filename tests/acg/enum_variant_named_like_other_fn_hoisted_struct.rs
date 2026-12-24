struct P;
impl P {
    fn f(&self, n: i32) -> String {
        #[derive(Debug)]
        enum ExprVerbatim {
            Empty,
            Become(Become),
            Builtin(Builtin),
        }
        #[derive(Debug)]
        struct Become {
            x: i32,
        }
        #[derive(Debug)]
        struct Builtin {
            name: String,
        }
        let e = if n == 0 {
            ExprVerbatim::Empty
        } else if n == 1 {
            ExprVerbatim::Become(Become { x: 5 })
        } else {
            ExprVerbatim::Builtin(Builtin { name: "b".to_string() })
        };
        match e {
            ExprVerbatim::Empty => "empty".to_string(),
            ExprVerbatim::Become(b) => format!("become {}", b.x),
            ExprVerbatim::Builtin(b) => format!("builtin {}", b.name),
        }
    }
}
fn g() -> i32 {
    struct Become {
        y: i32,
    }
    let b = Become { y: 3 };
    b.y
}
fn main() {
    println!("{}", g());
    let p = P;
    println!("{} {} {}", p.f(0), p.f(1), p.f(2));
}
