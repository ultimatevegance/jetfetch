import assert from "node:assert/strict";
import {readFileSync, existsSync} from "node:fs";
import {detect} from "./locale.js";
import {version, platforms, asset, release} from "./releases.js";
import {shots, screenshot} from "./screens.js";
import {films, rates, speedChart} from "./showcase.js";

assert.equal(version, JSON.parse(readFileSync(new URL("./package.json", import.meta.url))).version);

const get = file => readFileSync(new URL(file, import.meta.url), "utf8");
const normalized = file => get(file).replaceAll("\r\n", "\n");
assert.equal(get("../Cargo.toml").match(/^version = "([^"]+)"/m)[1], version);
assert.equal(normalized("public/licenses/Phosphor.txt"), normalized("../packaging/PHOSPHOR.txt"));
assert.equal(normalized("public/mark.svg"), normalized("../assets/mark.svg"));
const html = get("index.html");
const lock = JSON.parse(get("package-lock.json"));
assert.equal(lock.version, version);
assert.equal(lock.packages[""].version, version);
for (const [, href] of html.matchAll(/href="([^"]+\/jetfetch\/releases\/[^"]+)"/g)) {
  assert.ok([release, asset("JetFetch-Chrome.zip"), asset("JetFetch-engine-sources.tar.gz"), asset("SHA256SUMS.txt")].includes(href), href);
}
assert.ok(html.includes(`property="og:title" content="JetFetch v${version} |`));
assert.ok(html.includes(`property="og:image" content="https://ultimatevegance.github.io/jetfetch/screens/${shots.collections}.webp"`));
for (const [, label] of html.matchAll(/data-version>([^<]+)/g)) assert.equal(label, "v" + version);
const views = Array.from(html.matchAll(/data-screen="(\w+)"/g), match => match[1]);
assert.deepEqual(views, Object.keys(shots));
const features = Array.from(html.matchAll(/data-feature="(\w+)"/g), match => match[1]);
assert.equal(features.length, 8);
assert.equal(new Set(features).size, features.length);
assert.deepEqual(Array.from(html.matchAll(/data-panel="(\w+)"/g), match => match[1]), features);
const art = new Set(Array.from(html.matchAll(/data-art="(\w+)"/g), match => match[1]));
for (const [, key] of html.matchAll(/data-illustration="(\w+)"/g)) assert.ok(art.has(key), key);
for (const [, key] of html.matchAll(/data-(?:source|shot)="(\w+)"/g)) assert.ok(Object.hasOwn(shots, key), key);
for (const [, hash] of html.matchAll(/href="#([\w-]+)"/g)) assert.ok(html.includes(`id="${hash}"`), hash);

const posters = Array.from(html.matchAll(/src="\.\/posters\/([\w-]+)\.webp"/g), match => match[1]);
assert.equal(new Set(posters).size, 12);
for (const slug of posters) assert.ok(existsSync(new URL(`public/posters/${slug}.webp`, import.meta.url)), slug);
assert.deepEqual(Array.from(html.matchAll(/data-film="([\w-]+)"/g), match => match[1]), Object.keys(films));
const catalog = get("../src/feeds/open_films.rs").replaceAll("_", "");
for (const [slug, editions] of Object.entries(films)) {
  assert.ok(posters.includes(slug));
  const start = catalog.indexOf(`"${slug}"`);
  assert.ok(start >= 0, slug);
  const film = catalog.slice(start, catalog.indexOf("]", start));
  for (const [quality, bytes] of Object.entries(editions)) {
    const variant = {"4K": "FourK", "1080p": "FullHd", "720p": "Hd"}[quality];
    const extension = quality === "4K" && slug !== "charge" ? "zip" : "mp4";
    assert.match(film, new RegExp(`\\b${variant},\\s*"[^"]+\\.${extension}",\\s*${bytes}\\b`), `${slug} ${quality}`);
  }
}
assert.ok(existsSync(new URL("public/wing.webp", import.meta.url)));
assert.equal(rates.length, 61);
const chart = speedChart(rates);
assert.ok(!/NaN|Infinity/.test(chart.path));
for (let i = 0; i < rates.length; i++) assert.equal(chart.sample(i).rate, rates[i]);
for (let frame = 0; frame <= 600; frame++) {
  const {rate, top} = chart.sample(frame / 10);
  assert.ok(rate >= 4.99 && rate <= 8.71 && top >= 0 && top <= 100);
}

const languages = ["en", "zh-CN", "zh-TW"];
const keys = Object.keys(JSON.parse(get("locales/en.json"))).sort();
const screenshots = new Set();
for (const code of languages) {
  const locale = JSON.parse(get("locales/" + code + ".json"));
  assert.deepEqual(Object.keys(locale).sort(), keys);
  for (const key of ["play", "pause", "resume", "replay", "carousel", "startRotation", "stopRotation"]) assert.ok(locale[key], key);
  for (const name of features) assert.ok(locale[name] && locale[name + "Text"], name);
  for (const [, key] of html.matchAll(/data-(?:t|label)="(\w+)"/g)) assert.ok(locale[key], key);
  for (const name of views) {
    assert.ok(locale[name] && locale[name + "Caption"] && locale[name + "Alt"], name);
    for (const theme of ["dark", "light"]) {
      const shot = screenshot(name, code, theme);
      assert.ok(existsSync(new URL("public/" + shot, import.meta.url)), shot);
      screenshots.add(shot);
    }
  }
  for (const [os, pkg] of Object.entries(platforms)) {
    assert.ok(locale[os] && locale[pkg.title]);
    for (const [key, file] of [pkg.primary, pkg.alternate]) {
      assert.ok(locale[key]);
      assert.equal(new URL(asset(file)).pathname, "/ultimatevegance/jetfetch/releases/download/v" + version + "/" + file);
    }
  }
  assert.ok(Object.values(locale).every(text => text.trim()));
}
assert.equal(screenshots.size, languages.length * views.length * 2);
const readme = get("../README.md");
const tourLinks = new Set();
for (const [, view, picture] of readme.matchAll(/href="https:\/\/ultimatevegance\.github\.io\/jetfetch\/\?view=(\w+)#tour">\s*<picture>([\s\S]*?)<\/picture>/g)) {
  tourLinks.add(view);
  for (const [attribute, theme] of [["srcset", "dark"], ["src", "light"]]) {
    const file = screenshot(view, "en", theme).slice(2);
    assert.ok(picture.includes(`${attribute}="site/public/${file}"`), `${view}: ${file}`);
  }
}
assert.deepEqual(tourLinks, new Set(views));
for (const [, path] of readme.matchAll(/(?:src|srcset)="(site\/[^"]+)"/g)) {
  assert.ok(existsSync(new URL("../" + path, import.meta.url)), path);
}
assert.ok(existsSync(new URL("public/screens/chrome.webp", import.meta.url)));
assert.equal(detect("zh-Hant-HK"), "zh-TW");
assert.equal(detect("zh_CN"), "zh-CN");
assert.equal(detect("fr"), "en");
console.log(`Verified JetFetch ${version}, ${screenshots.size} screenshots, ${features.length} feature panels, translations, film editions and the speed chart.`);
