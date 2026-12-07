struct Holder(Option<&'static str>);

fn take(holder: &mut Holder) -> Option<&'static str> { holder.0.take() }
impl Holder {
    fn take(&mut self) -> Option<&'static str> { self.0.take() }
}

fn via_function(mut holder: Holder) -> &'static str {
    let local = &mut holder;
    let value = take(local);
    value.unwrap()
}

fn via_method(mut holder: Holder) -> &'static str {
    let local = &mut holder;
    let value = local.take();
    value.unwrap()
}

fn main() {
    println!("{} {}", via_function(Holder(Some("a"))), via_method(Holder(Some("b"))));
}
