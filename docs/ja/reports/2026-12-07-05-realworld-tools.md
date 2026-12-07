# 実アプリを 4 つのビルドツールで: zago、cargo、forge (と blaze)

日付: 2026-12-07

[実アプリ風のベンチマーク](2026-12-07-02-realworld-bench.md) では、アプリケーションの形をした 4 つのプログラムで
zago と cargo を比べた。`bench/realworld.py` は、同じシナリオをほかのビルドツールでも計れるようになった
(`--tools`)。

| ツール | 何か | ここでのビルドのしかた |
|---|---|---|
| zago | zust の cargo 互換のビルダー。zustc をプロセス内で動かす | `zago build` (debug、`-O` なし) |
| cargo | LLVM を使う rustc | `cargo build` (debug プロファイル、インクリメンタル) |
| forge | [0xtlt/forge](https://github.com/0xtlt/forge): rustc のフロントエンドに、LLVM の代わりに forge のコード生成をつなぐ。cargo を包む CLI と、コンパイル済みの crate のストアを持つ | `forge build` (debug プロファイル)。cold ビルドの前に空にした自分専用のストア (`FORGE_STORE`) で |
| blaze | [indexable-inc/blaze](https://github.com/indexable-inc/blaze): デーモンがワークスペースをコンパイル済みに保つ cargo の代わり | cold ビルドの前に `blaze stop` してから `blaze build` (ここでは計れなかった。後述) |

ツールとアプリごとに、cold ビルド、プログラムが `expected.txt` を出力するか、no-op・edit-app (`fn main` の先頭に
1 行)・edit-type (derive の付いた型に doc コメント) のそれぞれ 3 回のビルドの時間の中央値を計る。

要約:

- **いちばん小さい errors (4 crate):** zago の編集ビルドは 3 つのツールでいちばん速く、ほかのツールの 0.5-0.8 倍の
  時間で済む。
- **async と service (14 と 26 crate):** zago の編集ビルドはほかのツールの 7-21 倍、no-op ビルドは 11-12 倍かかる。
- **forge と cargo:** forge の edit-app ビルドは 4 つのアプリすべてで cargo より遅く、edit-type ビルドは 2 つのアプリ
  (async と derive) で速い。

## 計り方

```
python3 bench/realworld.py --reps 3 --no-valgrind --tools cargo,forge
```

- **マシン:** 4 コア (Intel Xeon @ 2.30 GHz)。共有のマシンなので、時間は実行ごとに 10-30% 動く。
- **zago:** main の `f9a7a93` に [mizchi/zust#1393](https://github.com/mizchi/zust/pull/1393) を足したもの。この修正が
  ないと service はビルドできない。
- **cargo:** rustc 1.100.1。
- **forge:** v0.1.6。`8fbccec` のソースから、rustc 1.100.1 (cargo と同じ rustc) 向けのプラグインでビルドした。

## 結果

時間: cold は秒、ほかのシナリオはミリ秒。

| アプリ | シナリオ | zago | cargo | forge |
|---|---|---:|---:|---:|
| async | cold | 10.1 | 5.2 | 5.0 |
| async | no-op | 288 | 26 | 23 |
| async | edit-app | 3817 | 182 | 361 |
| async | edit-type | 3497 | 503 | 315 |
| async | run | crash (mizchi/zust#1338) | pass | pass |
| derive | cold | 6.6 | 4.5 | 5.2 |
| derive | no-op | 62 | 20 | 22 |
| derive | edit-app | 1268 | 531 | 618 |
| derive | edit-type | 1816 | 1051 | 771 |
| derive | run | pass | pass | pass |
| errors | cold | 3.9 | 2.5 | 2.6 |
| errors | no-op | 42 | 19 | 19 |
| errors | edit-app | 149 | 204 | 301 |
| errors | edit-type | 187 | 242 | 300 |
| errors | run | pass | pass | pass |
| service | cold | 21.9 | 6.5 | 6.2 |
| service | no-op | 354 | 31 | 30 |
| service | edit-app | 5818 | 281 | 508 |
| service | edit-type | 6591 | 397 | 420 |
| service | run | pass | pass | pass |

zago の時間とそれぞれのツールの時間の比:

| アプリ | ツール | cold | no-op | edit-app | edit-type |
|---|---|---:|---:|---:|---:|
| async | cargo | 1.9x | 11.2x | 20.9x | 7.0x |
| async | forge | 2.0x | 12.4x | 10.6x | 11.1x |
| derive | cargo | 1.5x | 3.1x | 2.4x | 1.7x |
| derive | forge | 1.3x | 2.8x | 2.1x | 2.4x |
| errors | cargo | 1.6x | 2.2x | 0.7x | 0.8x |
| errors | forge | 1.5x | 2.2x | 0.5x | 0.6x |
| service | cargo | 3.4x | 11.5x | 20.7x | 16.6x |
| service | forge | 3.6x | 11.8x | 11.5x | 15.7x |

## 分かったこと

### 1. crate のグラフが小さいと、zago がいちばん速い

errors (thiserror と anyhow、4 crate) では、zago の edit-app ビルドは 149 ms で、cargo は 204 ms、forge は 301 ms。
ほかの仕事が少ないときは、関数単位のキャッシュが効く。編集は変わった関数をコンパイルし直してリンクし直すだけで済む。
ほかのツールは rustc を通すので、インクリメンタルのキャッシュが効く前に、編集した crate 全体を構文解析し直し、
マクロを展開し直す。

### 2. グラフが大きいと、依存に対する zago 自身の仕事が大半を占める

service では、cargo が 0.3-0.4 s、forge が 0.4-0.5 s で済む編集に、zago は 5.8-6.6 s かかる。no-op は、ほかの 2 つの
ツールがどちらも 30 ms ほどなのに対して 288-354 ms かかる。原因は前の報告で見つけたものと同じ:

- 編集のたびに、依存 crate のテキストを準備し直す (`(prepare)` と、zustc の `prep` と `refs`)。
- no-op でも、すべての crate のテキストをハッシュする (mizchi/zust#1353)。

ここで比べたツールには、どちらにもこのコストがない。どちらも依存 crate をコンパイル済みの成果物 (rmeta と rlib)
として持っている。これを zago にも持たせるのが `ZUSTC_RMETA` (mizchi/zust#1287) である。

### 3. forge: debug の編集では cargo より速くならない

forge が置き換えるのは LLVM なので、変えられるのはコード生成の時間だけである。debug ビルドでは:

- **edit-app:** すべてのアプリで cargo より遅い (async で 361 ms 対 182 ms、service で 508 ms 対 281 ms)。cargo の
  インクリメンタルコンパイルは、編集が触れなかったコード生成単位を使い回す。forge のコード生成は、編集した crate の
  より多くをやり直しているように見える (ここではそれ以上追っていない)。forge のストアは crate 単位なので、効くのは
  変わらなかった crate で、変わった crate には効かない。
- **edit-type:** async と derive で cargo より速い (async で 315 ms 対 503 ms、derive で 771 ms 対 1051 ms)。derive の
  展開が crate の多くを変えるので、cargo のインクリメンタルコンパイルが使い回せるものが少ない。errors と service では
  わずかに遅い (300 ms 対 242 ms、420 ms 対 397 ms)。
- **cold ビルド:** ストアが空なら、cargo とほぼ同じ。

forge が狙うのはリリースビルド (LLVM に対する実行時間とバイナリサイズ) で、ここのシナリオはそれを計っていない。

### 4. zago の async を除き、どのツールのプログラムも期待どおりの出力をする

async アプリは、前と同じく zago では落ちる (mizchi/zust#1338、`Default::default()` で作った `Rc` の clone の
ミスコンパイル)。forge のプログラムは、4 つのアプリすべてで rustc のものと同じ出力をする。

## blaze: ここでは計れなかった

この環境では blaze を動かせなかった:

- **ソースから:** blaze は blaze でビルドされる。crate が独自の構文 (`using`) を使うので、`cargo build -p blaze-cli`
  は `blaze-own` で止まる。
- **最新のリリース 0.20261203.1:** x86-64 Linux 向けのビルドがない。
- **x86-64 Linux 向けがある最後のリリース 0.20261027.0:** `bench/vs_blaze.py` が使ったもの。ダウンロードでき、
  SHA256SUMS とも一致したが、このセッションではダウンロードしたバイナリの実行が許されなかった。

それでも `bench/realworld.py` は blaze に対応している。blaze のあるマシンでは、`--tools cargo,blaze,forge`
(か `$BLAZE`) でその列が加わる。cold ビルドの前にデーモンを止め、ほかのシナリオでは動かしたままにする
(`bench/vs_blaze.py` と同じ)。

## 次

- blaze が動くところ (macOS か ARM64 Linux、または x86-64 向けのある新しいリリース) で計る。
- forge のリリースビルド (`--release`) を動かし、forge の目的であるプログラムの実行時間を比べる。
- グラフが大きいときの差は、進行中の依存の準備済みインターフェース (mizchi/zust#1287) と no-op の鮮度判定
  (mizchi/zust#1353) が縮めるはずのもの。それぞれの効果を、ほかの 2 つのツールに対して見られるのがこの表である。
