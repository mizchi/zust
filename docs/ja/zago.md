# zago: Cargo のパッケージを zustc で

`zago` は、`cargo build` が rustc でビルドするように、Cargo のパッケージを zustc でビルドする。Cargo.toml と
Cargo.lock を読み、ソースを見つけ、cargo と同じように feature を有効にし、そのグラフを同じプロセスの中で zustc の
ワークスペースのビルドに渡す。`zago metadata` は `cargo metadata` の JSON を書く。計画と残り: mizchi/zust#28。

```bash
cargo install --path crates/zago
```

```bash
zago run
```

## コマンド

| コマンド | すること |
|---|---|
| `zago build` | マニフェストのパッケージ (仮想ワークスペースならすべてのメンバー) とその依存をビルドする |
| `zago check` | ビルドがコンパイルするすべてのクレートを検査し、それぞれのエラーを並べる (後述)。オブジェクトは書かない |
| `zago run [-- 引数]` | ビルドしてから、バイナリを実行する (いくつかあるときは `--bin` で選ぶ) |
| `zago test [フィルタ] [-- 引数]` | テストをビルドし、テストごとに別のプロセスで、すべてを同時に動かす (下で述べる) |
| `zago metadata` | パッケージのグラフを、`cargo metadata --format-version 1` が書く形で出す |
| `zago clean` | `target/zust` を消す |

オプション:
- `--manifest-path <Cargo.toml>`: パッケージ。なければ、今のディレクトリから上へ、いちばん近い Cargo.toml を使う。
- `-r` / `--release`: zustc の `-O`。
- `-F` / `--features a,b`、`--all-features`、`--no-default-features`。`dep/feat` は依存の feature を指す。
- `--target <triple>`: `x86_64-unknown-linux-gnu` (既定) か `wasm32-unknown-unknown`。
  - wasm32 では、bin ごとに 1 つの wasm モジュール `target/zust/wasm32-unknown-unknown/<profile>/<bin>.wasm` になる。
  - `zago run` は cargo と同じようにそれを動かす: `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER` のプログラム
    (空白で分ける) に、モジュールと引数を渡す。このリポジトリでは、ランナーは `node tests/wasm/run.mjs`。
  - ビルドスクリプトは、今までどおりホスト向けにビルドし、ホストで動かす。
- `--bin <名前>`、`-j <n>`、`--time` (zustc の時間)、`--no-cache`。
- `--build-script-compiler auto|zustc|rustc`: ビルドスクリプトを何でコンパイルするか (下に)。既定の `auto` は
  zustc を試し、だめなら rustc を使う。
- `-v`: zago が zustc に渡すワークスペースを、`zustc build` の形で出す。`target/zust/<profile>/zago-ws.txt` にも
  書くので、`zustc build` で同じビルドを繰り返せる。クレート名と実行ファイルの名前が違う bin (パッケージの lib と
  bin はパッケージの名前を共有するので、bin のクレートは `<名前>-bin` になる) には `exe=<名前>` が付く。クレートごとの、
  ビルドスクリプトが与える cfg と、`env!` の環境 (`CARGO_PKG_*`、`OUT_DIR`) もそこに付く (`cfg=`、`env=`)。名前を変えた
  依存も (`extern=common=crypto_common`)。
- `--filter-platform <triple>` (metadata)。
- `--locked` は Cargo.lock の作成や更新が必要ならエラーにする。`--offline` は Cargo のローカルキャッシュだけを使う。
  `--frozen` は両方を指定した場合と同じ。

出力は `target/zust/[<triple>/]<profile>/` に置き (`CARGO_TARGET_DIR` で `target` が変わる)、cargo 自身の出力とは
分ける。バイナリは `target/zust/debug/<名前>`。

## 読むもの

- **マニフェスト。**
  - `[package]`。ワークスペースのメンバーが受け継ぐフィールド (`version.workspace = true` など) も。
  - `[lib]` と `[[bin]]`、それに Cargo が自分で見つけるターゲット: `src/lib.rs` (`autolib = false` でなければ)、
    `src/main.rs`、`src/bin/*.rs`、`src/bin/*/main.rs` (`autobins = false` でなければ)。
  - bin の `required-features`: それが無効な間は、既定のビルドはその bin を入れず、名前で求めると何が足りないかを
    言う。`default-run` は `zago run` の bin を選ぶ。
  - 3 種類の依存。`[target.'cfg(..)']` の下のものも。名前の変更、`optional`、`default-features`、`features` も。
  - `[features]` と `[workspace]`:
    - `*` のグロブを使えるメンバー。ディレクトリごとに 1 つ;
    - ワークスペースのディレクトリの中の path の依存。cargo と同じく、並べなくてもメンバーになる;
    - `exclude`、`default-members`、`[workspace.dependencies]`;
    - メンバー自身の Cargo.toml を渡したとき (`--manifest-path`) も、メンバーが受け継ぐフィールド;
    - コマンドが扱うパッケージ: メンバー自身のマニフェストはそのメンバーを選び、ワークスペースの根のマニフェストは
      `default-members` (グロブも)、なければ根のパッケージ、それもなければすべてのメンバーを選ぶ。`--features` と
      `default-run` はその選んだものに効く。
  - TOML のパーサは zago 自身のもの (`crates/zago/src/toml.rs`)。
- **Cargo.lock** (バージョン 1 から 4)。初回の `build`、`run`、`check`、`test` で lock がなければ、
  PATH 上の Cargo で `cargo generate-lockfile` を実行する。lock にあるパッケージで新しい依存を満たせば
  zago が依存関係を書き足す。必要なパッケージやメンバーがなければ `cargo fetch` で lock を更新する。
- **ソース。**
  - ワークスペースのメンバーと path の依存。
  - `$CARGO_HOME/registry/src` にある crates.io のパッケージ (`cargo fetch` がそこに置く)。
  - ダウンロードされていないパッケージ (別のプラットフォームのもの) は、cargo の index のキャッシュ
    (`registry/index/*/.cache`) から、その依存と feature を読む。`metadata` にはそれで足りる。ビルドにソースが必要なら
    `cargo fetch` を実行してグラフを読み直す。実行する Cargo コマンドは標準エラーに表示する。
    Cargo が見つからなければ必要なコマンドをエラーに示す。

## feature の有効にし方は cargo と同じ

- **`zago build`** は cargo の feature のリゾルバ (resolver 2 と 3) の規則を使う。ビルドに使うのはこれである:
  - ホスト向けにビルドするパッケージ (ビルド用の依存、proc macro、それらが使うもの) は、自分の feature の組を持つ;
  - dev-dependencies は入れない;
  - `[target.'cfg(..)']` の依存は、それがある側のプラットフォームで確かめる;
  - 弱い `dep?/feat` は、ほかの何かが `dep` を有効にするまで待つ。
- **`zago metadata`** は `cargo metadata` が出すものを出す。それは cargo の依存のリゾルバから来る:
  - パッケージごとに feature の組は 1 つで、すべての種類、すべてのプラットフォームにわたる;
  - 弱い `dep?/feat` も、`dep` をグラフに入れる;
  - `--filter-platform` はどの辺を見せるかを選ぶだけである。辺は、その宣言のどれかが当てはまれば見せ、その
    `dep_kinds` にはすべての宣言を並べる。
- **どちらでも:**
  - `x/f` は依存 `x` を有効にし、`x` が optional なら、`x` という名前の feature があればそれも有効にする;
  - どの feature も `dep:` で名指ししない optional の依存には、その名前の暗黙の feature がある。

`crates/zago/tests/zago.rs` は、テストのパッケージと、cratebench/ui の dioxus と leptos のアプリ (344 と 180 の
パッケージ。wasm32 と x86-64 Linux の `--filter-platform` でも) について、`zago metadata` と `cargo metadata` が同じ
グラフを出すことを確かめる。dioxus では、zago は 39 ms、cargo は 320 ms かかる。

## ビルドスクリプト

パッケージの `build.rs` は、cargo と同じく、そのクレートをビルドする前に実行する:

- **コンパイル。** ホスト向けのバイナリで、パッケージのビルド用の依存を使う。
  - `auto` (既定): zustc が、ビルド用の依存とスクリプトを 1 つの zustc のワークスペースとしてビルドする。zustc が
    できないとき (zustc にない std の関数、proc-macro のビルド用の依存) は、代わりに rustc がビルドする: ビルド用の
    依存を rlib に (proc macro は dylib に) してから、スクリプトを。
  - `-v` は、どちらがスクリプトをビルドしたか、zustc がなぜできなかったかを出す。zago はソースが変わるまでその
    選択を覚えておく。
- **実行。** パッケージのディレクトリで、cargo が設定する変数を付けて実行する:
  - `OUT_DIR`、`TARGET`、`HOST`、`NUM_JOBS`、`OPT_LEVEL`、`DEBUG`、`PROFILE`;
  - `CARGO_MANIFEST_DIR`、`CARGO_MANIFEST_PATH`、`CARGO_MANIFEST_LINKS`、`CARGO_PKG_*`;
  - `CARGO_FEATURE_<名前>` と `CARGO_CFG_<キー>` (ターゲットの rustc の値);
  - `RUSTC`、`RUSTDOC`、`CARGO`、`CARGO_ENCODED_RUSTFLAGS`;
  - 依存する `links` のパッケージからの `DEP_<LINKS>_<キー>`。

  `RUSTC` は本物の rustc なので、スクリプトの試しのコンパイルと版の確認は、cargo のときと同じものを見る。
- **出力** (`cargo:` と `cargo::` の形):
  - `rustc-cfg` と `rustc-env` は、パッケージのクレートに渡す;
  - `warning` は出し、`error` はビルドを止める;
  - `metadata` (古い形では、ほかのキーすべて) は、依存する側のスクリプトに `DEP_<LINKS>_<キー>` として渡す;
  - ネイティブビルドでは `rustc-link-lib` のライブラリ名を、指定なし、`static=`、`dylib=` の各形式で受け付ける。
    `rustc-link-search` のディレクトリから探し、見つからなければシステムのリンカーに渡す。未対応の指示は警告する。
- **もう一度実行するとき。** 出力は `target/zust/<profile>/build/<パッケージ>-<ハッシュ>/run` に取っておく。スクリプトが
  変わったとき、cargo の変数が変わったとき、`rerun-if-changed` / `rerun-if-env-changed` が名指しするファイルか変数が
  変わったときに、もう一度実行する。どちらも出さないスクリプトは、cargo と同じく、パッケージのどれかのファイルが
  変わったときに実行する。
  - 実行している間に依存するファイルが変わったとき (消えたときも: ディレクトリの時刻でわかる)、ディレクトリが
    読めなかったとき、名指しするファイルがないとき (cargo はそういうスクリプトを毎回実行する) は、その結果を
    取っておかない。
  - スクリプトをもう一度実行する前に、前の結果を消す。なので、失敗した実行が使い回せるものを残すことはない。
  - ターゲットディレクトリを共有する 2 つの zago のプロセスは、cargo と同じく順に動く: ビルドは最初のビルド
    スクリプトから最後のクレートのコンパイルまでそのディレクトリをロックするので、スクリプトが書いた `OUT_DIR` が
    そのままクレートの読むものになる。
- **rustc のビルド** (ホスト向けのライブラリとスクリプト) は、rustc (`rustc -vV`)、ソース、依存の成果物、それらの
  ビルドスクリプトが `OUT_DIR` に書いたファイルが同じ間は取っておく。
  - ホスト向けのライブラリには、何からビルドしたかのハッシュで名前を付ける: パッケージ、features、依存を何から
    ビルドしたか、ビルドスクリプトが返したもの、`OUT_DIR` の中身。target ディレクトリのものは何も入れない: 新しい
    target ディレクトリでも、別のプロジェクトでも、registry のパッケージは同じ名前に、rustc は同じコマンドになる。
    rustc には `--remap-path-prefix=<target ディレクトリ>=/zago-target` を渡すので、ライブラリのファイルも同じになる
    (でなければ、`OUT_DIR` のファイルの `include!` が target ディレクトリのパスを埋め込む)。だからストア (下) と
    rustc の前に置いたコンパイラキャッシュが効く。zago は cargo と同じく `RUSTC_WRAPPER` (ワークスペースの
    メンバーには `RUSTC_WORKSPACE_WRAPPER` も) を通して rustc を実行する: `RUSTC_WRAPPER=kache`
    ([kache](https://github.com/kunobi-ninja/kache)) か `sccache` にすると、serde (derive) と thiserror を使うプロジェクトのコールドビルドは
    8.9 秒から 3.1 秒になる ([測定](reports/2026-12-06-02-shared-store-design.md))。

どのクレートも、`env!` / `option_env!` のために cargo の変数を受け取る: `CARGO_PKG_*`、`CARGO_MANIFEST_DIR`、
`CARGO_CRATE_NAME`、bin なら `CARGO_BIN_NAME`。`OUT_DIR` とスクリプトの `rustc-env` はその上に加わる。

## proc-macro の依存

Linux x86-64 のデバッグビルドでは、既定で [zustc の worker](#zustc-の-proc-macro-worker) を使う。
ツールチェインのサーバーを使う場合は、rustc が proc-macro の依存を dylib に、その依存を rlib にビルドする。
それらのビルドスクリプトが先に走り、ビルドしたものはビルドスクリプトのホスト用ライブラリと同じように取っておく。
zustc には、そのクレートを、その名前のスタブのライブラリと、横に置いた dylib として渡す (ワークスペースのファイルの
`pm=PATH`)。ツールチェインの proc-macro サーバ (rustc の sysroot の `libexec/rust-analyzer-proc-macro-srv`。`rustc`
コンポーネントに入っている) が dylib を読み込み、使っているところを 1 つずつ展開する:
- **何が「使っているところ」か。** zustc は名前で見つける。前に zago の検査が見つけていたのと同じ:
  - 属性マクロ: `#[wasm_bindgen]`、`#[wasm_bindgen_macro::wasm_bindgen(..)]`、または `use` で取り込んだ名前
    (名前を変えたものも);
  - derive: `#[derive(.., Describe)]`。言語の derive と同じ名前のものは、std の外からその名前を取り込んでいるとき
    だけ数える;
  - 関数のようなマクロ: `pm::html!(..)`。アイテム・文・式のどの位置でもよい。その出力は、`macro_rules!` の呼び出しを
    展開したものと同じところに置く。
  - 数えるのは、そのクレートからたどり着く proc-macro のクレートだけ: 依存、またはそのライブラリが再エクスポート
    するもの。std やツールへのパス (`#[rustfmt::skip]`) は、proc macro のものではない。
  - **どのクレートのものか。** パスは、それが始まるクレートのマクロ: `pm::make!()`、またはライブラリ `re` が
    再エクスポートしているなら `re::make!()` (その `pub use`。名前の変更やグロブも)。そうしたパスは、
    `macro_rules! make` があっても proc macro のもので、`stringify!(..)` の中では書いたまま残す。`use` で取り込んだ
    名前は (波括弧の中でも)、その `use` が始まるクレートのマクロ。`use` はクレートごとに 1 つの表なので、2 つの
    モジュールが別々のクレートのマクロを同じ名前で取り込むと、区別しない。
- **マクロが受け取るもの。**
  - アイテムのトークン。cfg は評価済みで、doc コメントは `#[doc = ".."]` になっている。
  - そのクレートのコンパイル時の環境 (`CARGO_PKG_*`)。`CARGO_MANIFEST_DIR` をカレントディレクトリにする。
  - 属性マクロのアイテムには、その属性を含めない。derive のアイテムには、その `#[derive]` を含めず、アイテムは
    ほかの derive を持ったまま残る。
- **出力はもう一度読む**。なので、出力が使うマクロも順に展開する (rustc と同じく外側から)。マクロの呼び出しの引数は、
  その呼び出しを展開するまで読まない。
- **キャッシュ。** 展開したものは、そのクレートのほかの前処理と一緒に取っておく。dylib をビルドし直したら、展開も
  やり直す。
- **まだのもの。**
  - span はどれも呼び出したところのもの。zustc は proc macro の出力の衛生性 (hygiene) を持たず、展開したものの中の
    エラーは使っているところを指す。
  - ビルドスクリプトのビルド用の依存に proc macro があるもの: そのスクリプトは rustc がビルドする。

rustc 経路でサーバーがないとき (`ZUSTC_PROC_MACRO_SRV` が空で設定されている、またはツールチェインにない) は、proc-macro の依存は
その名前のスタブのライブラリだけになる。なので、それを再エクスポートするだけのクレートはビルドできる
(`pub use thiserror_impl::*;` や、serde の `derive` feature)。zustc は知らない属性を黙って捨てるので、そのときは
proc macro を使うと、何もビルドする前にエラーになる:
- ビルドのどれかのクレートが、スタブの derive (`#[derive(thiserror::Error)]`) か属性マクロ (`#[wasm_bindgen]`。
  名前を変えたもの `use wasm_bindgen::prelude::wasm_bindgen as wb;` も) を使っていれば、#29 を示すエラーになる。
  - それぞれのクレートは zustc が読むとおりに読む: そのモジュールの木のファイルを、その feature と cfg で。なので、
    たどり着かないファイルの中、無効な cfg の下、呼ばれもエクスポートもされない `macro_rules!` の本体で使っている
    ものは数えない。
  - proc-macro のクレートのルートは、その feature で読む。なので、`#[cfg_attr(feature = "x", proc_macro_attribute)]`
    は、その feature が有効なら数える;
- 関数のようなマクロ (`html!(..)`) は、#29 を示す `compile_error!` に展開する。

### zustc の proc-macro worker

Linux x86-64 のデバッグビルドでは、proc-macro の依存に zustc の worker を使う。
worker のビルドに失敗し、ツールチェインに proc-macro サーバーがあれば、その依存を rustc でビルドする。
リリースビルドとほかのホストでは、ツールチェインのサーバーを使う。
`ZUST_STORE` を有効にした場合も、サーバーがあれば使う。プロジェクト間でキャッシュ済みのホストライブラリを再利用できる。
明示的に選ぶには `--proc-macro-compiler rustc`、Linux x86-64 で zustc に限定するには
`--proc-macro-compiler zustc` を指定する。

zago は proc-macro パッケージとホスト用の依存を zustc のワークスペースでビルドし、最初の展開時に worker を起動する。
ホスト側の feature、依存の別名、ビルドスクリプトの出力は通常経路と同じ処理で扱う。
スクリプトのコンパイラは `--build-script-compiler` で選べる。
ホスト用ライブラリの依存にある proc macro も worker で実行する。

worker は呼び出し位置の span を持つトークン木を受け取る。属性マクロには引数と対象アイテムを別々の
ストリームで渡せる。worker は入力から返されたトークンか、`TokenStream::from_str` で作った生成ソースを
テキストに変換する。worker のホスト依存では `proc-macro2` の
フォールバックのパーサーとフォーマッターを使い、テキストで受け渡す。
計測にはホスト側のビルド、worker の起動、転送、マクロの実行、
出力の変換が含まれる。

統合テストの derive は `proc-macro2` 1.0.107、`syn` 3.0.10、`quote` 1.0.47 を使う。
`syn` が入力を読み、`quote!` で識別子を差し込んで worker から生成コードを返す。
ツールチェーンのサーバーを無効にしても、アプリの出力は Cargo でビルドした場合と一致する。
テストでは `--build-script-compiler zustc` を使う。`proc-macro2` のビルドスクリプトも zustc で
ビルドするが、スクリプト自身の機能検出では rustc を呼び出す。 [worker のテスト](../../crates/zago/tests/zago.rs)

`displaydoc` 0.2.7 は、ユニット構造体とフィールドをメッセージに差し込むタプル構造体で動く。
各 derive は個別に実行し、実行ファイルの出力を Cargo と比較する。両方を同じモジュールに置くと、
生成した補助トレイトのスコープを分けられず、zago のどちらの経路でも失敗する。

`thiserror-impl` 2.0.21 の worker は、ユニット構造体と、フィールドを位置や名前でメッセージに
差し込む構造体や enum を展開できる。ツールチェーンのサーバーを無効にしても実行結果は Cargo と一致し、
同じ設定でリアルワールドの `errors` ベンチマークも期待どおりの出力になる。
zustc でビルドした `serde_derive` 1.0.229 の worker は、リアルワールドの `derive` ベンチマークで
`Serialize` と `Deserialize` をそれぞれ 26 回展開する。ツールチェーンの proc-macro サーバーを
無効にしても、JSON の往復変換や不正入力の拒否を含む実行結果が、ベンチマークの期待値と一致する。
`yoke-derive` 0.8.4 は、借用フィールドを持つ構造体の `Yokeable` を展開できる。
ツールチェーンのサーバーを無効にしても、実行結果は Cargo と一致する。
`icu_normalizer` 2.4.0 の調査構成も、`yoke-derive` を worker で実行し、
`displaydoc` など他の crate にはツールチェーンのサーバーを使う設定でビルドできる。

2026-12-07 の最初の実験では、依存のない `Describe` のテストを Apple Silicon 上の Colima の
Linux x86-64 コンテナ（Rosetta）で実行した。`zago build --offline --time -j 1` の実時間を、
経路を交互に切り替えながら各 5 回測った中央値を示す。初回は毎回新しい target ディレクトリを使い、
共有ストアを無効にした。

| 条件 | ツールチェーンのサーバー | zustc の worker |
| --- | ---: | ---: |
| 空の target | 1,584 ms | 716 ms |
| 変更なし | 218 ms | 35 ms |
| derive の入力の外を編集 | 697 ms | 322 ms |
| derive の入力を編集 | 653 ms | 333 ms |

変更なしのビルドでは worker の実行ファイルを再利用し、展開は 0 回。展開キャッシュはクレート単位なので、
どちらの編集でも二つの derive を再展開する。これらの実時間はツールの起動を含む。この環境で
`rustc --print sysroot` 単体は 114 ms だった（5 回の中央値）。

`syn` と `quote` を使う derive も同じ環境で測った。共有ストアを無効にし、初回は毎回新しい target
ディレクトリを使って、経路を交互に各 3 回測った中央値を示す。編集では生成されたメソッドの呼び出し側だけを変更した。

| 条件 | ツールチェーンのサーバー | zustc の worker |
| --- | ---: | ---: |
| 空の target | 8,796 ms | 5,839 ms |
| 変更なし | 258 ms | 174 ms |
| derive の入力の外を編集 | 697 ms | 446 ms |

## クレートの再ビルド: 依存の本体を外す

クレートのビルドは依存のインターフェースを丸ごと読みますが、コンパイルするのは呼ぶ総称の fn だけです。ビルドのたびに
zustc は、コンパイルしたどの fn も呼ばず参照もしなかった依存の fn を `<crate>.bodies`（ターゲットディレクトリの、
クレートのオブジェクトの隣）に記録します。そのクレートの次のビルドは、テキストの前処理前にその本体を型エラーになる
`0u8()` に置き換えます。後のすべての段が読む量が減ります。realworld のアプリでは、依存を
変えずにアプリの `main.rs` を編集したビルドで、アプリのクレートが 20–24% 速くなります（derive 1393 → 1116 ms、
service 6114 → 4655 ms、async 2644 → 2085 ms。[計測](https://github.com/mizchi/zust/issues/1287)）。

- 外した本体が必要になるとビルドが失敗します。編集が、それまで呼んでいなかった fn を呼んだときです。そのクレートは
  すべての本体で作り直されます。クレート自身のコードのエラーは、作り直さずに最初のビルドから出します。外した本体は
  コンパイルされないので、すべての本体でのビルドと同じエラーです。ほかのエラーは、すべての本体でのビルドのものです。
  外れたときの代償は失敗した試みと、
  キーが変わった fn を次のビルドがコンパイルし直す分です（derive: 2 回のビルドで合わせて約 3 秒）。
- 記録にかかわらず残すもの: `const fn` の本体、`impl Trait` を返す fn（型の中にあっても）の本体、転送の impl
  （`impl .. for &T`、`&mut T`、`Box<T>`）の fn の本体。zust はこれらをコンパイルせずに読みます。コンパイルされずに
  ビルドを失敗させた本体は、それ以降残します。
- 依存の場所は、記録したときと同じインターフェースのテキストの間だけ有効です（記録はその fingerprint を持ちます）。
  テキストが同じ間、外す本体の集合は縮むだけなので、fn のキャッシュのキーは前のビルドのままです。
- `ZUSTC_DROP_BODIES=0` で無効になります。`--no-cache` のビルドは使いません。

## プロジェクトが共有するストア

`ZUST_STORE=1` (か `ZUST_STORE=<ディレクトリ>`) にすると、registry のパッケージのクレートをプロジェクトと target
ディレクトリの間で共有する: ビルドはそれぞれのオブジェクトと展開を `$XDG_CACHE_HOME/zust/store`
(`~/.cache/zust/store`) に置き、同じクレートが要る別のプロジェクトのビルドは、展開とコンパイルの代わりにそこから
取る (`--time` は `from the store` と出す)。registry のパッケージの rustc のホスト向けライブラリ (proc macro、
ビルドスクリプトの依存) も、名前のハッシュでそこに置く (`--time` は `from the store (rustc)`)。ただし、target
ディレクトリのパスを値として持ちうるものは置かない: ソースが同じ文の `include!` の外で `OUT_DIR` を書くもの、
ビルドスクリプトが target ディレクトリを含む `rustc-env` を返すもの。既定では使わない。

- キーはクレートの指紋: zustc (バイナリの大きさと時刻)、設定、クレートのテキスト、features、cfg、環境、proc macro
  (rustc が何からビルドしたかで)、依存のインタフェース。プロジェクトのものは何も入れない: `OUT_DIR` と
  `CARGO_MANIFEST_DIR` が効くのは、クレートか依存がテキストでその名前を書くときだけで (`OUT_DIR` のファイルの
  `include!` は、すでにテキストに展開されている)、proc macro のスタブのパスは target ディレクトリからの相対で取る。
- 取るときに、ファイルをそれぞれハッシュと照らす。合わないものがあればそのエントリは外れとし、エントリを消す。
  ファイルはコピーし、リンクしない。ストアのディレクトリは `0700`。
- ストアは予算 `ZUST_STORE_MAX` (既定は 2G) に収める: エントリを足したビルドは、収まるまで、最も長く使われていない
  ものを消す。`zago store stats` は大きさを出し、`zago store gc [--max <大きさ>]` は削る。
- 共有しないもの: ワークスペース自身のクレートと path のパッケージ (panic のメッセージがそのファイルを名指す)、
  proc macro のスタブ、関数ごとの編集用キャッシュ (`<crate>.cache`)。
- 別のプロジェクトがビルドした serde (derive) と thiserror を使うプロジェクトのコールドビルドは、ストアだけで
  8.3–9.1 秒から 2.8–3.1 秒になる。残りはおもにビルドスクリプトで、これはプロジェクトごとにビルドして実行する
  ([設計と測定](reports/2026-12-06-02-shared-store-design.md))。

## 検査

`zago check` は、`zago build` と同じくクレートを用意し (ビルドスクリプトと proc macro は走る)、それから依存の順に
各クレートを型検査して、コンパイルする代わりにそのエラーを 1 行ずつ出す:

```text
error: crate `util`: /path/to/util/src/lib.rs:5:5: mismatched types: expected `u32`, found `&str`
error: crate `util`: /path/to/util/src/lib.rs:11:5: mismatched types: expected `bool`, found `u8`
error: crate `app`: src/main.rs:3:21: mismatched types: expected `String`, found `i32`
error: 3 errors in 2 crates
```

- ビルドはクレートの最初のエラーで止まる。検査は続ける: どの fn の本体も検査してそれぞれのエラーを並べ、クレートの
  エラーはそれに依存するクレートを止めない (クレートは依存のオブジェクトではなくソースを使う)。
- 依存の行のエラー (このクレートの型でのその generic fn のインスタンス) は、依存のファイルに、それを見つけた最初の
  クレートの下に 1 度だけ出す。
- 本体より前の解析のエラー (アイテムのシグネチャで解決しない名前、形の崩れたアイテム) は、`zustc check` と同じく、
  いまもそのクレートのただ 1 つのエラーである。
- ソースが読めないか展開できないクレート (どの規則にも合わない `macro_rules!` の呼び出し、読み込めない proc macro)
  は、そのエラーを持つ。それを使うクレートは検査しない: それを検査するためのそのインタフェースがない。zago はそう
  言い (``warning: crate `app` not checked: its dependency `util` could not be read or expanded``)、ほかのクレートを
  検査する。ビルドスクリプトが失敗するクレート、ビルドできない proc-macro のクレート、proc-macro サーバなしで
  スタブのマクロを使うクレートも同じである。
- オブジェクトは書かず、ビルドのオブジェクトがあってもクレートを新しいとはみなさない。エラーのなかったクレートには、
  検査したものを残す: フィンガープリント (`<name>.chk`。ビルドの `<name>.fp` と同じく、クレートのソース、設定、依存の
  インタフェース) と、検査した関数ごとの印 (`<name>.check-cache`。ビルドの `<name>.cache` は読むが書かない)。次の
  検査は、フィンガープリントが同じクレートを飛ばし (`--time` では `fresh (checked)`)、ほかのクレートでは変わった
  関数だけを検査する。エラーのあるクレートは毎回検査し直す。クレートは 1 つずつ順に検査する (ビルドは古いクレートを
  一度にコンパイルする)。

### エディタから

`Session::check_workspace_with` は、エディタ (zust-analyzer) が使う検査である。引数が 2 つ増える:

- `only`: 検査して報告するクレート。それ以外も、それらのクレートが使うインタフェースのために読み込んで展開する。依存
  自身の本体は検査しない: 依存が 2 つある小さなクレートで、検査は 135 ms から 60 ms になった。
- `overlay`: それらのファイルの代わりに読む (パス, テキスト) の組。まだ保存していない文書である。overlay にある
  モジュールのファイルも、`include!` や `include_str!` が読むファイルも、そこから読む。

呼び出しの間で保持する 1 つの Session では、編集で変わらなかった関数は検査し直さない。

### ライブラリとして

zago はライブラリでもある (`zago::resolve`、`zago::compile`)。`backends` feature は既定で有効で、zustc のバイナリと
同じく、ネイティブコードの Cranelift と、ターゲット `wasm32-unknown-unknown` を持つ。feature なし
(`default-features = false`) のライブラリは Cranelift をリンクしない。ネイティブコードはビルドスクリプトも含めて
zust-core が持つバックエンドの minclif でビルドし、wasm32 は持たない。zago のバイナリは feature を必要とする。

## テスト

`zago test` は libtest ではなく nextest の方式で動く (mizchi/zust#96)。選んだパッケージのテストのクレートをビルドする:
lib の単体テスト、各 bin の単体テスト、各結合テスト (`[[test]]`、`tests/*.rs`、`tests/*/main.rs`) を、dev-dependencies
込みで。各実行ファイルのテストを列挙し、テストごとに別のプロセスで、コアに分けて同時に動かす。

```bash
zago test
```

```bash
zago test --lib parse -- --include-ignored
```

- テストのクレートは (後述の `harness = false` のものを除き) どれも `zustc --test` でビルドする。`#[cfg(test)]` のアイテムを残し、`#[test]` の関数を集め (`macro_rules!` が作るものも:
  展開したソースから集める)、
  ハーネスの `main` を足す (クレート自身の `main` は呼ばれない)。ハーネスがするのは、テストの列挙と、名前を
  指定されたテストを 1 つ動かすことだけ:
  - panic は 101 で終わり、`Err` を返す `Result` のテストは 1 で終わる。
  - `#[should_panic]` のテストは子プロセスで動かし、その終了コードと stderr から、`expected` の文字列で panic
    したかを見る。

  なので、コンパイルしたプログラムに `catch_unwind` もスレッドも出力の捕捉もいらない。コマンドラインは libtest のもの
  (`--list --format terse`、`--exact`、`--ignored`、`--include-ignored`、`--skip`、フィルタ) なので、cargo-nextest も
  これらの実行ファイルを動かせる。実行ファイルを引数なしで直接動かすと、テストを 1 つずつ順に、それぞれ子プロセスで
  動かし、libtest の形で報告する。
- テストは、プロセスが 0 で終われば通ったものとする。ランナーは libtest のコマンドラインで話すので、
  `cargo test --no-run` がビルドする実行ファイルも動かせる。テストは 2 つの実行の結果を比べる
  (`crates/zago/tests/zago.rs`)。
- `cratebench/test.py` は、cratebench のクレート自身のテスト (上流のリポジトリのもの) を `zago test` と
  `cargo test` で動かし、テストごとに比べる。CI は一致したクレート (`cratebench/test_passing.txt`) を確かめる。
  `cratebench/test_result.md` にはすべてのクレートの結果があり、zago がまだビルドできないものは最初のエラーを載せる。
- テストは cargo と同じく、パッケージのディレクトリで動く。結合テストは、パッケージのバイナリを
  `CARGO_BIN_EXE_<name>` で見つける。
- 出力: テストが終わるたびに 1 行 (`PASS [ 0.012s] (3/9) pkg (lib) tests::adds`、または `FAIL`・`TIMEOUT`・`SIGNAL`)。
  失敗したものはその後に stdout と stderr を出す。最後にまとめを出す。テストが失敗したら終了コードは 101。
- 長いテストから始める。順番は `target/zust/<profile>/test-times` に残した前回の時間で決める。長いテストが最後に
  始まると、終わりにそれだけが残って動くことになる。
- オプション:
  - `--lib`、`--bin <name>`、`--bins`、`--tests`、`--test <name>` でターゲットを選ぶ: それだけをビルドする
    (`CARGO_BIN_EXE_` のために bin も)。
  - `--no-run` はビルドして、実行ファイルを並べるだけ。
  - `--fail-fast` は、失敗の後に新しいテストを始めない (既定ではすべてのテストを動かす。`--no-fail-fast` も受け付ける)。
- `--` の後: `<filter>`、`--exact`、`--skip <s>`、`--ignored`、`--include-ignored`、`--list`、`--test-threads <n>`
  (既定はコアの数)。`--nocapture` と `--show-output` も受け付ける: 失敗したテストの出力は必ず出す。
- 60 秒たっても動いているテストには `SLOW` と出し、300 秒たっても動いているものは止めて失敗にする
  (`ZAGO_TEST_SLOW`、`ZAGO_TEST_TIMEOUT`。秒で)。
- ターゲットの `test = false` は、そのテストを外す (cargo と同じく、名前で選んだとき (`--lib`、`--bin x`、`--test x`) は
  動かす)。`harness = false` のターゲットはハーネスなしでビルドし (自分の `main`。cargo と同じく `cfg(test)` は付ける)、
  ターゲットの名前の 1 つのテストとして動かす: 0 で終われば通る。`zago metadata` は結合テストを
  cargo と同じく並べる。
- `--target wasm32-unknown-unknown`: テストのクレートはどれも wasm のモジュールになり、各テストを
  `$CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER <module> <name> --exact` で動かす (このリポジトリではランナーは
  `node tests/wasm/run.mjs`)。モジュールは子プロセスを起こせないので、`#[should_panic]` のテストはモジュールの中で動き、
  ランナーがその終了コード (101) と panic のメッセージを確かめる。そこでは算術の検査はメッセージなしで trap するので、
  `expected` はそれに合わない。
- `zago test` はライブラリのドキュメントにある Rust のコードブロックも実行する。doc テストだけを実行するには
  `zago test --doc` を使う。無効にするには `[lib]` に `doctest = false` を指定する。
  `src/lib.rs - example (line 3)` のような名前で絞り込める。edition 2024 でまとめてビルドできる例は
  1 つの実行ファイルにし、実行時には例ごとにプロセスを分ける。
- ベンチマークは未対応。

## まだのもの (mizchi/zust#28)

- **依存のライブラリと同じ名前のモジュール:** bin やテストのクレートのトップレベルのモジュールが依存のライブラリと同じ
  名前のとき (spin の単体テストの `mod lock_api` とライブラリ lock_api)、両者を区別しない: クレートのモジュールと
  ライブラリは 1 つの名前空間にある。(1 つのライブラリの 2 つの版は mizchi/zust#1005 から、proc macro も
  mizchi/zust#1562 からビルドできる。名前を変えた依存 `common = { package = "crypto-common" }` は、それを使うクレートの
  中でだけその名前のライブラリになる: ワークスペースのファイルの `extern=`。rustc の `--extern common=..` と同じ。)
- **ほかのソース:** git の依存、ほかのレジストリ、ソースの置き換え。
- **`[patch]`、自前のリゾルバ、`doc` はない。** zago は `[patch]` を読まない。`[patch]` でパスに置き換えたパッケージは、そのディレクトリへの
  パス依存を先に読んでいた場合にだけ見つかり、それ以外はエラーになる ("no directory for the path package")。
