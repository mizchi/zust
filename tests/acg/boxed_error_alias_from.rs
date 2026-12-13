mod server {
    type Error = Box<dyn std::error::Error + Send + Sync>;

    pub fn unsupported() -> Error {
        let failure = Error::from("request is not supported");
        assert_eq!(failure.to_string(), "request is not supported");
        failure
    }
}

fn main() {
    assert_eq!(server::unsupported().to_string(), "request is not supported");
}
