# Sequencer での作業指針

Rust の波形シーケンサー、オフライン DSP、Rust / Wasm デモを含むワークスペース。資料と説明は日本語で書く。設計案、現在実行できる機能、形式検証で保証した範囲を区別する。

## 最初に確認する場所

- `README.md` に実行手順と設計資料へのリンクがある。公開資料の本文、ブラウザのデモ、ダウンロード用コードは `docs/index.html` にある。構想の補足は `docs/README.md` を参照する。
- `docs/api_contract.rs` は単独で保存して `rustc --edition=2021` で動かす教材。48 kHz のフレーム単位で処理し、発音ログを返す。通常のビルドに Kani や外部クレートを要求しない。
- `docs/layout.rs` は配置と並べ替えの独立教材。定数の順序を変更した場合は `docs/index.html` の `layoutDefs` と `tests/check_docs.py` の `test_layout_contract` を照合する。
- `crates/sequencer` は本体。`wav` は任意機能。`crates/sequencer-dsp` は独立したオフライン解析。`crates/studio` は Rust 例と Wasm の公開関数を含む。実際のデモは `docs/studio/`。Rust を変更したら `scripts/build-studio.sh` で配信用の `studio.wasm` を更新し、変更したソースと一緒に管理する。
-公開 API 案を変更するときは、利用者が書く短い例と処理の流れを先に確認する。
- 本体の実装順は `docs/index.html` の第 11 章（`#implementation-plan`）にある。各段階の `#stage-N` と第 9 章の `#checks-N` を対応させる。Kani の検証関数は本体の `src/proofs.rs`、DSP の `src/lib.rs`、教材の `verification/` に分ける。

## CodeGraph で変更範囲を調べる

Claude Code のプロジェクト設定は `.mcp.json`。MCP の `codegraph_explore` に、たとえば `Who calls scheduled_frame?` と問い合わせる。CLI では次の手順を使える。

```sh
codegraph status --strict
codegraph explore "Who calls scheduled_frame?"
codegraph implementations Tone
codegraph impact scheduled_frame --depth 1
```

- 初回はリポジトリのルートで `codegraph init --yes` を実行する。`.codegraph/.gitignore` は追跡されているので、ディレクトリの存在だけで初期化済みと判断しない。差分の反映は `codegraph sync`。DB、ログ、ソケットはコミットしない。
- 検索結果から実装と検証関数を一緒に読む。CodeGraph が使えない場合や結果が不完全な場合は `git grep -n scheduled_frame -- docs verification` などで直接検索する。
- HTML 内の Rust と JavaScript は直接確認する。`verification/verify.py` は `<code>` の ID `source`、`channelMath`、`readMono` から Rust を抽出する。ID、エスケープ、コードの配置を変えたら、抽出処理と `tests/check_docs.py`、コピー・ダウンロード機能も確認する。

## 設計上の約束

- `Tone` は何を発生させるか、`Sequence` は次のステップとその長さを決める。バッファの境界や先読みは `Engine` 側（教材では `trace`）で扱う。`tone_fn`、`generate`、`map_hits` と合成で表現できるかを先に検討する。
- `A ~B . D` の反転はその発音だけに作用する。休符は時間を進め、発音回数を消費しない。`Some(Step::rest(...))` と列の終端 `None` を区別する。
- `subdivide_range` は元の譜面上の半開区間全体を子の譜面で置き換える。境界は区間の先頭から丸め、後続の拍を動かさない。ループは展開後のマスと幅をたどる。教材の `split_boundary` とブラウザの `splitScore` を照合する。
- `Tail::Natural` は素材の終わりまで鳴らす。`Cut` と `Fade` は元の Step を越える音にだけ適用する。時刻をずらしても譜面上の終端を保つ。`api_contract.rs` の発音ログ、HTML の `voiceWindow`、`#source` の `voice_window` とゲイン計算を合わせる。
- `LoopMode::Forward` は先頭に戻る。`PingPong` は両端を 1 周に 1 回ずつ通る（`A B C D C B`）。トラックの方式は内側の反復を含む譜面全体に適用し、各発音の波形の向きは保つ。
- 補正後の時刻で並べ、同時刻では生成順を保つ。出力区間は `[start, stop)`。曲頭より早い音は 0 に揃え、先読み幅を超える前倒しや時刻のオーバーフローはエラーにする。
- `Layout` は役割と格納順、または独立した本数を表す。同じ本数から配置を推測しない。対応表は出力番号から入力番号を引く。LFE の番号とサブウーファーの台数は区別する。
- チャンネル間で対応させるのはフレーム数。インターリーブされた値の個数はフレーム数とチャンネル数の積になる。素材の解析や BPM 推定はオフライン DSP 側の設計として扱う。

## 検証の進め方

1. 計算規則を変更したら、本体・DSP・教材それぞれの検証対象に合わせて、実行コードを呼ぶ Kani の性質を追加・更新する。入力の前提とループ展開の根拠を明記し、境界の到達可能性も確認する。
2. `python3 verification/verify.py` で実行する。Kani の準備は `README.md` と `.github/workflows/verify.yml` を参照。反例、未解決の判定、展開不足を区別し、検証できた範囲を報告する。件数や範囲を変えたら資料の第 9 章と `docs/README.md` も更新する。
3. 教材の接続や表示、入出力は該当する実行テストで補う。リポジトリのルートから実行する。

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-features --all-targets -- -D warnings
cargo test --locked --workspace --all-features
cargo test --locked -p sequencer --no-default-features
scripts/build-studio.sh
python3 tests/check_studio.py -v
workdir=$(mktemp -d)
rustc --edition=2021 -Dwarnings --test docs/api_contract.rs -o "$workdir/checks"
"$workdir/checks"
rustc --edition=2021 -Dwarnings --test docs/layout.rs -o "$workdir/layout-checks"
"$workdir/layout-checks"
python3 tests/check_docs.py -v
```

GitHub Pages の公開元は `gh-pages` ブランチのルートで、内容は `main` の `docs/` に対応する。ルートの開発者向け文書と公開資料の変更を区別する。
