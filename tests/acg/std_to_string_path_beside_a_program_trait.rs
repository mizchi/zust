// A program's own `trait ToString` beside std's: the std path names std's trait (42, the Display text), the
// unqualified one the program's ("local")
trait ToString {
    fn to_string(&self) -> String;
}

impl ToString for u8 {
    fn to_string(&self) -> String {
        "local".into()
    }
}

struct Shown;

impl std::fmt::Display for Shown {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("shown")
    }
}

fn main() {
    println!("{}", std::string::ToString::to_string(&42u8));
    println!("{}", ToString::to_string(&42u8));
    println!("{}", <u8 as ToString>::to_string(&7));
    println!("{}", std::string::ToString::to_string(&Shown));
    let w: Vec<String> = [1u8, 2].iter().map(|x| ToString::to_string(x)).collect();
    println!("{:?}", w);
}
