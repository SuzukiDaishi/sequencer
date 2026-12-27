# Sequencer

Rust で PCM 波形を並べ、曲全体やトラック別の音を取り出すライブラリです。1 小節をまとめて生成する場合と、アプリが用意した可変長バッファに書き込む場合で同じエンジンを使います。

**[Sequencer Studio で試す](https://suzukidaishi.github.io/sequencer/studio/)** · [日本語の Rust 例](crates/studio/examples/rhythm.rs) · [状態遷移の例](crates/studio/examples/scenes.rs) · [設計資料](https://suzukidaishi.github.io/sequencer/) · [CI](https://github.com/SuzukiDaishi/sequencer/actions/workflows/verify.yml)

## 最初の 1 小節

```rust
use sequencer::prelude::*;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let click = Sample::mono(vec![0.5], 48_000)?;
    let mut song = Sequencer::new(48_000, 120.0)?;
    song.track(click, "x... .... x... ....")?;
    let pcm = song.render_bars(1)?;
    assert_eq!(pcm.len(), 96_000);
    assert_eq!((pcm[0], pcm[48_000]), (0.5, 0.5));
    Ok(())
}
```

動作確認環境は Rust 1.90.0、Linux x86_64 です。クローンしたリポジトリのルートで実行します。再生デバイスや追加の音声素材は不要です。

```sh
cargo test --locked -p sequencer --no-default-features --test first_bar
cargo run --locked --release -p studio --example rhythm -- rhythm.wav
cargo run --locked --release -p studio --example scenes -- scenes.wav
cargo doc --no-deps --workspace --all-features
```

- [rhythm.rs](crates/studio/examples/rhythm.rs) は打音を分割し、名前付きの譜面、3 連符、折り返し、別テンポのトラックを重ねて 4 秒の WAV を作ります。
- [scenes.rs](crates/studio/examples/scenes.rs) は探索から警戒、戦闘、探索への遷移を 700 フレームずつ処理し、10 秒の WAV を作ります。
- 別の Cargo プロジェクトで使うには `cargo add sequencer --path /path/to/sequencer/crates/sequencer` を実行します。WAV 入出力を使う場合は `--features wav` を追加します。crates.io には公開していません。

## ブラウザで音を作る

1. [波形エディター](https://suzukidaishi.github.io/sequencer/studio/) でデモの打音か手元の音声を開きます。ドラムループは「打音検出（マルチバンド）」を選び、必要なら BPM を入力して「分割する」を押します。等分割、ランダム分割、従来の簡易検出も使えます。波形のダブルクリックで境界を追加し、ドラッグして調整します。
2. 音程・BPM・ループ候補を確認し、ゲイン、速度、フェード、正規化、逆再生を試聴します。「サンプルに登録」を押し、バンクの音名の ＋ でトラックに追加します。
3. 「シーケンサー」で A/B の譜面を編集します。右クリックでその一音を反転し、Shift ＋ クリックで強さを変えます。「範囲を細分割」で開始 5、終了 8、分割数 7 を指定すると、16 ステップ中の 2 拍目だけが 7 連になります。編集欄は 1 始まり、Rust の範囲は 0 始まりです。
4. 再生順と出力の長さを選びます。全体をステレオ、選んだトラックをマスター前のモノラルで WAV に保存できます。再読み込みで編集内容が消えるので、必要な音は保存してください。

ファイルは端末内で処理します。Studio では 48 MB・2 分以内の音声を読み込めます。打音検出用にファイルの全チャンネルを 44.1 kHz でデコードし、解析結果を編集・登録用の 48 kHz モノラル波形に対応付けます。分割数と登録数に固定上限はありません。等分・ランダム分割は元のフレーム数まで、バンクは合計 4 分まで、譜面は 16 トラック・出力 1〜8 小節です。再生中の編集は Worker でループを再生成し、AudioWorklet で現在の再生位置に合わせます。非対応環境では Web Audio のループ再生を使います。

```sh
rustup target add wasm32-unknown-unknown
scripts/build-studio.sh
python3 -m http.server 8000 --bind 127.0.0.1 --directory docs
```

[ローカルの Studio](http://127.0.0.1:8000/studio/) を開きます。`docs/studio/studio.wasm` はビルド済みなので、試聴だけなら最後のコマンドで起動できます。[Rust と Wasm の境界](crates/studio/src/web.rs)・[デモ用の譜面の変換](crates/studio/src/lib.rs)・[再生処理](docs/studio/player.js) を追うとデータが渡る順序を確認できます。

## ドラムループから単発音を取り出す

[打音検出の実装](crates/sequencer-dsp/src/drum/mod.rs) はインターリーブの PCM を借用します。解析は再生コールバックの外で一度だけ行います。

```rust
use sequencer_dsp::{Result, Wave};

fn drum_pads(pcm: &[f32], rate: u32, channels: usize) -> Result<Vec<Vec<f32>>> {
    let wave = Wave::new(pcm, rate, channels)?;
    let slices = wave.drum_slices(Some(130.0))?; // BPM が不明なら None
    (0..slices.hits().len()).map(|i| slices.pad(i)).collect()
}
```

- `hits()` は切断位置 `start`、推定アタック `attack`、検出ピーク `peak`、相対スコア `score` を返します。位置はすべて元のフレーム番号です。BPM は弱音の判定だけを補助し、発音を拍に移動しません。
- `pad(i)` は 0 始まりの打音を選び、全チャンネルを保持して両端を短くフェードします。`boundaries()` は冒頭の待ち時間も含めて先頭から末尾までを区切ります。隣り合う位置を `wave.slice(start..end)` に渡すと、フェード前の PCM を取り出せます。無音なら打音は 0 個、境界は先頭と終端だけです。
- Studio ではファイル名から読み取った BPM を変更・消去できます。橙色の線は `needs_review()` が真の弱い候補です。「次の弱い候補」で試聴し、余韻の途中に不要な境界があれば前の区間を選んで「結合」します。「一括登録」では冒頭の待ち時間を省きます。自動フェードを外すと手動の長さに戻せます。

## ライブラリの構成

| 機能 | 実装と利用方法 |
| --- | --- |
| [音](crates/sequencer/src/tone.rs) | `Sample` をそのまま使うか、`wrap`、`layer`、`tone_fn`、`RoundRobin`、`RandomTone`、`Switch`、`Event` を組み合わせる。独自型は `Tone::trigger` を実装する。 |
| [譜面](crates/sequencer/src/sequence.rs) | `Grid`、`Timeline`、`generate`、`map_hits` を使う。独自型は `Sequence::next_step` を実装する。休符は `Step::rest`、終了は `None`。 |
| [再生](crates/sequencer/src/engine.rs) | `render_bars_to` で曲とステムを取得する。連続再生は `prepare` で同時発音数を指定し、`Control::start` の後に `Engine::render` か `render_to` を繰り返す。 |
| [入出力](crates/sequencer/src/io.rs) | `BlockIo` に用意済みのバッファを渡す。チャンネル順は `Layout`、変換係数は `Matrix`。各トラックのゲインとダッキングの後でステムを分岐し、ミックスにのみマスター音量を掛ける。 |
| [外部操作](crates/sequencer/src/control.rs) | パラメータ、平滑化、発音、状態の変更を送る。`Control::next_event` から通知を取り、`active` と `lost_events` で状態と欠落数を確認する。 |
| [オフライン解析](crates/sequencer-dsp/src/lib.rs) | `sequencer-dsp` は独立したクレート。借用した PCM を等分・ランダム分割し、ゼロクロス、発音位置、ループ端、単音の YIN、BPM と拍位置の候補を得る。 |
| [実例と境界テスト](crates/sequencer/tests/engine.rs) | 変拍子、テンポの変更、遷移、外部入力、サラウンド出力などを使ったコードを確認できる。 |

先読みの初期値は 50 ms です。それより早く音をずらす場合は `set_lookahead` で広げてください。発音の予約は各トラック 1,024 件、制御キューと通知キューもそれぞれ 1,024 件です。ボイス上限を超えた新規発音は見送り、`dropped_voices()` で数えます。ステムなどを含む `BlockIo` の構築やユーザー定義の処理ではメモリを確保することがあるため、再生コールバックの外で準備してください。

`transpose` は再生速度と音程が連動します。長さを保つ移調、HDR ミックス、VST プラグインは今後の検討対象です。BPM は規則的な打音、音程は単音を想定した推定です。複雑な録音では倍・半テンポや倍音を拾う場合があります。

## 実装と設計資料

[設計資料](https://suzukidaishi.github.io/sequencer/) には当初の API 案、[実装計画](https://suzukidaishi.github.io/sequencer/#implementation-plan)、独立した教材も含まれます。実際のシグネチャは Cargo の生成ドキュメントを参照してください。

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

[範囲を選んで試聴する](https://suzukidaishi.github.io/sequencer/#subdivide-range)と、16 マスのうち 2 拍目だけを 8 等分したハイハットと、元の譜面を聴き比べられます。次は本体の API です。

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

[時刻付きの Rust API 案](https://suzukidaishi.github.io/sequencer/#music-api)と[要求を取り消すときの規則](https://suzukidaishi.github.io/sequencer/#music-requests)を掲載しています。[本体の Arrangement](crates/sequencer/src/arrangement.rs) と [Rust 例](crates/studio/examples/scenes.rs) で動作を確認できます。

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

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-features --all-targets -- -D warnings
cargo test --locked --workspace --all-features
cargo test --locked -p sequencer --no-default-features
cargo run --release -p sequencer --example load
```

[負荷測定](crates/sequencer/examples/load.rs) では 48 kHz、256 フレーム、32 音でブロックごとにテンポを変更します。Linux x86_64 の共有環境（AMD EPYC 9V74）で 750 ブロックずつ 3 回測定したところ、各回の中央値は 0.40〜0.43 ms、最大値は 12.38 ms でした。測定中の確保・解放・発音の欠落は各 0 件です。2,250 ブロックのうち 4 件で、処理時間が 1 ブロックの音声時間 5.33 ms を超えました。リアルタイム再生の期限は保証していません。接続先の機器とバッファ長で確認してください。Studio は事前に波形を生成します。

計算や境界条件は [Kani による形式検証](https://suzukidaishi.github.io/sequencer/#formal) を優先します。Linux x86_64、rustup、安定版 Rust、Python 3 の環境で実行します。最初の 2 行は初回のみ必要です。

```sh
cargo +stable install --locked --version '=0.69.0' kani-verifier
cargo kani setup
python3 verification/verify.py
```

[実行スクリプト](verification/verify.py) は [本体](crates/sequencer/src/proofs.rs) 10 件と [DSP](crates/sequencer-dsp/src/lib.rs) 2 件、到達条件 11 件を直接確認します。補正時刻とブロックの境界、反復、反転、チャンネル数、状態予約などの性質が対象です。DSP の等分割は最大 4,096 フレーム、32 分割の範囲です。単発音のフェードは 8〜192 kHz、32 bit で表せる正のフレーム数と区間内のアタック位置について、両端の加工域が重ならないことを確認します。打音の検出精度は形式検証の対象外です。`--only library` でこの部分だけ実行できます。

さらに独立教材の [発音・譜面](verification/contract.rs) と [チャンネル配置と HTML 内の音声処理](verification/audio.rs) を検証します。各関数に前提と範囲があります。たとえば予約の安定整列は 2 音が対象です。[GitHub Actions](.github/workflows/verify.yml) も main への push とプルリクエストで同じスクリプトを実行します。

ブラウザの操作や生成コードとの連携を変更した場合は、[回帰テスト](tests/check_docs.py) も実行します。Python の仮想環境を使い、`chromium` が PATH にあれば 2 行目を省けます。

```sh
python3 -m pip install playwright
python3 -m playwright install chromium
python3 tests/check_docs.py -v
python3 tests/check_studio.py -v
```
