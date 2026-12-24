trait Family {
    type Item: ?Sized;
}

fn unpack<'a, T: 'static>(value: Box<<&'a T as Family>::Item>)
where
    for<'b> &'b T: Family,
    <&'static T as Family>::Item: Sized,
{
    let _item = *value;
}

fn main() {}
