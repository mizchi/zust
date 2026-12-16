wit_bindgen::generate!({
    inline: r"
        package survey:guest;
        world guest {
            import measure: func(value: string) -> u32;
            export string-length: func(value: string) -> u32;
            export host-string-length: func() -> u32;
            export echo: func(value: string) -> string;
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

    fn echo(value: String) -> String {
        value
    }
}

export!(Component);
