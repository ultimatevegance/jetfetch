// From the desktop Open shorts catalog, in bytes. No film data is downloaded here.
export const films = {
  "tears-of-steel": { "4K": 6_737_593_114, "1080p": 247_686_928, "720p": 225_159_290 },
  charge: { "4K": 191_560_304, "1080p": 100_635_721, "720p": 54_603_117 },
  "sprite-fright": { "1080p": 110_581_245, "720p": 102_392_846 },
  "big-buck-bunny": { "4K": 671_868_845, "1080p": 276_266_905, "720p": 153_020_278 },
};

// Approximate one-second samples from the 60 s chart in screens/dashboard.webp.
// The original capture used three rate-limited transfers on localhost.
export const rates = [
  8.5, 8.5, 8.5, 8.6, 8.7, 8.6, 8.5, 8.2, 7.8, 7.3,
  6.8, 6.4, 6.0, 5.7, 5.5, 5.5, 5.6, 5.8, 6.1, 6.5,
  6.9, 7.2, 7.4, 7.5, 7.5, 7.4, 7.3, 7.0, 6.6, 6.2,
  5.8, 5.6, 5.4, 5.3, 5.1, 5.3, 5.5, 5.8, 6.2, 6.7,
  7.4, 7.9, 8.2, 8.5, 8.7, 8.7, 8.5, 8.1, 7.6, 7.2,
  6.6, 6.1, 5.6, 5.3, 5.0, 5.0, 5.0, 5.3, 5.7, 6.1, 6.5,
];

const $ = selector => document.querySelector(selector);
const all = selector => document.querySelectorAll(selector);

// Smooth adjacent samples without changing their timestamps. The SVG and
// the numeric readout use the same cubic interpolation, including on seek.
export function speedChart(samples) {
  const y = rate => (9.5 - rate) * 36;
  const slope = samples.map((rate, i) => {
    const before = rate - samples[i - 1];
    const after = samples[i + 1] - rate;
    return before * after > 0 ? (before + after) / 2 : 0;
  });
  const segments = samples.slice(1).map((end, i) => {
    const start = samples[i];
    return [start, start + slope[i] / 3, end - slope[i + 1] / 3, end];
  });
  const step = 1200 / segments.length;
  const point = (time, rate) => `${(time * step).toFixed(2)},${y(rate).toFixed(2)}`;
  const path = `M${point(0, samples[0])}` + segments.map(([, a, b, end], i) =>
    `C${point(i + 1 / 3, a)} ${point(i + 2 / 3, b)} ${point(i + 1, end)}`
  ).join("");
  function sample(time) {
    const i = Math.min(segments.length - 1, Math.floor(time));
    const [start, a, b, end] = segments[i];
    const u = time - i;
    const v = 1 - u;
    const rate = v ** 3 * start + 3 * v * u * (v * a + u * b) + u ** 3 * end;
    return { rate, top: y(rate) / 2 };
  }
  return { path, sample };
}

function playback(button, duration, draw, t, icon) {
  let progress = 0;
  let frame = null;
  const label = button.querySelector("[data-t]");
  let symbol;
  function localize() {
    const action = frame !== null ? "pause" : progress === 1 ? "replay" : progress ? "resume" : "play";
    const next = action === "resume" ? "play" : action;
    if (symbol !== next) {
      symbol = next;
      icon(button.firstElementChild, next);
    }
    if (!label) button.setAttribute("aria-label", t(action));
    else if (label.textContent !== t(action)) label.textContent = t(action);
  }
  function pause() {
    if (frame !== null) cancelAnimationFrame(frame);
    frame = null;
    localize();
  }
  function seek(value) {
    progress = value;
    pause();
    draw(progress);
  }
  function play() {
    if (frame !== null) return;
    const initial = progress === 1 ? 0 : progress;
    let start;
    function tick(now) {
      start ??= now;
      progress = Math.min(1, initial + (now - start) / duration);
      draw(progress);
      if (progress === 1) pause();
      else frame = requestAnimationFrame(tick);
    }
    frame = requestAnimationFrame(tick);
    localize();
  }
  button.addEventListener("click", () => frame === null ? play() : pause());
  document.addEventListener("visibilitychange", () => { if (document.hidden) pause(); });
  return { seek, play, pause, localize };
}

function coverWall(t, icon, motion) {
  const track = $(".demo-track");
  const fill = track.firstElementChild;
  const percent = $("#demo-percent");
  const player = playback($("#film-play"), 4400, value => {
    const progress = Math.floor(value * 100);
    fill.style.transform = `scaleX(${value})`;
    if (track.getAttribute("aria-valuenow") !== String(progress)) {
      track.setAttribute("aria-valuenow", progress);
      percent.textContent = `${progress}%`;
    }
  }, t, icon);
  let film = "charge";
  let quality = "4K";
  function select(slug, edition) {
    film = slug;
    const available = films[film];
    quality = available[edition] ? edition : Object.keys(available)[0];
    for (const button of all("[data-film]")) {
      const selected = button.dataset.film === film;
      button.setAttribute("aria-pressed", selected);
      if (selected) $("#film-title").textContent = button.firstElementChild.alt;
    }
    for (const button of all("[data-quality]")) {
      button.hidden = !available[button.dataset.quality];
      button.setAttribute("aria-pressed", button.dataset.quality === quality);
    }
    const bytes = available[quality];
    const size = bytes >= 2 ** 30 ? (bytes / 2 ** 30).toFixed(2) + " GiB" : Math.round(bytes / 2 ** 20) + " MiB";
    const format = quality === "4K" && film !== "charge" ? "ZIP" : "MP4";
    $("#film-page").href = `https://studio.blender.org/projects/${film}/`;
    $("#film-size").textContent = `${format} · ${size}`;
    player.seek(0);
    if (!motion.matches) player.play();
  }
  for (const button of all("[data-film]")) button.onclick = () => select(button.dataset.film, quality);
  for (const button of all("[data-quality]")) button.onclick = () => select(film, button.dataset.quality);
  const observer = new IntersectionObserver(([entry]) => {
    if (!entry.isIntersecting) player.pause();
  });
  observer.observe($(".film-preview"));
  motion.addEventListener("change", player.pause);
  select(film, quality);
  return player.localize;
}

function speedDemo(t, icon, motion) {
  const section = $("#speed");
  const panel = $(".speed-panel");
  const seek = $("#seek");
  const reading = $("#reading");
  const control = $("#speed-play");
  const trace = $(".trace");
  const wing = $(".wing");
  const chart = speedChart(rates);
  $("#curve").setAttribute("d", chart.path);
  $("#area").setAttribute("d", chart.path + " V200 H0 Z");

  function draw(progress) {
    const time = progress * 60;
    const {rate, top} = chart.sample(time);
    const value = rate.toFixed(1);
    const second = Math.round(time);
    const stamp = second === 60 ? "1:00" : "0:" + String(second).padStart(2, "0");
    if (reading.textContent !== value) reading.textContent = value;
    seek.value = second;
    seek.setAttribute("aria-valuetext", `${stamp} · ${value} MiB/s`);
    trace.style.setProperty("--played", `${progress * 100}%`);
    trace.style.setProperty("--height", `${top}%`);
    if (!motion.matches) wing.style.setProperty("--flight", progress);
  }
  const player = playback(control, 4800, draw, t, icon);
  // Direct manipulation takes priority until the visitor leaves the section.
  let manual = false;
  let playOnEntry = false;
  seek.oninput = () => {
    playOnEntry = false;
    manual = true;
    player.seek(seek.valueAsNumber / 60);
  };
  control.addEventListener("click", () => {
    playOnEntry = false;
    manual = true;
  });
  let pending = null;
  function scroll() {
    pending = null;
    if (motion.matches) return;
    const rect = section.getBoundingClientRect();
    if (rect.bottom < 0 || rect.top > innerHeight) {
      if (manual) player.seek(1);
      manual = false;
      return;
    }
    if (playOnEntry && rect.top < innerHeight * .35) {
      playOnEntry = false;
      manual = true;
      player.seek(0);
      player.play();
    }
    if (manual) return;
    const lead = Math.min(innerHeight, panel.offsetHeight) * .64;
    const distance = lead + rect.height - panel.offsetHeight;
    const value = Math.min(1, Math.max(0, (lead - rect.top) / distance));
    player.seek(value);
  }
  function requestDraw() {
    pending ??= requestAnimationFrame(scroll);
  }
  for (const link of all('a[href="#speed"]')) link.onclick = event => {
    if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
    playOnEntry = !motion.matches;
    requestDraw();
  };
  function reset() {
    manual = false;
    playOnEntry = false;
    player.seek(1);
    if (!motion.matches) requestDraw();
  }
  window.addEventListener("scroll", requestDraw, { passive: true });
  window.addEventListener("resize", requestDraw);
  motion.addEventListener("change", reset);
  reset();
  playOnEntry = !motion.matches && location.hash === "#speed";
  return player.localize;
}

export function initShowcase(t, icon) {
  const motion = matchMedia("(prefers-reduced-motion: reduce)");
  const film = coverWall(t, icon, motion);
  const speed = speedDemo(t, icon, motion);
  return () => { film(); speed(); };
}
