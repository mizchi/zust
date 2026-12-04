# NoCompiler: zustc の RV64 コードのメモリ安全性を検査する (スパイク)

Date: 2026-12-04

zustc 自身の検査は部分的である (README、TODO.md)。借用検査は rustc の compile-fail テスト 355 件のうち 329 件を通し、privacy と unsafe の境界の一部は検査していない。[NoCompiler](https://github.com/h5i-dev/NoCompiler) (コミット `cd025e2`) は型付きアセンブリの検査器で、関数の契約に対して機械語のメモリ安全性 (範囲、解放後の使用、二重解放) を検査する。その健全性は RV64 (と AArch64) の機械語の意味論に対して Lean 4 で証明されている。コンパイラも注釈を書くツールも信頼しない。このレポートでは、zustc が検査していない部分の一部をこれで補えるか、その保証を zustc に持ち込めるかを調べた。

スパイクは [formal/nocompiler/](../../../formal/nocompiler/README.md) にあり、`formal/nocompiler/run.sh` で再実行できる。zustc のコードは変更していない。

## NoCompiler が補えるもの、補えないもの

| zustc の不足 | NoCompiler で補えるか |
|---|---|
| zustc が受理できない crate (TODO.md の crate の優先順位: 型の不一致、メソッドや prelude の型がない、パーサ、トレイトソルバ) | 補えない: コンパイル済みのコードを検査するもので、コンパイルはしない |
| rustc が拒否するのに zustc が受理するプログラム (借用検査、privacy、unsafe) | 一部: 受理したプログラムのコードがメモリ安全でない場合 |
| zustc のコード生成のバグ | 原理的には補える (2 つの関数のコードの等価性を証明できる)。ただし RV64 / AArch64 のみ |

`cd025e2` 時点の制約: RV64 と AArch64 のみ (x86-64 はない)。引数は整数、生ポインタ、整数と整数配列への参照、スライス。再帰、関数ポインタ、連結構造、スレッド、浮動小数点は扱わない。Rust-100 ベンチマーク (選ばれた 40 関数) では 55〜65% を証明する。Rust フロントエンドは契約を rustc の MIR (nightly、`rustc_private`) から作る。

NoCompiler が「rustc が解放後の使用を受理する」例として示している issue (rust-lang/rust#160525、インデックス式の中で `Box` が解放される) は、`zustc check` がソースの段階で拒否する。

```
error: uaf.rs:3:22: use of moved value: `arr[..][..]` (moved at 4:21)
```

対照ケース (配列をムーブせずに借用する) は通る。

## 方法

zustc のバックエンドは関数ポインタ (`Options::backend`) で、Cranelift バックエンドは acg が作った minclif の記録を組み立て直す。`zust-rvspike` は、zust_clif の x86-64 の結果をそのまま返しつつ、同じ記録を Cranelift の riscv64 でもコンパイルするバックエンドを渡す (`build.rs` が `crates/clif` をコピーし、ISA とリロケーションの種類を変える)。各関数の RV64 コードを 1 つの ELF 再配置可能オブジェクトに書き出す。関数名は x86-64 のオブジェクトから見つける (バックエンドが返したコードとバイト列が一致するシンボル)。

NoCompiler の `safe skeleton` は、オブジェクトの 1 関数を、そのバイト列に結び付いたアセンブリのテキストとして書き出す。契約を `#:` 行として足し、`safe check` で検査し、`safe verify-text` で検査したテキストがオブジェクトのコードであることを確かめる。

Cranelift の riscv64 のコードを NoCompiler (RV64IM + Zba + Zbb、C なし) が読めるようにするために、4 つの変換をした。

- trap (4 バイトのゼロ) を、戻らない呼び出し `jal ra, __zust_trap` にする (rustc の panic と同じ扱い)。
- GOT 経由の呼び出しを直接呼び出し (`R_RISCV_CALL_PLT`) にし、GOT からのアドレスの読み込みを PC 相対にする。
- `auipc` のラベルを指す `%pcrel_lo` のリロケーションのために、そこにローカルシンボルを置く。
- zustc の名前 `\u{1}fN` を `zust_fN` にする (アセンブラは `f99` をレジスタとして読む)。

zustc は `&[T]` を、rustc (2 つのレジスタ) と違って (ポインタ, 長さ) の組のアドレスとして渡す。NoCompiler のフィールドで表せる: `σ ↦ bytes[16] ro {0: int(p), 8: int(n)}, p ↦ bytes[n] ro`。

## 結果

例のプログラムの全関数 (prelude のものを含めて 34) が RV64 にコンパイルできた。手で書いた契約 (`examples/slices.contracts`) での結果:

| 関数 | 内容 | 判定 |
|---|---|---|
| `sum` | `&[u64]` のループ (ループ不変条件は手書き) | checked (16 クエリ、0.4〜0.7 ms)。テキストがオブジェクトと一致 (120 バイト) |
| `read_at` | `if i < xs.len() { xs[i] }` | checked (11 クエリ、0.3〜0.4 ms)。テキストがオブジェクトと一致 (88 バイト) |
| `get_nocheck` | 検査なしの `*xs.as_ptr().add(i)` | 拒否: `[mem-bounds] no capability provably covers the 1-byte access at p + i` |
| `get_off_by_one` | `if i <= xs.len()` | 同じく拒否。検査器の事実は `n - i >= 0` で、`n - i > 0` ではない |

検査器そのものは、ここでは 1 関数あたり 1 ミリ秒を大きく下回る。NoCompiler の Rust-100 ベンチマークの 1 関数あたり約 10 秒は、パイプライン全体 (rustc のビルド、契約の生成、Lean) の時間である。

Lean の証明 (`safe prove`) は実行していない: このセッションでは Lean のツールチェイン (elan) をインストールしなかった。

## 保証を zustc に持ち込めるか

NoCompiler の Lean の開発は、機械語の意味論の上に作られている。型言語そのもの (`Typed/Lang.lean`) が `Spec` → `Adequacy` → `Step` → `Env` → `Machine` (RV64) を import している。AArch64 への移植は `Typed/` の一部を再利用しているが、`A64/` に約 23,000 行を足し、DeepMind の arm64 の意味論を同梱している。したがって:

- **x86-64** (zustc が出力するもの): x86-64 の形式的な意味論と、AArch64 への移植と同じ規模の証明が要る。
- **minclif の IR** (バックエンドの前で検査する): IR の形式的な意味論と、証明のやり直しが要る。

どちらも Lean の証明をそのままは使えない。そのまま使えるのは、検査するコードが RV64 (または AArch64) の場合だけ、つまりこのスパイクのように同じ minclif の記録をもう一度 lowering する場合である。それで補えるもの:

- 補える: メモリ安全でないコードを作るフロントエンドと lowering の誤り (借用検査の誤った受理による解放後の使用、範囲検査の抜け)。両方のバックエンドが同じ記録を lowering するため。
- 補えない: x86-64 バックエンドの誤り (minclif の出力部、Cranelift の x86-64 の lowering)、リーク (TODO.md の実行時の項目)、privacy。
- NoCompiler 自身の制約 (型、ヒープ、呼び出し) がかかり、zustc のアロケータには契約が要る。

## 残っていること

- zustc の型 (整数、`&[int]`、`&int` の引数) から契約を生成し、zustc が注釈付きの RV64 テキストを自分で書けるようにすること。難しいのはループ不変条件で、NoCompiler の Rust フロントエンドは MIR と LLVM から推論している。進めるかどうかは未定。
- ヒープを使う関数 (`Box`、`Vec`) を検査するための、zustc のアロケータの契約。
- `safe prove` の実行 (Lean 4 v4.35.0)。
- rust#160525 とその対照ケースを、回帰テストとして `tests/security/` に加えること。
