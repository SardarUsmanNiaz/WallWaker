import { nearestTurn, palette } from "./palette.js";

const { invoke, convertFileSrc } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const $ = (id) => document.getElementById(id);
const el = (tag, props = {}, ...children) => {
  const node = Object.assign(document.createElement(tag), props);
  node.append(...children);
  return node;
};

const state = {
  folder: "",
  moods: [],
  wallpapers: [],
  current: null,
  filter: "all",
  live: null, // what the engine last told us
  depth: { ready: true, megabytes: 0 },
  working: new Set(), // pictures whose depth is being estimated
  versions: new Map(), // bumps a thumbnail's address after it changes
};
const current = () => state.wallpapers.find((w) => w.id === state.current);
const usedOn = (id) => (state.live?.status.monitors ?? []).filter((m) => m.wallpaper === id);

/* Messages ---------------------------------------------------------------- */

let toastTimer;
function toast(text, seconds = 5) {
  $("toast").textContent = text;
  $("toast").hidden = false;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => ($("toast").hidden = true), seconds * 1000);
}

/** Runs a command and shows what went wrong if it fails. */
async function attempt(command, args) {
  try {
    return { ok: true, value: await invoke(command, args) };
  } catch (error) {
    toast(String(error), 8);
    return { ok: false };
  }
}

/* Stage ------------------------------------------------------------------- */

/** The preview is a native window, so it has to be told where the page left room for it. */
async function placeStage() {
  const covered = !$("settings").hidden || !$("drop").hidden || !$("library").checkVisibility();
  if (!state.current || covered) return invoke("stage_hide");
  const box = $("stage").getBoundingClientRect();
  const scale = window.devicePixelRatio;
  const edge = [box.left, box.top, box.right, box.bottom].map((v) => Math.round(v * scale));
  try {
    await invoke("stage_show", { id: state.current, rect: [edge[0], edge[1], edge[2] - edge[0], edge[3] - edge[1]] });
    $("stage-note").textContent = "";
  } catch (error) {
    invoke("stage_hide");
    $("stage-note").textContent = String(error);
  }
}
new ResizeObserver(placeStage).observe($("stage"));

function wear(image) {
  let colors;
  try {
    colors = palette(image);
  } catch {
    return;
  }
  const style = document.documentElement.style;
  const now = getComputedStyle(document.documentElement);
  style.setProperty("--hue", nearestTurn(parseFloat(now.getPropertyValue("--hue")), colors.hue));
  style.setProperty("--chroma", colors.chroma);
  style.setProperty("--glow-hue", nearestTurn(parseFloat(now.getPropertyValue("--glow-hue")), colors.glowHue));
  style.setProperty("--glow-chroma", colors.glowChroma);
  setTimeout(() => {
    const canvas = new OffscreenCanvas(1, 1).getContext("2d");
    canvas.fillStyle = getComputedStyle(document.body).backgroundColor;
    canvas.fillRect(0, 0, 1, 1);
    invoke("frame_color", { rgb: [...canvas.getImageData(0, 0, 1, 1).data.slice(0, 3)] });
  }, 750);
}

/* Selection --------------------------------------------------------------- */

function thumbnail(w) {
  if (!w.thumbnail) return "";
  const path = `${state.folder}\\${w.id}\\${w.thumbnail}`;
  return `${convertFileSrc(path)}?v=${state.versions.get(w.id) ?? w.added}`;
}

async function select(id) {
  await flushEffects();
  state.current = id;
  const w = current();
  if (!w) return;
  $("title").value = w.title;
  $("collections").value = w.collections.join(", ");
  $("favorite").setAttribute("aria-pressed", w.favorite);
  for (const item of $("grid").children) item.setAttribute("aria-current", item.dataset.id === id);
  showApplied();
  showLooks(w);
  await placeStage();
  if (!w.thumbnail) await keepEffects(w); // Scenes get their picture the first time they're seen.
  else dress(w);
  drawMoods(w);
}

function dress(w) {
  const image = new Image();
  image.crossOrigin = "anonymous";
  image.onload = () => state.current === w.id && wear(image);
  image.src = thumbnail(w);
}

function showApplied() {
  const w = current();
  const monitors = state.live?.status.monitors ?? [];
  const target = $("monitor").value;
  const on = w ? usedOn(w.id) : [];
  const everywhere = on.length > 0 && (target ? on.some((m) => m.id === target) : on.length === monitors.length);
  $("apply").textContent = everywhere ? "On your desktop" : "Set as wallpaper";
  $("apply").classList.toggle("on", everywhere);
  $("apply").disabled = everywhere || !w;

  const wanted = monitors.length > 1 ? monitors.map((m) => m.id).join() : "";
  if ($("monitor").dataset.for !== wanted) {
    $("monitor").dataset.for = wanted;
    $("monitor").hidden = !wanted;
    $("monitor").replaceChildren(
      new Option("All monitors", ""),
      ...monitors.map((m, i) => new Option(`${i + 1}: ${m.name}${m.primary ? " (main)" : ""}`, m.id)),
    );
  }
  for (const item of $("grid").children) {
    const used = usedOn(item.dataset.id).length > 0;
    const badge = item.querySelector(".badge");
    if (used && !badge) item.querySelector(".frame").append(el("span", { className: "badge", textContent: "In use" }));
    if (!used) badge?.remove();
  }
}

/* Looks: moods and sliders ------------------------------------------------ */

const DIALS = [
  [["rain", "Rain"], ["glass", "Rain on glass"], ["lightning", "Lightning"], ["snow", "Snow"], ["fog", "Fog"]],
  [["rays", "Light rays"], ["cursor_light", "Mouse light"], ["motes", "Fireflies"], ["tint", "Light colour"]],
  [["parallax", "Mouse depth"], ["drift", "Slow drift"], ["speed", "Speed"], ["music", "Follow music"]],
  [["brightness", "Brightness"], ["saturation", "Colour"], ["warmth", "Warmth"], ["vignette", "Dark edges"]],
];
const SCENE_DIALS = new Set(["speed", "music", "brightness", "saturation", "warmth", "vignette", "tint"]);
const toHex = (tint) => "#" + tint.map((v) => Math.round(v * 255).toString(16).padStart(2, "0")).join("");
const fromHex = (hex) => [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255);

const dials = new Map();
for (const group of DIALS) {
  const box = el("div", { className: "dial-group" });
  for (const [key, name] of group) {
    const input = el("input", key === "tint" ? { type: "color" } : { type: "range", min: 0, max: 1, step: 0.01 });
    const row = el("label", { className: "dial" }, name, input);
    input.addEventListener("input", () => {
      change({ [key]: key === "tint" ? fromHex(input.value) : Number(input.value) });
    });
    dials.set(key, { input, row });
    box.append(row);
  }
  $("sliders").append(box);
}

function showDials(w) {
  for (const [key, { input, row }] of dials) {
    row.hidden = w.kind === "scene" && !SCENE_DIALS.has(key);
    input.value = key === "tint" ? toHex(w.effects.tint) : w.effects[key];
    if (key !== "tint") input.style.setProperty("--at", `${w.effects[key] * 100}%`);
  }
}

const sameLook = (a, b) =>
  Object.keys(a).every((k) => (k === "tint" ? a.tint.every((v, i) => Math.abs(v - b.tint[i]) < 0.01) : Math.abs(a[k] - b[k]) < 0.005));
const off = () => ({ ...state.moods[0].effects, parallax: 0, drift: 0 });
const moodEffects = (id) => (id === "off" ? off() : state.moods.find((m) => m.id === id).effects);

function showLooks(w) {
  $("moods").hidden = w.kind === "scene";
  $("scene-note").hidden = w.kind !== "scene";
  $("moods").replaceChildren(
    ...[{ id: "off", name: "Original", effects: off() }, ...state.moods].map((mood) => {
      const button = el("button", { type: "button" }, el("span", { className: "blank" }), mood.name);
      button.setAttribute("role", "radio");
      button.dataset.mood = mood.id;
      // Speed and music are habits, not looks, so a mood leaves them alone.
      button.onclick = () => change({ ...mood.effects, speed: current().effects.speed, music: current().effects.music });
      return button;
    }),
  );
  markMood(w);
  showDials(w);
  showDepthOffer(w);
}

function markMood(w) {
  const habits = { speed: w.effects.speed, music: w.effects.music };
  for (const button of $("moods").children) {
    button.setAttribute("aria-checked", sameLook({ ...moodEffects(button.dataset.mood), ...habits }, w.effects));
  }
}

/** Fills each mood button with this very picture in that mood. */
async function drawMoods(w) {
  if (w.kind === "scene") return;
  for (const button of [...$("moods").children]) {
    try {
      const bytes = await invoke("mood_preview", { id: w.id, effects: moodEffects(button.dataset.mood) });
      if (state.current !== w.id || !button.isConnected) return;
      const image = el("img", { src: URL.createObjectURL(new Blob([bytes], { type: "image/jpeg" })), alt: "" });
      image.onload = () => URL.revokeObjectURL(image.src);
      button.firstChild.replaceWith(image);
    } catch {
      return; // The stage already says what is wrong with this file.
    }
  }
}

let unsaved = null;
let saveTimer;
let tweaking = false;
function change(changes) {
  const w = current();
  if (!w) return;
  w.effects = { ...w.effects, ...changes };
  showDials(w);
  markMood(w);
  unsaved = w;
  clearTimeout(saveTimer);
  saveTimer = setTimeout(flushEffects, 1200);
  sendTweak();
}

/** Sends the newest values, never more than one message at a time. */
async function sendTweak() {
  if (tweaking) return;
  tweaking = true;
  try {
    for (let sent; unsaved && sent !== unsaved.effects; ) {
      sent = unsaved.effects;
      await invoke("tweak", { id: unsaved.id, effects: sent });
    }
  } finally {
    tweaking = false;
  }
}

async function flushEffects() {
  clearTimeout(saveTimer);
  const w = unsaved;
  unsaved = null;
  if (w) await keepEffects(w);
}

async function keepEffects(w) {
  const saved = await attempt("save_effects", { id: w.id, effects: w.effects });
  if (!saved.ok) return;
  w.thumbnail = saved.value.thumbnail;
  state.versions.set(w.id, Date.now());
  const image = $("grid").querySelector(`[data-id="${w.id}"] img`);
  if (image) image.src = thumbnail(w);
  if (state.current === w.id) dress(w);
}

/* Depth ------------------------------------------------------------------- */

function showDepthOffer(w) {
  const working = state.working.has(w.id);
  const missing = w.kind === "picture" && !w.depth;
  $("depth-offer").hidden = !missing || (state.depth.ready && !working);
  if (working) $("depth-text").textContent = "Working out what is near and far in this picture. It takes a few seconds and happens once.";
  else {
    $("depth-text").textContent =
      `Add real depth to your own pictures, so rain falls behind the trees. This needs one ${state.depth.megabytes} MB download. ` +
      "It runs on this PC and your pictures stay here.";
  }
  $("depth-get").hidden = working || downloading;
  $("depth-get").textContent = "Download";
}

let downloading = false;
$("depth-get").onclick = async () => {
  downloading = true;
  $("depth-get").hidden = true;
  $("depth-progress").hidden = false;
  const result = await attempt("download_depth_model");
  downloading = false;
  $("depth-progress").hidden = true;
  state.depth.ready = result.ok;
  if (current()) showDepthOffer(current());
};
listen("depth-download", ({ payload: [done, total] }) => ($("depth-progress").value = (done / total) * 100));

listen("depth", async ({ payload }) => {
  const item = $("grid").querySelector(`[data-id="${payload.id}"] .frame`);
  item?.querySelector(".busy")?.remove();
  if (payload.state === "working") {
    state.working.add(payload.id);
    item?.append(el("span", { className: "busy" }));
  } else {
    state.working.delete(payload.id);
    const w = state.wallpapers.find((x) => x.id === payload.id);
    if (payload.state === "failed") toast(`Depth could not be estimated for “${w?.title}”: ${payload.message}`, 8);
    else if (w) {
      w.depth = "depth.png";
      await keepEffects(w);
      if (state.current === w.id) {
        await placeStage();
        drawMoods(w);
      }
    }
  }
  if (current()?.id === payload.id) showDepthOffer(current());
});

/* Shelf ------------------------------------------------------------------- */

const KINDS = { picture: "Pictures", video: "Videos", scene: "Scenes" };

function filters() {
  const list = [["all", "All"]];
  if (state.wallpapers.some((w) => w.favorite)) list.push(["favorite", "Favourites"]);
  for (const [kind, name] of Object.entries(KINDS)) if (state.wallpapers.some((w) => w.kind === kind)) list.push([kind, name]);
  const names = [...new Set(state.wallpapers.flatMap((w) => w.collections))].sort((a, b) => a.localeCompare(b));
  $("known-collections").replaceChildren(...names.map((n) => new Option(n)));
  return list.concat(names.map((n) => [`in:${n}`, n]));
}

function drawShelf() {
  const list = filters();
  if (!list.some(([key]) => key === state.filter)) state.filter = "all";
  $("filter-list").replaceChildren(
    ...list.map(([key, name]) => {
      const button = el("button", { type: "button", textContent: name, onclick: () => ((state.filter = key), drawShelf()) });
      button.setAttribute("aria-pressed", key === state.filter);
      return button;
    }),
  );
  const words = $("search").value.trim().toLowerCase();
  const shown = state.wallpapers.filter(
    (w) =>
      (state.filter === "all" ||
        (state.filter === "favorite" && w.favorite) ||
        w.kind === state.filter ||
        w.collections.includes(state.filter.slice(3))) &&
      (!words || [w.title, ...w.collections].some((t) => t.toLowerCase().includes(words))),
  );
  $("grid").replaceChildren(...shown.map(shelfItem));
  $("empty").hidden = shown.length > 0;
  $("empty").textContent = words
    ? `Nothing matches “${$("search").value.trim()}”.`
    : "Your shelf is empty. Drop a picture, GIF or video anywhere in this window to add it.";
  showApplied();
}

function shelfItem(w) {
  const image = el("img", { alt: "", loading: "lazy", draggable: false });
  if (w.thumbnail) image.src = thumbnail(w);
  const frame = el("span", { className: "frame" }, image);
  if (state.working.has(w.id)) frame.append(el("span", { className: "busy" }));
  const item = el("button", { type: "button", className: "item", title: w.title }, frame, el("span", { className: "name", textContent: w.title }));
  item.dataset.id = w.id;
  item.setAttribute("aria-current", w.id === state.current);
  item.onclick = () => select(w.id);
  item.ondblclick = () => apply();
  return item;
}

$("search").oninput = drawShelf;
$("add").onclick = async () => {
  const extensions = ["jpg", "jpeg", "jfif", "png", "webp", "bmp", "gif", "mp4", "m4v", "mov", "mkv", "webm", "avi", "wmv"];
  const files = await window.__TAURI__.dialog.open({ multiple: true, filters: [{ name: "Pictures, GIFs and videos", extensions }] });
  if (files?.length) addFiles(files);
};

function addFiles(paths) {
  toast("Adding…", 60);
  invoke("import_files", { paths });
}
listen("files-dropped", ({ payload }) => addFiles(payload));
listen("imported", ({ payload: { done, total, wallpaper, error } }) => {
  if (wallpaper) {
    state.wallpapers.unshift(wallpaper);
    state.filter = "all";
    drawShelf();
  }
  if (error) toast(`Could not add ${error}`, 8);
  else toast(done < total ? `Added ${done} of ${total}` : `Added “${wallpaper.title}”`);
  if (done === total && wallpaper) select(wallpaper.id);
});

window.__TAURI__.webview.getCurrentWebview().onDragDropEvent(({ payload }) => {
  const over = payload.type === "enter" || payload.type === "over";
  if ($("drop").hidden === over) {
    $("drop").hidden = !over;
    placeStage();
  }
  if (payload.type === "drop" && payload.paths.length) addFiles(payload.paths);
});

/* Title row --------------------------------------------------------------- */

async function edit(changes) {
  const w = current();
  const saved = w && (await attempt("edit", { id: w.id, ...changes }));
  if (!saved?.ok) return;
  Object.assign(w, { title: saved.value.title, favorite: saved.value.favorite, collections: saved.value.collections });
  drawShelf();
}
for (const id of ["title", "collections"]) $(id).onkeydown = (e) => e.key === "Enter" && e.target.blur();
$("title").onchange = async (e) => {
  await edit({ title: e.target.value });
  e.target.value = current().title;
};
$("collections").onchange = (e) => edit({ collections: e.target.value.split(",") });
$("favorite").onclick = async () => {
  await edit({ favorite: !current().favorite });
  $("favorite").setAttribute("aria-pressed", current().favorite);
};

// Deleting takes a second press on the same button, which is quicker than a dialog and just as safe.
let sure = 0;
$("remove").onclick = async () => {
  const w = current();
  if (!w) return;
  if (Date.now() - sure > 4000) {
    sure = Date.now();
    return toast(`Press delete again to remove “${w.title}” from your library. The file you added it from is not touched.`, 4);
  }
  sure = 0;
  unsaved = null;
  if (!(await attempt("remove", { id: w.id })).ok) return;
  const at = state.wallpapers.indexOf(w);
  state.wallpapers.splice(at, 1);
  drawShelf();
  toast(`Deleted “${w.title}”`);
  await readEngine();
  const next = state.wallpapers[Math.min(at, state.wallpapers.length - 1)];
  if (next) select(next.id);
  else {
    state.current = null;
    placeStage();
  }
};

async function apply() {
  const w = current();
  if (!w) return;
  await flushEffects();
  const done = await attempt("apply", { id: w.id, monitor: $("monitor").value || null });
  if (done.ok) await readEngine();
}
$("apply").onclick = apply;
$("monitor").onchange = showApplied;

/* Engine ------------------------------------------------------------------ */

const ASLEEP = {
  user: "Paused",
  locked: "Asleep while the PC is locked",
  display_off: "Asleep while the screen is off",
  covered: "Asleep because windows cover the desktop",
  game: "Asleep while a full-screen app is open",
  battery: "Asleep to save battery",
};

async function readEngine() {
  state.live = await invoke("live");
  const live = state.live;
  $("pause").hidden = !live;
  if (!live) $("vitals").textContent = "The wallpaper engine isn’t running. Set a wallpaper to start it.";
  else {
    const { status, cost } = live;
    const reasons = status.monitors.map((m) => m.sleeping);
    const doing = !status.monitors.some((m) => m.wallpaper)
      ? "No wallpaper set"
      : reasons.length && reasons.every(Boolean)
        ? ASLEEP[reasons[0]]
        : "Running";
    const cpu = cost?.cpu_percent == null ? "" : `${cost.cpu_percent.toFixed(1)}% of your processor and `;
    const using = cost ? `, using ${cpu}${Math.round(cost.memory_mb)} MB of memory` : "";
    $("vitals").textContent = status.errors[0] ?? doing + using;
    $("pause").textContent = status.paused ? "Resume" : "Pause";
  }
  showApplied();
}
$("pause").onclick = async () => {
  await attempt("set_paused", { paused: !state.live.status.paused });
  readEngine();
};
// Only while someone is looking.
setInterval(() => document.visibilityState === "visible" && readEngine(), 2000);

/* Settings ---------------------------------------------------------------- */

const SETTINGS = [
  ["start_with_windows", "Start with Windows", "Your wallpaper is there from the moment you sign in."],
  ["sleep_in_games", "Sleep during games", "Stop on every monitor while a full-screen app is in front, so the game gets the whole graphics card."],
  ["battery", "On battery", "Battery saver always puts wallpapers to sleep.", [["reduce", "Move less often"], ["sleep", "Sleep"], ["ignore", "Same as plugged in"]]],
  ["max_fps", "Smoothness", "The most frames drawn each second. Only mouse movement uses more than 30.", [[30, "30"], [60, "60"], [120, "120"], [240, "240"]]],
  ["min_visible_percent", "Sleep when covered", "Stop once this little of the desktop can be seen.", [[0, "Completely covered"], [3, "Almost covered"], [15, "Mostly covered"], [50, "Half covered"]]],
];

async function drawSettings() {
  await readEngine();
  const settings = state.live?.status.settings;
  if (!settings) {
    $("settings-form").replaceChildren(el("p", { textContent: "Set a wallpaper first. Settings appear once the engine is running." }));
    return;
  }
  $("settings-form").replaceChildren(
    ...SETTINGS.map(([key, what, why, options]) => {
      const input = options
        ? el("select", {}, ...options.map(([value, name]) => new Option(name, value)))
        : el("input", { type: "checkbox", className: "switch", checked: settings[key] });
      if (options) input.value = settings[key];
      input.onchange = async () => {
        settings[key] = !options ? input.checked : typeof options[0][0] === "number" ? Number(input.value) : input.value;
        if (!(await attempt("set_settings", { settings })).ok) drawSettings();
      };
      return el("label", { className: "setting" }, el("span", { className: "what", textContent: what }), input, el("span", { className: "why", textContent: why }));
    }),
  );
}
$("settings-toggle").onclick = async () => {
  const open = $("settings").hidden;
  $("settings").hidden = !open;
  $("library").hidden = open;
  $("settings-toggle").textContent = open ? "Back to library" : "Settings";
  $("settings-toggle").setAttribute("aria-expanded", open);
  if (open) drawSettings();
  placeStage();
};

/* Start ------------------------------------------------------------------- */

const begun = await attempt("start");
if (begun.ok) {
  Object.assign(state, { folder: begun.value.folder, moods: begun.value.moods, wallpapers: begun.value.wallpapers, depth: begun.value.depth });
  await readEngine();
  drawShelf();
  const inUse = state.live?.status.monitors.find((m) => m.wallpaper)?.wallpaper;
  const first = state.wallpapers.find((w) => w.id === inUse) ?? state.wallpapers[0];
  if (first) await select(first.id);
  // Fill in any missing pictures quietly, one at a time.
  for (const w of [...state.wallpapers]) if (!w.thumbnail) await keepEffects(w);
}
