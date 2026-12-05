#![allow(dead_code, unreachable_code)]

async fn already_returned() {
    return;
    already_returned().await;
}

async fn boxed() {
    Box::pin(boxed()).await;
}

fn main() {}
