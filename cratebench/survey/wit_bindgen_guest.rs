wit_bindgen::generate!({
    inline: r"
        package survey:guest;
        world guest {
            import measure: func(value: string) -> u32;
            import transform: func(value: string) -> string;
            export string-length: func(value: string) -> u32;
            export host-string-length: func() -> u32;
            export echo: func(value: string) -> string;
            export host-echo: func(value: string) -> string;
            export list-copy: func(value: list<u32>) -> list<u32>;
            export fields: func(value: tuple<u32, string>) -> tuple<u32, string>;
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

    fn host_echo(value: String) -> String {
        transform(&value)
    }

    fn list_copy(value: Vec<u32>) -> Vec<u32> {
        value
    }

    fn fields(value: (u32, String)) -> (u32, String) {
        value
    }
}

export!(Component);
