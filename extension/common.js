// All site access is transient and initiated by a user gesture.
export const HOST = "app.jetfetch.bridge";

export function makeRequest(mode, input) {
  const links = input.split(/\r?\n/).map(s => s.trim()).filter(Boolean);
  if (!links.length || links.length > 100 || (mode === "video" && links.length !== 1)) {
    throw new Error("invalid");
  }
  for (const link of links) {
    const u = new URL(link);
    const allowed = mode === "video" ? ["http:", "https:"] : ["http:", "https:", "ftp:", "magnet:"];
    if (!allowed.includes(u.protocol) || u.username || u.password || link.length >= 16384) {
      throw new Error("invalid");
    }
    if (u.protocol === "magnet:" && !u.searchParams.getAll("xt").some(
      xt => /^urn:btih:(?:[0-9a-f]{40}|[a-z2-7]{32})$/i.test(xt)
    )) throw new Error("invalid");
  }
  const message = mode === "video" ? {mode, url: links[0]} : {mode: "direct", links};
  if (new TextEncoder().encode(JSON.stringify(message)).length > 65536) throw new Error("invalid");
  return message;
}

export async function send(mode, input) {
  let message;
  try {
    message = makeRequest(mode, input);
  } catch {
    return "invalid";
  }
  try {
    const reply = await chrome.runtime.sendNativeMessage(HOST, message);
    return reply?.ok ? "sent" : "rejected";
  } catch {
    return "setup";
  }
}

export function locale(value) {
  const s = value.toLowerCase().replaceAll("_", "-");
  if (s.split("-")[0] !== "zh") return "en";
  return /-(hant|tw|hk|mo)(-|$)/.test(s) ? "zh_TW" : "zh_CN";
}

export async function catalog() {
  const { language } = await chrome.storage.local.get({language: "auto"});
  const selected = locale(language === "auto" ? chrome.i18n.getUILanguage() : language);
  const response = await fetch(chrome.runtime.getURL(`_locales/${selected}/messages.json`));
  const messages = await response.json();
  return {language, t: key => messages[key]?.message || chrome.i18n.getMessage(key) || key};
}

// This function runs in an isolated world in just the active tab. No cookies,
// response bodies, request headers or browser history are read.
export function scanPage() {
  const candidates = new Map();
  function add(value, kind) {
    if (!value || candidates.size >= 40) return;
    try {
      const url = new URL(value, document.baseURI);
      if (!/^https?:$/.test(url.protocol) || url.username || url.password) return;
      if (!candidates.has(url.href)) {
        const filename = url.pathname.split("/").pop() || "/";
        candidates.set(url.href, {url: url.href, label: kind + "  ·  " + url.hostname + " / " + filename});
      }
    } catch { /* Ignore invalid markup. */ }
  }
  for (const element of document.querySelectorAll("video, audio, video source, audio source")) {
    add(element.currentSrc || element.getAttribute("src"), element.tagName === "AUDIO" ? "Audio" : "Media");
  }
  for (const meta of document.querySelectorAll('meta[property="og:video"], meta[property="og:video:url"], meta[name="twitter:player:stream"]')) {
    add(meta.content, "OG");
  }
  for (const asset of performance.getEntriesByType("resource")) {
    const ext = asset.name.match(/\.(m3u8|mpd|mp4|webm|m4a|mp3|mov)(?:[?#]|$)/i);
    if (ext) add(asset.name, ext[1].toUpperCase());
  }
  return [...candidates.values()];
}
