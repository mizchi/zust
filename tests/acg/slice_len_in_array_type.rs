macro_rules! named {
    ($($item:ident),+) => {
        #[derive(Debug, Clone, Copy)]
        enum Tag { $($item,)* }
        impl Tag {
            const ALL: [Tag; <[&str]>::len(&[$(stringify!($item)),*])] = [$(Tag::$item),*];
        }
    }
}
named!(Red, Yellow, Blue);
fn main() {
    let bytes: [u8; <[u8]>::len(&[1, 2])] = [3, 4];
    println!("{:?} {:?}", Tag::ALL, bytes);
}
