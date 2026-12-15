import {catalog, send} from "./common.js";

async function register() {
  const {t} = await catalog();
  await chrome.contextMenus.removeAll();
  chrome.contextMenus.create({id: "link", title: t("link"), contexts: ["link"]});
  chrome.contextMenus.create({id: "media", title: t("media"), contexts: ["video", "audio"]});
  chrome.contextMenus.create({id: "page", title: t("page"), contexts: ["page", "video", "audio"]});
}

chrome.runtime.onInstalled.addListener(register);
chrome.runtime.onStartup.addListener(register);
chrome.storage.onChanged.addListener(changes => { if (changes.language) register(); });
chrome.contextMenus.onClicked.addListener(async info => {
  const mode = info.menuItemId === "link" ? "direct" : "video";
  const target = ({link: info.linkUrl, page: info.pageUrl, media: info.srcUrl})[info.menuItemId];
  const result = await send(mode, target || "");
  const {t} = await catalog();
  await chrome.action.setBadgeText({text: result === "sent" ? "" : "!"});
  await chrome.action.setTitle({title: t(result)});
});
