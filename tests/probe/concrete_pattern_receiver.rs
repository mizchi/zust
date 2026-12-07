trait Label {
    fn code(&self) -> u32;
}

struct Display;

impl Label for Display {
    fn code(&self) -> u32 { 7 }
}

impl<T: Label> Label for &T {
    fn code(&self) -> u32 { 42 }
}

struct Entry {
    display: Option<Display>,
}

fn opaque<T: Label>(label: T) -> impl Label { label }

fn measure(entry: &Entry) -> (u32, u32) {
    let with_if = if let Some(display) = &entry.display {
        display.code()
    } else {
        0
    };
    let with_match = match &entry.display {
        Some(display) => display.code(),
        None => 0,
    };
    (with_if, with_match)
}

fn main() {
    assert_eq!(measure(&Entry { display: Some(Display) }), (7, 7));
    assert_eq!(measure(&Entry { display: None }), (0, 0));
    assert_eq!(opaque(Display).code(), 7);
    assert_eq!(opaque(&Display).code(), 42);
}
