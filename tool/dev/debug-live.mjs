// Loads the real app (index.html) from the dev server in headless WebKit (the
// engine of Tauri's WKWebView) against live data, and prints the console with
// times, what the map holds, and a screenshot: for when stations or reports do
// not show. Nothing presses the web's welcome dialog, so it covers the picture.
// Usage: node tool/dev/debug-live.mjs [seconds] [outfile]
import { webkit } from "playwright";

const secs = Number(process.argv[2] || 16);
const out = process.argv[3] || "/tmp/trem-live.png";
const url = "http://localhost:1420/";

const browser = await webkit.launch();
const page = await browser.newPage({ viewport: { width: 1280, height: 815 }, deviceScaleFactor: 1 });

const t0 = Date.now();
const stamp = () => `+${((Date.now() - t0) / 1000).toFixed(1)}s`;
page.on("console", (m) => console.log(`${stamp()} [${m.type()}]`, m.text()));
page.on("pageerror", (e) => console.log(`${stamp()} [PAGEERROR]`, e.message));
page.on("requestfailed", (r) =>
  console.log(`${stamp()} [REQFAIL]`, r.url().slice(0, 80), r.failure()?.errorText),
);

await page.goto(url, { waitUntil: "domcontentloaded", timeout: 30000 }).catch((e) => console.log("goto:", e.message));

await page.waitForTimeout(secs * 1000);

// Probe live state from inside the page (exposed via window.__trem in main.tsx).
const state = await page
  .evaluate(() => {
    const t = window.__trem;
    if (!t) return { exposed: false };
    const map = t.variable.map;
    const srcCount = (id) => {
      try {
        return map?.getSource(id)?._data?.geojson?.features?.length ?? "n/a";
      } catch {
        return "err";
      }
    };
    return {
      exposed: true,
      stations: Object.keys(t.variable.station || {}).length,
      reports: (t.variable.data.report || []).length,
      rtsFeatures: srcCount("rts"),
      reportFeatures: srcCount("report-markers-geojson"),
      styleLoaded: map?.isStyleLoaded?.() ?? "no map",
      hasMap: !!map,
    };
  })
  .catch((e) => ({ evalError: e.message }));

console.log(`${stamp()} STATE`, JSON.stringify(state));

await page.screenshot({ path: out });
await browser.close();
console.log("screenshot ->", out);
