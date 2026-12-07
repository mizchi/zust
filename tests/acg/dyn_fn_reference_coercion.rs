use std::cell::Cell;

struct Callbacks<'a> {
    change: Option<&'a dyn Fn(u16)>,
}

fn notify(callback: &dyn Fn(u16), value: u16) {
    callback(value);
}

impl Callbacks<'_> {
    fn change(&self, value: u16) {
        if let Some(callback) = &self.change {
            notify(callback, value);
            notify(&callback, value + 1);
        }
    }
}

fn report_layout(callback: &dyn Fn()) {
    println!("{} {}", std::mem::size_of_val(callback), std::mem::align_of_val(callback));
    callback();
}

fn main() {
    let result = Cell::new(0);
    let add = |value| result.set(result.get() + value);
    Callbacks { change: Some(&add) }.change(5);
    Callbacks { change: None }.change(60);
    println!("{}", result.get());

    let callback: &dyn Fn() = &|| println!("called");
    report_layout(callback);
    report_layout(&callback);
    report_layout(&&callback);
}
