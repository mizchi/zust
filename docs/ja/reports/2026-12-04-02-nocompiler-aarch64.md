# AArch64 での NoCompiler: zustc の AArch64 コードと、macOS への移植に要るもの

Date: 2026-12-04

[2026-12-04-01](2026-12-04-01-nocompiler-spike.md) の続き。前回は zustc の RV64 コードを NoCompiler で検査した。zustc は Linux x86-64 でしか動かないため、macOS (Apple Silicon、AArch64) で動くかは分からない。このレポートでは、スパイクを NoCompiler がやはりモデル化している AArch64 (DeepMind の arm64 の意味論を使う) に移し、zustc を macOS に移植するのに要るものを挙げる。

スパイクは [formal/nocompiler/](../../../formal/nocompiler/README.md) にある。ツールは `zust-ncspike <aarch64|riscv64>` になり (以前は `zust-rvspike`)、`formal/nocompiler/run.sh` は両方のターゲットを検査する。zustc のコードは変更していない。

## スパイクの変更

- `build.rs` は、コピーした Cranelift バックエンドを選んだ ISA 向けにコンパイルさせ、AArch64 のリロケーションを ELF の種類に対応付ける。
- AArch64 のコードにも RV64 と同じ種類の変換が要る。trap (`udf`) を `bl __zust_trap` にし、GOT 経由の呼び出し (`adrp; ldr; ..; blr`) を `bl` にする。zustc のコードでは `ldr` と `blr` の間に引数の移動が入ることが多いので、後続の命令から `blr` を探す。ただし、その間の命令にアドレスのレジスタでありうるレジスタ欄が 1 つもない場合に限る。
- 関数名: 最初の版は、関数の x86-64 のコードを `x86.o` のシンボルと 8 バイトまでの違いを許して照合していたため、`sum_raw_oob` を `sum_raw` と取り違えた (2 つのコードは 1 バイトしか違わない)。今は、各 x86-64 関数の末尾に、記録の番号を変位に持つ 8 バイトの NOP を置くので、1 つのシンボルがちょうど 1 つの記録を指す。

## 結果

| 関数 | riscv64 | aarch64 |
|---|---|---|
| `sum` (`&[u64]` のループ) | checked | 拒否: `profile` |
| `read_at` (`&[u8]` の範囲検査付きの読み出し) | checked | 拒否: `profile` |
| `get_nocheck` (検査なしの読み出し) | 拒否: `mem-bounds` | 拒否: `mem-bounds` |
| `get_off_by_one` (`i <= len`) | 拒否: `mem-bounds` | 拒否: `mem-bounds` |
| `sum_raw` (生ポインタと長さのループ) | checked (1.4 ms) | checked (0.9 ms) |
| `sum_raw_oob` (末尾の 1 つ先を読む) | 拒否: `mem-bounds` | 拒否: `mem-bounds` |

checked の関数はすべて、テキストがオブジェクトのバイト列と一致した (`safe verify-text`)。

NoCompiler の AArch64 検査器 (`cd025e2` 時点) は、フィールド付きの capability を扱わない。ロードはフィールドの値を使わず、フィールド付きの capability を持つ間はストア (スタックへのものも含む) も呼び出しもできない ("a store with a capability whose validity reads memory (fields, tokens) is not in the AArch64 profile yet")。zustc は `&[T]` を (ポインタ, 長さ) の組のアドレスとして渡すので、スライスの契約にはフィールドが要る (`σ ↦ bytes[16] ro {0: int(p), 8: int(n)}`)。したがって AArch64 ではスライスの関数を 1 つも検査できない。`sum` と `read_at` はプロローグの x29/x30 の `stp` で止まり (`profile`)、`get_nocheck` と `get_off_by_one` は読み出しで止まる (`mem-bounds`)。σ から読んだポインタが `p` だと分からないためである。正しい読み出しもそこで止まるので、AArch64 ではこの 4 つの判定は安全なコードと安全でないコードを区別していない。`struct { const unsigned char *p; unsigned long n; } *` を受け取り、`i < n` のあとで `p[i]` を読み、そうでなければ `noreturn` の関数を呼ぶ C の関数を clang 18 (`-O1`) でコンパイルすると、AArch64 では同じように (範囲内の `ldrb` で) 拒否され、RV64 では checked になる。rustc はスライスを 2 つのレジスタで渡すので、そのスライスの契約にフィールドは要らないが、`&Vec<T>` やポインタを持つ構造体には要る。RV64 の検査器はフィールドを扱う (ロード、ストア、呼び出し)。

もう 1 つの違い: NoCompiler の AArch64 検査器は `int` の結果に既知の値を求めるが、メモリから読んだ値はそこでは既知の値を持たない。そのため AArch64 の契約では `out x0: int` を省いた。

## zustc のコードのどれだけを AArch64 が受け付けるか

`examples/` の 50 本のプログラムを `zust-ncspike aarch64` でビルドした: 4983 関数で、Cranelift の AArch64 バックエンドがコンパイルできなかったものはなかった。コードは実行していない (AArch64 のオブジェクトの出力、リンク、ランタイムがまだない) ので、分かったのは lowering が zustc の記録するものを扱えるということだけである。

## macOS への移植に要るもの

| 部分 | 現状 | Apple Silicon の macOS では |
|---|---|---|
| コード生成 | minclif (x86-64 のみ) か、ホスト向けの Cranelift | AArch64 向けの Cranelift (このスパイクと同じ)。minclif は x86-64 のまま |
| 呼び出し規約 | `crates/clif` に `CallConv::SystemV` が固定で書かれている | `AppleAarch64` (x18 は予約、可変長引数とスタック渡しの引数に独自の規則) |
| オブジェクトファイル | `minclif::write_object` が x86-64 の ELF を書く | Mach-O (シンボルの先頭に `_`、独自のリロケーションの種類) |
| リンク | `cc` と wild / mold / lld / ld | `cc` (ld64) と libSystem |
| ランタイム (prelude) | libc 経由だが、Linux 固有の部分がある | OS ごとの層: `std::env::args` は `/proc/self/cmdline` を読む。スレッドは futex の syscall (202) を使う。`__errno_location` (macOS では `__error`)。`struct stat` / `dirent` は x86-64 Linux のレイアウト。`pipe2` / `accept4`、Linux のソケットの番号と抽象ソケット名 |
| CI | Linux | macOS arm64 のランナー |

AArch64 では、NoCompiler の結果を zustc が出力するコードそのものについてのものにできる: Mach-O のオブジェクトに入れるバイト列を、`safe skeleton` のために ELF のオブジェクトにも包めばよい。x86-64 では、同じ記録をもう一度 lowering したものについての結果にしかならない。

## 残っていること (決めること)

- スライスの ABI: `&[T]` / `&str` を rustc のように 2 つのレジスタで渡せば、契約からフィールドがなくなり、スライスの関数も NoCompiler の AArch64 の profile に入る。acg、バックエンド、セルフホストにまたがる変更である。
- AArch64 でフィールド付きの capability (フィールドの値を使うロード、それを持つ間のストアと呼び出し) を扱うよう、NoCompiler の作者に頼むかどうか (RV64 の検査器にはある)。
- 上の macOS への移植を始めるかどうか、どの順に進めるか。
- 前回のレポートにある、zustc の型からの契約の生成。
