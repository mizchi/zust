"""Bundle the complete syntax and base module trees with a comparison driver."""
from pathlib import Path
import re
import sys

from bundle import body, expand_enc_struct, with_prelude


def module_tree(name):
    src = body(f"crates/{name}/src/lib.rs")
    # Both crate roots are merged. Their inner docs no longer start the crate.
    return re.sub(r"^//!", "//", src, flags=re.M)


def main(out_dir):
    root = Path(__file__).parent
    print((root / "mini_pm2.rs").read_text())
    for name in ("memchr", "unicode_ident"):
        print(f"mod {name} {{")
        print((root / f"mini_{name}.rs").read_text())
        print("}")
    print(module_tree("base"))
    src = module_tree("syntax").replace("pub use zust_base::*;", "")
    src = expand_enc_struct(src)
    src = re.sub(r"(?<![\w:])(memchr|unicode_ident|proc_macro2)::", r"crate::\1::", src)
    print(with_prelude(src, out_dir))
    print((root / "syntax_driver.rs").read_text())


if __name__ == "__main__":
    main(sys.argv[1])
