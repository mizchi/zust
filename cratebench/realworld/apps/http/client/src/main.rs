use clap::Parser;
use messages::Message;
use std::time::Duration;

#[derive(Parser)]
struct Args {
    #[arg(long)]
    url: String,
    #[arg(long)]
    name: String,
    #[arg(long)]
    bad: bool,
    #[arg(long)]
    cancel: bool,
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let args = Args::parse();
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    if args.cancel {
        let request = client.get(format!("{}/pending", args.url)).send();
        assert!(tokio::time::timeout(Duration::from_secs(1), request)
            .await
            .is_err());
        println!("cancelled");
        return;
    }
    let post = client.post(format!("{}/hello", args.url));
    if args.bad {
        let response = post
            .header("content-type", "application/json")
            .body("{")
            .send()
            .await
            .unwrap();
        println!("{}", response.status().as_u16());
        return;
    }
    let response = post
        .json(&Message { name: args.name })
        .send()
        .await
        .unwrap();
    let status = response.status().as_u16();
    let body = response.json::<Message>().await.unwrap();
    println!("{} {}", status, body.name);
}
