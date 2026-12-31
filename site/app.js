// The page: MapLibre draws `world` and any cell present at the maps address,
// answered by the crate's lookup in wasm through a protocol handler, and the
// look editor applies the crate's style. A look that fills regions draws
// them from the regions archive, answered the same way. No host but the
// maps address is ever asked for anything.
import { Map as MapLibreMap, NavigationControl, addProtocol } from "./vendor/maplibre-gl.mjs";
import init, { Maps, Regions, cellContaining, currentKey, presets as presetsJson, regionsKey, styleFor } from "./wasm/basable_maps.js";

const TILE_SCHEME = "basable";
const COLORS = ["land", "water", "green", "roads", "buildings", "labels", "borders"];
const BORDERS = ["country", "region", "county", "locality"];
const REGION_LEVELS = ["country", "region"];
// The palette the editor starts from: six colours, which is how many
// colour numbers the regions carry, so no two neighbours match.
const PALETTE = ["#e8c1a0", "#f4d6a0", "#b8d8be", "#a9cbe3", "#d7b5d8", "#f2b5a7"];
const HEX = /^#[0-9a-f]{6}([0-9a-f]{2})?$/i;

const status = document.getElementById("status");

function say(text, error = false) {
  status.textContent = text;
  status.classList.toggle("error", error);
}

// The maps address: the URL's, the config's, the one the config names for
// this page's hostname, or derived from that hostname.
function mapsAddress() {
  const params = new URLSearchParams(location.search);
  const fromUrl = params.get("maps");
  if (fromUrl) return fromUrl.replace(/\/$/, "");
  const config = window.BASABLE_MAPS || {};
  const configured = config.maps || (config.named && config.named[location.hostname]) || "";
  if (configured) return configured.replace(/\/$/, "");
  return derivedMapsAddress(location.hostname);
}

// The public bucket of the environment that answers at `hostname`, as the
// platform names the two: `<name>.basable.dev` (preview) and
// `<name>.basable.live` (live) read `<name>.public.s3.<that domain>`. Before
// 2026-12-29 the pair was `<name>.<environment>.basable.com` and
// `<name>.public.s3.<environment>.basable.com`, which an environment that
// has slept since then keeps until it is deployed again. `null` for any
// other name: such a page says where its map is in config.js.
function derivedMapsAddress(hostname) {
  const host = hostname.toLowerCase();
  const now = host.match(/^([^.]+)\.(basable\.(?:dev|live))$/);
  if (now) return `https://${now[1]}.public.s3.${now[2]}`;
  const before = host.match(/^([^.]+)\.(preview|live)\.basable\.com$/);
  if (before) return `https://${before[1]}.public.s3.${before[2]}.basable.com`;
  return null;
}

// A byte range of an object under the maps address, `null` when it does not exist.
function reader(maps) {
  return async (key, offset, length) => {
    const url = `${maps}/${key.split("/").map(encodeURIComponent).join("/")}`;
    const response = await fetch(url, { headers: { Range: `bytes=${offset}-${offset + length - 1}` } });
    if (response.status === 404 || response.status === 416) return null;
    if (!response.ok) throw new Error(`${url}: ${response.status}`);
    const bytes = new Uint8Array(await response.arrayBuffer());
    // A host that ignored the range sent the whole object.
    return response.status === 200 && bytes.length > length ? bytes.subarray(offset, offset + length) : bytes;
  };
}

// The look as the page holds it: a preset and the changes on top, the
// document the crate's style takes.
function emptyLook(preset) {
  return { preset, colors: {}, borders: {} };
}

function resolved(look, presets) {
  const preset = presets.find((p) => p.name === look.preset) || presets[0];
  return {
    colors: { ...preset.colors, ...look.colors },
    border_width: look.border_width ?? preset.border_width,
    borders: { ...preset.borders, ...look.borders },
    labels: look.labels ?? preset.labels,
    dark: preset.dark,
  };
}

// A look's regions if they are what the crate's style takes, else none:
// a level, at least one colour, each `#rrggbb` or `#rrggbbaa`.
function validRegions(regions) {
  if (!regions || !REGION_LEVELS.includes(regions.level)) return undefined;
  if (!Array.isArray(regions.colors) || !regions.colors.length || !regions.colors.every((c) => HEX.test(c))) return undefined;
  const out = { level: regions.level, colors: [...regions.colors] };
  if (Number.isFinite(regions.opacity)) out.opacity = Math.min(1, Math.max(0, regions.opacity));
  // The picked regions have no control here; a look that came with them keeps them.
  const picked = Object.entries(regions.picked || {}).filter(([, color]) => HEX.test(color));
  if (picked.length) out.picked = Object.fromEntries(picked);
  return out;
}

// A look from elsewhere, as the page holds it.
function taken(look) {
  return { ...emptyLook(look.preset), ...look, regions: validRegions(look.regions) };
}

function lookFromUrl(presets) {
  const params = new URLSearchParams(location.search);
  const json = params.get("look");
  if (json) {
    try {
      const look = JSON.parse(json);
      if (presets.some((p) => p.name === look.preset)) return taken(look);
    } catch (_) {
      // Not a look: fall through to the preset or the default.
    }
  }
  const preset = params.get("preset");
  if (preset && presets.some((p) => p.name === preset)) return emptyLook(preset);
  const stored = localStorage.getItem("basable-maps:look");
  if (stored) {
    try {
      const look = JSON.parse(stored);
      if (presets.some((p) => p.name === look.preset)) return taken(look);
    } catch (_) {
      // A stored look that is not one: start from the default.
    }
  }
  return emptyLook(presets[0].name);
}

// A palette drawn at random: the hues spread evenly round the wheel from
// a random start, so the colours stay apart, in a random order, so two
// numbers next to each other are not two hues next to each other; pale
// on a light look and deep on a dark one, so labels and roads still read.
function randomPalette(count, dark) {
  const start = Math.random() * 360;
  const hues = Array.from({ length: count }, (_, i) => (start + (i * 360) / count) % 360);
  for (let i = hues.length - 1; i > 0; i--) {
    const j = Math.floor(Math.random() * (i + 1));
    [hues[i], hues[j]] = [hues[j], hues[i]];
  }
  const saturation = 0.45 + Math.random() * 0.3;
  const lightness = dark ? 0.28 + Math.random() * 0.1 : 0.7 + Math.random() * 0.1;
  return hues.map((hue) => hslToHex(hue, saturation, lightness));
}

function hslToHex(hue, saturation, lightness) {
  const a = saturation * Math.min(lightness, 1 - lightness);
  const channel = (n) => {
    const k = (n + hue / 30) % 12;
    const value = lightness - a * Math.max(-1, Math.min(k - 3, 9 - k, 1));
    return Math.round(value * 255).toString(16).padStart(2, "0");
  };
  return `#${channel(0)}${channel(8)}${channel(4)}`;
}

// The look with nothing redundant: a colour equal to the preset's is not a change.
function tidy(look, presets) {
  const preset = presets.find((p) => p.name === look.preset);
  const out = { preset: look.preset };
  const colors = {};
  for (const c of COLORS) if (look.colors[c] && look.colors[c] !== preset.colors[c]) colors[c] = look.colors[c];
  if (Object.keys(colors).length) out.colors = colors;
  if (look.border_width !== undefined && look.border_width !== preset.border_width) out.border_width = look.border_width;
  const borders = {};
  for (const b of BORDERS) if (look.borders[b] !== undefined && look.borders[b] !== preset.borders[b]) borders[b] = look.borders[b];
  if (Object.keys(borders).length) out.borders = borders;
  if (look.labels !== undefined && look.labels !== preset.labels) out.labels = look.labels;
  if (look.regions) {
    out.regions = { level: look.regions.level, colors: look.regions.colors };
    if (look.regions.opacity !== undefined && look.regions.opacity !== 1) out.regions.opacity = look.regions.opacity;
    if (look.regions.picked) out.regions.picked = look.regions.picked;
  }
  return out;
}

async function main() {
  await init();
  const presets = JSON.parse(presetsJson());
  const maps = mapsAddress();
  document.getElementById("maps-address").textContent = maps || "the maps bucket (not configured)";

  // The editor's controls.
  const presetSelect = document.getElementById("preset");
  for (const p of presets) {
    const option = document.createElement("option");
    option.value = p.name;
    option.textContent = p.title;
    presetSelect.append(option);
  }
  const swatches = document.getElementById("colors");
  const colorInputs = {};
  for (const c of COLORS) {
    const label = document.createElement("label");
    label.className = "swatch";
    const input = document.createElement("input");
    input.type = "color";
    input.dataset.color = c;
    label.append(input, document.createTextNode(c));
    swatches.append(label);
    colorInputs[c] = input;
  }
  const widthInput = document.getElementById("border-width");
  const widthOut = document.getElementById("border-width-out");
  const borderInputs = Object.fromEntries(BORDERS.map((b) => [b, document.querySelector(`[data-border="${b}"]`)]));
  const labelsInput = document.getElementById("labels");
  const regionsSelect = document.getElementById("regions-level");
  const paletteSwatches = document.getElementById("regions-colors");
  const shuffleButton = document.getElementById("regions-shuffle");
  const opacityInput = document.getElementById("regions-opacity");
  const opacityOut = document.getElementById("regions-opacity-out");
  const lookJson = document.getElementById("look-json");
  const links = document.getElementById("preset-links");
  links.innerHTML = presets
    .map((p) => `<a href="?preset=${p.name}">${p.title}</a>${maps ? ` (<a href="${maps}/looks/${p.name}.json">json</a>)` : ""}`)
    .join(" · ");

  let look = lookFromUrl(presets);
  // The palette, the opacity and the picked regions outlive the switch:
  // turning the regions off and on again brings back what was there.
  let palette = look.regions ? look.regions.colors : PALETTE;
  let opacity = look.regions?.opacity ?? 1;
  let picked = look.regions?.picked;

  // One swatch per colour of the palette, made again when their number changes.
  function showPalette() {
    if (paletteSwatches.children.length !== palette.length) {
      paletteSwatches.replaceChildren();
      palette.forEach((_, i) => {
        const input = document.createElement("input");
        input.type = "color";
        input.setAttribute("aria-label", `Regions colour ${i + 1}`);
        input.addEventListener("input", () => {
          palette = palette.map((color, at) => (at === i ? input.value : color));
          applyRegions();
        });
        paletteSwatches.append(input);
      });
    }
    palette.forEach((color, i) => {
      paletteSwatches.children[i].value = color.slice(0, 7);
    });
  }

  function show() {
    const r = resolved(look, presets);
    document.documentElement.dataset.theme = r.dark ? "dark" : "light";
    presetSelect.value = look.preset;
    for (const c of COLORS) colorInputs[c].value = r.colors[c].slice(0, 7);
    widthInput.value = r.border_width;
    widthOut.textContent = Number(r.border_width).toFixed(1);
    for (const b of BORDERS) borderInputs[b].checked = r.borders[b];
    labelsInput.checked = r.labels;
    regionsSelect.value = look.regions ? look.regions.level : "";
    showPalette();
    opacityInput.value = opacity;
    opacityOut.textContent = Number(opacity).toFixed(2);
    lookJson.textContent = JSON.stringify(tidy(look, presets), null, 2);
    localStorage.setItem("basable-maps:look", JSON.stringify(tidy(look, presets)));
  }

  // The map, if a build is published at the address.
  let map = null;
  const style = () => JSON.parse(styleFor(JSON.stringify(tidy(look, presets)), maps || "https://maps.invalid"));

  function apply() {
    show();
    if (map) map.setStyle(style(), { diff: true });
  }

  // The regions as the controls have them: none when the select says off.
  function applyRegions() {
    const level = regionsSelect.value;
    look.regions = level ? { level, colors: palette, opacity, picked } : undefined;
    apply();
  }

  presetSelect.addEventListener("change", () => {
    // A preset is the basemap's colours; the regions over it stay.
    look = { ...emptyLook(presetSelect.value), regions: look.regions };
    apply();
  });
  regionsSelect.addEventListener("change", applyRegions);
  shuffleButton.addEventListener("click", () => {
    palette = randomPalette(palette.length, resolved(look, presets).dark);
    // A shuffle is asking to see it: off becomes countries.
    if (!regionsSelect.value) regionsSelect.value = REGION_LEVELS[0];
    applyRegions();
  });
  opacityInput.addEventListener("input", () => {
    opacity = Number(opacityInput.value);
    applyRegions();
  });
  for (const c of COLORS) {
    colorInputs[c].addEventListener("input", () => {
      look.colors[c] = colorInputs[c].value;
      apply();
    });
  }
  widthInput.addEventListener("input", () => {
    look.border_width = Number(widthInput.value);
    apply();
  });
  for (const b of BORDERS) {
    borderInputs[b].addEventListener("change", () => {
      look.borders[b] = borderInputs[b].checked;
      apply();
    });
  }
  labelsInput.addEventListener("change", () => {
    look.labels = labelsInput.checked;
    apply();
  });
  document.getElementById("copy-look").addEventListener("click", async () => {
    await navigator.clipboard.writeText(lookJson.textContent);
    say("Copied.");
  });
  document.getElementById("reset-look").addEventListener("click", () => {
    look = emptyLook(look.preset);
    palette = PALETTE;
    opacity = 1;
    picked = undefined;
    apply();
  });

  show();

  if (!maps) {
    say("No maps address: set it in config.js or add ?maps=https://... to the URL.", true);
    return;
  }

  const read = reader(maps);
  let current;
  try {
    const pointer = await fetch(`${maps}/${currentKey()}`);
    if (!pointer.ok) throw new Error(`${pointer.status}`);
    current = await pointer.json();
  } catch (e) {
    say(`No build is published at ${maps} yet (tiles/current.json: ${e.message}). The publishing Job writes it.`, true);
    return;
  }
  say(`Build ${current.build}. Opening world...`);
  const tiles = await Maps.open(current.build, read);

  // The regions archive, opened the first time a regions tile is asked
  // for: a look that fills no regions never reads the pointer. An address
  // with no pointer has no regions; the map is then the basemap alone,
  // and the status line says so.
  let regions = null;
  let regionsNote = "";
  function openRegions() {
    const none = (why) => {
      regionsNote = ` ${why}`;
      say(`Build ${current.build}.${regionsNote}`, true);
      return null;
    };
    regions ??= (async () => {
      const pointer = await fetch(`${maps}/${regionsKey()}`);
      if (!pointer.ok) return none(`No regions are published here yet (${regionsKey()}: ${pointer.status}).`);
      return Regions.open((await pointer.json()).version, read);
    })().catch((e) => none(`The regions could not be opened (${e.message || e}).`));
    return regions;
  }
  // What the status line says after the place: nothing, unless the look
  // asks for regions the address does not have.
  const note = () => (look.regions ? regionsNote : "");

  // MapLibre asks for basable://tiles/z/x/y and, for a look that fills
  // regions, basable://regions/z/x/y; the lookup answers the first from
  // world or the right cell and the regions archive the second, both read
  // by range from the bucket.
  addProtocol(TILE_SCHEME, async ({ url }) => {
    const m = url.match(/^basable:\/\/(tiles|regions)\/(\d+)\/(\d+)\/(\d+)$/);
    if (!m) throw new Error(`not a tile URL: ${url}`);
    const from = m[1] === "regions" ? await openRegions() : tiles;
    const data = from ? await from.tile(Number(m[2]), Number(m[3]), Number(m[4])) : null;
    return { data: data ? data.buffer : new ArrayBuffer(0) };
  });

  const start = { lon: 4.9, lat: 52.37, zoom: 6.5 };
  map = new MapLibreMap({
    container: "map",
    style: style(),
    center: [start.lon, start.lat],
    zoom: start.zoom,
    maxZoom: 18,
    attributionControl: { compact: false },
  });
  map.addControl(new NavigationControl({ visualizePitch: false }), "top-left");
  // For the console: the map and the lookup, so a person can poke at them.
  window.basableMaps = { map, tiles, maps, build: current.build, regions: openRegions };
  map.on("load", () => {
    const [x, y] = cellContaining(start.lon, start.lat);
    say(`Build ${current.build}. Cell ${x},${y} under the centre; pan anywhere.${note()}`, Boolean(note()));
  });
  map.on("error", (e) => {
    const text = (e.error && e.error.message) || String(e.error || e);
    // A missing glyph range or sprite is loud; a tile nobody holds is quiet.
    if (!/tile/i.test(text)) say(text, true);
  });
  map.on("moveend", () => {
    const c = map.getCenter();
    const [x, y] = cellContaining(c.lng, c.lat);
    say(`Build ${current.build}. Zoom ${map.getZoom().toFixed(1)}, cell ${x},${y} under the centre.${note()}`, Boolean(note()));
  });

  pictures(map, () => tidy(look, presets));
}

// Where the API answers: the config's, the URL's, or this page's own origin.
function apiAddress() {
  const fromUrl = new URLSearchParams(location.search).get("api");
  const configured = (window.BASABLE_MAPS && window.BASABLE_MAPS.api) || "";
  return (fromUrl || configured || location.origin).replace(/\/$/, "");
}

// The view as a picture drawn by the API: an image by its address, and a
// print asked for, waited for and linked once its file is in the bucket.
function pictures(map, currentLook) {
  const api = apiAddress();
  const printStatus = document.getElementById("print-status");
  const tell = (text, error = false) => {
    printStatus.textContent = text;
    printStatus.classList.toggle("error", error);
  };
  const size = () => {
    const box = map.getContainer().getBoundingClientRect();
    return { width: Math.round(box.width), height: Math.round(box.height) };
  };

  document.getElementById("open-image").addEventListener("click", () => {
    const c = map.getCenter();
    const { width, height } = size();
    const query = new URLSearchParams({
      center: `${c.lng.toFixed(6)},${c.lat.toFixed(6)}`,
      zoom: map.getZoom().toFixed(3),
      size: `${width}x${height}`,
      ratio: String(Math.min(2, window.devicePixelRatio || 1)),
      look: JSON.stringify(currentLook()),
    });
    window.open(`${api}/api/static.png?${query}`, "_blank", "noopener");
  });

  const call = async (method, body) => {
    const response = await fetch(`${api}/api/print.v1.PrintService/${method}`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(body),
    });
    const answer = await response.json().catch(() => ({}));
    if (!response.ok) throw new Error(answer.message || `${response.status}`);
    return answer.print || {};
  };

  const button = document.getElementById("make-print");
  button.addEventListener("click", async () => {
    let [widthMm, heightMm] = document.getElementById("paper").value.split("x").map(Number);
    if (document.getElementById("landscape").checked) [widthMm, heightMm] = [heightMm, widthMm];
    const c = map.getCenter();
    // The paper shows what the map shows across its width: the scale is
    // how much larger the paper is than the view, in CSS pixels.
    const scale = ((widthMm / 25.4) * 96) / size().width;
    button.disabled = true;
    tell("Asking for the print...");
    try {
      let print = await call("CreatePrint", {
        lookJson: JSON.stringify(currentLook()),
        lon: c.lng,
        lat: c.lat,
        zoom: map.getZoom(),
        widthMm,
        heightMm,
        dpi: Number(document.getElementById("dpi").value),
        scale,
      });
      while (print.phase === "rendering") {
        tell("Drawing the print...");
        await new Promise((resolve) => setTimeout(resolve, 1500));
        print = await call("GetPrint", { id: print.id });
      }
      if (print.phase !== "done") throw new Error(print.failure || "the print failed");
      const megabytes = (Number(print.bytes) / (1 << 20)).toFixed(1);
      printStatus.classList.remove("error");
      printStatus.innerHTML = "";
      const link = document.createElement("a");
      link.href = print.url;
      link.target = "_blank";
      link.rel = "noopener";
      link.textContent = `The print: ${print.widthPx} by ${print.heightPx} pixels, ${megabytes} MiB`;
      printStatus.append(link, document.createTextNode(`. It is kept until ${new Date(Number(print.expiresAtMs)).toLocaleDateString()}.`));
    } catch (e) {
      tell(`No print: ${e.message || e}`, true);
    } finally {
      button.disabled = false;
    }
  });
}

main().catch((e) => say(e.message || String(e), true));
