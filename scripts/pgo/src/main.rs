use serde::{Deserialize, Serialize};

#[derive(thiserror::Error, Debug)]
enum DataError {
    #[error("no name")]
    MissingName,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
struct Entry {
    name: String,
    count: u32,
}

#[tracing::instrument]
fn parse(input: &str) -> Result<Entry, DataError> {
    let mut parts = input.split(':');
    let name = parts.next().ok_or(DataError::MissingName)?.to_owned();
    let count = parts.next().and_then(|x| x.parse().ok()).unwrap_or(0);
    Ok(Entry { name, count })
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let valid = regex::Regex::new("^[A-Z]").unwrap();
    for entry in ["Oak:7", "Maple:4"].iter().filter_map(|s| parse(s).ok()) {
        if valid.is_match(&entry.name) {
            println!("{}", serde_json::to_string(&entry).unwrap());
        }
    }
}
