import en from "./locales/en.json";
import simplified from "./locales/zh-CN.json";
import traditional from "./locales/zh-TW.json";
import { detect } from "./locale.js";
import icons from "./icons.js";
import { shots, screenshot } from "./screens.js";
import { initShowcase } from "./showcase.js";
import { carousel } from "./carousel.js";
import { platforms, release, version, asset } from "./releases.js";

const $ = selector => document.querySelector(selector);
const all = selector => document.querySelectorAll(selector);
const words = { en, "zh-CN": simplified, "zh-TW": traditional };
const memory = {
  get(key) { try { return localStorage.getItem("jetfetch." + key); } catch { return null; } },
  set(key, value) { try { localStorage.setItem("jetfetch." + key, value); } catch { /* Storage can be disabled. */ } }
};
const userAgent = navigator.userAgentData?.platform || navigator.platform || "";
let platform = /Win/i.test(userAgent) ? "win" : /Linux/i.test(userAgent) ? "linux" : "mac";
const requested = new URLSearchParams(location.search).get("view");
let screen = Object.hasOwn(shots, requested) ? requested : "dashboard";
let current = "en";
let theme = memory.get("theme") === "light" ? "light" : "dark";
const t = key => words[current][key] || en[key];

function icon(node, key) {
  node.setAttribute("aria-hidden", "true");
  node.innerHTML = icons[key];
}
for (const node of all(".rotation")) node.append($("#rotation-controls").content.cloneNode(true));
for (const node of all("[data-icon]")) icon(node, node.dataset.icon);

function updateScreen() {
  const image = $("#preview");
  const src = screenshot(screen, current, theme);
  if (image.getAttribute("src") !== src) {
    image.onload = () => {
      if (!matchMedia("(prefers-reduced-motion: reduce)").matches) {
        image.animate([{ opacity: .64, transform: "translateY(5px)" }, { opacity: 1, transform: "none" }], {duration: 320, easing: "ease-out"});
      }
    };
    image.src = src;
  }
  image.alt = "JetFetch · " + t(screen + "Alt");
  $("#caption").textContent = t(screen + "Caption");
}

function updateDetails() {
  for (const button of all("[data-shot]")) {
    const view = button.dataset.shot;
    const image = button.querySelector("img");
    const src = screenshot(view, current, theme);
    if (image.getAttribute("src") !== src) image.src = src;
    image.alt = t(view + "Alt");
    button.setAttribute("aria-label", `${t("zoom")} · ${t(view)}`);
  }
  if (modal.open) updateLarge(modal.dataset.view);
}

function updatePlatform() {
  for (const button of all("[data-os]")) {
    button.setAttribute("aria-pressed", String(button.dataset.os === platform));
  }
  const pkg = platforms[platform];
  $("#package").textContent = t(pkg.title);
  $("#dependency").textContent = t(platform);
  for (const kind of ["primary", "alternate"]) {
    const [label, filename] = pkg[kind];
    const link = $("#" + kind);
    link.href = asset(filename);
    link.querySelector("span[data-package]").textContent = t(label);
  }
}

function changeAppearance() {
  document.documentElement.className = theme;
  document.documentElement.dataset.theme = theme;
  $("meta[name=theme-color]").content = theme === "dark" ? "#060914" : "#f2f7ff";
  icon($("#theme span"), theme === "dark" ? "sun" : "moon");
}

function translate() {
  const selected = $("#language").value;
  current = selected === "system" ? detect(navigator.languages?.[0] || navigator.language || "en") : selected;
  document.documentElement.lang = current;
  document.title = t("title") + " v" + version + " | " + t("first") + (current === "en" ? " " : "") + t("second");
  $("meta[name=description]").content = t("intro");
  $("#lang-label").textContent = {en: "EN", "zh-CN": "简中", "zh-TW": "繁中"}[current];
  for (const node of all("[data-t]")) node.textContent = t(node.dataset.t);
  for (const node of all("[data-label]")) node.setAttribute("aria-label", t(node.dataset.label));
  for (const option of $("#feature-select").options) option.textContent = t(option.value);
  localizeShowcase();
  tour.localize();
  features.localize();
  updatePlatform();
  updateScreen();
  updateDetails();
}
const saved = memory.get("language");
$("#language").value = Object.hasOwn(words, saved) ? saved : "system";
$("#language").onchange = () => { memory.set("language", $("#language").value); translate(); };
window.addEventListener("languagechange", translate);
$("#theme").onclick = () => {
  theme = theme === "light" ? "dark" : "light";
  memory.set("theme", theme);
  changeAppearance();
  updateScreen();
  updateDetails();
};
if (location.hash === "#tour") $("#preview").loading = "eager";
const tour = carousel($("#tour"), {
  field: "screen", initial: screen, duration: 6500, live: $("#caption"),
  autoplay: !Object.hasOwn(shots, requested),
  show(key, manual) {
    if (manual) {
      const url = new URL(location.href);
      url.searchParams.set("view", key);
      url.hash = "tour";
      window.history.replaceState(null, "", url);
    }
    // translate() loads the initial screenshot in the visitor's language.
    if (screen === key) return;
    screen = key;
    updateScreen();
  },
}, t, icon);
const featureSelect = $("#feature-select");
for (const {dataset} of all("[data-feature]")) featureSelect.add(new Option(t(dataset.feature), dataset.feature));
const features = carousel($("#features"), {
  field: "feature", initial: "discovery", duration: 11000, live: $(".feature-text"),
  show(key) {
    featureSelect.value = key;
    for (const panel of all("[data-panel]")) panel.classList.toggle("current", panel.dataset.panel === key);
    const selected = $(".feature-text .current").dataset.illustration;
    for (const image of all("[data-art]")) image.hidden = image.dataset.art !== selected;
  },
}, t, icon);
featureSelect.onchange = () => features.select(featureSelect.value);
for (const button of all("[data-os]")) button.onclick = () => {
  platform = button.dataset.os;
  updatePlatform();
};
const modal = $("#lightbox");
function updateLarge(view) {
  modal.dataset.view = view;
  modal.setAttribute("aria-label", `JetFetch · ${t(view)}`);
  $("#large").src = screenshot(view, current, theme);
  $("#large").alt = t(view + "Alt");
}
function expand(view) {
  updateLarge(view);
  modal.showModal();
  $("#close").focus();
}
$("#expand").onclick = $("#screen").onclick = () => expand(screen);
for (const button of all("[data-shot]")) button.onclick = () => expand(button.dataset.shot);
for (const button of all("[data-source]")) button.onclick = () => {
  for (const choice of all("[data-source]")) choice.setAttribute("aria-pressed", String(choice === button));
  $("#search .detail-shot").dataset.shot = button.dataset.source;
  updateDetails();
};
$("#close").onclick = () => modal.close();
modal.onclick = event => { if (event.target === modal) modal.close(); };
$("#release").href = release;
$("#sums").href = asset("SHA256SUMS.txt");
$("#sources").href = asset("JetFetch-engine-sources.tar.gz");
$(".chrome-download").href = asset("JetFetch-Chrome.zip");
for (const node of all("[data-version]")) node.textContent = "v" + version;
const localizeShowcase = initShowcase(t, icon);
changeAppearance();
translate();
