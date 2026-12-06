# 設計メモ: プロジェクトが共有する、crate ごとの出力のストア (F)

日付: 2026-12-06

[forge の調査](2026-12-06-01-forge-survey.md)の候補 F: zago と `zustc build` の crate ごとの出力を、内容をキーにして
プロジェクトと worktree が共有するストアに置き、依存 crate を使う 2 つ目のプロジェクトや新しい worktree がそれを
コンパイルし直さないようにする。この報告は、出力が今なにに依存しているか、[kache](https://github.com/kunobi-ninja/kache)
(rustc のコンパイラキャッシュ) が何をしていて zust に使えるか、zago の前に kache を置いた結果、手を付ける前に決める
問いを記録する。追跡する issue: [mizchi/zust#1049](https://github.com/mizchi/zust/issues/1049)。

## ワークスペースのビルドが残すもの

zago と `zustc build` はワークスペースを crate ごとにビルドし (`crates/core/src/session/build.rs` の
`build_workspace`)、`target/zust/<profile>/` に crate ごとに次のものを残す:

| ファイル | 中身 | 役割 |
|---|---|---|
| `<crate>.o` | crate のオブジェクト | リンクの入力 |
| `<crate>.iface` | crate のインタフェース (項目をスタブにしたもの) | 依存する側がこれに対して検査される |
| `<crate>.prep` | マクロ展開後のソース | 次のビルドの指紋がこれと比べる |
| `<crate>.fp` | 速い指紋 | 何も変わらないビルドは、ソースを読まずにここで止まる |
| `<crate>.fp2` | 精密な指紋 (`precise_fp`) | 展開後のソースと、使う依存の項目が変わらないビルドは `.o` を使い回す |
| `<crate>.cache` | 関数ごとのキャッシュ | 編集後のビルドは、変わった関数だけをコンパイルする |

指紋がハッシュするもの:

- コンパイラ: `crates/core/src/session.rs` の `compiler_id()`。`/proc/self/exe` の大きさと更新時刻;
- 最適化レベルとバックエンド、ライブラリかどうか;
- `add_crate_cfg`: edition、features、cfg、crate のコンパイル時の環境 (`CrateSpec::env`)、依存に付ける名前、
  proc macro ならその dylib のパス、大きさ、更新時刻;
- 展開後のソースとその表示用のファイル名、依存のインタフェース (`.fp2` では、crate から名前で届く項目だけ)。

serde (derive)、thiserror、`cc` を使うビルドスクリプトを持つ path crate からなるプロジェクトで測ると、プロジェクトを
指す部分は次のとおり:

| crate | プロジェクトを指す部分 |
|---|---|
| ビルドスクリプトのない registry の crate (例: `cfg-if`) | なし: 表示用のパスは Cargo の registry の絶対パスで、マシン上のどのプロジェクトでも同じ |
| ビルドスクリプトのある registry の crate (`serde_core`、`serde`、`thiserror`) | 環境の `OUT_DIR` (`target/zust/debug/build/<pkg>-<hash>/out`) |
| proc macro (`serde_derive`、`thiserror_impl`) | スタブのソース (`target/zust/debug/proc-macro-stubs/<crate>.rs`) と、dylib のパスと更新時刻 (`target/zust/debug/build/deps/lib<crate>-<hash>.so`) |
| proc macro に依存する crate (`serde`) | 依存の表示名を通じて、proc macro のスタブのファイル名 |
| ワークスペースと path の crate | `CARGO_MANIFEST_DIR`、`CARGO_MANIFEST_PATH`、`OUT_DIR`。表示用のパスはワークスペースからの相対パス |

だから、ビルドスクリプトがなく、依存もそういう crate だけの registry の crate は、今でもどのプロジェクトでも同じ
キーになる。ほかの crate はキーの正規化が要る。

zago は proc macro とビルドスクリプトを rustc でビルドする: `$RUSTC` か `rustc` を (`crates/zago/src/build_script.rs`)、
`RUSTC_WRAPPER` を通さず直接呼び、自前のキャッシュキー (`rustc_id()`: `rustc -vV` とパス) を使う。

## kache

kache (コミット `ac91b56` を読んだ) は、rustc の出力をキャッシュする `RUSTC_WRAPPER` で、C、C++、CUDA のコンパイラも
その名前の shim を通してキャッシュする。

- ストア: BLAKE3 で番地を付けた blob (`store/blobs/ab/…`) と、SQLite の索引。crate は `kache-store` (rusqlite、
  blake3、serde、toml) とバイナリ。
- キー: コンパイラのバージョン、引数、dep-info が挙げるソースファイル、コンパイルが読む環境変数。パスは番兵
  (`/kache/workspace`、`/kache/.cargo`、`/kache/profile`) に正規化し、チェックアウトとユーザをまたいでエントリを共有する。
- 復元: reflink、だめならハードリンク (何も書き換えない出力だけ)、だめならコピー。
- `seed_new_targets` は、Cargo が走る前に registry の crate の出力を新しい target ディレクトリにコピーする。
- 予算付きの GC、`dup` の指標 (2 回以上保存されたバイト数)、`kache explain` (なぜ外れたか)。
- C コンパイラ: `kache init --shims` は、`cc`、`gcc`、`clang` … という名前で kache へのリンクを張ったディレクトリを
  作り、それを `PATH` の先頭に置く。

kache は zustc をキャッシュできない: rustc と C 系のコンパイラしか認識せず、ほかのものはそのまま通す。kache が
示すのは、下の設計が、日々使われている道具が行き着いた形だということである: 内容で引く blob、索引、番兵への
パスの正規化、reflink かコピーでの復元、予算付きの GC。

## zago の前に kache を置く

2026-12-06 に kache 2.5.0 (専用のキャッシュディレクトリと設定、ローカルのストアだけ) で、serde (derive)、thiserror、
ビルドスクリプトが `cc` で C のファイルをコンパイルする path crate からなるプロジェクトで試した。zago はそのうち
12 の単位を rustc でビルドし (proc macro、syn、quote、proc-macro2、unicode-ident、ビルドスクリプト)、残りの crate を
zustc でビルドする。時間は `target/zust` を消した後の `zago build` のもの:

| | コールドビルド |
|---|---:|
| zago、rustc はそのまま | 8.9 秒 |
| zago、`RUSTC` = `kache rustc "$@"` を実行するスクリプト、最初のビルド | 10.4 秒 |
| 同じもの、もう一度 (zago は今のまま) | 10.3 秒: rustc の 12 単位のうち 5 がヒット |
| 同じもの、zago のホスト用ライブラリのハッシュを内容で、パス抜きで取る (ローカルの変更、コミットしない): 同じプロジェクトでもう一度 | 3.4 秒: 12 のうち 12 がヒット |
| 同じもの、別のディレクトリにコピーしたプロジェクトで | 3.3 秒: 12 のうち 12 がヒット |

- kache は zago の rustc 呼び出しをそのまま受け付ける: zago は `--crate-name`、`--emit=link,dep-info`、`--out-dir` を
  渡していて、kache に要るのはそれである。
- 今の zago では、依存にビルドスクリプトを持つものが 1 つもない単位しかヒットしない。zago はホスト用ライブラリに
  ハッシュで名前を付ける (`-C metadata`。`crates/zago/src/build_script.rs` の `host_libs_rustc`)。そのハッシュには、
  依存の成果物の大きさと更新時刻 (`file_fp`)、`OUT_DIR` のファイルのパス、大きさ、更新時刻、`--extern` のパスが
  入っている。新しいビルドは新しいファイルを書くので、proc-macro2 が新しいハッシュになり、その上の単位はすべて
  新しいコマンドラインになる。プロジェクトをまたぐと、パスも違う。
- 依存の成果物と `OUT_DIR` のファイルを内容でハッシュし、パスを `OUT_DIR` からの相対にし、`--extern` を名前だけに
  すると、別のディレクトリからでもすべての単位がヒットする。コールドビルドは 8.9 秒から 3.4 秒になる: proc macro を
  使うプロジェクトでは、コールドな zago のビルドの大半は zustc ではなく、rustc が syn とその仲間をビルドする時間で
  ある。試した変更は `file_fp` を全部置き換えたので、何も変わらないビルドもパッケージのファイルを読むようになる。
  本物は、成果物と `OUT_DIR` だけを内容でハッシュするか、ハッシュを大きさと更新時刻で覚えておく。
- C のコンパイル: `kache init --shims DIR` をして `DIR` を `PATH` の先頭に置くと、ビルドスクリプトの `cc` の呼び出しは
  2 回目のビルドでヒットする (`-E` の検査はヒットしない)。
- 残る 3.3 秒は、zustc が zust の crate をコンパイルする時間、ビルドスクリプトが走る時間、kache が復元する時間である。
  そこは kache では助からない: F が保存するのはその部分である。

## 問い

### 0. ストアの前に: zago のホスト用ライブラリのハッシュを再現できるものにする

ストアの問いではないが、試した結果では最も安い一歩である: ハッシュを内容で、パス抜きで取れば、zago の前に置いた
kache (か sccache) だけで、proc macro を使うプロジェクトのコールドビルドの大半がなくなる。自前のストアでも、これらの
単位には同じ性質が要る。推奨: これを先に、独立したプルリクエストでやる (成果物と `OUT_DIR` のハッシュを内容で取り、
大きさと更新時刻で覚えておく。パスは `OUT_DIR` からの相対。extern は名前だけ)。kache 経由の `RUSTC` も文書に書く。

### 1. ストアが最初に持つもの

- (a) registry の crate だけ。ソースは変わらない (registry のパスはバージョンを含む)。キーで正規化が要るのは `OUT_DIR`
  と proc macro だけ。そしてコールドビルドの大半を占める: 上のプロジェクトは、自前の crate 2 つに対して、registry の
  crate 3 つと proc macro 2 つ (と、rustc がビルドする syn、quote、proc-macro2) を持つ。
- (b) ワークスペースの crate も、worktree をまたいで: キーと、オブジェクトにコンパイルされる panic の位置で、
  ワークスペースのパスを読み替える必要がある (forge は `/forge-workspace` でそうしている)。
- (c) すべて。編集用のキャッシュ (`.cache`) も。

推奨: (a)。(b) はバイナリの中身を変える (panic のメッセージがファイルを名指す) ので、別に判断が要る。(c) は関数ごとの
キャッシュを共有するが、そのエントリが役に立つのは同じチェックアウトの次の編集だけである。

### 2. エントリが持つもの

- (a) `.o` だけ。ヒットしても、キーを計算するために crate を構文解析して展開する。
- (b) `.o`、`.iface`、`.prep`: ヒットすると、crate を展開せずに、依存する側が要るものを復元する。

推奨: (b)。キーは、正規化した後で `.fp2` がハッシュするもの。`.fp` と `.fp2` は復元の後にローカルで書く。`.cache` は
入れない。

### 3. キー

- コンパイラ: `compiler_id()` はバイナリの大きさと更新時刻。同じバイナリを使うプロジェクトの間で共有するなら、
  これで足りる。バイナリの内容をハッシュすると、プロセスごとに約 30 MB を読む。今のままにして、そう書いておく。
- 環境: `CrateSpec::env` 全体ではなく、crate が読む変数 (`env!`、`option_env!`、ビルドスクリプトの
  `rerun-if-env-changed` が挙げるもの) だけをハッシュする。すると `OUT_DIR` が効くのは、crate がそれを文字列として
  読むところだけになる (まれ: `include!(concat!(env!("OUT_DIR"), …))` は展開されるので、取り込んだテキストはすでに
  キーに入っている)。あるいは、kache のように `OUT_DIR` を番兵に置き換える。
- proc macro: パスと更新時刻の代わりに dylib の内容のハッシュ、パスの代わりにスタブの内容。

推奨: 読む変数だけと、proc macro の内容のハッシュ。番兵は、パスが出力に入るところでだけ (問い 1 の (b) だけ)。

### 4. 場所と、いつ使うか

- 場所: `$ZUST_STORE`、なければ `$XDG_CACHE_HOME/zust/store`、なければ `~/.cache/zust/store`。
- 既定で有効か、オプトインか: ヒット率と GC を測るまではオプトイン (`ZUST_STORE=…` か zago のフラグ)。
- GC: 大きさの予算 (たとえば 2 GiB)。最も長く使われていないものから消す。kache と同じく、ストアに書いたビルドの
  終わりに走らせる。`zago store gc` と `zago store stats` (kache の `dup` 付き)。

推奨: 挙げたとおり。

### 5. 整合性

- ディレクトリは 0700 で、ユーザが作る。エントリは一時的な名前で書いてから rename する。
- blob はハッシュで名前を付け、復元のときに検査する (合わなければ外れとし、blob を消す)。
- 復元は reflink、だめならコピー。ハードリンクは使わない: zago は `.o` をその場で書き換える。
- 外部 crate は使わない: ハッシュはリポジトリ自身のもの (`KeyHasher`、128 ビット)、索引は SQLite ではなく小さい
  ファイルのディレクトリ。

推奨: 挙げたとおり。

## 次

0–5 を決める。その後のストアの最初の一歩は小さい: ビルドスクリプトがなく、その下にもない registry の crate は、
今でもプロジェクトに依存しないキーを持つ。だから、それらの `.o`、`.iface`、`.prep` を保存して復元すれば、`OUT_DIR` と
proc macro の正規化を書く前に、ヒット率と節約を測れる。

## 決めたことと、やったこと

2026-12-06 に、0–5 の推奨をそのまま採ると決めた。先にキーからプロジェクトのパスを除いておき、この種の後のアイデア
(rustc の前のキャッシュ、ストア) がその上に乗れるようにするためである。
[mizchi/zust#1052](https://github.com/mizchi/zust/pull/1052) でやったこと:

- **0.** zago はホスト向けのライブラリに、次のもので名前を付ける: 依存を何からビルドしたか (依存自身のハッシュ。
  path のパッケージならそのファイルも)、`OUT_DIR` の中身 (`OUT_DIR` からの相対パスと内容。大きさと mtime で
  `build/content-hashes` に覚えておく)、`OUT_DIR` を `$OUT_DIR` と書いたビルドスクリプトの出力。テストは、依存が
  `OUT_DIR` のファイルを取り込む proc macro を 2 つの target ディレクトリにビルドし、名前が同じことを確かめる。
- **3.** 指紋 (`.fp`、`.fp2`、展開のキー) は、クレートも依存もテキストで名前を書いていなければ、`OUT_DIR`、
  `CARGO_MANIFEST_DIR`、`CARGO_MANIFEST_PATH` の値を入れない。proc macro は、dylib のパスと時刻の代わりに rustc が
  何からビルドしたか (`CrateSpec::proc_macro_key`、zago が渡す) で取る。表示名は target ディレクトリからの相対で
  取る。`.fp2` は、依存をワークスペース内の番号ではなく名前で取る。
- **1、2、4、5.** `ZUST_STORE=1` (かディレクトリ) と `crates/core/src/store.rs`。中身は推奨したストアのとおり:
  registry のクレート (`CrateSpec::shared`) を持ち、オプトインで、予算は 2 GiB (`ZUST_STORE_MAX`)。
  `zago store stats` と `zago store gc` を足した。ディレクトリは 0700 で、ファイルをそれぞれハッシュで検査する。
  推奨から変えたところが 3 つある:
  - キーは `.fp2` ではなく速い指紋 `.fp`。展開の前に計算するので、ヒットすればコンパイルだけでなく展開も飛ばす。
  - エントリは `.o` と `.prep` を持つ。`.iface` は入れない: ビルドは、ストアを引く前にインタフェースのハッシュを
    テキストから計算する。
  - 復元は、各ファイルを読んで検査し、書く。つまりコピーで、reflink はしない。

上と同じプロジェクトで、別のプロジェクトがストアを埋めた後に測ると、serde_core、serde、thiserror がストアから
来て、コールドビルドの zustc の部分は 1.9 秒から 1.1 秒になる。rustc の前に kache も置くと、全体は 8.9 秒から
2.5–2.9 秒になる。

その後、同じプルリクエストで:

- zago は cargo と同じく `RUSTC_WRAPPER` (メンバーには `RUSTC_WORKSPACE_WRAPPER` も) を通して rustc を実行する。
  kache や sccache に `RUSTC` の細工は要らない。
- rustc のホスト向けライブラリを並べてビルドする: 依存がビルド済みのものを、ジョブ数まで一度に。
- registry のパッケージのホスト向けライブラリもストアに入れる。キーは名前のハッシュ。rustc に
  `--remap-path-prefix=<target ディレクトリ>=/zago-target` を渡すと、どの target ディレクトリでもライブラリは同じ
  ファイルになる (テストがバイトを比べる) ので、ストアのライブラリはここでビルドする依存先に合う。kache なしで
  ストアだけでも、別のプロジェクトがストアを埋めていれば、同じプロジェクトのコールドビルドは 8.3–9.1 秒から
  2.8–3.1 秒になる。残りのうち約 2 秒は、zustc の 1.2 秒の前のビルドスクリプト (プロジェクトごとにビルドして実行)。

既知の制限:

- プロジェクト自身のクレートと path のパッケージは共有しない (問い 1 の (b))。
- テキストに現れない形で `OUT_DIR` を読むクレートは、それ抜きでキーを取られる: 展開中に環境を読む proc macro や、
  `env!(concat!("OUT", "_DIR"))`。
- `compiler_id` は今もバイナリの大きさと mtime。同じソースから作り直した zago は、新しいエントリから始める。
