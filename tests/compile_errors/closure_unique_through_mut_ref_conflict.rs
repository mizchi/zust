// The unique borrow of `*tool` such a closure takes still conflicts with a use of it while the closure lives (E0503)
struct Tool { args: Vec<String>, n: usize }
struct Build { k: usize }
impl Build { fn supported(&self, t: &Tool) -> bool { t.n > self.k } }
fn flags(build: &Build, tool: &mut Tool) {
    let mut push = |flag: String| {
        if build.supported(tool) { tool.args.push(flag); }
    };
    let n = tool.n;
    push("ab".into());
    println!("{}", n);
}
fn main() { let mut t = Tool { args: vec![], n: 2 }; flags(&Build { k: 1 }, &mut t); }
