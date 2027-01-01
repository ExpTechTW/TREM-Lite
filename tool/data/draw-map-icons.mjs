// Draws the desktop app's map icons, apps/desktop/assets/map/icons.png: one
// 128 px cell under another, in the order src/map/icons.rs names them.
//
//   0–9    a circle with an intensity level's label
//   10–19  a square with it
//   20–23  a square with a long-period class, 1–4
//   24–28  the epicentre cross: plain, then numbered 1–4
//
// The colours are packages/core/src/lib/constants.ts's, the crosses
// packages/core/src/assets/map's, and the levels are drawn as
// packages/core/src/features/map/icons.ts draws them for the web version.
//
// Run: bun tool/data/draw-map-icons.mjs   (Playwright's Chromium does the drawing)
import { readFileSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";

import { chromium } from "playwright";

import { COLOR, INTENSITY_LIST } from "../../packages/core/src/lib/constants.ts";

const CELL = 128;
const ROOT = resolve(import.meta.dirname, "../..");
const ASSETS = resolve(ROOT, "packages/core/src/assets");
const OUT = resolve(ROOT, "apps/desktop/assets/map/icons.png");

const data = (path, type) => `data:${type};base64,${readFileSync(resolve(ASSETS, path)).toString("base64")}`;

const CIRCLE = `<circle cx="30" cy="30" r="28"`;
const SQUARE = `<rect x="2" y="2" width="56" height="56" rx="10" ry="10"`;

const icon = (shape, label, fill, text) => `
  <svg viewBox="0 0 60 60">
    ${shape} fill="${fill}" stroke="${text}" stroke-width="3" />
    <text x="30" y="33" font-size="36" text-anchor="middle" dominant-baseline="middle" fill="${text}">${label}</text>
  </svg>`;

const level = (shape) => (label, i) => icon(shape, label, COLOR.INTENSITY[i], COLOR.INTENSITY_TEXT[i]);
const cells = [
  ...INTENSITY_LIST.map(level(CIRCLE)),
  ...INTENSITY_LIST.map(level(SQUARE)),
  ...[1, 2, 3, 4].map((i) => icon(SQUARE, i, COLOR.LPGM[i], COLOR.LPGM_TEXT[i])),
  ...["", 1, 2, 3, 4].map((n) => `<img src="${data(`map/cross${n}.png`, "image/png")}">`),
];

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: CELL, height: CELL * cells.length } });
await page.setContent(`<style>
  @font-face { font-family: Manrope; font-weight: 200 800; src: url(${data("fonts/Manrope-subset.woff2", "font/woff2")}); }
  body { margin: 0; background: transparent; }
  svg, img { display: block; width: ${CELL}px; height: ${CELL}px; }
  text { font: bold 36px Manrope; }
</style>${cells.join("")}`);
await page.evaluate(() => document.fonts.ready);
writeFileSync(OUT, await page.screenshot({ omitBackground: true }));
await browser.close();
console.log(`${OUT}: ${cells.length} icons`);
