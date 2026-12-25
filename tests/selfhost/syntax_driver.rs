// A deterministic record of the syntax operations on each source file.
fn digest(text: &str) -> u128 {
    let mut hash = key::KeyHasher::new();
    hash.add(&text);
    hash.finish()
}

fn visit(items: &[parse::Item], counts: &mut [usize; 3]) {
    use parse::ItemKind;
    for item in items {
        counts[0] += 1;
        match &item.kind {
            ItemKind::Fn(_, Some(body)) => {
                counts[1] += 1;
                for closure in ast_closure::closures_of(body) {
                    counts[2] += 1;
                    println!("closure {} {:?}", counts[2], ast_closure::free_vars(&closure));
                }
            }
            ItemKind::Impl(_, _, _, nested) | ItemKind::Trait(_, _, _, nested)
            | ItemKind::Mod(_, Some(nested)) | ItemKind::Extern(nested, _) => visit(nested, counts),
            _ => {}
        }
    }
}

fn summaries(src: &str) {
    let flat = lexer::flatten_modules(src).unwrap_or_else(|| src.to_string());
    let text = lexer::hoist_nested_items(&flat).unwrap_or(flat);
    let items = match lexer::split(&text) {
        Ok(items) => items,
        Err(e) => { println!("summary error {e}"); return; }
    };
    let mut sums = vec![types::Summary::default(); items.len()];
    for pass in 0..2 {
        for (i, it) in items.iter().enumerate() {
            let header = matches!(it.kind, lexer::ItemKind::ImplHeader | lexer::ItemKind::TraitHeader);
            if header != (pass == 0) { continue; }
            let owner = if header { None } else { ast_summary::owner_of(it, &sums) };
            match ast_summary::parse_and_summarize(&text, it, owner.as_ref()) {
                Ok(summary) => {
                    println!("summary {i} {summary:?}");
                    sums[i] = summary;
                }
                Err(e) => println!("summary {i} error {e}"),
            }
        }
    }
}

fn main() {
    let mut cache = prelude::SelectCache::default();
    for path in std::env::args().skip(1) {
        let src = std::fs::read_to_string(&path).unwrap();
        println!("file {path}");
        match lexer::split(&src) {
            Ok(items) => {
                for item in &items {
                    println!("item {:?} {} {} {:032x}", item.kind, item.start, item.end, item.hash);
                }
                let text = prelude::select(&src, &items);
                let cached = prelude::select_with(&src, &items, &mut cache);
                println!("prelude {} {:032x} {}", text.len(), digest(&text), text == cached);
            }
            Err(e) => println!("lex error {e}"),
        }
        match macros::expand(&src) {
            Ok(Some(text)) => println!("expanded {} {:032x}", text.len(), digest(&text)),
            Ok(None) => println!("no macros"),
            Err(e) => println!("expand error {e}"),
        }
        match parse::parse_file(&src) {
            Ok(file) => {
                let mut counts = [0usize; 3];
                visit(&file.items, &mut counts);
                println!("items functions closures {counts:?}");
            }
            Err(e) => println!("parse error {e}"),
        }
        summaries(&src);
    }
}
