/**
 * Map bootstrap — ported from archive/legacy/src/js/index/map.js.
 * MapLibre runs natively in the webview. Marker PNGs are now bundled Vite assets.
 */
import maplibregl, { type Map as MlMap } from "maplibre-gl";

import { MAP } from "@/lib/constants";
import { events } from "@/lib/events";
import { createLogger } from "@/lib/logger";
import { mark } from "@/lib/perf";
import { eventHoldsMap, variable } from "@/lib/variable";
import { isAutoFocusLocked } from "@/features/focus/focus";

import { watchContext } from "./context";
import { addImages } from "./icons";
import { registerMapProtocol } from "./mapProtocol";
import { MAP_STYLE } from "./style";

const log = createLogger("map");

function buildMap(container: HTMLElement): MlMap {
  // Must happen before the Map is constructed — the style references trem:// URLs.
  registerMapProtocol();
  return new maplibregl.Map({
    container,
    // MapLibre 5 asks for the discrete GPU by default, and on a dual-GPU
    // laptop WebKit keeps it powered for as long as the map exists, drawing or
    // not. The integrated GPU renders this map identically.
    canvasContextAttributes: { powerPreference: "default" },
    // No symbol fade. Every icon here allows overlap, so nothing is ever hidden
    // by a collision; the 300 ms fade only animated icons appearing and going,
    // and it kept the map redrawing while it ran — for the EEW cross, which
    // appears twice a second, for 300 ms of every flash. With the cross the
    // only thing changing, the map drew 17.7 frames a second with the fade
    // and 7 without. Icons now appear at once, as the lines already did.
    fadeDuration: 0,
    style: MAP_STYLE,
    center: [121.6, 23.5],
    zoom: 6.8,
    attributionControl: false,
    pitchWithRotate: false,
    dragRotate: false,
    maxZoom: 12,
    minZoom: 4,
  });
}

/**
 * Lets the map finish loading in a window that starts hidden.
 *
 * MapLibre processes its style — and renders — on animation frames, and a
 * hidden WKWebView fires none. A window autostarted into the tray therefore
 * never loaded its map, and everything waiting on `MapLoad`, the data pipeline
 * included, waited with it. Until the map has loaded, a hidden page gets
 * timer-driven frames; after that the native ones are restored, and renders
 * simply pause for as long as nothing is on screen.
 *
 * Timer frames get negative ids. A frame requested before the restore and
 * cancelled after it then reaches the native `cancelAnimationFrame`, which
 * ignores a negative id rather than cancelling some unrelated frame.
 */
function framesUntilLoaded(): () => void {
  if (document.visibilityState !== "hidden") return () => {};
  const { requestAnimationFrame: raf, cancelAnimationFrame: caf } = window;
  window.requestAnimationFrame = (cb) => -window.setTimeout(() => cb(performance.now()), 16);
  window.cancelAnimationFrame = (id) => (id < 0 ? window.clearTimeout(-id) : caf.call(window, id));
  return () => {
    window.requestAnimationFrame = raf;
    window.cancelAnimationFrame = caf;
  };
}

function initMap(container: HTMLElement): Promise<MlMap> {
  return new Promise((resolve) => {
    const restoreFrames = framesUntilLoaded();
    const map = buildMap(container);
    let done = false;
    const finish = (why: string) => {
      if (done) return;
      done = true;
      restoreFrames();
      log.info(`地圖樣式就緒（${why}）`);
      resolve(map);
    };
    // Only resolve once the STYLE is actually loaded — feature modules add
    // sources/layers on MapLoad and map.addSource throws if the style isn't ready.
    // WKWebView's `load`/`idle`/`styledata` timing is flaky, so we accept any of
    // them (all gated on isStyleLoaded) and keep a long last-resort cap.
    map.on("load", () => finish("load"));
    map.on("idle", () => finish("idle"));
    map.on("styledata", () => {
      if (map.isStyleLoaded()) finish("styledata");
    });
    map.on("error", (e: unknown) => {
      const msg = (e as { error?: { message?: string } })?.error?.message ?? String(e);
      // tile/glyph fetch failures (empty 404 tiles → "Load failed (0)") are
      // non-fatal — they must never block the style load.
      if (msg.includes(".pbf") || msg.includes(".png") || msg.includes("Load failed")) return;
      log.warn(`地圖錯誤：${msg}`);
    });
    // Poll as a belt-and-braces (some styledata events don't refire once ready).
    const poll = setInterval(() => {
      if (map.isStyleLoaded()) {
        clearInterval(poll);
        finish("poll");
      }
    }, 250);
    // Absolute last resort so the data pipeline never hangs forever.
    setTimeout(() => {
      clearInterval(poll);
      if (!done) {
        log.warn("地圖樣式 20s 內沒有就緒，照樣繼續，不讓資料流程卡住");
        finish("timeout");
      }
    }, 20000);
  });
}

/**
 * A window drag fires resize on every frame. Fit Taiwan once that stops,
 * not on each event — fitting every time redraws for the whole drag.
 */
const RESIZE_SETTLE_MS = 200;

/** Boot the map into `container`, populate `variable.map`, emit `MapLoad`. */
export async function setupMap(container: HTMLElement): Promise<MlMap> {
  const map = await initMap(container);
  watchContext(map);
  // The canvas already tracks the window. Fitting all-Taiwan on every resize
  // event redraws continuously, and it pulls the camera home during an alert
  // or while the user has locked it. Idle and unlocked, fit once the size settles.
  map.resize();
  map.fitBounds(MAP.BOUNDS, MAP.OPTIONS);
  let resizeTimer: ReturnType<typeof setTimeout> | null = null;
  map.on("resize", () => {
    if (resizeTimer !== null) clearTimeout(resizeTimer);
    resizeTimer = setTimeout(() => {
      resizeTimer = null;
      if (isAutoFocusLocked() || eventHoldsMap()) return;
      map.fitBounds(MAP.BOUNDS, MAP.OPTIONS);
    }, RESIZE_SETTLE_MS);
  });
  // Images are for markers only — never let them block MapLoad (and the data layer).
  try {
    await addImages(map);
  } catch (e) {
    log.warn("地圖圖示載入失敗（不影響其他功能）：", e);
  }
  variable.map = map;
  mark("map-ready");
  events.emit("MapLoad");
  log.info("地圖圖層與圖示都已加上，通知各模組（MapLoad）");
  return map;
}
