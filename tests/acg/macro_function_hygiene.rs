fn lock() -> u32 { 3 }

struct Wrapped<'a>(&'a u32);

macro_rules! functions {
    () => {
        fn first() -> u32 {
            let lock = lock();
            lock + 1
        }

        fn second() -> u32 {
            lock() + 2
        }

        fn nested() -> u32 {
            fn index() -> u32 { 6 }
            fn read_index() -> u32 { index() + 1 }
            let index = index();
            read_index() + index
        }

        fn item_from_template() -> u32 { 11 }

        fn read_item_from_template() -> u32 {
            let item_from_template = item_from_template();
            item_from_template + 1
        }

        impl<'v: 'a, 'a> From<&'v u32> for Wrapped<'a> {
            fn from(value: &'v u32) -> Self {
                Wrapped(value)
            }
        }

        fn labeled() -> u32 {
            'done: loop { break 'done 7; }
        }
    };
}

functions!();

fn main() {
    assert_eq!(first(), 4);
    assert_eq!(second(), 5);
    assert_eq!(nested(), 13);
    assert_eq!(read_item_from_template(), 12);
    assert_eq!(*Wrapped::from(&23).0, 23);
    assert_eq!(labeled(), 7);
}
