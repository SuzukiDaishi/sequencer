# Sequencer

手元の波形を並べて、Rust からリズムや音の鳴らし方を制御するライブラリの設計プロジェクトです。ブラウザで 1 小節を編集・試聴し、同じ設定の Rust コードを保存して WAV に書き出せます。

**[設計資料とデモを開く](https://suzukidaishi.github.io/sequencer/)** · [実装計画と完了条件](https://suzukidaishi.github.io/sequencer/#implementation-plan) · [API の検討メモ](docs/README.md) · [形式検証の結果](https://github.com/SuzukiDaishi/sequencer/actions/workflows/verify.yml)

現在は API の設計段階です。公開クレートや `Cargo.toml` はまだありません。[設計資料](docs/index.html)はローカルでもブラウザで開けます。試聴に Rust や CodeGraph は不要です。

## 実装の進め方

[最初の変更](https://suzukidaishi.github.io/sequencer/#first-pr)では、1 フレームの PCM を 1 小節に 2 回置きます。48 kHz・120 BPM・4/4 なら、96,000 フレームのうち位置 0 と 48,000 だけで鳴ります。

初版では、ここから音と譜面の合成、トラック別の時計とループ、モノラル・ステレオの連続出力までを作ります。一括出力と可変長ブロックで発音位置と PCM が一致することが[初版の完了条件](https://suzukidaishi.github.io/sequencer/#release-checks)です。ステム・外部制御・解析・音楽の遷移の着手順と判定項目は[第 11 章](https://suzukidaishi.github.io/sequencer/#milestones)にあります。

## A → 逆B → 休 → D を試す

[4 マスの譜面](https://suzukidaishi.github.io/sequencer/#named-steps)では、音の名前の前に `~` を付けるとその音だけ逆再生し、`.` では新しい音を鳴らさずに 1 マス進みます。

次は [発音順を記録する Rust 教材](docs/api_contract.rs) の `main` からの抜粋です。120 BPM の四分音符 1 拍を 500 ms とし、1 周分を準備します。

```rust
let kit = Kit::new([('A', Sample("A")), ('B', Sample("B")), ('D', Sample("D"))])?;
let pattern = kit.pattern("A ~B . D")?;
let (kit, rhythm) = kit.prepare(pattern.repeat(1)?, ms(500))?;
```

リポジトリのルートから次のコマンドで教材全体を実行できます。Rust 1.85.1 で動作を確認しています。

```sh
workdir=$(mktemp -d)
rustc --edition=2021 docs/api_contract.rs -o "$workdir/demo"
"$workdir/demo"
```

教材の出力では、同じ `A B C D` を [2 種類のループ](https://suzukidaishi.github.io/sequencer/#loop-mode) で鳴らしたときの最初の 8 マスを比較できます。

| 方式 | 最初の 8 マス |
| --- | --- |
| 先頭に戻る `LoopMode::Forward` | A → B → C → D → A → B → C → D |
| 折り返す `LoopMode::PingPong` | A → B → C → D → C → B → A → B |

[4 マスの試聴](https://suzukidaishi.github.io/sequencer/#named-steps)で「折り返す」を選ぶと、`A → 逆B → 休 → D → 休 → 逆B` が 1 周です。両端は 1 周に 1 回ずつ通り、戻りも B の波形は逆再生のままです。[トラックとシーケンス](https://suzukidaishi.github.io/sequencer/#track-loops)には別々の方式を指定できます。

教材の最後の 3 行には、元の 4 マスの発音時刻と向きが表示されます。休符の 1,000 ms には記録がありません。

```text
0 ms: A
500 ms: 逆B
1500 ms: D
```

音をファイルで聴くには、[第 8 章](https://suzukidaishi.github.io/sequencer/#example)から別の教材 `render.rs` を保存してください。こちらは 3 トラックのドラム譜面から `bar.wav` を作ります。

## 一部だけ細かく刻む

[範囲を選んで試聴する](https://suzukidaishi.github.io/sequencer/#subdivide-range)と、16 マスのうち 2 拍目だけを 8 等分したハイハットと、元の譜面を聴き比べられます。次は公開 API 案です。

```rust
let base = Grid::parse(16, "x.x. x.x. x.x. x.x.")?;
let fill = Grid::parse(8, "xxxx xxxx")?;
song.track(hat, base.subdivide_range(4..8, fill)?)?;
```

位置は 0 始まりです。`4..8` 全体を子の譜面で置き換えます。120 BPM・4/4 なら 500 ms から 62.5 ms 刻みで 8 回鳴り、3 拍目は元の 1,000 ms から始まります。[Rust 教材](docs/api_contract.rs)でも `kit.pattern` で作った譜面を同じ `subdivide_range` で組み合わせられます。

## Step を越える音の扱いを選ぶ

[余韻を聴き比べる](https://suzukidaishi.github.io/sequencer/#tone-tail)では、1 音ずつ設定を変えられます。指定を省くと素材の終わりまで鳴ります。

```rust
let kick = kick.tail(Tail::Cut);
let snare = snare.tail(Tail::Fade(ms(8), Ease::SmoothStep));
let hat = hat.tail(Tail::Natural);
```

120 BPM・16 分割なら 1 マスは 125 ms です。この例でスネアがマスを越える場合、117 ms からフェードして次のマスまでに消えます。短い音はそのまま鳴ります。[境界の規則とイージング](https://suzukidaishi.github.io/sequencer/#tail-rules)を確認できます。設定は発音ログと、ブラウザで保存する `render.rs` にも反映されます。

## チャンネルの順序を合わせる

[配置を編集するデモ](https://suzukidaishi.github.io/sequencer/#channel-routing)で「5.1 別順 → 5.1」を選ぶと、入力の `L C R SL SR LFE` を出力の `L R C LFE SL SR` に並べ替える対応表を確認できます。入力順と出力順は直接編集できます。

```rust
use Channel::*;

let file = Layout::ordered([L, C, R, SL, SR, Lfe(1)])?;
let map = file.permutation_to(&Layout::Surround51Side)?;
assert_eq!(map.indices(), &[0, 2, 1, 5, 3, 4]);
```

[単独で動く Rust 教材](docs/layout.rs)には、5.1.2、7.1.4、22.2 を含む 16 種類の配置を用意しました。5.2 は独立した LFE を 2 本持つ音源に使います。未登録の役割は `Custom(42)` のように共通の番号で指定できます。同じ 8 本でも 5.1.2 と 7.1 のように役割が違う場合は、並べ替えを拒否します。[配置と変換の規則](https://suzukidaishi.github.io/sequencer/#layout-order)も参照してください。

```sh
workdir=$(mktemp -d)
rustc --edition=2021 docs/layout.rs -o "$workdir/layout"
"$workdir/layout"
```

## 状態に合わせて曲を変える

[インタラクティブミュージックの仕様案](https://suzukidaishi.github.io/sequencer/#interactive-music)では、状態ごとに演奏区間と各パートの音量を指定します。

- **縦遷移**　探索から警戒に変わると、同じフレーズを保ちながら次の拍で打楽器を加えます。
- **横遷移**　戦闘に入ると、次の小節頭で戦闘曲を先頭から開始し、探索曲とクロスフェードします。

[時刻付きの Rust API 案](https://suzukidaishi.github.io/sequencer/#music-api)と[要求を取り消すときの規則](https://suzukidaishi.github.io/sequencer/#music-requests)を掲載しています。段階 08 で実装予定の任意拡張で、現在の試聴・WAV 教材には含まれていません。

## 設計の読みどころ

| 知りたいこと | 読む場所 |
| --- | --- |
| 何を鳴らすか。音の重ね方、ゲイン、逆再生 | [Tone と加工の組み合わせ](https://suzukidaishi.github.io/sequencer/#wrap) |
| いつ鳴らすか。休符と発音の違い、クロージャによる拡張 | [Sequence と generate](https://suzukidaishi.github.io/sequencer/#generate) |
| トラックごとの BPM、拍子、分割、繰り返し | [トラックの時計](https://suzukidaishi.github.io/sequencer/#track-tempo)・[2 段階のループ](https://suzukidaishi.github.io/sequencer/#track-loops) |
| ステム、外部入力、モノラル・ステレオ・サラウンド | [入出力](https://suzukidaishi.github.io/sequencer/#output)・[チャンネル変換](https://suzukidaishi.github.io/sequencer/#channels) |
| 素材の切り出し、ループ点、音程や BPM の推定 | [オフライン DSP](https://suzukidaishi.github.io/sequencer/#dsp) |

## CodeGraph で実装をたどる

[CodeGraph](https://github.com/colbymchenry/codegraph) は関数の呼び出し関係をローカルに索引化します。npm が使える場合、初回は次の手順で準備します。CLI を導入済みなら 1 行目は省けます。

```sh
npm install --global @colbymchenry/codegraph@1.6.7
codegraph init --yes
codegraph status --strict
```

たとえば、発音を前倒しする処理を変更する前に、次の順で呼び出し元と検証への影響を調べられます。

```sh
codegraph callees trace
codegraph callers scheduled_frame
codegraph impact scheduled_frame --depth 1
```

`scheduled_frame` は [Step::schedule](docs/api_contract.rs) と [Kani の検証関数](verification/contract.rs) から呼ばれます。索引の差分更新には `codegraph sync`、再構築には `codegraph index` を使います。`.codegraph/` 内のデータベースやログは各マシンで生成し、Git の管理対象から外しています。

Claude Code では、初期化後にこのリポジトリを開き直し、プロジェクトの [MCP 設定](.mcp.json) を確認して有効にすると、`codegraph_explore` を利用できます。設定はこのプロジェクトに限定し、MCP サーバーの利用統計送信を無効にしています。作業時の指針は [CLAUDE.md](CLAUDE.md) にあります。

**HTML 内のコードを探す場合**は、`docs/index.html` の `id="channelMath"`、`id="readMono"`、`id="source"` を直接検索してください。埋め込まれた Rust は CodeGraph の Rust 索引に含まれません。

## 変更を検証する

計算や境界条件は [Kani による形式検証](https://suzukidaishi.github.io/sequencer/#formal) を優先します。Linux x86_64、rustup、安定版 Rust、Python 3 の環境で実行します。最初の 2 行は初回のみ必要です。

```sh
cargo +stable install --locked --version '=0.69.0' kani-verifier
cargo kani setup
python3 verification/verify.py
```

[実行スクリプト](verification/verify.py) は [発音・譜面](verification/contract.rs) と [チャンネル配置と HTML 内の音声処理](verification/audio.rs) を検証します。各関数に前提と範囲があります。たとえば予約の安定整列は 2 音が対象です。[GitHub Actions](.github/workflows/verify.yml) も main への push とプルリクエストで同じスクリプトを実行します。

ブラウザの操作や生成コードとの連携を変更した場合は、[回帰テスト](tests/check_docs.py) も実行します。Python の仮想環境を使い、`chromium` が PATH にあれば 2 行目を省けます。

```sh
python3 -m pip install playwright
python3 -m playwright install chromium
python3 tests/check_docs.py -v
```
