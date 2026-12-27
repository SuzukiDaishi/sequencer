// ミックスは UI と再生スレッドの外で実行する。登録内容に変更があるときだけ PCM を送る。
import { load } from "./bridge.js";
const ready = load();
self.onmessage = async ({ data: { id, pads, project } }) => {
  try {
    const { w, input, compose } = await ready;
    if (pads) {
      w.clear_pads();
      for (const pad of pads) {
        input(pad);
        if (!w.register()) throw Error("波形を登録できません");
      }
    }
    const pcm = compose(project);
    self.postMessage({ id, pcm }, [pcm.buffer]);
  } catch (e) {
    self.postMessage({ id, error: e.message });
  }
};
