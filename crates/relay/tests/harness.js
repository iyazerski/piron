import { createContext, runInContext } from "node:vm";
import { Window } from "happy-dom";

const app = await Bun.file(new URL("../assets/app.js", import.meta.url)).text();
const sealing = await Bun.file(new URL("../assets/seal.js", import.meta.url)).text();
const SECRET = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8";

export async function mountPhone({
  url = "https://relay.example/#/",
  navigator,
  fetch,
  setup,
} = {}) {
  const window = new Window({ url });
  const { document } = window;
  document.body.innerHTML = '<div id="app"></div><div id="toasts"></div><div id="sheet-root"></div>';
  const context = createContext({
    window, document, location: window.location, history: window.history,
    navigator: navigator ?? window.navigator, localStorage: window.localStorage,
    Event: window.Event, ResizeObserver: window.ResizeObserver,
    matchMedia: window.matchMedia.bind(window),
    setTimeout: window.setTimeout.bind(window), clearTimeout: window.clearTimeout.bind(window),
    setInterval: () => 0, clearInterval() {},
    crypto, TextEncoder, TextDecoder, TextDecoderStream, btoa, atob, AbortSignal, AbortController, URL,
    PROVIDER_MARKS: {},
  });
  runInContext(sealing, context);
  const seal = runInContext("Seal", context);
  const link = await seal.derive(SECRET);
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
  const watch = async (path, options, frame) => {
    const data = new URL(path, window.location).searchParams.get("data");
    const sealed = await seal.seal(link.key, seal.aad.frame(nonceOf(data), 0), JSON.stringify(frame));
    return new Response(new ReadableStream({
      start(controller) {
        controller.enqueue(new TextEncoder().encode(`data: ${JSON.stringify({ sealed: sealed.data })}\n\n`));
        options.signal.addEventListener("abort", () => controller.close(), { once: true });
      },
    }));
  };
  const helpers = { window, document, context, seal, link, openCall, reply, watch };
  if (setup) await setup(helpers);
  context.fetch = (path, options) => fetch(path, options, helpers);
  runInContext(app, context);
  context.link = link;
  return {
    ...helpers,
    run: code => runInContext(code, context),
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
      runInContext("current?.destroy()", context);
      await window.happyDOM.close();
    },
  };
}
