import en from "./locales/en.json";
import simplified from "./locales/zh-CN.json";
import traditional from "./locales/zh-TW.json";
import { detect } from "./locale.js";
import icons from "./icons.js";

const $ = selector => document.querySelector(selector);
const all = selector => document.querySelectorAll(selector);
const words = { en, "zh-CN": simplified, "zh-TW": traditional };
const memory = {
  get(key) { try { return localStorage.getItem("jetfetch." + key); } catch { return null; } },
  set(key, value) { try { localStorage.setItem("jetfetch." + key, value); } catch { /* Storage can be disabled. */ } }
};
const platforms = {
  mac: ["JetFetch-macOS-universal", "brew install aria2"],
  win: ["JetFetch-Windows-X64", "choco install aria2"],
  linux: ["JetFetch-Linux-X64", "sudo apt install aria2 libvulkan1 libxkbcommon-x11-0 libfontconfig1"]
};
const shots = {
  dashboard: "dashboard",
  torrent: "bt-map",
  video: "site-video",
  queue: "queue",
  feeds: "site-subs"
};
const userAgent = navigator.userAgentData?.platform || navigator.platform || "";
let platform = /Win/i.test(userAgent) ? "win" : /Linux/i.test(userAgent) ? "linux" : "mac";
let screen = "dashboard";
let current = "en";
let theme = memory.get("theme") === "light" ? "light" : "dark";
const t = key => words[current][key] || en[key];

function icon(node, key) {
  node.setAttribute("aria-hidden", "true");
  node.innerHTML = icons[key];
}
for (const node of all("[data-icon]")) icon(node, node.dataset.icon);

function updateScreen() {
  const name = screen === "dashboard" ? (current === "zh-CN" ? "chinese-chart" :
    theme === "light" ? "daylight" : "dashboard") : shots[screen];
  const image = $("#preview");
  const src = "./screens/" + name + ".webp";
  if (image.getAttribute("src") !== src) {
    image.src = src;
    if (!matchMedia("(prefers-reduced-motion: reduce)").matches) {
      image.animate([{ opacity: .52, transform: "translateY(4px)" }, { opacity: 1, transform: "none" }], {duration: 260});
    }
  }
  image.alt = "JetFetch · " + t(screen);
  $("#caption").textContent = t(screen + "Caption");
  for (const button of all("[data-screen]")) {
    button.setAttribute("aria-pressed", String(button.dataset.screen === screen));
  }
}

function updatePlatform() {
  for (const button of all("[data-os]")) {
    button.setAttribute("aria-pressed", String(button.dataset.os === platform));
  }
  $("#dependency").textContent = t(platform);
  const [name, command] = platforms[platform];
  $("#package").textContent = name;
  $("#command").textContent = command;
}

function changeAppearance() {
  document.documentElement.className = theme;
  document.documentElement.dataset.theme = theme;
  $("meta[name=theme-color]").content = theme === "dark" ? "#060914" : "#f2f7ff";
  icon($("#theme span"), theme === "dark" ? "sun" : "moon");
  updateScreen();
}

function translate() {
  const selected = $("#language").value;
  current = selected === "system" ? detect(navigator.languages?.[0] || navigator.language || "en") : selected;
  document.documentElement.lang = current;
  document.title = t("title") + " | " + t("first") + (current === "en" ? " " : "") + t("second");
  $("meta[name=description]").content = t("intro");
  $("#lang-label").textContent = {en: "EN", "zh-CN": "简中", "zh-TW": "繁中"}[current];
  for (const node of all("[data-t]")) node.textContent = t(node.dataset.t);
  for (const node of all("[data-label]")) node.setAttribute("aria-label", t(node.dataset.label));
  updatePlatform();
  updateScreen();
}
const saved = memory.get("language");
$("#language").value = Object.hasOwn(words, saved) ? saved : "system";
$("#language").onchange = () => { memory.set("language", $("#language").value); translate(); };
window.addEventListener("languagechange", translate);
$("#theme").onclick = () => {
  theme = theme === "light" ? "dark" : "light";
  memory.set("theme", theme);
  changeAppearance();
};
for (const button of all("[data-screen]")) button.onclick = () => {
  screen = button.dataset.screen;
  updateScreen();
  button.scrollIntoView({block: "nearest", inline: "nearest"});
};
for (const button of all("[data-os]")) button.onclick = () => {
  platform = button.dataset.os;
  updatePlatform();
};
const modal = $("#lightbox");
$("#expand").onclick = $("#screen").onclick = () => {
  $("#large").src = $("#preview").src;
  $("#large").alt = $("#preview").alt;
  modal.showModal();
  $("#close").focus();
};
$("#close").onclick = () => modal.close();
modal.onclick = event => { if (event.target === modal) modal.close(); };
$("#copy").onclick = async () => {
  try {
    await navigator.clipboard.writeText($("#command").textContent);
    icon($("#copy span"), "check");
    $("#copy").setAttribute("aria-label", t("copied"));
    setTimeout(() => {
      icon($("#copy span"), "copy");
      $("#copy").setAttribute("aria-label", t("copy"));
    }, 1800);
  } catch {
    const range = document.createRange();
    range.selectNodeContents($("#command"));
    const selection = window.getSelection();
    selection.removeAllRanges();
    selection.addRange(range);
  }
};
translate();
changeAppearance();
