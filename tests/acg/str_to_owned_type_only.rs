use std::borrow::ToOwned;

type Text = <str as ToOwned>::Owned;
fn accepts(_: Text) {}

fn main() {
    let _ = accepts;
}
