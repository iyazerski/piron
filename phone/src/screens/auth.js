import { icon } from "../ui/icons.js";
import { h, haptic, isIOS, isStandalone, sheet, toast } from "../ui/components.js";
import { b64, loadLinks, post, refreshPush } from "../data/transport.js";
import { route } from "../navigation.js";

async function createPasskey(pair) {
  const { flow, options } = await post("/auth/register/start", { pair });
  const o = options.publicKey;
  o.challenge = b64.decode(o.challenge);
  o.user.id = b64.decode(o.user.id);
  o.excludeCredentials = (o.excludeCredentials || []).map(c => ({ ...c, id: b64.decode(c.id) }));
  const cred = await navigator.credentials.create({ publicKey: o });
  await post("/auth/register/finish", { flow, credential: {
    id: cred.id, rawId: b64.encode(cred.rawId), type: cred.type,
    response: {
      clientDataJSON: b64.encode(cred.response.clientDataJSON),
      attestationObject: b64.encode(cred.response.attestationObject),
      transports: cred.response.getTransports?.() || [],
    },
    extensions: cred.getClientExtensionResults(),
  } });
}

async function signInWithPasskey() {
  const { flow, options } = await post("/auth/login/start");
  const o = options.publicKey;
  o.challenge = b64.decode(o.challenge);
  o.allowCredentials = (o.allowCredentials || []).map(c => ({ ...c, id: b64.decode(c.id) }));
  const cred = await navigator.credentials.get({ publicKey: o });
  const r = cred.response;
  await post("/auth/login/finish", { flow, credential: {
    id: cred.id, rawId: b64.encode(cred.rawId), type: cred.type,
    response: {
      clientDataJSON: b64.encode(r.clientDataJSON),
      authenticatorData: b64.encode(r.authenticatorData),
      signature: b64.encode(r.signature),
      userHandle: r.userHandle ? b64.encode(r.userHandle) : null,
    },
    extensions: cred.getClientExtensionResults(),
  } });
}

function parsePairLink(raw) {
  const value = (raw || "").trim();
  if (!value) throw new Error("Paste the pairing link from Piron's Settings.");
  let hash = value;
  if (/^https?:\/\//i.test(value)) {
    let url;
    try { url = new URL(value); } catch { throw new Error("That doesn't look like a Piron pairing link."); }
    if (url.origin !== location.origin) throw new Error(`This link is for ${url.host}, not ${location.host}.`);
    hash = url.hash;
  }
  const idx = hash.indexOf("#/pair/");
  if (idx < 0) throw new Error("That doesn't look like a Piron pairing link.");
  const parts = hash.slice(idx + 2).split("/").map(decodeURIComponent);
  if (parts[0] !== "pair" || !parts[1] || !parts[2]) {
    throw new Error("The pairing link is incomplete. Copy it again from Piron's Settings.");
  }
  return { code: parts[1], secret: parts[2] };
}

export function pasteLinkSheet() {
  haptic(5);
  sheet(close => {
    const input = h("input", {
      class: "field",
      type: "url",
      placeholder: "Paste pairing link…",
      autocomplete: "off",
      autocapitalize: "off",
      spellcheck: "false",
    });
    const submit = () => {
      try {
        const { code, secret } = parsePairLink(input.value);
        // Replace the sheet entry without racing an asynchronous Back.
        close(true);
        history.replaceState(null, "", `#/pair/${encodeURIComponent(code)}/${encodeURIComponent(secret)}`);
        route();
      } catch (e) {
        toast({ title: "Couldn't use that link", body: e.message, kind: "error", timeout: 5000 });
      }
    };
    input.addEventListener("keydown", e => { if (e.key === "Enter") { e.preventDefault(); submit(); } });
    setTimeout(() => input.focus(), 50);
    return [
      h("h2", {}, "Link a computer"),
      h("div", { class: "note" }, "In Piron Settings → Phone on your computer, click Link phone, then Copy link and paste it below."),
      input,
      h("button", { class: "btn solid full", onclick: submit }, "Link"),
    ];
  });
}

const LINK_HINT = "On your computer, open Piron's Settings → Phone, choose Link phone, and scan the QR code or copy the link.";

export function signInView(hasPasskey = true) {
  const btn = h("button", { class: "btn solid" }, icon("key"), "Sign in with passkey");
  const paste = h("button", { class: "btn", onclick: pasteLinkSheet }, "Paste a pairing link");
  const actions = h("div", { class: "pair-actions" }, hasPasskey && btn, paste);
  const el = h("div", { class: "view" }, h("div", { class: "signin" },
    h("img", { src: "/icon-192.png", alt: "" }),
    h("h1", {}, "Piron"),
    h("p", {}, hasPasskey ? "Your pi chats, from anywhere." : LINK_HINT),
    actions,
    hasPasskey && h("div", { class: "pair-tip" }, "First time? ", LINK_HINT)));
  btn.addEventListener("click", async () => {
    btn.disabled = true;
    try {
      await signInWithPasskey();
      haptic(10);
      location.hash = "#/";
      route();
    } catch (e) {
      if (e.name !== "NotAllowedError") toast({ title: "Couldn't sign in", body: e.message, kind: "error", timeout: 6000 });
    } finally { btn.disabled = false; }
  });
  return { kind: "signin", el, destroy() {} };
}

export function pairView(code, secret) {
  const text = h("p", {}, "Checking the code…");
  const actions = h("div", { class: "pair-actions" });
  const tip = h("div", { class: "pair-tip hide" });
  const el = h("div", { class: "view" }, h("div", { class: "signin" },
    h("img", { src: "/icon-192.png", alt: "" }),
    h("h1", {}, "Link this phone"), text, actions, tip));
  const done = async machine => {
    text.textContent = `Connecting to ${machine.name}…`;
    actions.replaceChildren();
    tip.classList.add("hide");
    for (let i = 0; i < 20; i++) {
      const { machines } = await post("/api/machines");
      if (machines.find(m => m.id === machine.id)?.status.online) break;
      await new Promise(r => setTimeout(r, 500));
    }
    haptic(10);
    toast({ title: `Linked to ${machine.name}`, kind: "done", timeout: 2600 });
    // Replace the pairing page, so Back doesn't claim a spent code again.
    history.replaceState(null, "", "#/");
    route();
  };
  const claim = async () => {
    const { machine } = await post("/api/pair/claim", { code });
    await Seal.link(machine.id, secret);
    await loadLinks();
    refreshPush();
    await done(machine);
  };
  const failed = (title, e) => {
    if (e.name !== "NotAllowedError") toast({ title, body: e.message, kind: "error", timeout: 6000 });
  };
  const button = (label, solid, run, title) => {
    const btn = h("button", { class: solid ? "btn solid" : "btn" }, icon("key"), label);
    btn.addEventListener("click", async () => {
      for (const b of actions.querySelectorAll("button")) b.disabled = true;
      try { await run(); await claim(); }
      catch (e) { failed(title, e); }
      finally { for (const b of actions.querySelectorAll("button")) b.disabled = false; }
    });
    return btn;
  };
  (async () => {
    if (!secret) {
      text.textContent = "This code is from an older Piron. Update Piron on your computer, then link again.";
      return;
    }
    let info;
    try { info = await post("/auth/pair", { code }); }
    catch (e) {
      text.textContent = `This code doesn't work anymore. ${LINK_HINT}`;
      return;
    }
    if (info.signedIn) {
      text.textContent = `Linking to ${info.name}…`;
      try { await claim(); } catch (e) { failed("Couldn't link", e); text.textContent = e.message; }
      return;
    }
    if (info.known) {
      text.textContent = `Link this phone to ${info.name}. Sign in with your passkey, or create a new passkey if this device doesn't have one.`;
      if (info.hasPasskey) actions.append(button("Sign in with passkey", true, signInWithPasskey, "Couldn't sign in"));
      actions.append(button("Create a passkey", !info.hasPasskey, () => createPasskey(code), "Couldn't create the passkey"));
    } else {
      text.textContent = `Use Piron on ${info.name} from this phone. A passkey keeps your account signed in; your password manager saves it.`;
      actions.append(button("Create a passkey", true, () => createPasskey(code), "Couldn't create the passkey"));
      if (info.hasPasskey) actions.append(button("Sign in with existing passkey", false, signInWithPasskey, "Couldn't sign in"));
    }
    if (isIOS() && !isStandalone()) {
      tip.textContent = "Using iPhone? Add Piron to your Home Screen first (Share → Add to Home Screen), then open it from your Home Screen and tap Paste a pairing link so keys and notifications stay in the app.";
      tip.classList.remove("hide");
    }
  })();
  return { kind: "pair", el, destroy() {} };
}
