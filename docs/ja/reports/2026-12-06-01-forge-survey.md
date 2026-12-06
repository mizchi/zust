# 調査メモ: forge と、zustc が取り入れられるもの

日付: 2026-12-06

[forge](https://github.com/0xtlt/forge) (コミット `350e754`) は Rust で書かれた rustc のコード生成バックエンド
(`-Zcodegen-backend`) である。LLVM を置き換え、Cargo を包む `forge` CLI が付いていて、コンパイル済みの crate を
内容で引くストアで共有する。この報告は forge を zustc と比べ、zustc が取り入れられるものを挙げる。追跡する issue:
[mizchi/zust#1049](https://github.com/mizchi/zust/issues/1049)。

## 両者の違い

| | forge | zustc |
|---|---|---|
| フロントエンド | rustc のもの (構文解析、型検査、借用検査、MIR の最適化、単相化) | 自前 (字句解析、構文解析、型推論) |
| バックエンド | MIR → 自前の SSA IR → 約 60 の最適化パス → 自前の命令選択とエンコーダ (AArch64、x86-64、wasm32) | acg が minclif の命令列を記録し、Cranelift か minclif が機械語にする |
| 目標 | release ビルドの実行速度とバイナリサイズ (LLVM と比べて) | 編集して再ビルドするループ: 再ビルド時間、ピークメモリ、キャッシュの大きさ、バイナリサイズ |
| 差分ビルドの単位 | crate (Cargo の unit)。すべてのチェックアウトが共有するストアで引く | 関数。出力の隣のキャッシュで引く |

forge の最適化パス (インライン展開、SROA、ロード転送付きの CSE、LICM、ループのスカラ昇格、ベクトル化、
`fastpath` によるシュリンクラッピング、`heap2stack`、脱仮想化など。`crates/forge-opt/README.md` を参照) は、
どれも自前の IR の上で動く。zustc にはその種の IR がない。`-O` は構文木の段階で小さい関数をインライン展開し
(`crates/typeck/src/acg/p9_inline.rs`)、GVN と LICM は Cranelift の e-graph に任せている。だからパスはそのまま
では持ち込めない。持ち込めるのは、キャッシュ、オブジェクト、リンクの層のものである。

## zustc にすでにあるもの

| forge | zustc |
|---|---|
| オブジェクトライタでの同一コードの畳み込み (`forge-object/src/fold.rs`)。無名データもまとめる | インスタンスと無名データの ICF (`crates/core/src/session/build.rs` の `emit_object`) |
| プログラム全体のオブジェクトをキーで保存し、変わらないプログラムの再リンクではコード生成を飛ばす | オブジェクトが変わらないビルドはリンクしない |
| `FORGE_LAZY_LIBS`: どのリンクも読まないライブラリのオブジェクトはコンパイルしない | 到達する関数だけを構文解析し、検査し、コンパイルする |
| `FORGE_NO_ALLOC_REDIRECT`: 実行ファイルは `malloc` / `free` を直接呼ぶ | prelude は `malloc` を直接呼ぶ |
| 設定ごとの dep-info の項目で、何も変わらないビルドを何もしないままにする | `<output>.stamp` (blaze から借りたもの) |

## 候補

2026-12-06 (zustc 0188bce) に gen1000 (`python3 bench/gen.py 1000`) と `bench/rt` で測った。

| | 内容 (forge の考え方) | 効果 | 規模 |
|---|---|---|---|
| A | 単一 crate のビルドで `<output>.o` を残さない。次のビルドが新しいオブジェクトとバイト単位で比べるためだけに残している。stamp に持つハッシュで同じことができる (forge は出力ごとにハッシュの id を隣に置く) | gen1000: `g.o` は 379 KiB、`g.cache` は 387 KiB。KPI の「build cache on disk」は `.cache` しか数えないので、実際のディスク使用量は KPI の約 2 倍 | 小 |
| B | キャッシュを、リポジトリ内に書いた LZ4 相当の圧縮で縮める。外部 crate は使わない (forge は LTO 用の IR を LZ4 のブロックで持つ) | gzip -1: gen1000 のキャッシュは 396 KB → 55 KB (生成コードなので楽観的)、`bench/rt` の strings と sort は約 60 KB → 27 KB (2.2 倍)。何も変わらないビルドは stamp で止まる。編集後のビルドは展開の分を払う | 中 |
| C | いくつかの定数かシンボルだけが違う関数を、それらを引数に取る共通の本体でまとめる (forge の `merge_funcs.rs` の param merge)。ICF は同一のコードしか畳まない | バイナリサイズ。未計測。機械語の上では難しく、記録の上でやる必要がある | 大 |
| D | wasm モジュールを最小の LEB128 の即値で書き、型を重複除去し、最もよく呼ばれる関数に小さい番号を与える (forge-wasm の `shrink.rs`)。`write_module` は zustc 自身のリンカなのに、5 バイトと 10 バイトにパディングした即値を残している | wasm のサイズだけ。未計測 | 中 |
| E | どのブロックが cold かを Cranelift に伝える: panic か trap で終わるもの (forge の `layout` パスはそれらを最後に置く) | `-O` での実行速度だけ | 小 |
| F | プロジェクトと worktree が共有する、内容をキーにしたストアに crate ごとの出力を置く (プロジェクトをまたいだ依存 crate。ワークスペースのパスを読み替えた上で、worktree をまたいだワークスペースの crate) | 2 つ目のプロジェクトや新しい worktree のコールドビルド。おそらく効果は最大 | 大: キー、panic のパス文字列、gc、整合性の検査に設計が要る |
| G | 呼び出し箇所が 1 つの関数をコストモデル付きでインライン展開する (forge のインライナ: 定数は無料、呼び出しは 2 + 引数/2) | `-O` での実行速度。関数ごとのキャッシュキーとぶつかる | 中 |

取り入れないもの: forge の IR のパス (IR がない)、マシン上のすべてのビルドが共有するジョブサーバ (zago はプロセス内で
ビルドする)、ビルドスクリプトの C オブジェクトのキャッシュ (zago がビルドする crate でそれが要るものは少ない)。

## 次

まず A と E。小さく、効果がはっきりしていて、設計の判断が要らない。B は試作を KPI で測ってから。F は、手を付ける前に
一緒に設計する。C、D、G は後で。

## A と E の結果

- **A、済み。** `<output>.o` はリンカのために書き、リンクの後で消す (`--keep-obj` で残る)。キャッシュは、出力をリンク
  したオブジェクトのハッシュと、リンク直後の出力の stat のスタンプを持つ (`crates/core/src/session/build.rs` の
  `Session::build`)。だから変わらないオブジェクトでは、今までどおりリンクを飛ばす。gen1000 で残るのは `g`、`g.cache`、
  `g.link`、`g.stamp` で、前より 379 KiB 少ない。振る舞いが 2 つ変わる: 前回のリンクの後に出力が touch されたか置き
  換えられたときは、リンクを飛ばさない (前の検査は、出力がオブジェクトより古くないことしか見ていなかった)。
  `--no-cache` では常にリンクする。ワークスペースのビルド (`zustc build`、zago) はクレートごとの `.o` を残す:
  それはリンクの入力であり、次のビルドの指紋でもある。
- **E、不要。** Cranelift 0.137 は、`trap` で終わるブロックをすでに cold として配置する
  (`Function::is_effectively_cold`。`BlockLoweringOrder` が使う)。acg が cold にするブロック (acg の
  `set_cold_block` は空の関数) もすべて trap で終わる。明示的に印を付けても、`examples/` と `tests/acg/` の
  `-O` のバイナリ (約 830 本) は 1 バイトも変わらなかったので、変更は取りやめた。

## B と F

- **B、取り入れない。** 試作で測った: キャッシュのファイル全体を LZ4 にすると、gen5000 のキャッシュは 6.8 倍に縮むが、
  実際のコードでは 1.8 倍で、編集後のビルドの命令数が 5.5% 増える (毎回の圧縮と展開)。エントリごとなら 1.15–1.28 倍。
  名前の表なら実際のコードで 15–20% 縮む。[mizchi/zust#1064](https://github.com/mizchi/zust/issues/1064) に記録し、
  not planned で閉じた。
- **F、設計した。** [設計メモ](2026-12-06-02-shared-store-design.md)を参照: 出力が今なにに依存しているか、kache、
  zago の前に kache を置いた結果、決める問い。
