# 実アプリ風のベンチマーク: アプリケーションの形をしたコードで zago が遅いところ

日付: 2026-12-07

ほかのベンチマークは、生成したコード (`bench/gen*.py`) か、自分の依存を持たない少数の crate をビルドする。だから
実際のプログラムが zustc にさせること (proc-macro の展開、serde や thiserror の derive が生成するコード、async の
lowering、1 回のビルドで数十の crate) にはあまり届かない。この報告では、よく使われる crate の上に書いた
アプリケーションの形をしたプログラムを 4 つ (`cratebench/realworld/apps/`) と、そのビルドを計るスクリプト
(`bench/realworld.py`) を足し、そこから分かったことをまとめる。

要約: 小さいアプリでは zago は cargo に近い。crate のグラフが大きくなると (tokio、regex、chrono、tracing)、1 行の
編集が cargo のインクリメンタルビルドの 7-17 倍かかり、そのほとんどは依存のテキストに対する zustc 自身の仕事で
ある。proc-macro サーバーとリンカは多くても数パーセントにとどまる。

## アプリ

どのアプリもすべての crate の版を固定し (Cargo.toml と Cargo.lock)、zust の Cargo ワークスペースには入らず、
毎回同じ出力を出す。`expected.txt` は rustc でビルドしたときの出力。

| アプリ | 行数 | crate 数 | 依存 | 何を使うか | zago での実行 |
|---|---:|---:|---|---|---|
| `derive` | 380 | 8 | serde, serde_json | よく使う属性 (rename、rename_all、default、skip_serializing_if、tag、untagged、alias) を付けた `#[derive(Serialize, Deserialize)]` を 25 ほどの型に | pass |
| `errors` | 320 | 4 | thiserror, anyhow | `#[error]`、`#[from]`、`#[source]`、`transparent` を使ったエラーの enum、`From` を通す `?`、`context`、`bail!`、`ensure!`、ダウンキャスト | pass |
| `async` | 321 | 14 | tokio (`sync`), futures | async fn、futures の `LocalPool` に spawn するタスク、チャネル、`Mutex` / `RwLock` / `Semaphore`、select、ストリームのコンビネータ | クラッシュ (mizchi/zust#1338) |
| `service` | 471 | 26 | 上のすべてと regex, chrono, tracing, indexmap | 5 つのモジュールからなるタスク管理サービス: JSON の API、regex でのルーティング、`#[instrument]`、chrono の日付、手書きの serde の impl | pass |

よくある書き方を zustc がまだビルドできないところは、アプリの側で別の書き方にしてあり、その箇所のコメントに
イシューの番号がある (一覧は[下](#見つかったバグ))。tokio のランタイム (`rt`) はまだビルドできないので
(mizchi/zust#743)、アプリは tokio の `sync` だけを使う。

## 計り方

リポジトリの根で `cargo build --release -p zustc -p zago` の後に
`python3 bench/realworld.py [APP ...] [--reps N] [--no-valgrind] [--no-cargo] [--json PATH] [--markdown PATH]`。
アプリごとに、決まった作業ディレクトリ (`~/.cache/zust-realworld`。パスはビルドに入るので、数が動かないように)
で次を計る:

| シナリオ | 内容 |
|---|---|
| cold | ターゲットディレクトリのない状態からの `zago build`: すべての crate。proc-macro の crate は rustc がビルドする (時間だけ) |
| run | プログラムの出力を `expected.txt` と比べる |
| no-op | 同じビルドをもう一度 |
| edit-app | `fn main` の先頭に 1 行を足す (アプリ自身のコードの編集) |
| edit-type | derive の付いた型に doc コメントを足す (derive の入力が変わるので、その展開をやり直す) |

それぞれのシナリオの時間を計る (3 回のビルドの中央値)。valgrind があれば、ビルドが起動するすべてのプロセス
(zago (zustc はその中で動く)、ツールチェインの proc-macro サーバー、rustc、リンカ) の命令数を cachegrind で
-j 1 で数え、プロセスごとに分ける。edit-app のビルドのステージは `ZUSTC_PROF` と `zago --time` から取る。
続けて同じシナリオを、アプリのコピーで cargo (rustc の debug プロファイル、インクリメンタル) でも計る。

命令数は、valgrind の下のビルドだけを続けて、数えない 1 回の後に計る。zustc はキャッシュをコンパイラの同一性
(`/proc/self/exe` の stat) で引き、valgrind の下ではそれが valgrind のものになる。だから、ネイティブのビルドの後の
valgrind の下のビルドは、すべての crate の関数をコンパイルし直す (逆の順でも同じ)。(スクリプトの最初の版は、
編集のビルドをネイティブのビルドの直後に数えていた。その数はここの 3-4 倍で、ほとんどが依存のコンパイルし直しで
あり、そのビルドではビルドスクリプトも走り直していた)

マシン: 4 コア (Intel Xeon @ 2.30 GHz)。共有マシンなので時間は回ごとに 10-30% 動く。命令数の動きは 1% を十分に
下回る。zago と zustc は main の `cba676e`。cargo と proc-macro サーバーは rustc 1.100.1。

## 結果

時間 (zago) と、同じアプリでの cargo の時間:

| アプリ | cold (s) | no-op (ms) | edit-app (ms) | edit-type (ms) | cargo cold (s) | cargo no-op (ms) | cargo edit-app (ms) | cargo edit-type (ms) |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| async | 10.9 | 299 | 3609 | 3588 | 5.3 | 60 | 264 | 543 |
| derive | 8.6 | 117 | 1376 | 2139 | 5.2 | 48 | 698 | 1123 |
| errors | 3.9 | 84 | 227 | 263 | 3.2 | 60 | 222 | 264 |
| service | 21.8 | 421 | 6313 | 6524 | 7.2 | 56 | 368 | 572 |

zago の時間を cargo の時間で割ったもの:

| アプリ | cold | no-op | edit-app | edit-type |
|---|---:|---:|---:|---:|
| async | 2.0x | 5.0x | 13.7x | 6.6x |
| derive | 1.6x | 2.4x | 2.0x | 1.9x |
| errors | 1.2x | 1.4x | 1.0x | 1.0x |
| service | 3.0x | 7.5x | 17.2x | 11.4x |

プロセスごとの命令数 (百万):

| アプリ | シナリオ | zago | rustc | リンク | proc-macro サーバー |
|---|---|---:|---:|---:|---:|
| async | no-op | 2017 | 18 | | |
| async | edit-app | 27203 | 29 | 52 | 8 |
| async | edit-type | 27201 | 29 | 52 | 8 |
| derive | no-op | 241 | 18 | | |
| derive | edit-app | 9577 | 29 | 58 | 207 |
| derive | edit-type | 12214 | 29 | 58 | 207 |
| errors | no-op | 36 | 18 | | |
| errors | edit-app | 484 | 29 | 44 | 24 |
| errors | edit-type | 626 | 29 | 44 | 25 |
| service | no-op | 2997 | 18 | | |
| service | edit-app | 47561 | 29 | 122 | 65 |
| service | edit-type | 47590 | 29 | 122 | 66 |

(「rustc」は zago がツールチェインに問い合わせる `rustc -vV` と `rustc --print sysroot` で、編集のときはもう 1 回)

edit-app のビルドの時間の行き先 (ms):

| アプリ | (prepare) | (fp2) | prep | split | prelude | summaries | program | refs | アプリの crate | リンク |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| async | 1221 | 34 | 615 | 45 | 148 | 70 | 253 | 308 | 1746 | 20 |
| derive | 141 | 20 | 348 | 97 | 54 | 32 | 100 | 88 | 986 | 20 |
| errors | 68 | 1 | 7 | 1 | 4 | 5 | 7 | 3 | 41 | 22 |
| service | 1447 | 76 | 1749 | 306 | 292 | 113 | 361 | 693 | 4281 | 33 |

`(prepare)`、`(fp2)`、アプリの crate、リンクは zago の `--time` のもの。アプリの crate はアプリの crate に対する
zustc の仕事の全体で、prep から refs はそのうち時間のかかるステージ (`ZUSTC_PROF`)。

## 分かったこと

### 1. 編集のコストは、編集の大きさではなく依存の大きさで決まる

errors (4 crate) は cargo と同じくらい。service (26 crate) は `fn main` の 1 行の編集に 6.3 秒かかり (cargo は
0.37 秒)、zago は 476 億命令を使う。アプリの crate は 471 行で、時間は依存のテキストに対する仕事に使われ、それが
編集のたびにやり直される:

- `(prepare)` (service で 1.4 秒、async で 1.2 秒): zago が、古くなった crate のために依存の crate のテキストを
  準備し直し、展開し直す。
- zustc の中の `prep` (1.7 秒) と `refs` (0.7 秒) は、依存の分も含めたプログラム全体のテキストに対して走る。

async と service では、edit-type は edit-app と同じだけかかる (命令数で 0.1% 以内): 型への doc コメントは、
`fn main` の 1 行より多くも少なくもやり直さない。型に proc-macro の derive が付いている derive と errors では、
edit-type が 25-30% 多くかかる: derive の展開をやり直し、それが生成したコードを検査し直すためである。

依存の crate の準備済みインターフェース (`ZUSTC_RMETA`、mizchi/zust#1264、今日マージ) はここを狙っている。
別の回の計測 (時間は回ごとに動く) では、これを有効にすると derive の edit-app は 1591 ms から 1200 ms になったが、
async の `(prepare)` はほとんど動かず (1311 ms から 1248 ms)、service はビルドできなかった (regex-automata が
`unsupported item` で止まる)。どちらも、これを既定にすることを追う mizchi/zust#1287 に書いた。

### 2. 時間は proc macro には使われていない

proc-macro サーバーの命令数は、derive の編集のビルドで 2 億 700 万 (ビルドの 2%)、errors で 2400 万 (4%)、
async と service で 800 万-6500 万 (0.2% 未満)。コストになっているのは derive が生成するコードのほうである。
derive のアプリの crate は 380 行で、zustc で 1.0 秒かかる: 25 ほどの型の serde の展開である。cargo でも derive の
edit-type (1123 ms) は 4 つのアプリの編集のビルドでいちばん遅いので、これは rustc でも derive のコストであり、
そこでの zago は cargo の 1.9 倍。

### 3. tokio がグラフにあると、no-op のビルドが cargo の 5-7.5 倍

async と service の no-op は 299-421 ms (20-30 億命令) で、cargo は 56-60 ms。no-op で依存のソースファイルを
950 個開く (うち 491 個が tokio)。crate が新しいかどうかの鍵は、設定を適用したテキストのハッシュなので、zago は
毎回すべての crate のテキストを読み、モジュールを解決し、`cfg` を適用する。cargo は mtime を比べる。さらに
約 80 ms が上の 2 つの rustc への問い合わせで、cargo はこれを `target/.rustc_info.json` にキャッシュしている。
mizchi/zust#1353 に登録した。

### 4. 編集のたびにかかる小さなコスト

編集のビルドは proc-macro サーバーを起動し、rustc に 3 回問い合わせる (ここでは rustup のプロキシを通して 1 回
約 40 ms)。プログラムのリンクは 20-33 ms。

### 5. cold のビルドは cargo の 1.2-3 倍

cold のビルドは、proc-macro の crate を (cargo と同じく) rustc で、ほかのすべての crate を zustc でビルドする。
26 crate の service が cargo からいちばん遠い (21.8 秒に対して 7.2 秒)。

## 見つかったバグ

アプリを書く中で見つかったもの。どのアプリもこれを避けて書いてあり、その箇所のコメントにイシューの番号がある。

| イシュー | 内容 | 影響するアプリ |
|---|---|---|
| mizchi/zust#1337 | 拡張トレイトが固有メソッドと std の `FnMut::call_mut` を隠す (futures の `AsyncWriteExt::write`、`FnMut1::call_mut`) | async, service |
| mizchi/zust#1338 | 誤コンパイル: `Default::default()` で作った `Rc` の clone が segfault する (futures の `LocalPool`) | async (実行時のクラッシュ) |
| mizchi/zust#1339 | 誤コンパイル: `D: Debug` の境界の下の `self.0.fmt(f)` が、`D` が両方を持つと `Display::fmt` を呼ぶ | service |
| mizchi/zust#1340 | 誤コンパイル: `u128::from_str_radix` が num-traits の `Num::from_str_radix` を呼び、再帰する (chrono を含むグラフ) | service |
| mizchi/zust#1341 | タプルバリアントの `E::A { 0: x }` が通らない (タプルバリアントへの thiserror の `#[from]`) | errors, service |
| mizchi/zust#1342 | serde: 内部タグ付き enum のバリアントの中の enum がビルドできない | derive |
| mizchi/zust#1343 | `fn main() -> anyhow::Result<()>` が通らない | service |
| mizchi/zust#1344 | crate のグラフが大きくなると uuid と tracing で `[u8]` の大きさについての誤った E0277 | service |
| mizchi/zust#1345 | 解決できない値のパス: `<K as Ord>::cmp`、`tokio::macros::support::poll_fn` (`tokio::select!`) | async, service |
| mizchi/zust#1346 | `IndexMap` の clone で hashbrown の scopeguard に誤った E0515 | service |
| mizchi/zust#1347 | futures-util: `FutureExt::boxed` の出力、`join_all` の `FromIterator` | async |
| mizchi/zust#1348 | async とストリームのコードでの推論の穴 | async, service |
| mizchi/zust#1349 | ビルドキャッシュを書くときに zustc が `types_enc.rs:25:72` で panic する (futures の `buffered`) | async |
| mizchi/zust#1350 | `caps["id"].to_string()` に対する誤った「インデックスされた場所からムーブできない」 | service |
| mizchi/zust#743 (コメント) | tokio: `rt` がビルドできない。`mpsc::Receiver::recv` もできない | async, service |
| mizchi/zust#250 (コメント) | std に `LazyLock` がない | service |

## 次に

- `bench/realworld.py` を KPI のワークフローで走らせ (別の PR)、ほかの KPI と同じように、これらのアプリの編集の
  ビルドの変化が見えるようにする。
- 上のイシューが直ったら、アプリをふつうの書き方に戻す (tokio のランタイム、`tokio::select!`、中に enum を持つ
  `#[serde(tag)]`、`fn main() -> Result<()>`): 回避のひとつひとつが、ベンチマークがまだ届いていない機能である。
