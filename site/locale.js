export function detect(tag) {
  const locale = tag.toLowerCase().replaceAll("_", "-");
  if (locale.split("-")[0] !== "zh") return "en";
  return /-(tw|hk|mo|hant)(-|$)/.test(locale) ? "zh-TW" : "zh-CN";
}
