// One dedicated worker per recording. Terminating it releases the model and WASM heap.
const base = "https://raw.githubusercontent.com/dkaraush/tinyasr/c2e03f26442ab2e4b9e14c3919a85eede2f86d84/";
const assets = [
  ["web/tinyasr.wasm", "/q9nT4W2b/gCQzl/PBDxA9Xu+S/64ndJBgHqRa8usOc="],
  ["models/en-ru-uk.tzf.gz", "UhXU5skLnBGfEmeGLYODO6W26pwoxd9Ovv5CZeJvL1M="],
  ["models/silero_vad.onnx.gz", "T0/QlPfQWoUtA3xcGQyR/SwLhwR/T3iNpjrXMi5/vBM="],
];

async function verified(response, hash) {
  const bytes = await response.arrayBuffer();
  const digest = await crypto.subtle.digest("SHA-256", bytes);
  return new Uint8Array(digest).toBase64() === hash ? bytes : null;
}

async function asset(cache, [path, hash], download) {
  const url = base + path;
  const cached = await cache.match(url);
  let bytes = cached && await verified(cached, hash);
  if (!bytes) {
    if (!download) return null;
    const response = await fetch(url, { credentials: "omit", referrerPolicy: "no-referrer", signal: AbortSignal.timeout(300000) });
    if (!response.ok) throw new Error("Couldn't download TinyASR.");
    bytes = await verified(response, hash);
    if (!bytes) throw new Error("TinyASR download failed verification.");
    await cache.put(url, new Response(bytes));
  }
  if (!path.endsWith(".gz")) return new Uint8Array(bytes);
  const stream = new Blob([bytes]).stream().pipeThrough(new DecompressionStream("gzip"));
  return new Uint8Array(await new Response(stream).arrayBuffer());
}

let api, file;
let text = "";

function put(bytes) {
  const ptr = api.tinyasr_alloc(bytes.length);
  new Uint8Array(api.memory.buffer, ptr, bytes.length).set(bytes);
  return ptr;
}

function string(ptr) {
  const bytes = new Uint8Array(api.memory.buffer);
  return new TextDecoder().decode(bytes.subarray(ptr, bytes.indexOf(0, ptr)));
}

async function prepare(download) {
  const cache = await caches.open("piron-tinyasr-v1");
  const files = await Promise.all(assets.map(item => asset(cache, item, download)));
  if (files.includes(null)) return postMessage({ type: "confirm" });
  const [wasm, model, vad] = files;
  const { instance } = await WebAssembly.instantiate(wasm, { env: { now: () => performance.now() } });
  api = instance.exports;
  const err = api.tinyasr_alloc(256);
  const a = put(model), v = put(vad);
  const models = api.tinyasr_load(a, model.length, v, vad.length, err, 256);
  api.tinyasr_dealloc(a, model.length);
  api.tinyasr_dealloc(v, vad.length);
  if (!models) throw new Error(string(err));
  const lang = put(new TextEncoder().encode("en\0"));
  file = api.tinyasr_file_new(models, lang, 4, err, 256);
  if (!file) throw new Error(string(err));
  postMessage({ type: "ready" });
}

function drain() {
  for (let ptr; (ptr = api.tinyasr_file_next(file));) {
    for (const word of JSON.parse(string(ptr))) {
      if (text && !word.join) text += " ";
      text += word.text;
    }
  }
}

self.onmessage = async ({ data }) => {
  try {
    if (data.type === "prepare") return await prepare(data.download);
    if (data.type === "finish") {
      api.tinyasr_file_finish(file);
      drain();
      postMessage({ type: "result", text });
    } else {
      const samples = data.samples;
      const ptr = put(new Uint8Array(samples.buffer));
      api.tinyasr_file_push(file, ptr, samples.length);
      api.tinyasr_dealloc(ptr, samples.byteLength);
      drain();
    }
  } catch (error) {
    postMessage({ type: "error", message: error.message });
  }
};
