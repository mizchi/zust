wit_bindgen::generate!({
    inline: r"
        package survey:guest;
        world guest {
            import measure: func(value: string) -> u32;
            export string-length: func(value: string) -> u32;
            export host-string-length: func() -> u32;
        }
    ",
});

struct Component;

impl Guest for Component {
    fn string_length(value: String) -> u32 {
        value.len() as u32
    }

    fn host_string_length() -> u32 {
        measure("héllö")
    }
}

export!(Component);
