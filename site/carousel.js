// The progress ring is also the rotation clock, so pauses preserve the
// remaining reading time without keeping an interval running off screen.
export function carousel(section, {field, initial, duration, live, show, autoplay = true}, t, icon) {
  const root = section.querySelector(".rotation");
  const buttons = [...section.querySelectorAll(`[data-${field}]`)];
  const keys = buttons.map(button => button.dataset[field]);
  const toggle = root.querySelector(".rotate-toggle");
  const counter = root.querySelector(".counter");
  const motion = matchMedia("(prefers-reduced-motion: reduce)");
  const clock = toggle.querySelector("circle").animate(
    [{strokeDashoffset: "1"}, {strokeDashoffset: "0"}],
    {duration, fill: "both"}
  );
  clock.pause();
  let index = keys.indexOf(initial);
  let enabled = autoplay && !motion.matches;
  let visible = false;
  let hovering = false;

  function sync() {
    if (enabled && visible && !hovering && !document.hidden) clock.play();
    else clock.pause();
  }

  function localize() {
    section.setAttribute("aria-roledescription", t("carousel"));
    toggle.dataset.label = enabled ? "stopRotation" : "startRotation";
    toggle.title = t(toggle.dataset.label);
    toggle.setAttribute("aria-label", toggle.title);
    icon(toggle.firstElementChild, enabled ? "pause" : "play");
    live.setAttribute("aria-live", enabled ? "off" : "polite");
  }

  function enable(value) {
    if (enabled === value) return;
    enabled = value;
    localize();
    sync();
  }

  function render(manual) {
    counter.textContent = `${index + 1} / ${keys.length}`;
    buttons.forEach((button, i) => button.setAttribute("aria-pressed", String(i === index)));
    show(keys[index], manual);
  }

  function select(key, manual = true) {
    if (manual) enable(false);
    index = keys.indexOf(key);
    clock.currentTime = 0;
    render(manual);
    sync();
  }

  const step = (delta, manual, from = index) => select(keys[(from + delta + keys.length) % keys.length], manual);
  clock.onfinish = () => {
    if (enabled && clock.playState === "finished") step(1, false);
  };
  toggle.onclick = () => {
    hovering = false;
    enable(!enabled);
  };
  root.querySelector(".previous").onclick = () => step(-1, true);
  root.querySelector(".next").onclick = () => step(1, true);
  buttons.forEach((button, i) => {
    button.onclick = () => select(keys[i]);
    button.onkeydown = event => {
      const delta = {ArrowLeft: -1, ArrowRight: 1, ArrowUp: -1, ArrowDown: 1}[event.key];
      if (!delta) return;
      event.preventDefault();
      step(delta, true, i);
      buttons[index].focus({preventScroll: true});
    };
  });
  section.addEventListener("focusin", event => {
    if (!toggle.contains(event.target) || event.target.matches(":focus-visible")) enable(false);
  });
  section.addEventListener("click", event => {
    if (!toggle.contains(event.target) && event.target.closest("button, select, a")) enable(false);
  });
  // Don't mistake a stationary cursor during a page scroll for a hover.
  section.addEventListener("pointermove", event => {
    if (event.pointerType !== "mouse" || hovering || toggle.contains(event.target)) return;
    hovering = true;
    sync();
  });
  section.addEventListener("pointerleave", () => { hovering = false; sync(); });
  document.addEventListener("visibilitychange", sync);
  motion.addEventListener("change", () => { if (motion.matches) enable(false); });
  new IntersectionObserver(([entry]) => {
    visible = entry.intersectionRatio >= .3;
    sync();
  }, {threshold: .3}).observe(section);
  render(false);
  return { select, localize };
}
