// Gifsmith export worker: runs per-frame quantizing and LZW compression in Rust/Wasm.
// The main thread compiles the Wasm module once and hands it to each worker.
import init, { worker_quantize, worker_encode_frame } from "./pkg/gifsmith_wasm.js";

self.onmessage = async (e) => {
  const m = e.data;
  if (m.type === "init") {
    try {
      await init({ module_or_path: m.module });
      self.postMessage({ type: "ready" });
    } catch (err) {
      self.postMessage({ type: "init-error", error: String((err && err.message) || err) });
    }
    return;
  }
  try {
    let out;
    if (m.type === "quantize") {
      out = worker_quantize(m.rgba, m.width, m.height, m.dither, m.palette, m.colorCount, m.lut);
    } else if (m.type === "encode") {
      out = worker_encode_frame(m.cur, m.prev ?? undefined, m.width, m.height, m.transparent);
    } else {
      throw new Error(`Unknown job type: ${m.type}`);
    }
    self.postMessage({ id: m.id, out }, [out.buffer]);
  } catch (err) {
    self.postMessage({ id: m.id, error: String((err && err.message) || err) });
  }
};
