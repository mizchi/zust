use axum::{
    routing::{get, post},
    Json, Router,
};
use messages::Message;
use std::io::Write;
use tokio::{net::TcpListener, sync::Notify};

static STOP: Notify = Notify::const_new();

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let app = Router::new()
        .route(
            "/hello",
            post(|Json(mut value): Json<Message>| async move {
                value.name = format!("hello {}", value.name);
                Json(value)
            }),
        )
        .route(
            "/pending",
            get::<_, ((),), ()>(|| async {
                println!("pending");
                std::io::stdout().flush().unwrap();
                std::future::pending::<()>().await;
            }),
        )
        .route(
            "/stop",
            get(|| async {
                STOP.notify_one();
            }),
        );
    println!("{}", listener.local_addr().unwrap());
    std::io::stdout().flush().unwrap();
    axum::serve(listener, app)
        .with_graceful_shutdown(STOP.notified())
        .await
        .unwrap();
}
