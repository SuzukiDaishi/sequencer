# Sequencer の構想

**[GitHub Pages で設計資料を読む](https://suzukidaishi.github.io/sequencer/)** · [HTML ファイル](./index.html)

最初に、ライブラリを使う開発者が書くコードを比較できます。[Studio](https://suzukidaishi.github.io/sequencer/studio/) で Rust / Wasm 版を使えます。以下の API 案と現行の呼び出し方は一部異なります。第 1 章のブラウザ試聴、第 2 章のチャンネル変換、第 7 章の発音順の検証、第 8 章の WAV 出力は、ライブラリ本体がなくても動作します。

- [最初の一音と用途別のコード例](https://suzukidaishi.github.io/sequencer/#dx)
- [実装計画と完了条件](https://suzukidaishi.github.io/sequencer/#implementation-plan)
- [段階別の判定項目](https://suzukidaishi.github.io/sequencer/#acceptance)
- [Step の終わり方を音ごとに選んで試聴する](https://suzukidaishi.github.io/sequencer/#tone-tail)
- [A → 逆B → 休 → D を編集して試聴する](https://suzukidaishi.github.io/sequencer/#named-steps)
- [Kani による形式検証と保証範囲](https://suzukidaishi.github.io/sequencer/#formal)
- [実装前のレビューと教材で修正した問題](https://suzukidaishi.github.io/sequencer/#review)
- [コアと拡張の境界](https://suzukidaishi.github.io/sequencer/#core)
- [Tone・シーケンス・マスターの音量を比較する](https://suzukidaishi.github.io/sequencer/#mix)
- [パラメーターの外部公開と平滑化](https://suzukidaishi.github.io/sequencer/#params)
- [ダッキングと外部波形の入力](https://suzukidaishi.github.io/sequencer/#ducking)
- [ステム入出力・VST 音源・AudioWorklet](https://suzukidaishi.github.io/sequencer/#output)
- [5.1、5.2、5.1.2、7.1.4、22.2 と独自の配置を定義する](https://suzukidaishi.github.io/sequencer/#layout-order)
- [入力順と出力順を編集して信号経路を試す](https://suzukidaishi.github.io/sequencer/#channel-routing)
- [イベントの受信と Tone の再生状態](https://suzukidaishi.github.io/sequencer/#monitor)
- [状態で音楽を変える。縦遷移と横遷移](https://suzukidaishi.github.io/sequencer/#interactive-music)
- [将来の動的ミックスと HDR の検討](https://suzukidaishi.github.io/sequencer/#dynamic-mix)
- [オフライン DSP・ループ探索・基準音程の推定](https://suzukidaishi.github.io/sequencer/#dsp)
- [録音から BPM と拍位置を推定する](https://suzukidaishi.github.io/sequencer/#bpm-estimation)
- [波形の入力と音の選び方](https://suzukidaishi.github.io/sequencer/#input)
- [タイミング、確率、リズムの入れ子](https://suzukidaishi.github.io/sequencer/#sequences)
- [トラック別の BPM・拍子・拍の分割を比較する](https://suzukidaishi.github.io/sequencer/#track-tempo)
- [範囲を選んで細かく刻み、元の譜面と聴き比べる](https://suzukidaishi.github.io/sequencer/#subdivide-range)
- [トラックとシーケンスでループを組む](https://suzukidaishi.github.io/sequencer/#track-loops)
- [フェード、速度、ピッチ、BPM の変更](https://suzukidaishi.github.io/sequencer/#automation)
- [Tone を包んで加工する](https://suzukidaishi.github.io/sequencer/#wrap)
- [拍とミリ秒で次の発音を指定する](https://suzukidaishi.github.io/sequencer/#generate)
- [クロージャで独自の演奏を組み立てる](https://suzukidaishi.github.io/sequencer/#closures)
- [独自の型と trait の契約](https://suzukidaishi.github.io/sequencer/#contract)

リポジトリのファイル表示で HTML のソースが見える場合は、`docs/index.html` を保存してブラウザで開いてください。外部ライブラリやサーバーは不要です。第 8 章から、編集したパターンを含む `render.rs` を保存できます。Studio は HTTP 配信が必要です。ローカルではリポジトリ直下で `python3 -m http.server 8000 --bind 127.0.0.1 --directory docs` を実行して `http://127.0.0.1:8000/studio/` を開きます。

## 設計のポイント

`song.track(tone, sequence)?` を共通の入り口にします。音を選ぶ規則には `tone_fn`、間隔や休符を決める規則には `generate`、発音候補の強さを変える処理には `map_hits` を使います。エンジンが時刻を計算し、実際の発音順で Tone を呼び出します。

## Kani で形式検証する

リポジトリのルートで実行します。Linux x86_64、rustup、最新の安定版 Rust、Python 3 を使用します。最初の 2 行は初回だけ必要です。

```sh
cargo +stable install --locked --version '=0.69.0' kani-verifier
cargo kani setup
python3 verification/verify.py
```

[発音と譜面の検証](https://github.com/SuzukiDaishi/sequencer/blob/main/verification/contract.rs) は `api_contract.rs` を、[音声処理の検証](https://github.com/SuzukiDaishi/sequencer/blob/main/verification/audio.rs) は [チャンネル配置の教材](./layout.rs) と HTML に埋め込んだ Rust を使います。通常の教材をコンパイルする際には Kani は不要です。

- 時刻補正は `u64` の元時刻と `i64` の補正量を記号変数にし、`i128` で書いた仕様と照合します。繰り返しや先読みの境界も型の上限まで含みます。
- 範囲の細分は 1 マス 6,000 フレーム、区間幅と分割数がそれぞれ 1〜16 の場合に、両端、単調性、半フレーム以内の丸め誤差を検証します。元の 16 マスに 1 区間を設定した後の 2 区間目の可否も確認します。譜面の展開と再生の組み合わせは実行テストで照合します。
- 余韻は、重ねた音ごとの終端の適用、再生長・フェード長、4 曲線の両端と範囲外のゲインを検証します。曲線内部の減衰は試聴用コードと WAV の実行テストで照合します。
- 配置ごとの要素数は 6・7・8・12・24 本で計算し、オーバーフローも検証します。並べ替えは 5.1 の対応表を固定した 2 フレーム、独立した LFE の対応付けは 2 本のうち 1 本を LFE1 に固定した場合が対象です。
- 予約の安定整列は 2 音、チャンネル変換の書き込みは 2 フレームに限定しています。実行可能な例の各検証関数に前提があり、任意長の演奏全体や公開 API 案は保証範囲に含みません。
- [実行スクリプト](https://github.com/SuzukiDaishi/sequencer/blob/main/verification/verify.py) は Kani の JSON 出力を読み、本体 10 件、DSP 1 件、教材 30 件の成功と計 28 件の到達条件を確認します。反例や展開回数の不足、未解決の判定、検証の実行漏れがあれば失敗します。[保証範囲の一覧](https://suzukidaishi.github.io/sequencer/#formal)も参照してください。

## 教材とブラウザの動作確認

[発音順を確認する教材](./api_contract.rs) は音声を生成せず、発音時刻と加工結果を記録します。リポジトリのルートから次のコマンドでテストできます。

```sh
rustc --edition=2021 --test docs/api_contract.rs -o checks
./checks
```

教材の `trace` では時刻の補正量を符号付きフレーム数で返します。48 kHz で 5 ms 早める場合は `|_| -240` を渡します。曲頭より早くなる音はフレーム 0 に揃え、同じ位置の候補は生成順を保ちます。

ブラウザの回帰テストは [tests/check_docs.py](https://github.com/SuzukiDaishi/sequencer/blob/main/tests/check_docs.py) にあります。再生要求の競合、トラックの時計とループ、チャンネルの変換行列、AudioWorklet の配列転送、HTML 内の補間コード、編集後の WAV 出力を検査します。Rust 1.77 以降と Python のある環境で、リポジトリのルートから実行します。Playwright はテスト時だけ使用します。PATH に Chromium がある場合はブラウザのインストールを省けます。

```sh
python3 -m pip install playwright
python3 -m playwright install chromium
python3 tests/check_docs.py -v
```

Rust から音声波形を並べ、再生しながら鳴り方を変えられるライブラリを作る。開発者が、自分のアプリケーションにシーケンサーを組み込むための道具として使えることを目指す。

中心に置くのは、**手元の波形を渡し、短い記述で「いつ、どの音を鳴らすか」を表せること**。DAW の編集・再生機能を参考にする。専用の画面を持つアプリケーションの開発や MIDI の再生は、現時点の目標に含めない。

この文書は構想段階のメモ。以下の記法や Rust での構成案は、使い勝手を検討するための例であり、公開 API は未確定。

## 1 小節を書いてみる

たとえば、キック、スネア、ハイハットの短い波形を用意する。4/4 拍子の 1 小節を 16 等分し、トラックごとに音を置く。分割した一つひとつの位置を「ステップ」と呼ぶ。

```text
拍         1    2    3    4
キック     x... .... x... ....
スネア     .... x... .... x...
ハイハット x.x. x.x. x.x. x.x.
```

ここでは `x` でそのトラックの波形を鳴らし始め、`.` では新しい音を鳴らさない。空白は拍の区切りで、ステップ数には含めない。1 拍目ではキックとハイハットが同時に鳴る。2 拍目ではスネアとハイハットが重なる。

同じパターンを、手で書く場合にもコードで生成する場合にも扱いやすくしたい。たとえば、上のキックは次のどちらでも表現できる。

| 表現の候補 | キックの例 | 向いている用途 |
| --- | --- | --- |
| 文字列 | `"x... .... x... ...."` | 複数のトラックを縦に並べ、リズムを見比べる |
| 発音位置の配列 | `[0, 8]` | 先頭を 0 として、計算で音を置いたり移動したりする |

配列の例では、1 小節が 16 ステップであることを別に指定する。どちらの記法でも同じ位置に同じ音が鳴ることを、使い勝手を確かめる基準にする。1 トラックで音を使い分ける場合は、次のように名前を付ける。

## A → 逆B → 休 → D を 1 トラックで鳴らす

```rust
let kit = Kit::new([('A', a), ('B', b), ('D', d)])?;
let pattern = kit.pattern("A ~B . D")?;
song.track(kit, pattern)?;
```

`~B` はこのマスの B だけを逆再生する。`.` は新たな音を鳴らさず、1 マス進む。既定では前の音の余韻が残る。4/4・120 BPM の 1 小節では、0 秒に A、0.5 秒に逆 B、1 秒に休み、1.5 秒に D。並びを反転すると D → 休 → 逆B → A になる。

配列でも `kit.steps([Cue::Play('A'), Cue::Reverse('B'), Cue::Rest, Cue::Play('D')])?` と書ける。名前と向きは発音ごとに持つため、同じ素材を順方向と逆方向の両方で使える。[ブラウザの試聴](https://suzukidaishi.github.io/sequencer/#named-steps)では 4 マスを編集できる。[Rust 教材](./api_contract.rs)では 1 マスを 500 ms に固定し、発音時刻と向きを記録する。

譜面を別の Kit で鳴らす場合は、最初の発音前に名前が揃っているか確認する。たとえば `A . ~B` で B が未登録なら `step 2: unknown key B` を返す。教材の `kit.prepare(pattern.repeat(2)?, ms(500))?` は 2 周目の最後の休みまでを対象にする。書き出し範囲を長くしても 3 周目の音は入らない。

テストでは 4 マスの 2,401 通りについて文字列と配列の結果を比較する。同じ名前の音を重ねた場合、先読みで発音順が入れ替わった場合、最後の音が遅れた場合の挙動も確認する。

## Step を越えるときだけ余韻を切る

```rust
let short = snare.tail(Tail::Fade(ms(8), Ease::SmoothStep));
let pair = short.layer(cymbal);
```

- 既定の `Tail::Natural` は休符や次の発音をまたいで素材の終わりまで鳴らす。一括出力の長さは変えない。
- `Tail::Cut` は発音を作った Step の終端で切る。`Tail::Fade` はその直前に指定時間を使って消す。音がマスに収まれば追加の加工はしない。
- 上の例ではスネアにだけ 8 ms のフェードが掛かる。音源に近い指定を優先するため、親の制限を外すときは子に `Tail::Natural` を明示する。
- [発音ログの教材](./api_contract.rs)に元の Step 終端と設定を記録する。実際に PCM に適用する処理は[第 8 章](https://suzukidaishi.github.io/sequencer/#example)の `voice_window` と `gain` で確認できる。[イージングと境界の規則](https://suzukidaishi.github.io/sequencer/#tail-rules)も参照。

## トラックごとにテンポと分割数を変える

既定では曲の BPM と拍子に合わせる。BPM と拍子はトラックごとに上書きでき、1 小節の分割数は譜面ごとに決める。次は、キックの 1 拍を 4 分割、ハイハットの 1 拍を 3 分割する API 案。

```rust
let mut song = Sequencer::new(48_000, 120.0)?;
song.track(kick, "x... x... x... x...")?;
let hats = song.track(hat, "xxx xxx xxx xxx")?;
song.set_track_tempo(hats, Tempo::Bpm(90.0))?;
let pcm = song.render_bars(4)?;
```

4/4 拍子で曲の 4 小節は 8 秒。キックが 4 小節進む間にハイハットは 3 小節進む。曲の BPM を変えてもハイハットは 90 BPM を保つ。テンポの指定行を省くと、ハイハットは 3 分割のまま曲の BPM に追従する。

エンジンが各トラックの拍位置を共通の出力フレームに換算する。拍指定のオートメーションは対象トラックのテンポに従い、秒指定や波形の再生速度は変えない。書き出し範囲は曲の小節で決め、各ステムを同じ長さで取り出す。

## 選んだ区間だけ分割を変える

[試聴と連動するコード例](https://suzukidaishi.github.io/sequencer/#subdivide-range)では、`4..8` 全体を 8 等分する。最後の 1 マスだけに三連符を足す場合も、元の位置で指定できる。[発音ログの教材](./api_contract.rs)で実行できる例。

```rust
let kit = Kit::new([('D', Sample("hat"))])?;
let base = kit.pattern("D . D . D . D . D . D . D . D .")?;
let edited = base
    .subdivide_range(4..8, kit.pattern("D D D D D D D D")?)?
    .subdivide_range(15..16, kit.pattern("D . ~D")?)?;
let (kit, rhythm) = kit.prepare(edited.repeat(2)?, ms(125))?;
let hits = trace(kit, rhythm, 192_000, 128, 0, |_| 0)?;
```

元のマスにあった音は指定した子の譜面で置き換える。空白を含む区間にも音を置ける。子の休符は時間だけ進め、`Cut` と `Fade` は各子マスの終端を使う。幅を丸めて足さず、区間先頭から各境界を丸める。上の例で最後の三連符は 90,000、92,000（休符）、94,000（逆再生）フレーム。2 周目は 96,000 から始まる。

範囲の指定はループの設定より前に済ませる。隣接は許可し、重複、空、範囲外を拒否する。折り返す場合は展開したマスを幅ごとたどる。ライブラリでは拍位置で分割してトラックの時計を通し、教材では固定のフレーム数で確認する。`Tone` と `Sequence` に必須メソッドは追加しない。

## トラックとシーケンスでループを組む

シーケンスでは譜面の一部を繰り返し、トラックでは組み立てた譜面全体を繰り返せるようにする。次の例では、A を 2 回鳴らして B に進み、そのまとまりを 2 周する。演奏順は `A A B | A A B` となる。

```rust
let a = Grid::parse(4, "x.x.")?;
let b = Grid::parse(4, "x.xx")?;
let phrase = a.repeat(2)?.then(b);
let hats = song.track(hat, phrase)?;
song.set_track_loop(hats, Loop::Times(2))?;
```

[先頭に戻る方式と折り返す方式](https://suzukidaishi.github.io/sequencer/#loop-mode)を、内側と外側でそれぞれ選べる。上の API 案では `repeat` と `set_track_loop` が先頭に戻る既定の指定。折り返すには `a.looped(Loop::Times(2), LoopMode::PingPong)?`、トラックでは `song.set_track_loop_with(hats, Loop::Times(2), LoopMode::PingPong)?` を使う。

次は [Rust 教材](api_contract.rs)で実行できる例。シーケンスは折り返しで 2 周し、トラックはその 12 マスを先頭から繰り返す。

```rust
let kit = Kit::new([('A', Sample("A")), ('B', Sample("B")), ('D', Sample("D"))])?;
let pattern = kit.pattern("A ~B . D")?.looped(Loop::Times(2), LoopMode::PingPong)?;
let (kit, rhythm) = kit.prepare_track(pattern, ms(500), Loop::Forever, LoopMode::Forward)?;
let notes = trace(kit, rhythm, 288_000, 128, 0, |_| 0)?;
assert_eq!(notes.len(), 8); // 6 秒間に休みを除いて 4 音ずつ 2 周
```

| 方式 | 1 周分 | 1 マス 500 ms のとき |
| --- | --- | --- |
| `Forward` | `A ~B . D` | 2 秒 |
| `PingPong` | `A ~B . D . ~B` | 3 秒 |

- 折り返すときは端のマスを連続で発音しない。N ≥ 2 なら 1 周は `2 × (N − 1)` マス。1 マスだけなら 1 マスで 1 周。先頭の A は次の周に所属するため、最終周には追加しない。波形の向きも休符の長さも保つ。
- 回数は初回を含む。無限に繰り返す場合は `Loop::Forever` と方式を指定する。明示的な無限ループの外側にさらにループを重ねる指定や、空の譜面、0 周、周期や総マス数があふれる指定はエラーにする。
- 単独の文字列や Grid は既定で 1 小節ずつ繰り返す。強弱やゆらぎの加工後も元の反復設定を保つ。明示的なトラックの周回数があればそちらを使う。`repeat` や `then` で組んだ有限の列は指定した終端で止まる。
- 時刻の一覧を繰り返すには最後の休みを含む周期を指定する。状態を持つ生成器を繰り返すには、範囲とステップ数の上限を決め、休符を含めて事前に記録する。
- シーケンスの反復では譜面だけをたどる。トラックの反復では、そのトラックのオートメーションも同じ方向にたどる設計。どちらも発音中の余韻や別トラックの進行は維持する。
- 各ループはトラック自身の BPM と拍子で進む。曲の書き出し範囲は独立しており、無限ループも指定した範囲だけを出力する。

## 再生中に変えたいこと

シーケンスが決めるのは主に「いつ鳴らし始めるか」、波形側が決めるのは「鳴らし始めた音をどう再生するか」。この区別を操作する側にもわかりやすくする。

| 操作 | 期待する変化 |
| --- | --- |
| テンポ変更 | 曲に追従するトラックでは、曲の BPM を 120 から 60 にすると 1 拍を 4 分割したステップが 125 ms から 250 ms になる。固有の BPM を指定したトラックは個別に変更する。 |
| 波形の再生速度変更 | 一つの音を読み進める速さを変える。たとえば 1 秒の波形を 2 倍速で最後まで再生すると 0.5 秒になる。 |
| ピッチ変更 | 音の高さを変える。長さを保ったまま音程を変えるピッチシフトも検討する。 |
| シーケンスの逆再生 | ステップを逆方向にたどる。各波形はそのまま順方向に鳴らせる。 |
| 波形の逆再生 | 選んだ波形を末尾から先頭へ読む。発音位置はそのままにできる。 |

たとえば、等間隔に A、B、C の三つの音を置いた場合、シーケンスを末尾からたどると C、B、A の順に鳴る。B の波形だけを反転した場合は A、B、C の順のまま、B の音の立ち上がりと余韻が入れ替わる。両方の操作を組み合わせられるようにしたい。

## 波形の用意とシーケンサー本体の境界

利用者がどの段階まで素材を用意しているかによって、必要な処理は異なる。

| 手元の素材 | 再生までの流れ |
| --- | --- |
| メモリ上にある PCM データ | そのまま本体に渡す |
| すでに音ごとに切り分けた WAV ファイル | ファイルを読み込み、各波形を本体に渡す |
| 長い録音やループ素材 | 必要に応じて読み込み、区間を切り出し、各区間を音として本体に渡す |

本体は、波形がどこから来たかを知らなくても再生できるようにする。読み込みと分割も別々に使えると、たとえば利用者が自分で読み込んだ PCM に分割処理だけを適用できる。

### 分割のアイデア

素材をあらかじめ加工しておかなくても、その場で音を切り出してシーケンスに割り当てたい。DAW のようにランダムな位置で切る機能も候補にする。

一案として、**切る位置を決める処理**と**区間を再生する処理**を分ける。たとえば 2 秒の録音に対して 0.3 秒と 1.2 秒の位置を選べば、三つの区間ができる。各区間を元の波形と開始・終了位置の組で表せば、波形をコピーせずに並べ替えたり、中央の区間だけを逆再生したりできる。

ランダムに切る場合は、同じ結果を再現するために分割位置を保存できると便利。再生のたびに切り直す使い方も含め、いつ分割するかは今後検討する。

### BPM と拍位置の推定

録音からテンポを調べるときは、`sequencer_dsp::estimate_tempo(&pcm, sample_rate)?` で BPM と元の PCM 上の拍位置を候補ごとに受け取る。半分・倍のテンポも比較してから、採用した BPM を曲の初期値に使う。冒頭に無音がある素材やテンポが揺れる演奏は、切り出しに実際の拍位置を使う。無音や単発音で周期が分からない場合は候補を空にする。

### Rust での構成案

同じリポジトリで管理しながら、必要な機能だけを選べるようにする。WAV 読み込みは任意機能とし、自動分割、ループ点の探索、基準音程の推定、BPM と拍位置の推定は同じ Cargo ワークスペースの独立したオフライン解析クレートに分ける案を採用する。解析結果は素材と対応付けて保存し、再生時に使い回す。

**読み込みと分割を両方外した状態で、利用者が用意した PCM を鳴らせること**を確認する。ファイル形式に固有の型やデコーダーへの依存が、本体の利用に必要にならないようにする。

## コアと拡張の境界

再生時計、発音順、ボイスの寿命、トラックごとの音声生成と加算をコアで扱う。パラメーターは指定フレームで値を更新し、発音時または再生中のボイスから参照できる仕組みを持つ。更新は共有する値ごとに 1 回とし、同時発音数に左右されないようにする。Tone と Sequence に必須メソッドを増やさない。

- 変化させたい値だけハンドルで渡す。アプリからは時刻、目標値、即時・線形・指数平滑のいずれかを指定する。VST などへの公開は任意とする。
- ダッキングは対象トラックとキーのトラックを指定する拡張とする。キーにはシーケンスの音も、独立した入力トラックへ渡した録音やライブ音声も使える。減衰前の音量を参照し、対象にだけ減衰を適用してから出力する。

## モノラル・ステレオ・サラウンド

出力は既定でモノラル。ステレオにする場合は曲の設定を 1 行追加する。譜面や Tone の実装は共通で使える。

```rust
let kick = Sample::mono(kick_pcm, 48_000)?;
let room = Sample::interleaved(room_pcm, 48_000, Layout::Stereo)?;
let mut song = Sequencer::new(48_000, 120.0)?;
song.set_output_layout(Layout::Stereo)?;
song.track(kick, "x... x... x... x...")?;
song.track(room, "x... .... .... ....")?;
let lr = song.render_bars(1)?;
assert_eq!(lr.len(), 96_000 * 2);
```

- 素材、トラック、メインの配置を分ける。ステムはトラックの配置を保つ。トラックの既定は曲の出力配置で、`song.set_track_layout(id, layout)?` で個別に指定できる。
- `Layout::ordered([L, C, R, SL, SR, Lfe(1)])?` で素材の順序を宣言する。5.1 の側方と後方、5.1.2 の上層前方と上層中央は区別する。5.2 は独立した LFE を 2 本持つ 7 チャンネル。7.1.4 は 12 本、22.2 は ITU-R BS.2051-3 の System H に沿った 24 本。
- 役割が同じなら `permutation_to` で並べ替え、出力にない役割の扱いは変換行列で明示する。アプリ固有の役割には `Channel::Custom(id)`、役割を持たない N 本には `Layout::discrete(n)?` を使う。
- 1 フレームは同時刻の全チャンネル。インターリーブの要素数はフレーム数とチャンネル数の積。128 フレームのモノラル入力、ステレオのステム、5.1ch 出力はそれぞれ 128、256、768 要素になる。時計や発音通知はチャンネル間で共有する。

[第 2 章の図](https://suzukidaishi.github.io/sequencer/#channel-routing)で各入力の送り先を確認できる。行列を使って 5.1ch をステレオに変換する Rust 教材は標準ライブラリだけで動く。第 1 章の試聴と第 8 章の WAV 出力はモノラル専用。

## 音量とミックス

1. Tone のゲインを個々の音に掛ける。
2. 同じシーケンスで鳴る音をまとめ、トラックのゲインを掛ける。外部入力も独立したトラックで扱う。判定用のゲインはキーの音量に影響させず、ダッキングの減衰量は対象のトラックにだけ掛ける。
3. ここで各ステムを取り出す。メインに送るステムを出力配置に変換し、チャンネルごとの和にマスターゲインを掛ける。既定では全トラックが参加する。検出専用の入力は `song.set_main_output(key, false)?` でメインから外してもステムと判定信号を保つ。マスターを変えてもステムやダッキングの判定は変わらない。

利用者がバスを組み立てる手順は設けない。Wwise の HDR を参考にした全体の動的ミックスは将来の検討とし、導入する場合はダッキングの後、ステムを取り出す前に各トラックの音量を補正する。

## インタラクティブミュージックの仕様案

`song.state` で受け取った要求を、セクションとトラックごとの倍率に対応付ける。セクションは同時に進む音源トラックの集合。共通の環境音などはセクションの外に置く。通常の Tone と Sequence の実装はそのまま使う。

| 状態の変化 | 適用位置の既定案 | 動作 |
| --- | --- | --- |
| 探索 → 警戒 | 曲の次の拍 | 縦遷移。同じ区間を保ち、打楽器を 0 倍から 1 倍へ上げる |
| 警戒 → 戦闘 | 曲の次の小節頭 | 横遷移。戦闘曲を先頭から始め、旧セクションを消す |
| 戦闘 → 探索 | 曲の次の小節頭 | 横遷移。探索を先頭から始め、打楽器は無音で進める |

両方とも既定案は 250 ms の SmoothStep。境界前に状態が変わったら最新の要求で予約を置き換える。横遷移中は 2 セクションのクロスフェードを完了し、待機中の最新要求を次の境界で処理する。各トラックの BPM やループは独立に保ち、遷移の倍率はダッキング判定の前に適用する。

[時間軸と API 案](https://suzukidaishi.github.io/sequencer/#interactive-music)・[境界と割り込み](https://suzukidaishi.github.io/sequencer/#music-requests)・[実装後の判定項目](https://suzukidaishi.github.io/sequencer/#checks-8)。[Rust 例](https://github.com/SuzukiDaishi/sequencer/blob/main/crates/studio/examples/scenes.rs)で試せる。Kani では予約の置換・取消とフェード期限を検査する。

## 入出力と通知の方針

一括出力と可変長ブロック出力の両方で、ミックスとトラック別の音声（ステム）を選べるようにする。入力トラックも同じ期間の PCM を受け取る。複数のトラックは同じ時刻で一度だけ生成する。ネイティブ実行、WASM の AudioWorklet、VST 音源への接続はアプリ側で扱い、コンプやフィルターは後段に任せる。

時刻付きイベントはトラック ID とともに受け取る。再生状態を知りたい Tone だけを監視し、重なったボイスがすべて終了するまで再生中として扱う。本体の `Control::next_event`、`Control::active`、`Engine::active_tag` で取得できる。

## 実装計画

初版は 01〜04 とする。[各段階の実装先](https://suzukidaishi.github.io/sequencer/#milestones)と[判定項目](https://suzukidaishi.github.io/sequencer/#acceptance)は同じ番号で対応する。クレートの完了条件と、現在の教材の検証結果を分けて管理する。

| 段階 | 作るもの | 完了の目安 |
| --- | --- | --- |
| [01](https://suzukidaishi.github.io/sequencer/#stage-1) | PCM と固定グリッド | 文字列と位置配列で 1 小節が一致する |
| [02](https://suzukidaishi.github.io/sequencer/#stage-2) | Tone、Sequence、範囲の細分、ループ | 分割した区間の終端を保ち、折り返しでも各マスの幅・向き・休符を保つ |
| [03](https://suzukidaishi.github.io/sequencer/#stage-3) | 時計、先読み、乱数 | テンポを変えても前倒しした音を二度鳴らさない |
| [04](https://suzukidaishi.github.io/sequencer/#stage-4) | 一括・連続出力 | モノラル・ステレオで分割位置に依存せず出力できる |
| [05](https://suzukidaishi.github.io/sequencer/#stage-5) | ステム、入力、サラウンド | 配置が異なっても同じフレーム数で一度だけ生成する |
| [06](https://suzukidaishi.github.io/sequencer/#stage-6) | 外部操作、監視、ダッキング | 検出用入力や通知をメイン出力から独立に扱える |
| [07](https://suzukidaishi.github.io/sequencer/#stage-7) | WAV とオフライン DSP | 01 で入力形式を決めた後に着手し、解析結果を本体で再利用できる |
| [08](https://suzukidaishi.github.io/sequencer/#stage-8) | 縦遷移と横遷移 | 06 の外部制御を使い、音楽の切り替えと通知がブロック長に依存しない |

最初のテストは [1 小節の受け入れ例](https://suzukidaishi.github.io/sequencer/#first-pr)を外部利用者と同じ API で通すこと。新しい実装に移した計算規則は、クレートの関数を直接呼ぶ Kani の検証を追加する。
