struct Tag(u8);
static TAG: Tag = Tag(91);

impl AsRef<Tag> for &[u8] {
    fn as_ref(&self) -> &Tag {
        &TAG
    }
}

fn len<T: AsRef<[u8]>>(input: T) -> usize {
    input.as_ref().len()
}

fn main() {
    let slice: &[u8] = b"abc";
    let tag = <&[u8] as AsRef<Tag>>::as_ref(&slice);
    println!("{} {}", len(slice), tag.0);
}
