struct VNode(u32);
impl VNode {
    fn placeholder() -> Self {
        VNode(42)
    }
}
struct RenderError(u32);
type Element = std::result::Result<VNode, RenderError>;
fn main() {
    let placeholder = |_: ()| Element::Ok(VNode::placeholder());
    let error = |code| Element::Err(RenderError(code));
    let node = match placeholder(()) {
        Ok(node) => node.0,
        Err(_) => 0,
    };
    let code = match error(17) {
        Err(error) => error.0,
        Ok(_) => 0,
    };
    println!("{node} {code}");
}
