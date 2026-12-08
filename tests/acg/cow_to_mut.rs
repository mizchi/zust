use std::borrow::Cow;

fn main() {
    let text = String::from("a");
    let mut borrowed: Cow<'_, str> = Cow::Borrowed(text.as_str());
    borrowed.to_mut().push('b');
    borrowed.to_mut().push('c');
    let mut owned: Cow<'_, str> = Cow::Owned(String::from("d"));
    owned.to_mut().push('e');

    let values = [1, 2];
    let mut slice: Cow<'_, [i32]> = Cow::Borrowed(&values);
    slice.to_mut().push(3);
    slice.to_mut()[0] = 9;
    let mut owned_slice: Cow<'_, [i32]> = Cow::Owned(vec![4]);
    owned_slice.to_mut().push(5);

    println!("{} {} {}", text, borrowed.into_owned(), owned.into_owned());
    println!("{:?} {:?} {:?}", values, slice.into_owned(), owned_slice.into_owned());
}
