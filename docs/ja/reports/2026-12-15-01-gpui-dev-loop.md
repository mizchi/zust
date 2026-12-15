# gpui のアプリ: 最初のビルドと編集のループ、10 から 3000 のビューまで

日付: 2026-12-15

gpui のアプリケーションの準備と、編集の後のビルドにどれだけかかるか、そしてアプリが大きくなるとそれがどう伸びるか
を、cargo (rustc のインクリメンタルなデバッグビルド) と zago で測った。gpui 0.3.0 は Zed の UI フレームワークで、
crates.io に出ているもの。もっと小さいグラフでの zago と cargo の編集のループは
[2026-12-10-01](2026-12-10-01-dev-loop-bench.md) にある。

要点:

- **準備**は約 1.5 分: `cargo fetch` が 6 s (640 クレート、120 MB)、それから 443 クレートの最初の `cargo build` が
  4 コアで 99 s。ターゲットディレクトリーは 4.4 GiB、デバッグのバイナリーは 600 MB。
- 小さいアプリ (ビュー 10) の**編集のループ**は、どの編集でも約 2 sで、その 55-62% がリンク。`cargo check` は
  0.4 s。
- **伸びるのはアプリの大きさではなく、コードを持つクレートの大きさに沿って。** 一つのクレートでは、一つのビューの
  本体の編集が、ビュー 1000 (7.5 万行) で 7 s、3000 (22.5 万行) で 26 s。フィールドやビューを足すと 1000 で
  26-34 s、3000 で 64-100 sで、クレートを一から作るのに近く、rustc は 9.4 GiB になる。ビュー 100 ずつのクレートに
  分けると、同じ編集はビュー 1000 で 5-7 s、3000 で 10-13 s。デバッグ情報も減らすと (次) 2.6-3.8 sと
  3.7-5.5 s。
- **一番効く**のはデバッグ情報を減らすこと (`debug = "line-tables-only"`、依存クレートはなし): 小さいアプリで
  2.0 sが 1.3 sに、バイナリーは 600 MB が 116 MB に、リンカーの 2.7 GiB が 1 GiB になる。rustc 自身の LLD の
  代わりに mold を使っても時間はほとんど変わらない。メモリーは少なくて済む。
- **zago はグラフ全体を check できるようになった (gpui とアプリも)。ビルドはまだできない。** 途中で zago の
  バグを四つ直した (下)。直す前は gpui まで届かなかった。415 クレートのうち 271 はエラーなし、さらに 50 は依存先の
  コードのエラーだけ (gpui もその一つで、自身の 10.4 万行にはない)、94 にエラーがある (864、下限)。多いのは ash、
  x11rb-protocol、num-complex。何もない所からの `zago build` は、94 の一つ sha1_smol で 14 分後に止まる。

## 作ったもの

- **グラフ。** `gpui = "=0.3.0"` と、`x11` と `wayland` の feature を付けた `gpui_platform = "=0.3.0"`
  ([cratebench/gpui/Cargo.lock](../../../cratebench/gpui/Cargo.lock): ロックには全プラットフォームの 640
  パッケージ。cargo は x86-64 Linux ではそのうち 443 をビルドする。wgpu と naga、x11rb、wayland のクレート、zbus、
  ash、cosmic-text、resvg、コーデック付きの image など)。gpui 自身のソースは 10.4 万行。
  - 二つの feature がないと `gpui_platform::application()` はヘッドレスのプラットフォームになる: アプリはビルド
    できて動くが、ウィンドウを開かない。最初のビルドは誤ってそのグラフのものだった。その数値は使っていない。
  - gpui 0.3.0 には rustc 1.98 以降が要る: gpui-macros が `str::trim_prefix` を呼ぶ。コンテナーの rustc 1.97 では
    ビルドできなかった。数値はすべて rustc 1.100.1 のもの。
- **アプリ** (`bench/gpui_gen.py N DIR`、新規) はビュー N 個で、一つが一ファイル (73 行)。ビューは `impl Render`
  を持つ構造体: Tailwind 風のスタイルの div の列、状態の `format!`、`.when(..)` で出す三つの状態なしの
  コンポーネント (`#[derive(IntoElement)]` + `impl RenderOnce`、gpui-macros の derive)、そして
  `on_click(cx.listener(..))` で状態を変えて `cx.notify()` を呼ぶボタン。`main` はウィンドウを一つ開き、その
  ルートのビューがすべてのビューを `AnyView` としてスクロールする列に持つ。`--crates K` では、ビューはバイナリーの
  モジュールではなく、ワークスペースの K 個のライブラリークレートに入る。
- **ビルドはそれぞれ確かめた。** `BENCH_QUIT=1` で `xvfb-run -a target/debug/gpui-app` を動かすと、一フレーム
  描いて (Mesa のソフトウェア GL の上の wgpu) `views rendered: N` を出す。下のアプリはすべてこれを通った。

`python3 bench/gpui_bench.py` (新規) が編集のループを測る:

| シナリオ | 編集、それから `cargo build` |
|---|---|
| cold | 最初のビルド: 空のターゲットディレクトリーから全クレート (ビュー 10 のアプリ) |
| app-cold | アプリ自身のクレートを作り直す。依存はビルド済み (`cargo clean -p`) |
| no-op | 何も変えない |
| body | 一つのビューの `render` のフォーマット文字列 |
| child | 一つのビューのツリーに要素を一つ足す |
| field | 一つのビューの構造体にフィールドを足し、コンストラクターで設定してメソッドで読む |
| view | 新しいビュー: ファイル、`pub mod`、その `cx.new(..)` |
| error | 一つのビューの `render` に型エラー: ビルドが失敗するまで |
| fix | そのエラーを取り除く |
| check | body の編集の後の `cargo check` |

編集するのは真ん中のビュー。編集ごとにビルドし、それから元に戻してもう一度ビルドする (計らない)。3 回の繰り返しは
それぞれ別のテキストを書く。時間は 3 回の中央値 (ビュー 3000 では 1 回)。ピーク RSS はビルドの中で一番大きい
プロセスのもの。マシン: 4 コア (Intel Xeon @ 2.30 GHz)、15 GiB、rustc 1.100.1 (自身の LLD 23 でリンクする)。

## 準備

| 手順 | 時間 | ピーク RSS | 大きさ |
|---|---:|---:|---:|
| 空の `CARGO_HOME` への `cargo fetch` | 6.0 s | | 640 クレート: ダウンロード 120 MB、展開 991 MB |
| 最初の `cargo build` (全クレート、ビュー 10 のアプリ) | 98.7 s | 2.7 GiB | ターゲットディレクトリー 4.4 GiB、バイナリー 599 MiB |
| 同じものをデバッグ情報を減らして (下) | 77.4 s | 1.1 GiB | 2.0 GiB、バイナリー 116 MiB |

ビルドスクリプトが pkg-config で探す apt のパッケージは [cratebench/gpui/README.md](../../../cratebench/gpui/README.md)
にある。

## 大きさごとの編集のループ (一つのクレート、既定の dev プロファイル)

| ビュー | 行 | app-cold | no-op | body | child | field | view | error | fix | check | バイナリー | ピーク RSS |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 10 | 822 | 3.22 s | 258 ms | 2.02 s | 1.91 s | 2.09 s | 2.33 s | 427 ms | 1.88 s | 362 ms | 599 MiB | 2.7 GiB |
| 100 | 7572 | 9.37 s | 245 ms | 2.34 s | 2.69 s | 3.63 s | 4.56 s | 539 ms | 2.30 s | 491 ms | 641 MiB | 2.9 GiB |
| 1000 | 75072 | 38.7 s | 251 ms | 7.05 s | 13.3 s | 25.6 s | 33.8 s | 1.83 s | 6.99 s | 1.82 s | 841 MiB | 3.9 GiB |
| 3000 | 225072 | 115.2 s | 339 ms | 25.9 s | 26.9 s | 63.7 s | 99.8 s | 5.93 s | 22.4 s | 6.09 s | 1284 MiB | 9.4 GiB |

- ビュー 100 (8 千行) くらいまでは、どの編集も 2-5 s。そのうち 1.1-1.2 sは 600 MB のバイナリーのリンクで、
  どのビルドも払う (下)。
- そこから先は、時間がクレートの大きさに沿う。ビュー 1000 では body の編集が 7 sで、型を変える編集 (field) や
  モジュールを足す編集 (view) はクレートを一から作るのの 66-87% かかる。3000 では新しいビューが 100 sで、
  app-cold の 115 sに近く、一番大きい rustc は 9.4 GiB を持つ。8 GiB のマシンならスワップする。
- `check` と失敗するビルドは速いまま (0.4-6 s): エディターへの応答で時間がかかっているのではない。
- no-op はどの大きさでも 0.25-0.34 s (cargo の 443 クレートのフィンガープリント)。

body の編集のどれだけがリンクか。リンカーとして、それが動かす `cc` を計るスクリプトを置いた (`-C linker=`。別の
実行なので、合計は上の中央値と少し違う):

| アプリ | body の編集 | リンク | 割合 |
|---|---:|---:|---:|
| ビュー 10 | 1.80 s | 1.11 s | 62% |
| ビュー 100 | 2.21 s | 1.20 s | 55% |
| ビュー 1000、一つのクレート | 7.56 s | 2.34 s | 31% |
| ビュー 1000、10 クレート | 4.49 s | 2.73 s | 61% |

(`CARGO_TARGET_<triple>_LINKER` で与えたリンカーは全クレートのフィンガープリントに入る: 設定すると 443 すべてを
作り直す。)

## ビューをクレートに分ける

同じアプリで、ビューを 100 ずつライブラリークレートに入れたもの (`--crates`):

| ビュー | クレート | app-cold | body | child | field | view | error | check | バイナリー | 編集のピーク RSS |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 1000 | 1 | 38.7 s | 7.05 s | 13.3 s | 25.6 s | 33.8 s | 1.83 s | 1.82 s | 841 MiB | 3.7-3.9 GiB |
| 1000 | 10 | 35.4 s | 5.22 s | 5.07 s | 6.05 s | 7.11 s | 566 ms | 567 ms | 1090 MiB | 5.4 GiB |
| 3000 | 1 | 115.2 s | 25.9 s | 26.9 s | 63.7 s | 99.8 s | 5.93 s | 6.09 s | 1284 MiB | 5.3-9.4 GiB |
| 3000 | 30 | 97.9 s | 9.84 s | 10.9 s | 12.7 s | 13.4 s | 694 ms | 1.50 s | 2088 MiB | 10.6-10.9 GiB |

- 編集は 7.5 千行のクレート一つを作り直すので、field と view の編集はビュー 1000 で 4-5 倍、3000 で 5-7 倍速い。
- 残るのはリンクで、それが伸びる: クレートごとに gpui のジェネリックな要素のメソッドを自分で実体化するので、
  バイナリーは 1.3 倍 / 1.6 倍大きく、ビュー 3000 の 2.1 GB をリンクするのに LLD は 10.9 GiB を持つ。ビュー 1000
  ではリンクが body の編集の 61% (上)。3000 では計っていないが、主にリンカーが読むものを小さくするデバッグ情報の
  削減で、body の編集が 9.8 sから 3.7 sになる (次の節)。

## デバッグ情報とリンカー

ビュー 10 とビュー 1000 のアプリ (一つのクレート) で、既定から三通りに変えたもの:

| プロファイル | cold | 10: body | 10: view | 10: ピーク RSS | 1000: app-cold | 1000: body | 1000: child | 1000: field | 1000: view | バイナリー (10 / 1000) |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 既定 (`debug = 2`、LLD) | 98.7 s | 2.02 s | 2.33 s | 2.7 GiB | 38.7 s | 7.05 s | 13.3 s | 25.6 s | 33.8 s | 599 / 841 MiB |
| デバッグ情報を減らす | 77.4 s | 1.34 s | 1.46 s | 1.0 GiB | 28.2 s | 5.88 s | 7.76 s | 15.4 s | 24.5 s | 116 / 224 MiB |
| mold | 93.1 s | 2.06 s | 2.51 s | 0.7 GiB | 42.3 s | 8.37 s | 12.9 s | 22.8 s | 33.9 s | 636 / 879 MiB |
| デバッグ情報を減らして mold | 70.9 s | 1.24 s | 1.46 s | 1.0 GiB | 30.6 s | 5.91 s | 8.20 s | 16.4 s | 24.8 s | 153 / 262 MiB |

デバッグ情報を減らすのは `[profile.dev] debug = "line-tables-only"` と `[profile.dev.package."*"] debug = false`
(バックトレースは行を保つ。デバッガーには変数が見えない)。mold は 2.30 (Ubuntu 24.04 のもの) で、
`-C link-arg=-fuse-ld=mold` で与えた。

- デバッグ情報を減らすと、どのビルドも速くなる: 小さいアプリの編集は 3 分の 1、大きいアプリの編集は 17% (body)
  から 42% (child)、cold のビルドは 21 s。リンカーのメモリーは 3 分の 1 で済む。
- mold は、rustc 1.100 が x86-64 Linux で既定でリンクに使う LLD 23 より速くない。小さいアプリでは LLD の 4 分の 1
  のメモリーで済む。デバッグ情報を減らすと二つは同じ。

二つを合わせたもの、デバッグ情報を減らし、ビュー 100 ずつのクレートに分けたもの:

| ビュー | クレート | app-cold | no-op | body | child | field | view | error | fix | check | バイナリー | ピーク RSS |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 1000 | 10 | 26.4 s | 296 ms | 2.95 s | 2.55 s | 2.94 s | 3.75 s | 482 ms | 2.13 s | 560 ms | 229 MiB | 1.6 GiB |
| 3000 | 30 | 42.7 s | 277 ms | 3.68 s | 3.73 s | 4.42 s | 5.51 s | 512 ms | 3.33 s | 613 ms | 459 MiB | 2.7 GiB |

- ビュー 3000 (22.5 万行) でも、どの編集も 3.3-5.5 s。一つのクレートと既定のプロファイルでは 22-100 sだった。
  ビルドに要るのは 9.4 GiB ではなく 2.7 GiB。アプリのクレートを作り直すのは 115 sではなく 43 s。
- (ビュー 1000 の 3 回の繰り返しの 1 回目の横で zustc のリリースビルドが動いていた。中央値はそのまま使い、その
  実行の cold のビルド 86.7 sは使っていない。)

## zago

zago はまだアプリをビルドできない。途中で、そのバグを四つ見つけて直した:

- **依存クレート自身のツールチェーンのファイル。** convert_case 0.10 (derive_more のビルド依存) には 1.83.0 を
  固定する `rust-toolchain.toml` がある。zago は各パッケージのディレクトリーで rustc を動かし、rustup の `rustc`
  プロキシはディレクトリーからツールチェーンを選ぶので、rustup が 1.83.0 をインストールし、それは 1.100.1 が書いた
  rlib を読めなかった (E0514)。cargo の下では、プロキシがツールチェーンの `bin` を PATH の先頭に置くので、どの rustc
  も cargo を始めたものになる。zago も今は同じことをする: `RUSTC` がなければ、自身のディレクトリーが選ぶ rustc の
  `<sysroot>/bin/rustc` を動かす (`crates/zago/src/build_script.rs`)。
- **モジュールで定義した標準マクロの名前。** rustc-demangle 0.1.28 は `mod v0` で `macro_rules! write` を定義し
  (そこで `write!` を禁じるため)、lib.rs は `mod v0;` の後で `write!` を呼ぶ。zustc はモジュールの定義をクレート全体
  のものとしていた: `cannot find macro write`。今は定義のスコープが rustc と同じ: そのモジュールの中 (`#[macro_use]
  mod` なら、その後も)、ルートではその場所の後、それ以外では標準のマクロ (`crates/syntax/src/macros.rs` の
  `rename_shadowed_macros`。`tests/probe/macro_shadow_std_scope.rs` は rustc の出力を出す)。これで backtrace、
  gpui_scheduler、gpui の他のクレートが check に届くようになった。
- **`$f:expr` としての、引数が複数のクロージャー。** tiny-skia 0.12 は `blend_fn!(clear, |_, _, _, _| ..)` を
  呼び、zustc はフラグメントをクロージャーの最初のコンマで終えていた: `no rules of blend_fn__zm0! matched this
  call`。オペランドが始まる所では、クロージャーの `|..|` を丸ごと渡すようにした。`||` は二つのトークンとして渡す
  ので、その二つ目の `|` を別のリストの始まりとは取らない (libm の `select_once! { init: || { .. }, call: |f:
  Func| .. }`。この修正の最初の形はこれを壊した)。`tests/probe/macro_expr_closure_params.rs` は rustc の出力を
  出す。
- **式である `cfg_select!` のアーム。** gpui_platform 0.3 は `cfg_select! { target_os = "macos" => Rc::new(..),
  .. }` でプラットフォームを選ぶ。波括弧のないアームで、rustc 1.100 は受け付け、zustc は受け付けなかった (`no rules
  of cfg_select! matched this call`)。アームは今は `pred => { .. }` か `pred => expr,` で、二つ以上のトークンの式は
  一つの式のまま: `2 * cfg_select! { _ => 1 + 2 }` は rustc と同じく 6 (`crates/syntax/src/cfg.rs` の
  `expand_select`。`tests/probe/cfg_select_expr_arms.rs`)。

型検査器の panic (`Some` のヴァリアントのない `Option<..>`、`p4_methods.rs`) が、グラフ全体の `zago check` を一度
止めた。今はエラーになる。その後の実行では起きなかった。

四つを直した後の、ビュー 10 のアプリの `zago check` (ワークスペースのテストの横で 27 分。最後の修正の前の実行は、
gpui_platform とアプリに届かず、単独で 18 分、平均 1.2 コア。同じグラフの `cargo check` は、ビルドスクリプトと
proc macro がビルド済みで 49 s):

| クレート | |
|---:|---|
| 415 | グラフにあるもの、とアプリ (zago はいくつかのクレートを複数のバージョンでビルドする: skrifa、read-fonts、fontdb、harfrust) |
| 0 | check されないもの。直す前は 6 (tiny-skia を展開できず、resvg、gpui、gpui_renderer_wgpu、gpui_platform_linux、gpui_platform、アプリがそれに依存する) |
| 271 | エラーなし |
| 94 | エラー: 864、下限 (zustc は関数をその最初のエラーまでしか検査しない) |
| 50 | 依存先のコードのエラーだけで、それはその依存先で報告済み (zago はエラーを一度だけ出す): 自身のソースにはない。gpui、そのプラットフォームとレンダラーのクレート、アプリ、tiny-skia、resvg、cosmic-text、wgpu、wgpu-core、wgpu-hal、wayland のクレートがここに入る |

つまり、gpui 自身の 10.4 万行にはエラーがない: zustc の検査器が止まる所は gpui の下にある。gpui の
ワークスペースのクレートでエラーがある四つは、それぞれ一つか二つ: gpui_scheduler (`cannot find type Drain`、slab
の中)、gpui_util (`no method as_array on type [u8]`)、http_client (`cannot infer type parameter K` が二つ)、
sum_tree (借用のエラー)。

エラーのある所:

| クレート | エラー | 大半 |
|---|---:|---|
| x11rb-protocol | 304 | 生成された列挙型での型の不一致 (300) |
| ash | 184 | `a pointer to an extern fn that takes or returns a struct by value is not supported` (171): Vulkan の関数テーブル |
| num-complex | 82 | マクロからの `cannot find value .. (unsupported path)` (70) (`usize::new`) |
| jiff | 38 | `the trait bound StdFmtWrite<&mut Formatter>: fmt::Write is not satisfied` (20) |
| accesskit_consumer | 26 | ライフタイムと借用のエラー (21) |
| zbus_utils、zvariant_utils | 31 | `format argument must be a string literal` |
| 他の 87 | 199 | |

種類別: 型の不一致 382 (28 クレート)、構造体を引数に取る extern fn のポインター 171 (1)、未対応のパス 79 (7)、
満たされないトレイト境界 29 (6)、ないメソッド 28 (18。gpui_util の `[u8]` の `as_array`、smol_str の `[u8]` の
`make_ascii_lowercase`)、未対応の SIMD の組み込み関数 7 (3: aes、moxcms、pathfinder_simd)。クレートの調査
([CRATES_SUPPORT.md](../../../CRATES_SUPPORT.md)) は crates.io の上位 273 クレートのうち 272 をビルドするが、GUI
のスタックはそのずっと先まで届く: 生成された FFI (ash、x11rb)、色管理 (moxcms)、テキストのシェーピングとフォント
(harfrust、skrifa)、画像。

空のターゲットディレクトリーからのビュー 10 のアプリの `zago build` (`python3 bench/gpui_bench.py --tools zago
--cold --sizes 10`) は、843 s 後に 94 の一つ sha1_smol で失敗する (`no method named eq found for (u32, &[u8])`)。
zago は 4.7 GiB、ターゲットディレクトリーは 1.7 GiB。直す前は 306 s 後に tiny-skia の展開で失敗していた。グラフが
ビルドできるまで、zago での編集のループは計れない。

## 残っていること

- zago: 上の 94 クレート、一番多く止めているものから (ash の extern fn のポインター、x11rb-protocol の生成された
  列挙型、num-complex のパス)、グラフ全体が check を通るまで。それからビルド。エラーごとの一覧は
  mizchi/zust#2066。
- cargo の下での大きな gpui アプリの編集のループは、zust がなくそうとしている二つで占められている: 型を編集した後の
  クレート全体の作り直しと、0.6-2 GB のバイナリーのリンク。zago が gpui をビルドできるようになれば、このベンチ
  マーク (`python3 bench/gpui_bench.py --tools cargo,zago`) がどこまで行くかを示す。
