import {catalog, scanPage, send} from "./common.js";

const el = id => document.getElementById(id);
const input = el("input");
let mode = "video";
let t;
function status(key) {
  el("status").textContent = t(key);
  el("status").dataset.state = key;
}
function setMode(next) {
  mode = next;
  for (const key of ["video", "direct"]) {
    el(key).setAttribute("aria-pressed", String(key === mode));
  }
  el("label").textContent = t(mode === "video" ? "pageLabel" : "linksLabel");
  el("media-panel").hidden = next !== "video";
  status("notice");
}
async function translate() {
  const current = await catalog();
  t = current.t;
  document.documentElement.lang = current.language === "auto"
    ? chrome.i18n.getUILanguage() : current.language.replace("_", "-");
  el("language").value = current.language;
  for (const node of document.querySelectorAll("[data-i]")) node.textContent = t(node.dataset.i);
  setMode(mode);
}
await translate();
await chrome.action.setBadgeText({text: ""});
const [tab] = await chrome.tabs.query({active: true, currentWindow: true});
if (/^https?:/i.test(tab?.url)) input.value = tab.url;
for (const key of ["direct", "video"]) el(key).onclick = () => setMode(key);
el("language").onchange = async () => {
  await chrome.storage.local.set({language: el("language").value});
  await translate();
};
el("scan").onclick = async () => {
  const results = el("results");
  results.hidden = true;
  results.replaceChildren();
  try {
    const [{result}] = await chrome.scripting.executeScript({target: {tabId: tab.id}, func: scanPage});
    if (!result?.length) return status("empty");
    for (const {url, label} of result) {
      const choice = document.createElement("button");
      choice.textContent = label;
      choice.onclick = () => {
        input.value = url;
        status("notice");
      };
      results.append(choice);
    }
    results.hidden = false;
    status("choose");
  } catch {
    status("unavailable");
  }
};
el("send").onclick = async () => {
  el("send").disabled = true;
  try {
    status(await send(mode, input.value));
  } finally {
    el("send").disabled = false;
  }
};
