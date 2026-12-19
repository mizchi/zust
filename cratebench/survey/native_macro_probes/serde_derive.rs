#[derive(serde_derive::Serialize, serde_derive::Deserialize)]
struct Entry {
    #[serde(rename = "value")]
    count: u32,
}

fn main() {
    let entry: Entry = serde_json::from_str(r#"{"value":42}"#).unwrap();
    assert_eq!(entry.count, 42);
    let encoded = serde_json::to_string(&entry).unwrap();
    assert_eq!(encoded.as_str(), r#"{"value":42}"#);
}
