// Browser-API glue for Gifsmith's fast export path.
//
// All pixel work (palette, quantizing, dithering, frame diffs, LZW) stays in Rust/Wasm.
// This module only wraps APIs that are JS-native: WebCodecs, Web Workers, and WebGPU.
// Rust imports it via #[wasm_bindgen(module = "/js/engine.js")].
//
// Note: typed arrays passed in from Rust are views into Wasm memory, which are
// invalidated if that memory grows. Every function copies them before its first await.

const CANCELLED = "EXPORT_CANCELLED";
const siteUrl = (path) => new URL(path, document.baseURI);

/* ------------------------------------------------------------------ */
/* File access                                                         */
/* ------------------------------------------------------------------ */

const blobCache = new Map();

async function blobFor(url) {
  let blob = blobCache.get(url);
  if (!blob) {
    blob = await (await fetch(url)).blob();
    blobCache.set(url, blob);
  }
  return blob;
}

export async function urlByteLength(url) {
  return (await blobFor(url)).size;
}

export async function readUrlRange(url, start, end) {
  const blob = await blobFor(url);
  return new Uint8Array(await blob.slice(start, end).arrayBuffer());
}

/* ------------------------------------------------------------------ */
/* Worker pool                                                         */
/* ------------------------------------------------------------------ */

let poolPromise = null;
let nextJobId = 1;

function startWorker(module) {
  return new Promise((resolve, reject) => {
    const worker = new Worker(siteUrl("worker.js"), { type: "module" });
    const timer = setTimeout(() => {
      worker.terminate();
      reject(new Error("worker init timed out"));
    }, 15000);
    worker.onmessage = (e) => {
      const d = e.data || {};
      if (d.type === "ready") {
        clearTimeout(timer);
        worker.onmessage = null;
        resolve(worker);
      } else if (d.type === "init-error") {
        clearTimeout(timer);
        worker.terminate();
        reject(new Error(d.error));
      }
    };
    worker.onerror = (e) => {
      clearTimeout(timer);
      worker.terminate();
      reject(e.error || new Error(e.message || "worker failed to load"));
    };
    worker.postMessage({ type: "init", module });
  });
}

function getPool() {
  if (!poolPromise) {
    poolPromise = (async () => {
      if (typeof Worker === "undefined" || typeof WebAssembly === "undefined") return [];
      const module = await WebAssembly.compileStreaming(fetch(siteUrl("pkg/gifsmith_wasm_bg.wasm")));
      const size = Math.max(2, Math.min(8, navigator.hardwareConcurrency || 4));
      const settled = await Promise.allSettled(Array.from({ length: size }, () => startWorker(module)));
      const workers = settled.filter((s) => s.status === "fulfilled").map((s) => s.value);
      const failed = settled.find((s) => s.status === "rejected");
      if (!workers.length && failed) console.warn("[gifsmith] worker pool unavailable:", failed.reason);
      return workers;
    })().catch((err) => {
      console.warn("[gifsmith] worker pool unavailable:", err);
      return [];
    });
  }
  return poolPromise;
}

/** Number of ready workers (0 when workers are unavailable). Also warms the pool. */
export async function poolSize() {
  return (await getPool()).length;
}

/**
 * Runs `count` jobs across the pool, one in flight per worker.
 * makeJob(i) -> { msg, transfer }; onResult(i, out) is called as results arrive.
 */
function runJobs(workers, count, makeJob, onResult, isCancelled) {
  return new Promise((resolve, reject) => {
    if (count === 0) return resolve();
    let next = 0;
    let done = 0;
    let finished = false;

    const finish = (err) => {
      if (finished) return;
      finished = true;
      for (const w of workers) {
        w.onmessage = null;
        w.onerror = null;
      }
      err ? reject(err) : resolve();
    };

    const dispatch = (worker) => {
      if (finished || next >= count) return;
      if (isCancelled()) return finish(CANCELLED);
      const index = next++;
      const id = nextJobId++;
      const { msg, transfer } = makeJob(index);
      worker.onmessage = (e) => {
        const d = e.data;
        if (!d || d.id !== id) return; // late reply from a cancelled export
        if (d.error) return finish(new Error(d.error));
        onResult(index, d.out);
        done += 1;
        if (done === count) return finish();
        dispatch(worker);
      };
      worker.onerror = (e) => finish(e.error || new Error(e.message || "worker error"));
      worker.postMessage({ ...msg, id }, transfer || []);
    };

    workers.forEach(dispatch);
  });
}

/**
 * Quantizes RGBA frames (Uint8ClampedArray, transferred and therefore consumed)
 * to palette indices in parallel. Returns Array<Uint8Array>.
 */
export async function poolQuantize(frames, width, height, dither, palette, colorCount, lut, onProgress, isCancelled) {
  palette = palette.slice();
  lut = lut.slice();
  const workers = await getPool();
  if (!workers.length) throw new Error("no workers");
  const out = new Array(frames.length);
  let done = 0;
  await runJobs(
    workers,
    frames.length,
    (i) => ({
      msg: { type: "quantize", rgba: frames[i], width, height, dither, palette, colorCount, lut },
      transfer: [frames[i].buffer],
    }),
    (i, res) => {
      out[i] = res;
      onProgress(++done);
    },
    isCancelled,
  );
  return out;
}

/**
 * Frame-diffs and LZW-compresses output frames in parallel.
 * sequence[k] is the source frame index for output frame k; transparent < 0 disables diffs.
 * Returns Array<Uint8Array> of serialized EncodedFrame records, in output order.
 */
export async function poolEncode(indices, sequence, width, height, transparent, onProgress, isCancelled) {
  sequence = sequence.slice();
  const workers = await getPool();
  if (!workers.length) throw new Error("no workers");
  const out = new Array(sequence.length);
  let done = 0;
  await runJobs(
    workers,
    sequence.length,
    (k) => ({
      msg: {
        type: "encode",
        cur: indices[sequence[k]],
        prev: k > 0 && transparent >= 0 ? indices[sequence[k - 1]] : null,
        width,
        height,
        transparent,
      },
    }),
    (k, res) => {
      out[k] = res;
      onProgress(++done);
    },
    isCancelled,
  );
  return out;
}

/* ------------------------------------------------------------------ */
/* WebCodecs decoding                                                  */
/* ------------------------------------------------------------------ */

function readbackCanvas(width, height) {
  const canvas = document.createElement("canvas");
  canvas.width = width;
  canvas.height = height;
  return [canvas, canvas.getContext("2d", { willReadFrequently: true })];
}

/**
 * Decodes MP4 samples with VideoDecoder and returns one RGBA frame (Uint8ClampedArray)
 * per target time: for each target, the latest frame whose timestamp is <= the target,
 * matching what a <video> element shows after seeking there.
 *
 * config: { codec, codedWidth, codedHeight, description? }
 * chunks: Array<{ data: Uint8Array, timestamp, duration, key }> in decode order (µs)
 * crop:   [sx, sy, sw, sh] in display (post-rotation) pixels
 * captions: Array<{ start, end, canvas }> (µs) drawn over frames whose target falls inside
 */
export async function decodeVideoFrames(config, chunks, targetsUs, crop, outW, outH, rotation, overlay, captions, onProgress, isCancelled) {
  if (typeof VideoDecoder === "undefined") throw new Error("WebCodecs is not available");
  targetsUs = Float64Array.from(targetsUs);
  crop = Array.from(crop);
  const support = await VideoDecoder.isConfigSupported(config);
  if (!support.supported) throw new Error(`VideoDecoder doesn't support ${config.codec}`);

  const [, ctx] = readbackCanvas(outW, outH);
  let rotCanvas = null;
  let rotCtx = null;
  const results = new Array(targetsUs.length);
  let ti = 0;
  let prev = null;
  let failure = null;

  const captionFor = (t) => {
    for (let i = captions.length - 1; i >= 0; i--) {
      if (t >= captions[i].start && t < captions[i].end) return captions[i].canvas;
    }
    return null;
  };

  const grab = (frame, caption) => {
    let source = frame;
    if (rotation) {
      const fw = frame.displayWidth;
      const fh = frame.displayHeight;
      const dw = rotation % 180 ? fh : fw;
      const dh = rotation % 180 ? fw : fh;
      if (!rotCanvas) {
        rotCanvas = document.createElement("canvas");
        rotCanvas.width = dw;
        rotCanvas.height = dh;
        rotCtx = rotCanvas.getContext("2d");
      }
      rotCtx.setTransform(1, 0, 0, 1, 0, 0);
      if (rotation === 90) rotCtx.setTransform(0, 1, -1, 0, dw, 0);
      else if (rotation === 180) rotCtx.setTransform(-1, 0, 0, -1, dw, dh);
      else if (rotation === 270) rotCtx.setTransform(0, -1, 1, 0, 0, dh);
      rotCtx.drawImage(frame, 0, 0, fw, fh);
      source = rotCanvas;
    }
    ctx.clearRect(0, 0, outW, outH);
    ctx.drawImage(source, crop[0], crop[1], crop[2], crop[3], 0, 0, outW, outH);
    if (overlay) ctx.drawImage(overlay, 0, 0);
    if (caption) ctx.drawImage(caption, 0, 0);
    return ctx.getImageData(0, 0, outW, outH).data;
  };

  // Assign `frame` to every remaining target earlier than `limitUs`.
  const fill = (frame, limitUs) => {
    let data = null;
    let dataCaption = null;
    while (ti < targetsUs.length && targetsUs[ti] < limitUs) {
      const caption = captionFor(targetsUs[ti]);
      if (data && caption === dataCaption) {
        results[ti++] = data.slice();
      } else {
        data = grab(frame, caption);
        dataCaption = caption;
        results[ti++] = data;
      }
    }
    if (data) onProgress(ti);
  };

  const decoder = new VideoDecoder({
    output: (frame) => {
      try {
        if (failure) return frame.close();
        // 1µs tolerance: a target equal to a frame's timestamp shows that frame.
        const limit = frame.timestamp - 1;
        if (prev) {
          fill(prev, limit);
          prev.close();
        } else {
          fill(frame, limit);
        }
        prev = frame;
      } catch (err) {
        failure = err;
        frame.close();
      }
    },
    error: (err) => {
      failure = err;
    },
  });

  const cleanup = () => {
    if (prev) prev.close();
    prev = null;
    if (decoder.state !== "closed") decoder.close();
  };

  try {
    decoder.configure(config);
    for (const c of chunks) {
      if (failure) throw failure;
      if (isCancelled()) throw CANCELLED;
      if (ti >= targetsUs.length) break; // every target already has a frame
      while (decoder.decodeQueueSize > 6) {
        await new Promise((r) => {
          if ("ondequeue" in decoder) decoder.addEventListener("dequeue", r, { once: true });
          else setTimeout(r, 1);
        });
      }
      decoder.decode(
        new EncodedVideoChunk({
          type: c.key ? "key" : "delta",
          timestamp: c.timestamp,
          duration: c.duration,
          data: c.data,
        }),
      );
    }
    await decoder.flush();
    if (failure) throw failure;
    if (prev) fill(prev, Infinity);
    if (ti < targetsUs.length) throw new Error(`decoded ${ti} of ${targetsUs.length} frames`);
    return results;
  } finally {
    cleanup();
  }
}

/* ------------------------------------------------------------------ */
/* WebGPU quantizing (Bayer / no dither)                               */
/* ------------------------------------------------------------------ */

const SHADER = /* wgsl */ `
struct Params {
  width: u32,
  height: u32,
  count: u32,
  mode: u32,            // 1 = Bayer 4x4, 2 = none
  bayer: array<vec4<f32>, 4>,
};
@group(0) @binding(0) var<storage, read> src: array<u32>;
@group(0) @binding(1) var<storage, read> lut: array<u32>;
@group(0) @binding(2) var<storage, read_write> dst: array<u32>;
@group(0) @binding(3) var<uniform> P: Params;

fn lutAt(k: u32) -> u32 {
  return (lut[k >> 2u] >> ((k & 3u) * 8u)) & 255u;
}

fn quantize(p: u32) -> u32 {
  let c = src[p];
  var r = f32(c & 255u);
  var g = f32((c >> 8u) & 255u);
  var b = f32((c >> 16u) & 255u);
  if (P.mode == 1u) {
    let fp = p % (P.width * P.height);
    let x = fp % P.width;
    let y = fp / P.width;
    let o = P.bayer[y & 3u][x & 3u];
    r = clamp(r + o, 0.0, 255.0);
    g = clamp(g + o, 0.0, 255.0);
    b = clamp(b + o, 0.0, 255.0);
  }
  let k = ((u32(r) >> 3u) << 10u) | ((u32(g) >> 3u) << 5u) | (u32(b) >> 3u);
  return lutAt(k);
}

@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) nwg: vec3<u32>) {
  let i = gid.y * nwg.x * 256u + gid.x;
  let base = i * 4u;
  if (base >= P.count) { return; }
  var packed = 0u;
  for (var j = 0u; j < 4u; j = j + 1u) {
    let p = base + j;
    if (p < P.count) {
      packed = packed | (quantize(p) << (j * 8u));
    }
  }
  dst[i] = packed;
}`;

let gpuPromise = null;

function getGpu() {
  if (!gpuPromise) {
    gpuPromise = (async () => {
      if (!navigator.gpu) return null;
      const adapter = await navigator.gpu.requestAdapter();
      if (!adapter) return null;
      const device = await adapter.requestDevice();
      device.lost.then(() => {
        gpuPromise = null;
      });
      const pipeline = await device.createComputePipelineAsync({
        layout: "auto",
        compute: { module: device.createShaderModule({ code: SHADER }), entryPoint: "main" },
      });
      return { device, pipeline };
    })().catch((err) => {
      console.warn("[gifsmith] WebGPU unavailable:", err);
      gpuPromise = null;
      return null;
    });
  }
  return gpuPromise;
}

export async function gpuAvailable() {
  return !!(await getGpu());
}

const BAYER_4X4 = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5];

/**
 * Quantizes RGBA frames on the GPU with the same LUT and Bayer offsets as the Rust path.
 * mode: 1 = Bayer, 2 = none. Frames are left intact. Returns Array<Uint8Array>.
 */
export async function gpuQuantize(frames, width, height, mode, spread, lut, onProgress, isCancelled) {
  lut = lut.slice();
  const gpu = await getGpu();
  if (!gpu) throw new Error("WebGPU unavailable");
  const { device, pipeline } = gpu;

  const framePx = width * height;
  const maxBinding = device.limits.maxStorageBufferBindingSize;
  const framesPerBatch = Math.max(1, Math.min(frames.length, Math.floor(Math.min(maxBinding, 64 << 20) / (framePx * 4))));

  // Bayer offsets computed in f32 exactly as Rust does: (n/16 - 0.5) * spread.
  const params = new ArrayBuffer(80);
  const u = new Uint32Array(params, 0, 4);
  const bayer = new Float32Array(params, 16, 16);
  for (let i = 0; i < 16; i++) bayer[i] = Math.fround(Math.fround(BAYER_4X4[i] / 16 - 0.5) * Math.fround(spread));

  const lutBuf = device.createBuffer({ size: lut.byteLength, usage: GPUBufferUsage.STORAGE | GPUBufferUsage.COPY_DST });
  device.queue.writeBuffer(lutBuf, 0, lut);
  const paramBuf = device.createBuffer({ size: 80, usage: GPUBufferUsage.UNIFORM | GPUBufferUsage.COPY_DST });

  const out = new Array(frames.length);
  const buffers = [lutBuf, paramBuf];
  try {
    for (let first = 0; first < frames.length; first += framesPerBatch) {
      if (isCancelled()) throw CANCELLED;
      const n = Math.min(framesPerBatch, frames.length - first);
      const count = n * framePx;
      const outWords = Math.ceil(count / 4);

      const srcBuf = device.createBuffer({ size: count * 4, usage: GPUBufferUsage.STORAGE | GPUBufferUsage.COPY_DST });
      const dstBuf = device.createBuffer({ size: outWords * 4, usage: GPUBufferUsage.STORAGE | GPUBufferUsage.COPY_SRC });
      const readBuf = device.createBuffer({ size: outWords * 4, usage: GPUBufferUsage.MAP_READ | GPUBufferUsage.COPY_DST });
      buffers.push(srcBuf, dstBuf, readBuf);

      for (let f = 0; f < n; f++) {
        const px = frames[first + f];
        device.queue.writeBuffer(srcBuf, f * framePx * 4, px.buffer, px.byteOffset, px.byteLength);
      }
      u.set([width, height, count, mode]);
      device.queue.writeBuffer(paramBuf, 0, params);

      const bind = device.createBindGroup({
        layout: pipeline.getBindGroupLayout(0),
        entries: [
          { binding: 0, resource: { buffer: srcBuf } },
          { binding: 1, resource: { buffer: lutBuf } },
          { binding: 2, resource: { buffer: dstBuf } },
          { binding: 3, resource: { buffer: paramBuf } },
        ],
      });
      const groups = Math.ceil(outWords / 256);
      const gx = Math.min(groups, 65535);
      const gy = Math.ceil(groups / gx);
      const enc = device.createCommandEncoder();
      const pass = enc.beginComputePass();
      pass.setPipeline(pipeline);
      pass.setBindGroup(0, bind);
      pass.dispatchWorkgroups(gx, gy);
      pass.end();
      enc.copyBufferToBuffer(dstBuf, 0, readBuf, 0, outWords * 4);
      device.queue.submit([enc.finish()]);

      await readBuf.mapAsync(GPUMapMode.READ);
      const bytes = new Uint8Array(readBuf.getMappedRange());
      for (let f = 0; f < n; f++) {
        out[first + f] = bytes.slice(f * framePx, (f + 1) * framePx);
      }
      readBuf.unmap();
      for (const b of [srcBuf, dstBuf, readBuf]) b.destroy();
      buffers.length = 2;
      onProgress(first + n);
    }
    return out;
  } finally {
    for (const b of buffers) b.destroy();
  }
}

/* ------------------------------------------------------------------ */
/* Auto-captions (Whisper via transformers.js, in a worker)            */
/* ------------------------------------------------------------------ */

let captionWorker = null;
let nextCaptionId = 1;

function getCaptionWorker() {
  if (!captionWorker) {
    captionWorker = new Worker(siteUrl("caption-worker.js"), { type: "module" });
  }
  return captionWorker;
}

/** Decodes a file's first audio track to 16 kHz mono and returns [start, end) seconds. */
async function audioSlice(url, startS, endS) {
  const bytes = await (await blobFor(url)).arrayBuffer();
  const ctx = new OfflineAudioContext({ numberOfChannels: 1, length: 1, sampleRate: 16000 });
  let buffer;
  try {
    buffer = await ctx.decodeAudioData(bytes);
  } catch {
    throw new Error("This clip has no audio track the browser can decode.");
  }
  const rate = buffer.sampleRate;
  const from = Math.max(0, Math.floor(startS * rate));
  const to = Math.min(buffer.length, Math.ceil(endS * rate));
  const mono = new Float32Array(Math.max(0, to - from));
  for (let c = 0; c < buffer.numberOfChannels; c++) {
    const data = buffer.getChannelData(c);
    for (let i = 0; i < mono.length; i++) mono[i] += data[from + i] / buffer.numberOfChannels;
  }
  let peak = 0;
  for (let i = 0; i < mono.length; i += 64) peak = Math.max(peak, Math.abs(mono[i]));
  return { audio: mono, silent: peak < 0.003 };
}

/**
 * Transcribes [startS, endS] of a clip's audio. onProgress(stage, fraction|-1, detail).
 * Returns Array<{ start, end, text }> in clip time (seconds).
 */
export async function transcribeClip(url, startS, endS, model, language, onProgress) {
  onProgress("audio", -1, "");
  const { audio, silent } = await audioSlice(url, startS, endS);
  if (!audio.length) throw new Error("The selection has no audio.");
  if (silent) throw new Error("The selection's audio is silent.");

  let device = "wasm";
  if (navigator.gpu) {
    try {
      if (await navigator.gpu.requestAdapter()) device = "webgpu";
    } catch {}
  }

  const worker = getCaptionWorker();
  const id = nextCaptionId++;
  const chunks = await new Promise((resolve, reject) => {
    const onMessage = (e) => {
      const d = e.data;
      if (!d || d.id !== id) return;
      if (d.type === "progress") {
        if (d.stage === "download") onProgress("download", d.total ? d.loaded / d.total : -1, `${(d.loaded / 1048576).toFixed(0)} of ${(d.total / 1048576).toFixed(0)} MB`);
        else onProgress(d.stage, -1, d.device || "");
        return;
      }
      worker.removeEventListener("message", onMessage);
      worker.removeEventListener("error", onError);
      d.type === "result" ? resolve(d.chunks) : reject(new Error(d.error));
    };
    const onError = (e) => {
      worker.removeEventListener("message", onMessage);
      worker.removeEventListener("error", onError);
      captionWorker = null;
      reject(e.error || new Error(e.message || "Caption worker failed to load."));
    };
    worker.addEventListener("message", onMessage);
    worker.addEventListener("error", onError);
    worker.postMessage({ id, model, device, audio, language }, [audio.buffer]);
  });

  const span = endS - startS;
  return chunks
    .map((c) => ({
      start: startS + Math.max(0, Math.min(span, c.start)),
      end: startS + Math.max(0, Math.min(span, c.end ?? span)),
      text: String(c.text || "").trim(),
    }))
    .filter((c) => c.text && c.end > c.start);
}
