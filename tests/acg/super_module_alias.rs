mod value {
    pub struct ValueSerializer;
    pub struct KeySerializer;
}
mod ser {
    mod value {
        pub struct ValueSerializer<'a> { pub dst: &'a mut String }
        pub struct KeySerializer<'a> { pub dst: &'a mut String }
        impl<'a> ValueSerializer<'a> {
            pub fn with_style(dst: &'a mut String, style: u8) -> Self {
                dst.push_str(if style == 0 { "zero" } else { "other" });
                Self { dst }
            }
        }
    }

    pub mod document {
        use super::value;

        pub mod map {
            use super::value::ValueSerializer;
            use super::value::KeySerializer;

            pub fn write(dst: &mut String) {
                let value_serializer = ValueSerializer::with_style(dst, 0);
                let key_serializer = KeySerializer { dst: value_serializer.dst };
                key_serializer.dst.push_str(" key");
            }
        }
    }
}

fn main() {
    let mut output = String::new();
    ser::document::map::write(&mut output);
    assert_eq!(output, "zero key");
}
