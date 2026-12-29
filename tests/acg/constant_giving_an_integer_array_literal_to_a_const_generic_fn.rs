// A constant that gives an array of integer literals to a const generic fn: the literals are the parameter's elements,
// image-webp's `tree_nodes_from(SEGMENT_ID_TREE, [255; 3])` with `probs: [Prob; M]`, not i32s
mod common {
    pub(crate) type Prob = u8;
    pub(crate) const SEGMENT_ID_TREE: [i8; 6] = [2, 4, -0, -1, -2, -3];
}
use common::*;
#[derive(Debug, Clone, Copy)]
pub(crate) struct TreeNode { pub left: u8, pub right: u8, pub prob: Prob, pub index: u8 }
impl TreeNode {
    const UNINIT: TreeNode = TreeNode { left: 0, right: 0, prob: 0, index: 0 };
    const fn prepare_branch(t: i8) -> u8 { if t > 0 { (t as u8) / 2 } else { let value = -t; 0x80 | (value as u8) } }
}
const fn tree_nodes_from<const N: usize, const M: usize>(tree: [i8; N], probs: [Prob; M]) -> [TreeNode; M] {
    if N != 2 * M {
        panic!("invalid tree with probs");
    }
    let mut nodes = [TreeNode::UNINIT; M];
    let mut i = 0;
    while i < M {
        nodes[i].left = TreeNode::prepare_branch(tree[2 * i]);
        nodes[i].right = TreeNode::prepare_branch(tree[2 * i + 1]);
        nodes[i].prob = probs[i];
        nodes[i].index = i as u8;
        i += 1;
    }
    nodes
}
const SEGMENT_TREE_NODE_DEFAULTS: [TreeNode; 3] = tree_nodes_from(SEGMENT_ID_TREE, [255; 3]);
const fn first<const M: usize>(probs: [u8; M]) -> u8 { probs[0] }
const A: u8 = first([200, 1]);
const fn second<const M: usize>(probs: [u16; M]) -> [u16; M] { probs }
const B: [u16; 2] = second([60000; 2]);
fn main() {
    println!("{:?}", SEGMENT_TREE_NODE_DEFAULTS);
    println!("{} {:?}", A, B);
}
