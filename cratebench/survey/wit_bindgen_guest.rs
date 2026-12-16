wit_bindgen::generate!({
    inline: "package survey:guest; world guest { export string-length: func(value: string) -> u32; }",
});

struct Component;

impl Guest for Component {
    fn string_length(value: String) -> u32 {
        value.len() as u32
    }
}

export!(Component);
