export const $ = (id) => document.getElementById(id);
export const clamp = (x, a, b) => Math.max(a, Math.min(b, x));
export const num = (x) => String(x).padStart(2, "0");
const icons = {
  wave: "M2 10v4m4-8v12m4-15v18m4-13v8m4-11v14m4-9v4",
  grid: "M3 3h7v7H3zM14 3h7v7h-7zM3 14h7v7H3zM14 14h7v7h-7z",
  code: "M7 6l-6 6 6 6m10-12 6 6-6 6M14 4l-4 16",
  book: "M12 6Q7 3 2 5v14q5-2 10 1 5-3 10-1V5q-5-2-10 1v14",
  scan: "M8 3H3v5m13-5h5v5M3 16v5h5m8 0h5v-5M6 12h3l2-4 3 8 2-4h2",
  upload: "M12 16V3M7 8l5-5 5 5M4 15v6h16v-6",
  download: "M12 3v13M7 11l5 5 5-5M4 16v5h16v-5",
  plus: "M5 12h14M12 5v14",
  stop: "M5 5h14v14H5z",
  play: "M6 4v16l14-8Z",
  repeat: "M16 2l4 4-4 4M20 6H8Q3 6 3 11m5 11-4-4 4-4m-4 4h12q5 0 5-5",
  reset: "M3 5v6h6M3 11a9 9 0 1 1 2 7",
  reverse: "M8 4v16m12-15L10 12l10 7Z",
  normalize: "M4 3h16M4 21h16M9 9l3-3 3 3m-6 6 3 3 3-3M12 6v12",
  cut: "M20 4 8 16M20 20 8 8M9 6a3 3 0 1 1-6 0 3 3 0 1 1 6 0m0 12a3 3 0 1 1-6 0 3 3 0 1 1 6 0",
  join: "M2 12h8L6 8m4 4-4 4m16-4h-8l4-4m-4 4 4 4",
  bin: "M3 6h18m-16 0 1 15h12l1-15M9 6V3h6v3m-5 4v7m4-7v7",
  dice: "M3 3h18v18H3zM8 8h.2M12 12h.2M16 16h.2",
};
export function icon(k) {
  return (
    '<svg aria-hidden="true" viewBox="0 0 24 24" fill="' +
    (["play", "stop"].includes(k) ? "currentColor" : "none") +
    '" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="' +
    icons[k] +
    '"/></svg>'
  );
}
document.querySelectorAll("[data-i]").forEach((el) => (el.innerHTML = icon(el.dataset.i)));
export function running(id, yes) {
  const el = $(id);
  el.classList.toggle("running", yes);
  el.innerHTML =
    "<i>" + icon(yes ? "stop" : "play") + "</i>" + (yes ? "停止" : id === "play" ? "再生" : "試聴");
}
let timeout;
export function tell(msg, error = false) {
  clearTimeout(timeout);
  const toast = $("toast");
  toast.hidden = false;
  toast.textContent = msg;
  toast.className = error ? "error" : "";
  timeout = setTimeout(() => (toast.hidden = true), error ? 5200 : 2600);
}
export function el(parent, tag, cls = "", text = "") {
  const node = document.createElement(tag);
  node.className = cls;
  node.textContent = text;
  parent.append(node);
  return node;
}
export function btn(parent, text, action, title = "", cls = "") {
  const b = el(parent, "button", cls, text);
  b.onclick = action;
  if (title) {
    b.title = title;
    b.setAttribute("aria-label", title);
  }
  return b;
}
export function slider(parent, label, id, min, max, step, value, unit, action) {
  const wrap = el(parent, "label", "slider", label);
  const out = el(wrap, "output");
  const input = el(wrap, "input");
  Object.assign(input, { type: "range", id, min, max, step, value });
  input.setAttribute("aria-label", label);
  input.refresh = () => {
    out.textContent = Number(input.value).toFixed(step < 1 ? 2 : 0) + unit;
    input.style.setProperty("--fill", ((input.value - min) / (max - min)) * 100 + "%");
  };
  input.oninput = () => {
    input.refresh();
    action(+input.value);
  };
  input.refresh();
  return input;
}
export function bindNumber(node, cb) {
  let last = node.value;
  node.onchange = () => {
    node.value = node.value === "" ? last : clamp(Math.round(+node.value), +node.min, +node.max);
    last = node.value;
    cb(+node.value);
  };
}
export const pressed = (id) => $(id).getAttribute("aria-pressed") === "true";
export const press = (id, on) => $(id).setAttribute("aria-pressed", on);
export const colors = [
  "#78e4bf",
  "#ffa482",
  "#b1a1ff",
  "#ffd075",
  "#75bafa",
  "#f994be",
  "#99d675",
  "#9ad8e9",
];
export function download(blob, name) {
  const a = document.createElement("a");
  a.href = URL.createObjectURL(blob);
  a.download = name;
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 15000);
}
