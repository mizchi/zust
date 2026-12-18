# cratebench

crates.io の小さなクレートを zustc でビルドできるか・どのくらい速いかを rustc と比べる。

crates.io の上位のクレートをカテゴリごとに広く調べるのは [survey/](survey/README.md) (submodule を使わず、一時ディレクトリで。結果は
[../CRATES_SUPPORT.md](../CRATES_SUPPORT.md))。

- `vendor/<名前>/`: クレートの上流のリポジトリ (git submodule)。crates.io の配布物と `src/` が同じコミットに固定してある。
  取ってくるには、リポジトリの根で `git submodule update --init cratebench/vendor`

  | クレート | 上流 | 固定した版 |
  |---|---|---|
  | fnv | servo/rust-fnv | v1.0.7 (lib.rs がリポジトリの直下。run.py が src/lib.rs に置き直す) |
  | adler2 | oyvindln/adler2 | 2.0 (タグがないので main のコミット) |
  | hex | KokaKiwi/rust-hex | v0.4.3 |
  | itoa | dtolnay/itoa | 1.0.19 |
  | rustc-hash | rust-lang/rustc-hash | v2.1.3 |
  | cfg-if | rust-lang/cfg-if | v1.0.4 |
  | either | rayon-rs/either | 1.19.0 |
- `apps/<名前>/main.rs`: そのクレートを使うプログラム (最後に `done` を出す。edit の計測はこの行を書き換える)
- `crates.txt`: 名前・edition・feature
- `run.py`: `python3 cratebench/run.py [名前..]` (experiment のディレクトリで、`cargo build --release` の後)

結果は [../docs/reports/2026-11-16-21-cratebench.md](../docs/reports/2026-11-16-21-cratebench.md)。

## test.py: `zago test` と `cargo test`

`python3 cratebench/test.py [名前..] [--check] [--write]` (リポジトリの根で、`cargo build --release -p zago` の後)。
vendor/ のクレート自身のテスト (lib・bin・tests/。doc テストは数えない) を out/cratebench-test/ に写して、
`cargo test` と `zago test` で動かし、(ターゲット, テスト) ごとに ok / FAILED / ignored を比べる。

- `locks/<名前>.lock`: 両方が使う Cargo.lock (`--locked`)。ないものは cargo が作り、ここに残す
- `test_passing.txt`: cargo と一致したクレート。`--check` (CI) はこれらが一致し続けることを確かめる
- `test_result.md`: `--write` が書く、すべてのクレートの結果 (名前を指定したときは、そのクレートの行だけを書き換える)

## ui/: UI フレームワーク (dioxus / leptos) を wasm32 向けに

- `ui/apps/<名前>/`: そのフレームワークのカウンタのアプリ (Cargo.toml と Cargo.lock で版を固定。zust の Cargo の
  ワークスペースには入らない)
- `ui/run.py`: `python3 cratebench/ui/run.py [名前..] [--rustc]` (リポジトリの根で、`cargo build --release --workspace` の後。
  クレートを crates.io から取るのでネットワークが要る)。`zago metadata` の wasm32 向けのグラフを、葉から順に
  zustc でビルドし、失敗するクレートとその最初のエラーを、その上にあるクレートの数の順に出す。`--rustc` は先に
  `cargo build --target wasm32-unknown-unknown` で、rustc ならビルドできることを確かめる

結果は [../docs/reports/2026-11-21-03-ui-frameworks-wasm.md](../docs/reports/2026-11-21-03-ui-frameworks-wasm.md)。

## realworld/: アプリケーションの形をしたプログラムのビルドの重さ

- `realworld/apps/<名前>/`: よく使われるクレートの上に書いたアプリ (Cargo.toml と Cargo.lock で版を固定。zust の Cargo の
  ワークスペースには入らない)。`expected.txt` は rustc でビルドしたときの出力
  - `derive`: serde + serde_json。属性付きの derive を 25 ほどの型に
  - `errors`: thiserror + anyhow。エラーの enum、`?` と `From`、`context`、ソースの連鎖
  - `async`: tokio::sync + futures。async fn、チャネル、Mutex、select、ストリームのコンビネータ
  - `service`: 上のすべてに regex・chrono・tracing・indexmap を加えた、5 ファイルのサービス
  - `workspace`: service をワークスペースにしたもの。モデルとストアをライブラリ (`core/`、ws-core) に、derive を
    ワークスペース自身の proc-macro クレート (`derive/`、ws-derive) に分け、アプリを根に置く
- `bench/realworld.py`: `python3 bench/realworld.py [名前..] [--no-valgrind] [--tools cargo,blaze,forge] [--no-cargo]
  [--rustc]` (リポジトリの根で、`cargo build --release -p zustc -p zago` の後。初回はクレートを crates.io から取るので
  ネットワークが要る)。アプリごとに、cold・no-op・edit-app (`fn main` の先頭に 1 行)・edit-type (derive の付いた型に
  doc コメント) のビルドの時間と命令数 (cachegrind、プロセスごと)、edit-app のフェーズの内訳を出す。zago と cargo では
  開発ループのほかの編集も計る (編集する場所があるアプリだけ): 別モジュールの関数の本体 (edit-mod)、そこへの型エラーと
  その修正、その後や型にフィールドを足した後・ビルドの直後の check、ファイルをまたぐ関数名の変更、derive の追加、
  依存の feature の on/off、dev-dependency が feature を足す状態での build と test の交互、ワークスペースの proc-macro
  の本体、ライブラリだけのビルド (`--manifest-path`) とその後のアプリのビルド。同じシナリオを
  ほかのビルドツールでも計り、時間・プログラムの出力・zago の時間との比を並べる。ツールは cargo (rustc の debug
  プロファイル、インクリメンタル)、blaze (indexable-inc/blaze、デーモンが常駐する cargo の代わり)、forge
  (0xtlt/forge、LLVM の代わりに forge のコード生成を使う cargo) で、既定は cargo と、入っている blaze・forge
  (`$BLAZE` / `$FORGE`、PATH、forge は `~/.forge/bin` からも探す)。`--no-cargo` で cargo を省く

zustc がまだビルドできない書き方は、アプリの側で避けてある (その箇所のコメントにイシューの番号)。

結果は [../docs/reports/2026-12-07-02-realworld-bench.md](../docs/reports/2026-12-07-02-realworld-bench.md)。
