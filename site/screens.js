// Public ?view= links are stable even when screenshot filenames change.
export const shots = {
  dashboard: "dashboard",
  search: "search",
  collections: "collections",
  feeds: "site-subs",
  queue: "queue",
  torrent: "bt-map",
  video: "site-video",
  history: "history"
};

export function screenshot(view, language, theme) {
  const folder = language === "en" ? "" : language + "/";
  return `./screens/${folder}${theme === "light" ? "light/" : ""}${shots[view]}.webp`;
}
