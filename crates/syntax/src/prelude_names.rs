/// A cheap negative filter for the prelude's repeated name lookups. The
/// generated items and the selector share the same buckets. Zero is reserved
/// for items whose selection also depends on something other than the name.
pub fn name_bucket(name: &str) -> usize {
    let b = name.as_bytes();
    let n = b.len();
    if n == 0 { return 0; }
    (n * 181 + b[0] as usize * 67 + b[n / 2] as usize * 13 + b[n - 1] as usize) & 4095
}

/// Associated types and supertraits of standard traits with complete declarations here.
pub const STANDARD_ASSOC_TRAITS: &[(&str, &[&str], &[&str])] = &[
    ("Deref", &["Target"], &[]),
    ("DerefMut", &[], &["std::Deref"]),
    ("Index", &["Output"], &[]),
    ("IndexMut", &[], &["std::Index"]),
    ("Iterator", &["Item"], &[]),
    ("DoubleEndedIterator", &[], &["std::Iterator"]),
    ("ExactSizeIterator", &[], &["std::Iterator"]),
    ("FusedIterator", &[], &["std::Iterator"]),
    ("IntoIterator", &["Item", "IntoIter"], &[]),
    ("Future", &["Output"], &[]),
];

/// The traits and method names of operators that take their operands by value.
pub(crate) const VALUE_OPERATOR_METHODS: &[(&str, &str)] = &[
    ("Neg", "neg"), ("Not", "not"),
    ("Add", "add"), ("Sub", "sub"), ("Mul", "mul"), ("Div", "div"), ("Rem", "rem"),
    ("BitAnd", "bitand"), ("BitOr", "bitor"), ("BitXor", "bitxor"), ("Shl", "shl"), ("Shr", "shr"),
];

/// The operator traits (their declarations are added only when the user impls one by hand)
pub(crate) const OP_TRAITS: &[&str] = &[
    "Add", "Sub", "Mul", "Div", "Rem", "Neg", "Not", "BitAnd", "BitOr", "BitXor", "AddAssign", "SubAssign",
    "MulAssign", "DivAssign", "RemAssign", "BitAndAssign", "BitOrAssign", "BitXorAssign", "ShlAssign", "ShrAssign",
    "Shl", "Shr", "Index", "IndexMut", "From", "Deref", "IntoIterator", "Error", "AsRef", "AsMut", "Into", "Borrow", "BorrowMut",
    "FromIterator", "Extend", "Sum", "Product", "ToString",
];

/// Path segments that can request the PartialOrd function items.
pub(crate) const PARTIAL_ORDER_METHOD_NAMES: &[&str] = &[
    "lt", "le", "gt", "ge", "r#lt", "r#le", "r#gt", "r#ge",
];

/// When these names appear, the program is taken to use Iterator
pub(crate) const ITER_NAMES: &[&str] = &[
    "Iterator", "next", "map", "filter", "filter_map", "collect", "sum", "product", "count",
    "fold", "reduce", "for_each", "any", "all", "find", "position", "rposition", "partition", "cycle", "nth", "zip", "chain", "take", "skip",
    "take_while", "copied", "cloned", "into_iter", "flat_map", "flatten", "step_by", "peekable", "skip_while", "scan",
    "inspect", "find_map", "unzip",
];

/// Whether the identifier src[a..b] is at a method call (`.name(` / `.name::<`), not a field (`.next`)
pub(crate) fn method_call_at(src: &[u8], a: usize, b: usize) -> bool {
    if a > 0 && src[a - 1] == b'.' && b < src.len() && (src[b] == b'(' || src[b] == b':') {
        return true;
    }
    // (macro expansions put spaces between the tokens: `p1 . zip (p2)`)
    let mut i = a;
    while i > 0 && src[i - 1] == b' ' {
        i -= 1;
    }
    let mut j = b;
    while j < src.len() && src[j] == b' ' {
        j += 1;
    }
    (i < a || j > b) && i > 0 && src[i - 1] == b'.' && (i < 2 || src[i - 2] != b'.') && j < src.len() && (src[j] == b'(' || src[j] == b':')
}
