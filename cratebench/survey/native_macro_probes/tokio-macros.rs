#[tokio_macros::main(flavor = "current_thread")]
async fn main() {
    let task = tokio::spawn(async { 42 });
    assert_eq!(task.await.unwrap(), 42);
}
