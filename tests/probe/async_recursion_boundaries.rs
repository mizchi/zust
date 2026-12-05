#![allow(dead_code, unreachable_code)]

async fn already_returned() {
    return;
    already_returned().await;
}

async fn boxed() {
    Box::pin(boxed()).await;
}

async fn discarded_block() {
    let _ = async { discarded_block().await };
}

fn main() {}
