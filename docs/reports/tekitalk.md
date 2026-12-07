# 自作 rustc チャレンジ

登壇メモ。crate 調査は 2026-12-07 の `7d24baa`、UI テストは同日の `fdaff629`。性能比較は計測条件をそれぞれ添えた。

> Rust の編集後のビルドを速くしたくて、自分用のコンパイラを書いた。自分自身をビルドできるようになり、人気 crate の調査では 273 構成中 229 構成が通るところまで来た。次に困ったのは、何を直せば本当に rustc の代わりに使えるのか、毎回自分で考えて指示することだった。

## なぜ作ったか。最初のプロトタイプ

最初の `exrustc` は、Cranelift を使う開発ビルド向けの Rust サブセットコンパイラだった。変更した関数の機械語だけ作り直し、オブジェクトが同じならリンクも省く。追っていたのは、再ビルド時間、ピークメモリ、キャッシュ容量、生成バイナリのサイズ。初期版からサンプルを rustc でもビルドして実行結果を比べ、サイズに上限を置いた。 [初期 README](https://github.com/mizchi/zust/blob/1c6db3178/README.md) · [blaze・relax・wild の設計メモ](../ja/reports/2026-11-14-01-blaze-relax-wild-survey.md)

11/15 に自分の lexer をコンパイルし、11/16 には自分自身をコンパイルし直して同じ成果物が出るところまで進んだ。11/18 に rustc 自身の `tests/ui` を導入し、11/26（UTC）から crates.io の人気 crate を継続計測した。現在の主対象は Linux x86-64 で、Cargo パッケージは `zago` でビルドする。 [セルフホストのコミット](https://github.com/mizchi/zust/commit/9275b8d36) · [UI テストの導入](../ja/reports/2026-11-18-07-rustc-ui-tests.md) · [zago の構成](../zago.md)

## 現状。crate のビルド率は 13.9% から 83.9%

| 計測日（UTC） | ビルド成功 | 成功率 |
| --- | ---: | ---: |
| 11/26 初回 | 38 / 273 | 13.9% |
| 11/29 | 59 / 273 | 21.6% |
| 12/02 | 105 / 273 | 38.5% |
| 12/05 | 144 / 273 | 52.7% |
| 12/06 | 204 / 273 | 74.7% |
| 12/07 05:38（`64ed848`） | 220 / 273 | 80.6% |
| 12/07 10:12（`18a8fc6`） | 228 / 273 | 83.5% |
| 12/07 10:39（`7d24baa`） | **229 / 273** | **83.9%** |

約 11 日で 191 構成増えた。成功例は `serde`、`serde_json`、`syn`、`regex`、`anyhow`。残る 44 構成のうち、31 構成は自身に診断があり、13 構成は依存で止まっている。ダウンロード数で重み付けしたビルド成功率は 87.0%。 [crate 調査の集計](https://github.com/mizchi/zust/blob/d75f191da/CRATES_SUPPORT.md#summary) · [計測履歴](../../cratebench/survey/history.tsv)

測定では、人気 crate を一つだけ依存に指定した小さなライブラリを作り、指定の feature 構成で依存グラフごと `zago build` する。273 件は Linux x86-64 で調査した構成の数で、ホスト用の proc-macro crate 19 件と他プラットフォーム用 24 件は対象外。crate 自身のテスト実行は別計測。期間中に `derive_more` の feature 指定が一件変わっている。 [crate ダッシュボード](https://mizchi.github.io/zust/crates/) · [調査方法](../../cratebench/survey/README.md) · [feature 指定の変更](https://github.com/mizchi/zust/commit/3982004fc)

### 難しい crate を三つ見る

| 題材 | 何が難しいか |
| --- | --- |
| `clap` | `clap_builder` に 47 件の診断がある。調査で見えている範囲では、この一つの依存を通すと `clap`、`clap[derive]`、`clap_builder` の三構成が前に進む。 |
| `reqwest` | 依存のビルドで止まる。例えば `hyper` は単独の調査ではビルドできる。`reqwest` が要求する feature 構成だと `trace!` で止まる。 |
| `tokio` | デフォルト構成はビルドできる。`full` には 14 件の診断がある。現行の `async` は最初の `poll` で本体を最後まで実行するため、`.await` で中断・再開する挙動はビルド成功の先に残る。 |

[crate ごとの結果](../../CRATES_SUPPORT.md#all-crates) · [依存パッケージごとの優先度](../../CRATES_SUPPORT.md#packages-with-errors) · [現行の async の挙動](../language.md#not-supported)

## proc-macro。Cargo と rustc は何を待つか

`#[derive(Serialize)]` を付けると、コンパイル中に `serde_derive` の Rust コードが実行される。Cargo は `[lib] proc-macro = true` の crate とその依存を、rustc が動くホスト向けにビルドする。通常の rustc は得られた動的ライブラリをコンパイラのプロセスにロードする。 [Rust Reference](https://doc.rust-lang.org/reference/procedural-macros.html) · [rustc のローダー](https://doc.rust-lang.org/nightly/nightly-rustc/src/rustc_metadata/host_dylib.rs.html)

マクロは `proc_macro::TokenStream` を受け取ってトークンを返し、rustc がそれを構文木に取り込む。derive は元の型定義に `impl` などを追加する。属性マクロは属性の引数と項目を受け取って項目を置き換え、関数形式マクロは `m!(...)` の入力を処理する。展開結果にマクロが含まれていれば、それも解決して展開する。 [rustc の展開処理](https://rustc-dev-guide.rust-lang.org/macro-expansion.html)

待ち時間は三か所に出る。

| どこで待つか | 何が効くか |
| --- | --- |
| ホスト側のビルド | 空のキャッシュでは `syn` や `quote` を含む依存をビルドし、マクロを実行できるようにリンクする。展開が必要な crate はそこで待つ。`cargo check` でも展開が要るので、この部分の機械語は必要になる。Cargo の feature resolver v2 以降では、通常の依存とホスト側で同じ crate の feature が異なれば、ビルドが二つに分かれることもある。 |
| マクロの実行 | 呼び出すたびにマクロが入力を読み、出力を作る。例えば `syn` で構文を読み、`quote!` で出力トークンを組む。呼び出しの数とマクロ自身の処理量が効く。 |
| 生成コードの処理 | 追加された `impl` や関数も利用側の crate の一部として、型検査や必要なコード生成を受ける。マクロの実行が短くても、出力の量や型の複雑さで時間がかかる。 |

`cargo build --timings` では、ホスト側のライブラリが終わって利用側が動き出すところをビルド単位で追える。マクロ関数の実行時間だけを知りたいときは、別途計測が要る。 [Cargo の計測方法](https://doc.rust-lang.org/cargo/reference/timings.html) · [feature resolver](https://doc.rust-lang.org/cargo/reference/resolver.html#feature-resolver-version-2)

### zust はホスト側を自分でビルドできるか

通常の zago では、ホスト側を rustc でビルドし、zustc がツールチェーン付属の `rust-analyzer-proc-macro-srv` にトークンを送る。サーバーが動的ライブラリをロードして実行し、展開結果はクレート単位で再利用する。`serde` の derive、`thiserror`、C の build script を含む初回ビルドは **8.3〜9.1 秒**。別プロジェクトが埋めた `ZUST_STORE` を使うと **2.8〜3.1 秒**になり、残りの主な時間は build script だった。どちらもビルド全体の測定値だ。 [zago の通常経路](../zago.md#proc-macro-dependencies) · [共有ストアの計測](2026-12-06-02-shared-store-design.md#decided-and-done)

試作は `--experimental-proc-macro <package>` で一つの依存を指定する。zustc がその derive とホスト依存をネイティブの worker にし、同じプロセスを再利用して展開する。`proc-macro2` のフォールバック実装と、トークンをテキストにする経路を使った。Linux x86-64 の Colima 環境で、`syn` と `quote` を使う試作 derive の空ターゲットからのビルドは **8.80 秒から 5.84 秒**へ。共有ストアを無効にして各経路を 3 回ずつ測った中央値だ。実用 crate の速度は、動作確認とは別に計測する。 [worker の設計と計測](../zago.md#experimental-zustc-built-derive-worker)

| 実際の derive | worker で確認したところ |
| --- | --- |
| `displaydoc` 0.2.7 | ユニット構造体とタプル構造体を個別に展開し、Cargo と同じ表示結果を得た。別の derive が同じモジュールで同名の補助トレイトを生成すると、zago の通常経路でもスコープ解決に失敗する。 |
| `thiserror` 2.0.21 | ユニット構造体と、`#[error("invalid value {0}")]` を持つ enum が通った。ツールチェーンのサーバーを無効にして `invalid value 42 / unavailable` が出た。名前付きフィールドをエラーメッセージに埋め込むと、worker 内で二重解放が起きる。 |
| `serde_derive`、`yoke-derive` | `serde_derive` は `quote!` の反復で `BTreeSet<Name>` のトレイト解決、`yoke-derive` はホスト依存 `synstructure` の型不一致で止まる。 |

`thiserror` では、まず `syn` の `let parser = T::parse` からメソッドを呼ぶところが止まり、次に `Box<str>` のハッシュで止まった。ホストのビルドが通っても、`quote::format_ident!("{}{}", prefix, index)` の再帰展開で二つの引数が同じ束縛を参照し、数値が識別子に渡って落ちた。マクロの worker を作るだけで、ホスト側の型推論、所有権、マクロの名前解決まで試される。 [ケースと残課題](https://github.com/mizchi/zust/issues/1268) · [Cargo と照合する統合テスト](../../crates/zago/tests/zago.rs)

### 編集後の再ビルドには別のボトルネックがある

生成した 1,000 関数のうち一つを編集すると zustc は rustc の **9.6 倍速い**。一方、依存を変えずにアプリ側だけを編集すると、zustc は `syn` のアプリで **約 1.8 倍**、`rand` のアプリで **2.5 倍**の時間がかかる。これらのアプリは proc macro を実行する構成を含まず、依存 crate のインターフェースを判定するためのソース再読込と前処理が時間を使っている。 [実 crate の編集ベンチ](../../PERFORMANCE.md#against-rustc-every-week-real-crates-included) · [依存の読込処理](../../crates/core/src/session/build.rs)

## rustc 互換まで、あとどれだけか

### `tests/ui` の四つの通過条件

rustc 1.100.0 の `tests/ui` を、zustc のハーネスで実行する。分母は種類ごとの実行対象で、nightly 専用機能や補助 crate、未対応の特殊なフラグを必要とするケースは除く。初期の計測では対象件数も動いているので、各時点での通過数と通過率を併記する。 [UI テストの実行と集計](../../bench/rust_ui.py) · [ダッシュボードの履歴](https://mizchi.github.io/zust/dashboard/data/ui.json)

| 計測日（UTC） | run-pass | check-pass | build-pass | compile-fail |
| --- | ---: | ---: | ---: | ---: |
| 11/18 09:07（`fe0d84f8`） | 1,120（46.42%） | 831（45.99%） | 64（47.41%） | 2,291（31.14%） |
| 11/23 19:42（`0398e929`） | 1,839（77.11%） | 1,515（83.84%） | 102（75.56%） | 4,655（63.26%） |
| 11/26 21:51（`edee429d`） | 1,918（79.82%） | 1,557（85.88%） | 104（77.04%） | 5,442（73.68%） |
| 12/02 22:59（`185ca74a`） | 2,042（84.98%） | 1,628（89.80%） | 109（80.74%） | 5,711（77.32%） |
| 12/05 22:33（`6a98ec4a`） | 2,150（89.47%） | 1,641（90.51%） | 124（91.85%） | 5,982（80.99%） |
| 12/07 10:18（`fdaff629`） | 2,171（90.35%） | 1,660（91.56%） | 125（92.59%） | 5,995（81.17%） |
| 最終行の対象件数 | 2,403 | 1,813 | 135 | 7,386 |

| 種類 | 通ると何が分かるか | 対応が難しいところ |
| --- | --- | --- |
| `run-pass` | ビルドした実行ファイルが正常終了する。期待する標準出力があるケースでは出力も合う。 | `Drop` の順序やトレイトオブジェクトの呼び出し、`async` の中断・再開は、型を通すだけでは確認できない。`thiserror` の worker が起動した後で二重解放したケースも、実行して初めて見つかった。 |
| `check-pass` | 正しいプログラムを `zustc check` が受理する。 | あるトレイト境界を経由するときだけ決まる関連型や、クロージャの戻り値の型推論。呼び出しを一か所通す修正でも、別の impl を選ぶケースを壊しうる。 |
| `build-pass` | 型検査からコード生成・リンクまで終わり、指定された成果物を作れる。 | ジェネリックの実体化、レイアウト、ABI やシンボルの処理まで揃う必要がある。対象が 135 件なので、1 件でも率が約 0.74 ポイント動く。 |
| `compile-fail` | 誤ったプログラムを拒否し、注釈が指す行にエラーを出す。一部の注釈は診断文の一致で判定する。 | 借用がどこまで残るか、どのライフタイムがどれに結び付くかを追う。別の箇所で拒否しても通過にならない。受理すべき場合と拒否すべき場合を両方テストに置く。 |

四分類のテストはそれぞれ別の集合だ。`build-pass` が 92.59% でも、実行できる Rust プログラムの割合はそこから出せない。`compile-fail` は初回から 3,704 件増えたが、12/05 の夜から 12/07 の計測までは 13 件増。次の優先度を考えるときは、最近の伸びに加えて、誤って受理している具体例と診断を出せていない箇所を見る。 [計測の判定](../../bench/rust_ui.py) · [借用とライフタイムの対応状況](../../SUPPORT.md#checks-compile-fail)

| 到達点 | いま測れている残り |
| --- | --- |
| 調査対象の 90% がビルド | 273 構成のままなら **あと 17 構成**。95% なら **31 構成**。 |
| 対象の `tests/ui` が全分類で 90% | 現在の分母では、`compile-fail` が **あと 653 件**。 |
| 対象を決めて rustc の代わりに使う | 使いたい構成でビルドし、実行結果と誤ったプログラムの拒否を照合する。広い置き換えには `async` の中断・再開、panic の unwinding、標準ライブラリ、自前の proc-macro worker の対応範囲などが残る。 |

全面的な互換の期限は、今の計測からは出せない。`async` の状態機械のように実装を一つ入れると多くのケースに効くものもあれば、実運用でしか現れない組み合わせもある。 [言語・ランタイムの残課題](../../SUPPORT.md#what-is-next)

## 完全放置のためのテスト設計

人間が毎回レビューで確かめていたことを、先に CI の失敗条件にする。

- **出力を比べる。** 小さな再現プログラムと実 crate のサンプルを両コンパイラで実行し、出力の差を拾う。セルフホストではコンパイラが同じ成果物を再生成できるかも見る。 [テストの実行手順](../../CONTRIBUTING.ja.md#テスト)
- **一度通ったテストを守る。** rustc の `tests/ui` を固定し、通過済みのテストの一覧と種類ごとの最低通過数を記録する。`compile-fail` は注釈のある行で拒否することを求め、違う理由でたまたま通ったケースは通過数から除く。 [UI テストの判定と回帰監視](../../CONTRIBUTING.ja.md#rustc-自身のテスト集)
- **未知の失敗を探す。** 定期 fuzzing で入力を広げ、見つかった失敗を回帰テストに残す。既知の未対応の安全性テストは TODO として実行し、通るようになったら TODO を外すまで CI が失敗する。 [fuzz ワークフロー](../../.github/workflows/fuzz.yml) · [安全性テストの TODO](../../TODO.md)

## KPI ダッシュボード

| 見る場所 | 何を見るか |
| --- | --- |
| [開発の推移](https://mizchi.github.io/zust/dashboard/) | `tests/ui` の成功系と拒否系の推移。通過数の伸びと足踏みが見える。 |
| [crate 調査](https://mizchi.github.io/zust/crates/) | ビルド率、止まっている依存、次に直す候補。main の計測で更新する。 |
| [性能ベンチ](https://mizchi.github.io/zust/dev/bench/) | cold・no-op・編集後のビルド、`check`、キャッシュ容量、メモリなどの推移。 |

PR では KPI の上限を許容幅より超えると CI が失敗する。main で改善が計測されると上限を引き下げる。生成コードで自分の過去と比べる計測に加え、週次で実 crate を使って同じ環境の rustc とも比べる。 [KPI の運用](../../CONTRIBUTING.ja.md#kpi-と残っている作業) · [rustc との週次比較](../../PERFORMANCE.md#against-rustc-every-week-real-crates-included)

## クソPMとしての優先度指示

「互換率を上げて」で投げると、何が通ったら終わりか決まらない。crate 調査では、ビルドできない各構成のダウンロード数を、その依存グラフが必要とする修正候補に等分する。合計スコアに加えて、その修正だけで前に進める構成の数も見る。最新の上位は、見つからないメソッド、型の不一致、型引数の推論。 [優先度の計算方法](../../cratebench/survey/README.md#what-to-fix-by-importance) · [現在の修正候補](../../CRATES_SUPPORT.md#what-to-fix-by-importance)

> 「今日は `clap` を止めている `clap_builder` の診断を一つ選ぶ。rustc では通る最小ケースにして、zustc でも通るようにする。最後に `clap` の probe を回して、次にどこで止まるかまで残す」

性能の指示も同じ粒度にする。「proc macro を速くして」なら、同じ `serde` + `thiserror` の構成で、空のキャッシュ、共有キャッシュあり、アプリ側だけの編集を測る。初回にかかる rustc のホストビルドと、編集のたびにかかる依存の前処理は、改善を判定するベンチが違う。
