// Gifsmith caption worker: speech-to-text with Whisper (ONNX) via transformers.js.
// Audio arrives as 16 kHz mono Float32Array and never leaves this device. Model weights
// are fetched once from Hugging Face and cached by the browser (Cache Storage).
import { pipeline, env } from "./vendor/transformers-4.3.2.min.js";

env.allowLocalModels = false;
env.useBrowserCache = true;

let asr = null;
let loadedKey = "";

async function load(model, device, report) {
  const key = `${model}|${device}`;
  if (asr && loadedKey === key) return asr;
  if (asr) {
    await asr.dispose?.();
    asr = null;
  }
  const files = new Map();
  const progress_callback = (p) => {
    if (p.status === "progress" && p.file) {
      files.set(p.file, { loaded: p.loaded || 0, total: p.total || 0 });
      let loaded = 0;
      let total = 0;
      for (const f of files.values()) {
        loaded += f.loaded;
        total += f.total;
      }
      report({ stage: "download", loaded, total });
    }
  };
  // WebGPU: fp32 encoder + q4 decoder is the recommended Whisper mix. Wasm: 8-bit.
  const dtype = device === "webgpu" ? { encoder_model: "fp32", decoder_model_merged: "q4" } : "q8";
  asr = await pipeline("automatic-speech-recognition", model, { device, dtype, progress_callback });
  loadedKey = key;
  return asr;
}

self.onmessage = async (e) => {
  const { id, model, device, audio, language } = e.data;
  const report = (p) => self.postMessage({ id, type: "progress", ...p });
  try {
    let usedDevice = device;
    let transcriber;
    try {
      transcriber = await load(model, device, report);
    } catch (err) {
      if (device !== "webgpu") throw err;
      console.warn("[gifsmith] Whisper on WebGPU failed, using Wasm:", err);
      usedDevice = "wasm";
      transcriber = await load(model, "wasm", report);
    }
    report({ stage: "transcribe", device: usedDevice });
    const out = await transcriber(audio, {
      return_timestamps: true,
      chunk_length_s: 30,
      stride_length_s: 5,
      task: "transcribe",
      ...(language ? { language } : {}),
    });
    const chunks = (out.chunks && out.chunks.length ? out.chunks : [{ text: out.text, timestamp: [0, null] }]).map((c) => ({
      text: c.text,
      start: c.timestamp?.[0] ?? 0,
      end: c.timestamp?.[1] ?? null,
    }));
    self.postMessage({ id, type: "result", chunks, device: usedDevice });
  } catch (err) {
    self.postMessage({ id, type: "error", error: String((err && err.message) || err) });
  }
};
