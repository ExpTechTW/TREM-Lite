/**
 * The camera: follows the earthquake until the user moves the map by hand.
 * Ported from archive/legacy/src/js/index/core/focus.js.
 */
import maplibregl, { type FitBoundsOptions, type LngLatBoundsLike, type Map as MlMap } from "maplibre-gl";

import { getConfig, onConfigUpdated } from "@/lib/config";
import { MAP } from "@/lib/constants";
import { events } from "@/lib/events";
import { createLogger } from "@/lib/logger";
import type { Coord, TremConfig } from "@/lib/types";
import { variable } from "@/lib/variable";

const log = createLogger("focus");

/** The user moved the map: the camera stays where they put it until the focus button. */
let lock = false;
let isMouseDown = false;
let mapInitialized = false;

/**
 * The quickest the camera follows a change, and the fit's own duration: a
 * frame every 0.5 s must not restart the move before it lands.
 */
const FOCUS_GAP_MS = 800;
let lastFocus = -Infinity;
let pendingFocus: ReturnType<typeof setTimeout> | null = null;
/** The triggered stations the camera last followed, as a key. */
let rtsKey = "";

/**
 * Focus now, or — within FOCUS_GAP_MS of the last — once that has passed,
 * however many changes came meanwhile.
 */
function focusSoon(): void {
  if (pendingFocus) return;
  const wait = lastFocus + FOCUS_GAP_MS - performance.now();
  if (wait <= 0) {
    lastFocus = performance.now();
    focus();
    return;
  }
  pendingFocus = setTimeout(() => {
    pendingFocus = null;
    lastFocus = performance.now();
    focus();
  }, wait);
}

/** Set the auto-focus lock and notify the UI (e.g. tint the nav button). */
function setLock(v: boolean): void {
  if (lock === v) return;
  lock = v;
  events.emit("FocusLockChange", v);
}

/** Whether the camera may move by itself at all: the user's setting. */
export const autoZoom = (config: TremConfig = getConfig()) => !config["check-box"]["graphics-block-auto-zoom"];

/**
 * Hear of auto-zoom being turned on or off. `config-updated` carries the whole
 * config, so every other setting — the volume, TTS — arrives here too: without
 * the comparison, turning the volume down pulled the map back to the report.
 */
export function onAutoZoomChange(changed: (on: boolean) => void): void {
  let was = autoZoom();
  void onConfigUpdated((next) => {
    const on = autoZoom(next);
    if (on === was) return;
    was = on;
    changed(on);
  });
}

/** Register the periodic auto-focus tick plus the EEW + MapLoad subscriptions. */
export function initFocus(): void {
  setInterval(focus, 3000);
  events.on("EewRelease", focus);
  events.on("EewUpdate", focus);
  events.on("EewEnd", focus);
  events.on("MapLoad", onMapLoad);

  onAutoZoomChange((on) => {
    if (on) focusSoon();
    // Return to the normal Taiwan view as soon as auto-zoom is disabled.
    else focus_reset(true);
  });

  // The triggered stations change: follow at once rather than at the next
  // three-second tick, which left a short trigger never followed at all. After
  // the frame's other handlers, rts.ts's among them, which sets the bounds.
  events.on("DataRts", () =>
    queueMicrotask(() => {
      const key = variable.cache.bounds.rts.map((c) => `${c.lon},${c.lat}`).sort().join("|");
      if (key === rtsKey) return;
      rtsKey = key;
      focusSoon();
    }),
  );
  // Brought forward, by an alert or by hand: where things are, now.
  events.on("MainWindowHidden", (hidden) => {
    if (!hidden) focusSoon();
  });
}

/** Any manual pan/zoom locks auto-focus until the React nav button resets it. */
function onMapLoad(): void {
  const map = variable.map;
  if (!map || mapInitialized) return;
  mapInitialized = true;

  // Any touch of the map locks auto-focus so the camera stops fighting the
  // user, until they press the nav focus button (red while locked) to release
  // it — nothing else releases it. A touch counts as much as a click: on a
  // phone a pinch sends no mouse event at all, and used to leave auto-focus
  // free to undo the zoom a moment later.
  const manual = (how: string) => {
    if (lock) return;
    log.debug(`使用者${how}地圖，自動聚焦暫停，按定位鈕恢復`);
    setLock(true);
  };
  map.on("mousedown", () => {
    isMouseDown = true;
    manual("點擊");
  });

  map.on("mouseup", () => {
    isMouseDown = false;
  });

  map.on("touchstart", () => manual("觸控"));
  map.on("wheel", () => manual("捲動縮放"));
  // The keyboard, or anything else a person started: only such a move carries
  // its originating event.
  map.on("movestart", (e) => {
    if (e.originalEvent) manual("操作");
  });
}

/** Whether auto-focus is currently locked by a manual map interaction. */
export function isAutoFocusLocked(): boolean {
  return lock;
}

/** Whether the user is actively dragging the map (mouse button held down). */
export function mouseDown(): boolean {
  return isMouseDown;
}

/** Point the camera at what is happening, unless the user holds it or turned auto-zoom off. */
export function focus(): void {
  if (lock || !autoZoom()) return;

  const { lpgm, intensity, rts, report } = variable.cache.bounds;
  const places = lpgm.length ? lpgm : intensity.length ? intensity : [...rts, ...variable.data.eew.map((eew) => eew.eq)];
  if (places.length) updateMapBounds(places);
  else if (!report.length) focus_reset();
}

/**
 * Reset the camera to the default Taiwan bounds. Passing `isBtn` (the React nav
 * button click path) also clears the auto-focus lock, mirroring the old button
 * handler that re-enabled auto-focus.
 */
export function focus_reset(isBtn?: boolean): void {
  if (isBtn) setLock(false);
  else if (!autoZoom()) return;

  if (!variable.map) return;
  const phone = phonePadding();
  fitBounds(variable.map, MAP.BOUNDS, phone ? { ...MAP.OPTIONS, padding: phone } : MAP.OPTIONS);
}

/**
 * `map.fitBounds`, unless the camera is already where it would go.
 *
 * MapLibre animates even a move of zero length: a `fitBounds` to the current
 * camera still runs its whole `duration`, redrawing the map every frame. It was
 * called on every RTS frame while a report was on screen and every three
 * seconds while focusing, which kept the map rendering for half of each idle
 * second. `fitBounds` only ever changes centre, zoom and bearing — padding is
 * folded into those by `cameraForBounds` — so when all three are already there,
 * skipping it leaves the screen exactly as it was. The tolerances are far below
 * a pixel; they only absorb the rounding an animation's last frame leaves.
 */
function fitBounds(map: MlMap, bounds: LngLatBoundsLike, options: FitBoundsOptions): void {
  if (!map.isMoving()) {
    const target = map.cameraForBounds(bounds, options);
    if (target?.center !== undefined && target.zoom !== undefined) {
      const center = map.getCenter();
      const want = maplibregl.LngLat.convert(target.center);
      if (
        Math.abs(map.getZoom() - target.zoom) < 1e-6 &&
        Math.abs(center.lng - want.lng) < 1e-9 &&
        Math.abs(center.lat - want.lat) < 1e-9 &&
        map.getBearing() === (target.bearing ?? 0)
      ) {
        return;
      }
    }
  }
  map.fitBounds(bounds, options);
}

type Padding = Record<"top" | "bottom" | "left" | "right", number>;

/**
 * On a phone held upright the map is the top of the screen, under the EEW
 * card and nothing else: a fit clears the card, and little more.
 */
function phonePadding(): Padding | null {
  if (!window.matchMedia("(max-width: 640px)").matches) return null;
  const card = document.querySelector(".legacy-eew-panel:not(.is-pip)")?.getBoundingClientRect();
  return { top: Math.round((card?.bottom ?? 0) + 12), bottom: 16, left: 16, right: 16 };
}

/**
 * The padding a fit keeps clear on each side: 150 px on a desktop, less on a
 * phone, where 150 on both sides would leave the map no room at all.
 */
function defaultPadding(): Padding {
  const phone = phonePadding();
  if (phone) return phone;
  if (window.matchMedia("(max-height: 500px)").matches) return { top: 30, bottom: 30, left: 150, right: 60 };
  return { top: 150, bottom: 150, left: 150, right: 150 };
}

/** Fit the map around the given places. */
export function updateMapBounds(places: Coord[]): void {
  if (!variable.map) return;
  const bounds = new maplibregl.LngLatBounds();
  for (const { lon, lat } of places) bounds.extend([lon, lat]);
  fitBounds(variable.map, bounds, { padding: defaultPadding(), maxZoom: 8, duration: 500 });
}
