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
  own: [], // moods this person saved
  wallpapers: [],
  trying: null, // a picture from Discover that has not been kept
  current: null,
  filter: "all",
  tab: "library",
  live: null, // what the engine last told us
  depth: { ready: true, megabytes: 0 },
  working: new Set(), // pictures whose depth is being estimated
  versions: new Map(), // bumps a thumbnail's address after it changes
};
const find = (id) => state.wallpapers.find((w) => w.id === id) ?? (state.trying?.id === id ? state.trying : undefined);
const current = () => find(state.current);
const usedOn = (id) => (state.live?.status.monitors ?? []).filter((m) => m.wallpaper === id);

/* Messages ---------------------------------------------------------------- */

let toastTimer;
let offer = null;
function toast(text, seconds = 5) {
  offer = null;
  say(text);
  passes(seconds);
}
/** Takes the message away after a while, unless there are downloads to ask about. */
function passes(seconds) {
  toastTimer = setTimeout(() => (arrived.length ? offerArrived() : ($("toast").hidden = true)), seconds * 1000);
}
function say(text) {
  $("toast-text").textContent = text;
  $("toast-do").hidden = $("toast-no").hidden = !offer;
  $("toast").hidden = false;
  clearTimeout(toastTimer);
  stir();
}
/** A message with a button, which waits until it is answered. */
function ask(text, button, action) {
  offer = action;
  $("toast-do").textContent = button;
  say(text);
}
/** Says what was done, with a moment to take it back. */
function undoable(text, undo) {
  ask(text, "Undo", undo);
  $("toast-no").hidden = true;
  passes(8);
}
for (const id of ["toast-do", "toast-no"]) {
  $(id).onclick = () => {
    const action = offer;
    const passing = $("toast-no").hidden;
    offer = null;
    $("toast").hidden = true;
    if (!passing) arrived = [];
    if (id === "toast-do") action();
    if (passing && arrived.length) offerArrived();
  };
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

/* The view: the wallpaper itself, running behind this page ------------------ */

/** Fills the window with the current wallpaper, or says why it can't. */
async function showView() {
  $("view").classList.toggle("empty", !state.current);
  if (!state.current) {
    document.body.classList.add("bare");
    $("view-note").textContent = "Drop a picture here";
    return invoke("stage_hide");
  }
  try {
    await invoke("stage_show", { id: state.current });
    $("view-note").textContent = "";
    document.body.classList.remove("bare");
  } catch (error) {
    document.body.classList.add("bare");
    $("view-note").textContent = String(error);
  }
}

/** Opens one small panel and closes any other. True if that closed one. */
function openPop(id) {
  stir();
  let closed = false;
  for (const pop of document.querySelectorAll(".pop")) {
    closed ||= !pop.hidden && pop.id !== id;
    pop.hidden = pop.id !== id;
    $(`${pop.id}-toggle`).setAttribute("aria-expanded", pop.id === id);
  }
  if (id) $(id).querySelector("select, input, button").focus();
  return closed;
}

// Leave the mouse alone for a moment and only the wallpaper remains.
const IDLE_AFTER = 6000;
let idleTimer;
function stir() {
  document.documentElement.classList.remove("idle");
  clearTimeout(idleTimer);
  idleTimer = setTimeout(rest, IDLE_AFTER);
}
function rest() {
  const typing = document.activeElement?.matches("input:not([type=range]), select");
  const open = !$("settings").hidden || document.querySelector(".pop:not([hidden])") || !$("drop").hidden || document.body.classList.contains("all");
  if (typing || open || !state.current || !$("toast").hidden) return stir();
  document.documentElement.classList.add("idle");
}
let mouseAt = "";
window.addEventListener("pointermove", (e) => {
  // The browser repeats the last position when the page changes under a still mouse.
  const now = `${e.screenX},${e.screenY}`;
  if (now !== mouseAt) stir();
  mouseAt = now;
});
for (const event of ["pointerdown", "keydown", "wheel", "focus"]) window.addEventListener(event, stir, { passive: true });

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
  style.setProperty("--dim", colors.dim);
  style.setProperty("--glow-hue", nearestTurn(parseFloat(now.getPropertyValue("--glow-hue")), colors.glowHue));
  style.setProperty("--glow-chroma", colors.glowChroma);
  setTimeout(() => {
    const canvas = new OffscreenCanvas(1, 1).getContext("2d");
    canvas.fillStyle = "oklch(0.4 " + colors.chroma + " " + colors.hue + ")";
    canvas.fillRect(0, 0, 1, 1);
    invoke("edge_color", { rgb: [...canvas.getImageData(0, 0, 1, 1).data.slice(0, 3)] });
  }, 750);
}

/* Selection --------------------------------------------------------------- */

function thumbnail(w) {
  if (!w.thumbnail) return "";
  const path = `${state.folder}\\${w.id}\\${w.thumbnail}`;
  return `${convertFileSrc(path)}?v=${state.versions.get(w.id) ?? w.added}`;
}

const tile = (id) => $("library").querySelector(`[data-id="${id}"]`);

function showFavorite(w) {
  $("favorite").setAttribute("aria-pressed", w.favorite);
  $("favorite").lastElementChild.textContent = w.favorite ? "Favourite" : "Add to favourites";
}

/** The name, and what can be done with it: less for a picture that isn't in the library yet. */
function showFacts(w) {
  $("title").value = w.title;
  $("collections").value = w.collections.join(", ");
  showFavorite(w);
  for (const id of ["favorite", "collections", "clip-toggle", "remove"]) $(id).hidden = Boolean(w.trying);
  $("keep").hidden = !w.trying;
  $("page").hidden = !w.page;
}

async function select(id) {
  discover.wanted = null; // Whatever is still downloading should not take over from this.
  await flushEffects();
  state.current = id;
  const w = current();
  if (!w) return;
  showFacts(w);
  markFound();
  for (const item of $("library").children) item.setAttribute("aria-current", item.dataset.id === id);
  tile(id)?.scrollIntoView({ block: "nearest", inline: "nearest", behavior: "smooth" });
  showApplied();
  showLooks(w);
  await showView();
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
  for (const item of $("library").querySelectorAll(".tile")) {
    const used = usedOn(item.dataset.id).length > 0;
    const badge = item.querySelector(".badge");
    if (used && !badge) item.querySelector(".frame").append(el("span", { className: "badge", textContent: "On desktop" }));
    if (!used) badge?.remove();
  }
}

/* Looks: moods and sliders ------------------------------------------------ */

const DIALS = [
  ["Weather", [["rain", "Rain"], ["glass", "Rain on glass"], ["lightning", "Lightning"], ["snow", "Snow"], ["fog", "Fog"], ["wind", "Moving clouds"]]],
  ["Sky and light", [["aurora", "Northern lights"], ["stars", "Shooting stars"], ["fireworks", "Fireworks"], ["rays", "Light rays"], ["glow", "Glowing lights"], ["cursor_light", "Mouse light"]]],
  ["In the air", [["motes", "Fireflies"], ["embers", "Embers"], ["petals", "Falling petals"], ["bubbles", "Bubbles"], ["caustics", "Water light"], ["ripples", "Ripples"]]],
  ["Colour", [["brightness", "Brightness"], ["contrast", "Contrast"], ["saturation", "Colour"], ["warmth", "Warmth"], ["hue", "Colour shift"], ["daylight", "Time of day"]]],
  ["Finish", [["wash", "Colour wash"], ["tint", "Light colour"], ["soften", "Blurred distance"], ["vignette", "Dark edges"], ["grain", "Film grain"], ["tape", "Old tape"]]],
  ["Movement", [["parallax", "Mouse depth"], ["drift", "Slow drift"], ["speed", "Speed"], ["music", "Follow music"], ["pixels", "Pixel art"]]],
];
const HINTS = {
  daylight: "Follows the clock: warm mornings and evenings, dim nights",
  tint: "The colour of rays, fireflies, embers, petals and the colour wash",
  wash: "Paints the whole picture in shades of the light colour",
  hue: "Turns every colour into another one",
  aurora: "Shows in the sky, or in whatever is furthest away",
  stars: "Best on dark pictures",
  soften: "Blurs what is far away and keeps near things sharp",
  ripples: "Bends the picture like water, or like hot air",
  wind: "Moves the sky, in pictures that have one",
  music: "Moves with whatever this PC is playing",
};
const SCENE_DIALS = new Set(["speed", "music", "brightness", "contrast", "saturation", "warmth", "hue", "wash", "tint", "vignette", "grain", "daylight"]);
const toHex = (tint) => "#" + tint.map((v) => Math.round(v * 255).toString(16).padStart(2, "0")).join("");
const fromHex = (hex) => [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255);

const dials = new Map();
for (const [title, group] of DIALS) {
  const box = el("div", {}, el("h2", { textContent: title }));
  for (const [key, name] of group) {
    const input = el("input", key === "tint" ? { type: "color" } : { type: "range", min: 0, max: 1, step: 0.01 });
    const row = el("label", { className: "dial", title: HINTS[key] ?? "" }, name, input);
    input.addEventListener("input", () => {
      change({ [key]: key === "tint" ? fromHex(input.value) : Number(input.value) });
    });
    dials.set(key, { input, row });
    box.append(row);
  }
  $("adjust").append(box);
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
const NEUTRAL = new Set(["brightness", "contrast", "saturation", "warmth", "hue", "speed"]);
const off = () => Object.fromEntries(Object.entries(state.moods[0].effects).map(([k, v]) => [k, k === "tint" ? v : NEUTRAL.has(k) ? 0.5 : 0]));
const moodEffects = (id) => (id === "off" ? off() : [...state.own, ...state.moods].find((m) => m.id === id).effects);

function showLooks(w) {
  $("tab-moods").hidden = w.kind === "scene"; // Scenes are drawn from scratch and come with their own.
  if (w.kind === "scene" && state.tab === "moods") openTab("library");
  else if (state.tab === "adjust") openTab("adjust"); // Scenes have fewer buttons.
  $("moods").replaceChildren(
    ...[{ id: "off", name: "Original", effects: off() }, ...state.own, ...state.moods].map((mood) => {
      const button = el("button", { type: "button", className: "tile" }, el("span", { className: "frame" }), el("span", { className: "name", textContent: mood.name }));
      button.setAttribute("role", "radio");
      button.dataset.mood = mood.id;
      // Speed, music and time of day are habits, not looks, so a mood leaves them alone.
      button.onclick = () => change({ ...mood.effects, ...habits(current()) });
      return button;
    }),
  );
  markMood(w);
  showDials(w);
  showDepth(w);
}
const habits = ({ effects }) => ({ speed: effects.speed, music: effects.music, daylight: effects.daylight });

function markMood(w) {
  for (const button of $("moods").children) {
    button.setAttribute("aria-checked", sameLook({ ...moodEffects(button.dataset.mood), ...habits(w) }, w.effects));
  }
  $("own-remove").hidden = state.tab !== "moods" || !chosenOwn();
}
const chosenMood = () => $("moods").querySelector("[aria-checked=true]")?.dataset.mood;
const chosenOwn = () => state.own.find((m) => m.id === chosenMood());

/* Moods of your own */

function showOwn(moods) {
  state.own = moods;
  showLooks(current());
  drawMoods(current());
}
$("own-toggle").onclick = () => openPop($("own").hidden ? "own" : null);
$("own").onsubmit = async (e) => {
  e.preventDefault();
  const name = $("own-name").value.trim();
  const saved = name && (await attempt("save_mood", { name, effects: current().effects }));
  if (!saved?.ok) return;
  $("own-name").value = "";
  openPop(null);
  showOwn(saved.value);
  toast(`Saved “${name}”. You'll find it under Moods.`);
};
$("own-remove").onclick = async () => {
  const { id, name, effects } = chosenOwn();
  const left = await attempt("remove_mood", { id });
  if (!left.ok) return;
  showOwn(left.value);
  undoable(`Deleted the mood “${name}”. Pictures that use it keep their look.`, async () => {
    const back = await attempt("save_mood", { name, effects });
    if (back.ok) showOwn(back.value);
  });
};
$("surprise").onclick = () => {
  const others = [...state.own, ...state.moods].filter((m) => m.id !== chosenMood());
  const mood = others[Math.floor(Math.random() * others.length)];
  change({ ...mood.effects, ...habits(current()) });
  $("moods").querySelector(`[data-mood="${mood.id}"]`)?.scrollIntoView({ block: "nearest", inline: "center", behavior: "smooth" });
};
$("clear").onclick = () => {
  const w = current();
  const before = w.effects;
  change(off());
  undoable("Cleared every setting for this wallpaper.", () => change(before, w));
};

/** Fills each mood button with this very picture in that mood. */
async function drawMoods(w) {
  if (w.kind === "scene") return;
  for (const button of [...$("moods").children]) {
    try {
      const bytes = await invoke("mood_preview", { id: w.id, effects: moodEffects(button.dataset.mood) });
      if (state.current !== w.id || !button.isConnected) return;
      const image = el("img", { src: URL.createObjectURL(new Blob([bytes], { type: "image/jpeg" })), alt: "" });
      image.onload = () => URL.revokeObjectURL(image.src);
      button.firstChild.replaceChildren(image);
    } catch {
      return; // The stage already says what is wrong with this file.
    }
  }
}

let unsaved = null;
let saveTimer;
let tweaking = false;
function change(changes, w = current()) {
  if (!w) return;
  if (unsaved && unsaved !== w) flushEffects();
  w.effects = { ...w.effects, ...changes };
  if (w === current()) {
    showDials(w);
    markMood(w);
  }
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
  const frame = tile(w.id)?.firstChild;
  if (frame) {
    if (!frame.querySelector("img")) frame.prepend(el("img", { alt: "", draggable: false }));
    frame.querySelector("img").src = thumbnail(w);
  }
  if (state.current === w.id) dress(w);
}

/* Depth ------------------------------------------------------------------- */

function showDepth(w) {
  const working = state.working.has(w.id);
  const missing = w.kind === "picture" && !w.depth;
  $("depth").hidden = !missing || (state.depth.ready && !working);
  $("depth-text").textContent = working
    ? "Working out what is near and far. It takes a few seconds, once."
    : `Give pictures real depth, so they move in 3D and rain falls behind the trees. Needs one ${state.depth.megabytes} MB download. Your pictures never leave this PC.`;
  $("depth-get").hidden = working || downloading;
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
  if (current()) showDepth(current());
};
listen("depth-download", ({ payload: [done, total] }) => ($("depth-progress").value = (done / total) * 100));

listen("depth", async ({ payload }) => {
  const item = tile(payload.id)?.firstChild;
  item?.querySelector(".busy")?.remove();
  if (payload.state === "working") {
    state.working.add(payload.id);
    item?.append(el("span", { className: "busy" }));
  } else {
    state.working.delete(payload.id);
    const w = find(payload.id);
    if (!w) return; // Only tried out, and gone already.
    if (payload.state === "failed") toast(`Depth could not be estimated for “${w.title}”: ${payload.message}`, 8);
    else {
      w.depth = "depth.png";
      if (state.current === w.id) await showView(); // The flat picture melts into the living one.
      await keepEffects(w);
      if (state.current === w.id) drawMoods(w);
    }
  }
  if (current()?.id === payload.id) showDepth(current());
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

let shown = [];
function drawShelf() {
  const list = filters();
  if (!list.some(([key]) => key === state.filter)) state.filter = "all";
  $("filter").replaceChildren(...list.map(([key, name]) => new Option(name, key)));
  $("filter").value = state.filter;
  const words = $("search").value.trim().toLowerCase();
  shown = state.wallpapers.filter(
    (w) =>
      (state.filter === "all" ||
        (state.filter === "favorite" && w.favorite) ||
        w.kind === state.filter ||
        w.collections.includes(state.filter.slice(3))) &&
      (!words || [w.title, ...w.collections].some((t) => t.toLowerCase().includes(words))),
  );
  $("library").replaceChildren(...shown.map(shelfItem));
  if (!shown.length) {
    const why = words ? `Nothing matches “${$("search").value.trim()}”.` : "Your library is empty. Pictures, GIFs, videos and whole folders all work.";
    $("library").append(el("p", { className: "none", textContent: why }));
  }
  showApplied();
  markFound();
}
$("filter").onchange = () => ((state.filter = $("filter").value), drawShelf());

/* Dock */

const TABS = ["library", "discover", "moods", "adjust"];
const SHELVES = new Set(["library", "discover"]);
function openTab(name) {
  stir();
  openPop(null);
  state.tab = name;
  for (const tab of TABS) {
    $(tab).hidden = tab !== name;
    $(`tab-${tab}`).setAttribute("aria-selected", tab === name);
    $(`tab-${tab}`).tabIndex = tab === name ? 0 : -1;
  }
  const scene = current()?.kind === "scene"; // Moods are for pictures and videos.
  for (const tool of $("tools").querySelectorAll("[data-for]")) {
    tool.hidden = !tool.dataset.for.split(" ").includes(name) || (scene && tool.dataset.for.startsWith("moods"));
  }
  $("own-remove").hidden = name !== "moods" || !chosenOwn();
  $(name).querySelector("[aria-checked=true], [aria-current=true]")?.scrollIntoView({ block: "nearest", inline: "center" });
  if (!SHELVES.has(name)) showAll(false);
  if (name === "discover" && !discover.page) browse();
}
function showAll(open) {
  stir();
  document.body.classList.toggle("all", open);
  $("expand").textContent = open ? "Show less" : "Show all";
  $("expand").setAttribute("aria-expanded", open);
  const shelf = $(state.tab);
  shelf.querySelector("[aria-current=true]")?.scrollIntoView({ block: "nearest", inline: "nearest" });
}
for (const tab of TABS) $(`tab-${tab}`).onclick = () => openTab(tab);
$("tab-discover").onclick = () => {
  if (state.tab !== "discover") showAll(true); // Browsing wants the whole window.
  openTab("discover");
};
$("expand").onclick = () => showAll(!document.body.classList.contains("all"));

// A strip runs sideways, so let an ordinary mouse wheel move it.
for (const strip of document.querySelectorAll(".strip")) {
  strip.addEventListener("wheel", (e) => {
    if (e.deltaX || document.body.classList.contains("all")) return;
    strip.scrollBy({ left: e.deltaY * 1.6, behavior: "smooth" });
  }, { passive: true });
}

window.addEventListener("keydown", (e) => {
  if (e.key === "Escape") {
    if (openPop(null)) return;
    else if (!$("settings").hidden) openSettings(false);
    else if (document.body.classList.contains("all")) showAll(false);
    return;
  }
  const step = { ArrowLeft: -1, ArrowRight: 1 }[e.key];
  if (!step || e.target.closest?.("input, select, #settings")) return;
  e.preventDefault();
  const list = e.target.closest?.("[role=tablist]") ? [...document.querySelectorAll("[role=tab]:not([hidden])")] : state.tab === "moods" ? [...$("moods").children] : null;
  if (list) {
    const at = list.findIndex((b) => b.matches("[aria-selected=true], [aria-checked=true]"));
    const next = list[(at + step + list.length) % list.length];
    next.click();
    next.focus();
    next.scrollIntoView({ block: "nearest", inline: "nearest", behavior: "smooth" });
  } else if (state.tab === "discover") {
    // Looking at one means downloading it, so the arrows only move along the shelf.
    const tiles = [...$("discover").querySelectorAll(".tile")];
    const next = tiles[Math.max(0, Math.min(tiles.length - 1, tiles.indexOf(document.activeElement) + step))];
    next?.focus();
    next?.scrollIntoView({ block: "nearest", inline: "nearest", behavior: "smooth" });
  } else if (shown.length) {
    const at = shown.findIndex((w) => w.id === state.current);
    select(shown[(at + step + shown.length) % shown.length].id);
  }
});

function shelfItem(w) {
  const image = el("img", { alt: "", loading: "lazy", draggable: false });
  if (w.thumbnail) image.src = thumbnail(w);
  const frame = el("span", { className: "frame" }, image);
  if (state.working.has(w.id)) frame.append(el("span", { className: "busy" }));
  const item = el("button", { type: "button", className: "tile", title: w.title }, frame, el("span", { className: "name", textContent: w.title }));
  item.dataset.id = w.id;
  item.setAttribute("aria-current", w.id === state.current);
  item.onclick = () => {
    if (w.id !== state.current) select(w.id);
    else if (document.body.classList.contains("all")) showAll(false); // A second click goes to it.
  };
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
listen("imported", ({ payload: { done, total, wallpaper, error } }) => {
  if (wallpaper) {
    state.wallpapers.unshift(wallpaper);
    state.filter = "all";
    drawShelf();
  }
  if (error) toast(`Could not add ${error}`, 8);
  else toast(done < total ? `Added ${done} of ${total}` : `Added “${wallpaper.title}”`);
  if (done === total && wallpaper) {
    showAll(false);
    select(wallpaper.id);
    if (wallpaper.kind !== "scene") openTab("moods"); // What people want to do next.
  }
});

window.__TAURI__.webview.getCurrentWebview().onDragDropEvent(({ payload }) => {
  const over = payload.type === "enter" || payload.type === "over";
  $("drop").hidden = !over;
  if (payload.type === "drop" && payload.paths.length) addFiles(payload.paths);
});

/* Discover: trending pictures from Wallhaven -------------------------------- */

const FEEDS = [
  ["Popular", [["Trending this week", { order: "1w" }], ["Trending today", { order: "1d" }], ["Trending this month", { order: "1M" }], ["Best of the year", { order: "1y" }], ["Just added", { order: "new" }]]],
  ["Trending by topic", [
    ["Anime", { anime: true }], ["Games", { words: "video games" }], ["Cars", { words: "cars" }], ["Space", { words: "space" }],
    ["Nature", { words: "nature" }], ["Cities", { words: "cityscape" }], ["Cyberpunk", { words: "cyberpunk" }], ["Fantasy", { words: "fantasy art" }],
    ["Minimal", { words: "minimalism" }], ["Dark", { words: "dark" }],
  ]],
];
const feeds = FEEDS.flatMap(([, list]) => list.map(([, query]) => ({ words: "", order: "3M", anime: false, ...query })));
let count = 0;
$("feed").append(...FEEDS.map(([label, list]) => el("optgroup", { label }, ...list.map(([name]) => new Option(name, count++)))));
$("feed").append(el("option", { value: "search", textContent: "Search results", hidden: true }));

const discover = { page: 0, more: false, busy: false, turn: 0, wanted: null };

/** Starts the chosen list or search from the top. */
function browse() {
  Object.assign(discover, { page: 0, more: true, busy: false, turn: discover.turn + 1 });
  // Empty frames hold the place until the first pictures arrive.
  $("discover").replaceChildren(...Array.from({ length: 24 }, () => el("span", { className: "tile waiting" }, el("span", { className: "frame" }))));
  $("discover").scrollTo(0, 0);
  browseOn();
}

async function browseOn() {
  if (discover.busy || !discover.more) return;
  discover.busy = true;
  const turn = discover.turn;
  const words = $("hunt").value.trim();
  // The menu names what is on show, and a search is none of its lists.
  if (words) $("feed").value = "search";
  const query = words ? { words, order: "match", anime: false } : feeds[$("feed").value];
  let result, problem;
  try {
    result = await invoke("discover", { ...query, page: discover.page + 1 });
  } catch (error) {
    problem = String(error);
  }
  if (turn !== discover.turn) return; // Something else was asked for since.
  discover.busy = false;
  for (const old of $("discover").querySelectorAll(".waiting, .none")) old.remove();
  if (problem) {
    const again = el("button", { type: "button", textContent: "Try again", onclick: () => (discover.page ? (again.parentNode.remove(), browseOn()) : browse()) });
    return $("discover").append(el("p", { className: "none", textContent: problem }, again));
  }
  discover.page += 1;
  discover.more = result.more;
  const known = new Set([...$("discover").children].map((t) => t.dataset.found));
  $("discover").append(...result.found.filter((f) => !known.has(f.id)).map(foundItem));
  if (!$("discover").children.length) $("discover").append(el("p", { className: "none", textContent: `Wallhaven has nothing for “${words}”. Try fewer words.` }));
  markFound();
  const last = $("discover").lastElementChild;
  if (discover.more && last.matches(".tile")) nearEnd.observe(last);
}
const nearEnd = new IntersectionObserver((seen) => {
  for (const { isIntersecting, target } of seen) {
    if (!isIntersecting) continue;
    nearEnd.unobserve(target);
    browseOn();
  }
}, { root: $("discover"), rootMargin: "700px" });

const sharpness = (f) => (f.width >= 7600 ? "8K" : f.width >= 5000 ? "5K" : f.width >= 3800 ? "4K" : f.width >= 2500 ? "1440p" : "1080p");
function foundItem(f) {
  const image = el("img", { alt: "", loading: "lazy", draggable: false, referrerPolicy: "no-referrer", src: f.thumb });
  const name = sharpness(f) + (f.saves ? `, ${f.saves} ${f.saves === 1 ? "save" : "saves"}` : "");
  const item = el("button", { type: "button", className: "tile", title: `${f.width} × ${f.height}` }, el("span", { className: "frame" }, image), el("span", { className: "name", textContent: name }));
  item.dataset.found = f.id;
  item.dataset.page = f.page;
  item.onclick = () => tryOut(f, item);
  return item;
}

/** Marks what is on show and what is already in the library. */
function markFound() {
  const kept = new Set(state.wallpapers.map((w) => w.page));
  for (const item of $("discover").querySelectorAll("[data-page]")) {
    item.setAttribute("aria-current", item.dataset.page === current()?.page);
    const badge = item.querySelector(".badge");
    if (!kept.has(item.dataset.page)) badge?.remove();
    else if (!badge) item.firstChild.append(el("span", { className: "badge", textContent: "In your library" }));
  }
}

/** Fills the window with a picture, alive, without adding it to the library. */
async function tryOut(f, item) {
  const had = [...state.wallpapers, state.trying].find((w) => w?.page === f.page);
  discover.wanted = f.id;
  if (had) {
    showAll(false);
    await select(had.id);
    return showCurrentFound();
  }
  if (item.querySelector(".busy")) return;
  const busy = el("span", { className: "busy" });
  item.firstChild.append(busy);
  await flushEffects();
  const got = await attempt("try_out", { id: f.id, showing: state.current });
  busy.remove();
  if (!got.value || discover.wanted !== f.id) return;
  state.trying = got.value;
  if (state.tab === "discover") showAll(false);
  await select(got.value.id);
  showChosen();
  showCurrentFound();
}
function showCurrentFound() {
  $("discover").querySelector("[aria-current=true]")?.scrollIntoView({ block: "nearest", inline: "center", behavior: "smooth" });
}

async function keep() {
  const w = current();
  const kept = await attempt("keep", { id: w.id });
  if (!kept.ok) return false;
  Object.assign(w, { trying: false, added: kept.value.added });
  state.trying = null;
  state.wallpapers.unshift(w);
  drawShelf();
  if (state.current === w.id) showFacts(w);
  return true;
}
$("keep").onclick = async () => {
  const { title } = current();
  if (await keep()) toast(`Added “${title}” to your library`);
};
$("page").onclick = () => attempt("open_page", { id: state.current });

$("feed").onchange = () => {
  $("hunt").value = "";
  browse();
};
let huntTimer;
$("hunt").oninput = () => {
  clearTimeout(huntTimer);
  if (!$("hunt").value.trim()) $("feed").value = 0;
  huntTimer = setTimeout(browse, 600);
};

/* Live wallpapers from sites that open in the browser */

$("sites-toggle").onclick = () => openPop($("sites").hidden ? "sites" : null);
for (const button of $("sites").querySelectorAll("[data-site]")) {
  button.onclick = async () => {
    if ((await attempt("open_site", { site: button.dataset.site })).ok) openPop(null);
  };
}
let arrived = [];
listen("downloaded", ({ payload }) => {
  arrived.push(payload);
  offerArrived();
});
function offerArrived() {
  const files = arrived;
  const name = files[0].split("\\").pop();
  const one = files.length === 1;
  ask(one ? `“${name}” is in your Downloads folder.` : `${files.length} new wallpapers are in your Downloads folder.`, one ? "Add it" : "Add them", () => addFiles(files));
}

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
  if (!current()) return;
  await edit({ favorite: !current().favorite });
  showFavorite(current());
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
    showChosen();
    showView();
  }
};

function showChosen() {
  $("chosen").hidden = !state.current;
  for (const tab of ["moods", "adjust"]) $(`tab-${tab}`).disabled = !state.current;
  if (!state.current) openTab("library");
}

/* Saving a clip ----------------------------------------------------------- */

$("clip-toggle").onclick = () => openPop($("clip").hidden ? "clip" : null);
$("clip").onsubmit = async (e) => {
  e.preventDefault();
  const w = current();
  const safe = w.title.replace(/[\\/:*?"<>|]/g, "").trim() || "Wallpaper";
  const path = await window.__TAURI__.dialog.save({ defaultPath: `${safe}.mp4`, filters: [{ name: "Video", extensions: ["mp4"] }] });
  if (!path) return;
  await flushEffects();
  $("clip-progress").value = 0;
  $("clip-choices").hidden = true;
  $("clip-busy").hidden = false;
  const saved = await attempt("save_clip", { id: w.id, seconds: Number($("clip-length").value), tall: $("clip-shape").value === "tall", path });
  $("clip-choices").hidden = false;
  $("clip-busy").hidden = true;
  if (!saved.ok) return;
  openPop(null);
  toast(saved.value ? `Saved ${path}` : "Stopped. Nothing was saved.");
};
$("clip-stop").onclick = () => invoke("stop_clip");
listen("clip", ({ payload }) => ($("clip-progress").value = payload));

async function apply() {
  const w = current();
  if (!w) return;
  await flushEffects();
  if (w.trying && !(await keep())) return;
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
  if (!live) $("vitals").textContent = "Nothing on your desktop yet";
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

const groups = () => filters().map(([key, name]) => [key, key === "all" ? "All wallpapers" : name]);
const SETTINGS = [
  ["change_every", "Change by itself", "Your wallpapers take turns.", () => [[0, "Never"], [5, "Every 5 minutes"], [15, "Every 15 minutes"], [30, "Every 30 minutes"], [60, "Every hour"], [240, "Every 4 hours"], [1440, "Every day"]]],
  ["change_among", "Take turns from", "Also what “Next wallpaper” in the tray picks from.", groups],
  ["start_with_windows", "Start with Windows", "Your wallpaper is there from the moment you sign in."],
  ["sleep_in_games", "Sleep during games", "Stop on every monitor while a full-screen app is in front, so the game gets the whole graphics card."],
  ["battery", "On battery", "Battery saver always puts wallpapers to sleep.", () => [["reduce", "Move less often"], ["sleep", "Sleep"], ["ignore", "Same as plugged in"]]],
  ["max_fps", "Smoothness", "The most frames drawn each second. Only mouse movement uses more than 30.", () => [[30, "30"], [60, "60"], [120, "120"], [240, "240"]]],
  ["min_visible_percent", "Sleep when covered", "Stop once this little of the desktop can be seen.", () => [[0, "Completely covered"], [3, "Almost covered"], [15, "Mostly covered"], [50, "Half covered"]]],
];

async function drawSettings() {
  const settings = await invoke("settings");
  $("settings-form").replaceChildren(
    ...SETTINGS.map(([key, what, why, choices]) => {
      const options = choices?.();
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
function openSettings(open) {
  stir();
  $("settings").hidden = !open;
  $("settings-toggle").setAttribute("aria-expanded", open);
  if (!open) return $("settings-toggle").focus();
  drawSettings();
  $("settings-close").focus();
}
$("settings-toggle").onclick = () => openSettings(true);
$("settings-close").onclick = () => openSettings(false);
$("view").addEventListener("pointerdown", () => {
  if (!$("settings").hidden) openSettings(false);
  openPop(null);
});

/* Window buttons ---------------------------------------------------------- */

const frame = window.__TAURI__.window.getCurrentWindow();
$("minimize").onclick = () => frame.minimize();
$("maximize").onclick = () => frame.toggleMaximize();
$("close").onclick = async () => {
  await flushEffects();
  frame.close();
};
window.addEventListener("resize", async () => {
  const full = await frame.isMaximized();
  $("maximize").setAttribute("aria-label", full ? "Restore" : "Maximise");
  $("maximize").querySelector("path").setAttribute("d", full ? "M.5 2.500h7v7h-7zM2.500 2.500v-2h7v7h-2" : "M.5.5h9v9h-9z");
});

/* Start ------------------------------------------------------------------- */

openTab("library");
stir();
const begun = await attempt("start");
if (begun.ok) {
  Object.assign(state, { folder: begun.value.folder, moods: begun.value.moods, own: begun.value.own_moods, wallpapers: begun.value.wallpapers, depth: begun.value.depth });
  await readEngine();
  drawShelf();
  const inUse = state.live?.status.monitors.find((m) => m.wallpaper)?.wallpaper;
  const first = state.wallpapers.find((w) => w.id === inUse) ?? state.wallpapers[0];
  $("about-app").textContent = `${begun.value.name} ${begun.value.version}. Free and open source, with no ads, accounts or tracking.`;
  if (first) await select(first.id);
  else showView();
  showChosen();
  // Fill in any missing pictures quietly, one at a time.
  for (const w of [...state.wallpapers]) if (!w.thumbnail) await keepEffects(w);
}
