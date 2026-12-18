import { readFileSync } from "node:fs";
import { createContext, runInContext, SourceTextModule } from "node:vm";
import { Window } from "happy-dom";

const assets = new URL("../src/", import.meta.url);
const sealing = await Bun.file(new URL("seal.js", assets)).text();
const SECRET = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8";

export async function mountPhone({ url = "https://relay.example/#/", fetch, setup }) {
  const window = new Window({ url });
  const { document } = window;
  document.body.innerHTML = '<div id="app"></div><div id="toasts"></div><div id="sheet-root"></div>';
  const context = createContext({
    window, document, location: window.location, history: window.history,
    navigator: window.navigator, localStorage: window.localStorage,
    Event: window.Event, ResizeObserver: window.ResizeObserver,
    matchMedia: window.matchMedia.bind(window),
    setTimeout: window.setTimeout.bind(window), clearTimeout: window.clearTimeout.bind(window),
    setInterval: () => 0, clearInterval() {},
    crypto, TextEncoder, TextDecoder, TextDecoderStream, AbortSignal, AbortController, URL,
  });
  runInContext(sealing, context);
  const seal = runInContext("Seal", context);
  const link = await seal.derive(SECRET);
  // Pause startup before it loads real links or routes the page.
  seal.links = () => new Promise(() => {});
  const nonceOf = data => seal.b64.decode(data).slice(1, 13);
  const openCall = async options => {
    const { data } = JSON.parse(options.body);
    return { data, request: JSON.parse(await seal.open(link.key, seal.aad.call(), data)) };
  };
  const reply = async (data, payload) => {
    const sealed = await seal.seal(link.key, seal.aad.reply(nonceOf(data)), JSON.stringify(payload));
    return Response.json({ sealed: sealed.data });
  };
  const watch = async (path, options, ...frames) => {
    const data = new URL(path, window.location).searchParams.get("data");
    return new Response(new ReadableStream({
      async start(controller) {
        for (const [index, frame] of frames.entries()) {
          const sealed = await seal.seal(link.key, seal.aad.frame(nonceOf(data), index), JSON.stringify(await frame));
          controller.enqueue(new TextEncoder().encode(`data: ${JSON.stringify({ sealed: sealed.data })}\n\n`));
        }
        options.signal.addEventListener("abort", () => controller.close(), { once: true });
      },
    }));
  };
  if (setup) await setup({ window, context });
  context.fetch = (path, options) => fetch(path, options, { openCall, reply, watch });
  const modules = new Map();
  function load(path, parent) {
    const url = new URL(path, parent?.identifier ?? assets);
    if (!modules.has(url.href)) {
      modules.set(url.href, new SourceTextModule(readFileSync(url, "utf8"), { context, identifier: url.href }));
    }
    return modules.get(url.href);
  }
  const app = load("./app.js");
  await app.link(load);
  await app.evaluate();
  const navigation = load("./navigation.js").namespace;
  const transport = load("./data/transport.js").namespace;
  return {
    window, document, link,
    route: navigation.route, call: transport.call, links: transport.links,
    store: load("./data/store.js").namespace.store,
    waitFor: check => new Promise(resolve => {
      if (check()) return resolve();
      const observer = new window.MutationObserver(() => {
        if (check()) {
          observer.disconnect();
          resolve();
        }
      });
      observer.observe(document.body, { childList: true, subtree: true });
    }),
    async close() {
      navigation.current?.destroy();
      await window.happyDOM.close();
    },
  };
}
