import assert from "node:assert/strict";
import {readFileSync, existsSync} from "node:fs";
import {detect} from "./locale.js";

const get = file => readFileSync(new URL(file, import.meta.url), "utf8");
const html = get("index.html");
const locales = ["en", "zh-CN", "zh-TW"].map(code => JSON.parse(get("locales/" + code + ".json")));
for (const locale of locales) {
  assert.deepEqual(Object.keys(locale).sort(), Object.keys(locales[0]).sort());
  for (const [, key] of html.matchAll(/data-(?:t|label)="(\w+)"/g)) assert.ok(locale[key], key);
  for (const [, name] of html.matchAll(/data-screen="(\w+)"/g)) assert.ok(locale[name + "Caption"]);
  assert.ok(Object.values(locale).every(text => text.trim()));
}
for (const shot of ["dashboard", "queue", "site-subs", "bt-map", "site-video", "chrome","daylight","chinese-chart"]) {
  assert.ok(existsSync("public/screens/" + shot + ".webp"), shot);
}
assert.equal(detect("zh-Hant-HK"), "zh-TW");
assert.equal(detect("zh_CN"), "zh-CN");
assert.equal(detect("fr"), "en");
console.log("Verified screenshots, translated strings and language detection.");
