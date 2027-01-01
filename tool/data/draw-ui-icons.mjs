// Turns the interface's icons (Lucide, ISC license) into lines the desktop app
// can draw: apps/desktop/src/ui/icons.rs. Run: bun tool/data/draw-ui-icons.mjs
//
// Each icon is a few open or closed lines on Lucide's 24×24 grid; curves
// become short straight pieces no further than TOLERANCE from the curve.
import { writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { resolve } from "node:path";

import { chromium } from "playwright";

// The web version's own copies.
const require = createRequire(resolve(import.meta.dirname, "../../packages/core/package.json"));
const { createElement } = require("react");
const { renderToStaticMarkup } = require("react-dom/server");
const lucide = require("lucide-react");

const OUT = resolve(import.meta.dirname, "../../apps/desktop/src/ui/icons.rs");
const TOLERANCE = 0.02;
const ICONS = [
  "Settings", "Crosshair", "WifiOff", "AlertTriangle", "SlidersHorizontal", "BellRing", "Volume2", "Info",
  "Minus", "X", "ChevronDown", "ChevronRight", "Play", "Copy", "FolderOpen", "ExternalLink",
];

const browser = await chromium.launch();
const page = await browser.newPage();
const lines = {};
for (const name of ICONS) {
  await page.setContent(renderToStaticMarkup(createElement(lucide[name])));
  lines[name] = await page.evaluate(() => {
    const STEP = 0.05;
    const out = [];
    for (const shape of document.querySelectorAll("svg > *")) {
      const length = shape.getTotalLength();
      let line = [];
      for (let at = 0; ; at = Math.min(at + STEP, length)) {
        const { x, y } = shape.getPointAtLength(at);
        const last = line.at(-1);
        // A jump is where one part of a path ends and the next begins.
        if (last && Math.hypot(x - last[0], y - last[1]) > 3 * STEP) {
          out.push(line);
          line = [];
        }
        line.push([x, y]);
        if (at >= length) break;
      }
      out.push(line);
    }
    return out;
  });
}
await browser.close();

/** Douglas–Peucker. */
function simplify(line) {
  const [a, b] = [line[0], line.at(-1)];
  const length = Math.hypot(b[0] - a[0], b[1] - a[1]);
  let [far, most] = [0, TOLERANCE];
  for (let n = 1; n < line.length - 1; n++) {
    const p = line[n];
    const away = length < 1e-6
      ? Math.hypot(p[0] - a[0], p[1] - a[1])
      : Math.abs((b[0] - a[0]) * (a[1] - p[1]) - (a[0] - p[0]) * (b[1] - a[1])) / length;
    if (away > most) [far, most] = [n, away];
  }
  if (!far) return [a, b];
  return [...simplify(line.slice(0, far + 1)).slice(0, -1), ...simplify(line.slice(far))];
}

const constant = (name) => name.replace(/(?<=[a-z])(?=[A-Z])/g, "_").toUpperCase();
const number = (v) => {
  const text = String(Math.round(v * 100) / 100);
  return text.includes(".") ? text : `${text}.0`;
};
const body = ICONS.map((name) => {
  const rows = lines[name].map((line) => {
    const points = simplify(line).map(([x, y]) => `(${number(x)}, ${number(y)})`);
    return `    &[${points.join(", ")}],\n`;
  });
  return `pub const ${constant(name)}: Icon = &[\n${rows.join("")}];\n`;
});
writeFileSync(
  OUT,
  `//! The interface's icons as lines on a 24×24 grid. Written by\n//! tool/data/draw-ui-icons.mjs; do not edit.\n\n#![cfg_attr(rustfmt, rustfmt_skip)]\n\n/// Each line's points; one that ends where it began is closed.\npub type Icon = &'static [&'static [(f32, f32)]];\n\n${body.join("\n")}`,
);
console.log(ICONS.length, "icons ->", OUT);
