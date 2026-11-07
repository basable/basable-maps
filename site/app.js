// The page: MapLibre draws `world` and any cell present at the maps address,
// answered by the crate's lookup in wasm through a protocol handler, and the
// look editor applies the crate's style. No host but the maps address is
// ever asked for anything.
import { Map as MapLibreMap, NavigationControl, addProtocol } from "./vendor/maplibre-gl.mjs";
import init, { Maps, cellContaining, currentKey, presets as presetsJson, styleFor } from "./wasm/basable_maps.js";

const TILE_SCHEME = "basable";
const COLORS = ["land", "water", "green", "roads", "buildings", "labels", "borders"];
const BORDERS = ["country", "region", "county", "locality"];

const status = document.getElementById("status");

function say(text, error = false) {
  status.textContent = text;
  status.classList.toggle("error", error);
}

// The maps address: the config's, the URL's, or derived from this page's hostname.
function mapsAddress() {
  const params = new URLSearchParams(location.search);
  const fromUrl = params.get("maps");
  if (fromUrl) return fromUrl.replace(/\/$/, "");
  const configured = (window.BASABLE_MAPS && window.BASABLE_MAPS.maps) || "";
  if (configured) return configured.replace(/\/$/, "");
  const m = location.hostname.match(/^([^.]+)\.(preview|live)\.basable\.com$/);
  if (m) return `https://${m[1]}.public.s3.${m[2]}.basable.com`;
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

function lookFromUrl(presets) {
  const params = new URLSearchParams(location.search);
  const json = params.get("look");
  if (json) {
    try {
      const look = JSON.parse(json);
      if (presets.some((p) => p.name === look.preset)) return { ...emptyLook(look.preset), ...look };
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
      if (presets.some((p) => p.name === look.preset)) return look;
    } catch (_) {
      // A stored look that is not one: start from the default.
    }
  }
  return emptyLook(presets[0].name);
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
  const lookJson = document.getElementById("look-json");
  const links = document.getElementById("preset-links");
  links.innerHTML = presets
    .map((p) => `<a href="?preset=${p.name}">${p.title}</a>${maps ? ` (<a href="${maps}/looks/${p.name}.json">json</a>)` : ""}`)
    .join(" · ");

  let look = lookFromUrl(presets);

  function show() {
    const r = resolved(look, presets);
    document.documentElement.dataset.theme = r.dark ? "dark" : "light";
    presetSelect.value = look.preset;
    for (const c of COLORS) colorInputs[c].value = r.colors[c].slice(0, 7);
    widthInput.value = r.border_width;
    widthOut.textContent = Number(r.border_width).toFixed(1);
    for (const b of BORDERS) borderInputs[b].checked = r.borders[b];
    labelsInput.checked = r.labels;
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

  presetSelect.addEventListener("change", () => {
    look = emptyLook(presetSelect.value);
    apply();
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

  // MapLibre asks for basable://tiles/z/x/y; the lookup answers from world
  // or the right cell, read by range from the bucket.
  addProtocol(TILE_SCHEME, async ({ url }) => {
    const m = url.match(/^basable:\/\/tiles\/(\d+)\/(\d+)\/(\d+)$/);
    if (!m) throw new Error(`not a tile URL: ${url}`);
    const data = await tiles.tile(Number(m[1]), Number(m[2]), Number(m[3]));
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
  window.basableMaps = { map, tiles, maps, build: current.build };
  map.on("load", () => {
    const [x, y] = cellContaining(start.lon, start.lat);
    say(`Build ${current.build}. Cell ${x},${y} under the centre; pan anywhere.`);
  });
  map.on("error", (e) => {
    const text = (e.error && e.error.message) || String(e.error || e);
    // A missing glyph range or sprite is loud; a tile nobody holds is quiet.
    if (!/tile/i.test(text)) say(text, true);
  });
  map.on("moveend", () => {
    const c = map.getCenter();
    const [x, y] = cellContaining(c.lng, c.lat);
    say(`Build ${current.build}. Zoom ${map.getZoom().toFixed(1)}, cell ${x},${y} under the centre.`);
  });
}

main().catch((e) => say(e.message || String(e), true));
