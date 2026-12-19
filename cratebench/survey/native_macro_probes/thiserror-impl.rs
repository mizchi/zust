#[derive(Debug, thiserror_impl::Error)]
#[error("invalid value {0}")]
struct AppError(u32);

fn main() {
    let value = AppError(42);
    let error: &dyn std::error::Error = &value;
    let rendered = error.to_string();
    assert_eq!(rendered.as_str(), "invalid value 42");
}
