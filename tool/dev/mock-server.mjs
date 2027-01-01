// Stands in for ExpTech's servers, so the desktop app can be run against a
// made-up earthquake: stations, the live stream, reports, and the clock.
//
//   bun tool/dev/mock-server.mjs [--port 8787] [--scene quake|quiet] [--delay 12] [--tiles DIR]
//   TREM_HOME=/tmp/trem TREM_MOCK=http://127.0.0.1:8787 cargo run
//
// The app (a debug build) then asks http://127.0.0.1:8787/<host>/<path> for
// every https://<host>/<path>. The scene "quake" has a magnitude 6.4 begin
// `delay` seconds after the first live connection; its warnings, shake report
// and earthquake report follow. Map tiles come from DIR (tiles/z/x/y.pbf,
// terrain/z/x/y.png), or without one from the real server.
import { createServer } from "node:http";
import { existsSync, readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { gzipSync } from "node:zlib";
import { parseArgs } from "node:util";

const { values: args } = parseArgs({
  options: {
    port: { type: "string", default: "8787" },
    scene: { type: "string", default: "quake" },
    delay: { type: "string", default: "12" },
    tiles: { type: "string" },
  },
});

const region = JSON.parse(
  readFileSync(resolve(import.meta.dirname, "../../packages/core/src/data/region.json"), "utf8"),
);
const towns = Object.entries(region).flatMap(([city, list]) =>
  Object.entries(list).map(([town, t]) => ({ city, town, code: t.code, lat: t.lat, lon: t.lon })),
);
const stations = towns.map((t, n) => ({ ...t, id: (0x1100000 + n * 0x1357).toString(16).toUpperCase() }));

// ─── the earthquake ─────────────────────────────────────────────────────────

const QUAKE = { lat: 23.86, lon: 121.72, depth: 16, mag: 6.4, loc: "花蓮縣近海" };
let origin = null; // ms, once the scene has begun

const km = (a, b) => {
  const rad = Math.PI / 180;
  const x = (b.lon - a.lon) * Math.cos(((a.lat + b.lat) / 2) * rad) * 111.2;
  return Math.hypot(x, (b.lat - a.lat) * 111.2);
};
/** What the earthquake brings to a place: when, and how strong. */
function shaking(place) {
  const far = Math.hypot(km(QUAKE, place), QUAKE.depth);
  const pga = 1.657 * Math.exp(1.533 * QUAKE.mag) * far ** -1.607;
  return { p: far / 6.1, s: far / 3.5, pga, i: 2 * Math.log10(pga) + 0.7 };
}
const levelOf = (i) => (i < 0 ? 0 : i < 4.5 ? Math.round(i) : i < 5 ? 5 : i < 5.5 ? 6 : i < 6 ? 7 : i < 6.5 ? 8 : 9);

function frame(now) {
  const list = {};
  const since = origin == null ? -1 : (now - origin) / 1000;
  for (const s of stations) {
    const noise = -3 + Math.random() * 0.9 + (s.code % 7) * 0.12;
    const { p, s: arrival, pga, i } = shaking(s);
    let now_i = noise;
    if (since > p) now_i = Math.max(noise, Math.min(i, since > arrival ? i : i * 0.45) - Math.max(0, since - arrival - 12) * 0.12);
    const at = Math.max(0.2, pga * 10 ** ((now_i - i) / 2));
    list[s.id] = { i: +now_i.toFixed(2), pga: +at.toFixed(2), ...(now_i > 0.5 && { alert: 1 }) };
  }
  const listed = since > 6 && since < 240;
  return {
    source: "mock",
    ts: now,
    eq: listed ? [[QUAKE.lat, QUAKE.lon, QUAKE.depth, Math.round(origin / 1000)]] : [],
    stations: list,
  };
}

const eew = (serial, mag, final) => ({
  author: "cwa", id: "1150999", serial, status: 1, final: final ? 1 : 0,
  eq: { time: origin, lon: QUAKE.lon, lat: QUAKE.lat, depth: QUAKE.depth, mag, loc: QUAKE.loc, max: 7 },
  time: Date.now(),
});

function areas() {
  const out = {};
  for (const t of towns) {
    const level = levelOf(shaking(t).i);
    if (level > 0) (out[level] ??= []).push(t.code);
  }
  return out;
}

const CODES = ["0", "1", "2", "3", "4", "5-", "5+", "6-", "6+", "7"];
function shakeReport(serial, last) {
  const body = Object.entries(areas())
    .sort((a, b) => b[0] - a[0])
    .map(([level, codes]) => `<Area level="${CODES[level]}">${codes.map((c) => `<Town code="${c}"/>`).join("")}</Area>`)
    .join("");
  const id = new Date(origin + 8 * 3600_000).toISOString().replace(/\D/g, "").slice(0, 14);
  return `<Report><Head><EventID>${id}</EventID><InfoType>${last ? "最終" : "發表"}</InfoType><Serial>${serial}</Serial></Head><Body>${body}</Body></Report>`;
}

function report(quake, number, at) {
  const list = {};
  for (const t of towns) {
    const level = levelOf(shaking.call(null, { ...t, lat: t.lat - quake.lat + QUAKE.lat, lon: t.lon - quake.lon + QUAKE.lon }).i - (QUAKE.mag - quake.mag) * 1.33);
    if (level < 1) continue;
    const city = (list[t.city] ??= { int: 0, town: {} });
    city.int = Math.max(city.int, level);
    city.town[t.town] = { lat: t.lat, lon: t.lon, int: level };
  }
  const p = new Date(at + 8 * 3600_000).toISOString().replace(/\D/g, "");
  return {
    id: `115${String(number).padStart(3, "0")}-${p.slice(0, 4)}-${p.slice(4, 8)}-${p.slice(8, 14)}`,
    lat: quake.lat, lon: quake.lon, depth: quake.depth, loc: `${quake.loc} (位於${quake.loc})`, mag: quake.mag,
    time: at, trem: 0, int: Math.max(0, ...Object.values(list).map((c) => c.int)), list,
  };
}

const started = Date.now();
const HOUR = 3600_000;
const reports = [
  [{ lat: 24.0, lon: 121.6, depth: 14.1, loc: "花蓮縣秀林鄉", mag: 4.5 }, 0, 1],
  [{ lat: 22.9, lon: 121.0, depth: 20, loc: "臺灣南部海域", mag: 4.9 }, 98, 5],
  [{ lat: 24.1, lon: 121.6, depth: 10, loc: "花蓮縣豐濱鄉", mag: 5.2 }, 97, 26],
  [{ lat: 24.5, lon: 122.0, depth: 30, loc: "臺灣東部海域", mag: 4.3 }, 0, 40],
  [{ lat: 24.5, lon: 122.2, depth: 40, loc: "臺灣東部海域", mag: 5.0 }, 96, 65],
  [{ lat: 24.0, lon: 121.6, depth: 12, loc: "花蓮縣秀林鄉", mag: 3.6 }, 0, 80],
  [{ lat: 23.4, lon: 120.5, depth: 8, loc: "嘉義縣中埔鄉", mag: 4.1 }, 0, 121],
  [{ lat: 23.5, lon: 120.4, depth: 15, loc: "嘉義市西區", mag: 4.5 }, 95, 170],
  [{ lat: 22.6, lon: 120.9, depth: 9, loc: "屏東縣來義鄉", mag: 4.2 }, 0, 221],
  [{ lat: 24.8, lon: 121.9, depth: 60, loc: "宜蘭縣近海", mag: 4.8 }, 94, 260],
].map(([quake, number, hours]) => report(quake, number, started - hours * HOUR));

// ─── the stream ─────────────────────────────────────────────────────────────

const clients = new Set();
const pack = (value) => gzipSync(typeof value === "string" ? value : JSON.stringify(value)).toString("base64");
function send(event, value) {
  for (const res of clients) res.write(`event: ${event}\ndata: ${pack(value)}\n\n`);
}

function begin() {
  if (args.scene !== "quake" || begin.done) return;
  begin.done = true;
  const at = (seconds, run) => setTimeout(run, (Number(args.delay) + seconds) * 1000);
  at(0, () => {
    origin = Date.now();
    console.log("地震開始");
  });
  at(8, () => send("eq.eew.v1", [eew(1, 5.6, false)]));
  at(11, () => send("eq.eew.v1", [eew(2, 6.1, false)]));
  at(16, () => send("eq.eew.v1", [eew(3, 6.4, false)]));
  at(30, () => send("eq.eew.v1", [eew(4, 6.4, true)]));
  at(24, () => send("trem.intensity.v1", shakeReport(1, false)));
  at(60, () => send("trem.intensity.v1", shakeReport(2, true)));
  at(80, () => send("eq.eew.v1", []));
  at(90, () => {
    reports.unshift(report(QUAKE, 99, origin));
    send("eq.report.v1", { reason: 1, data: reports[0] });
  });
}

setInterval(() => clients.size && send("trem.rts.v1", frame(Date.now())), 1000);
setInterval(() => {
  for (const res of clients) res.write(`: ping ${Math.floor(Date.now() / 1000)}\n\n`);
}, 10_000);

// ─── the server ─────────────────────────────────────────────────────────────

const json = (res, value) => {
  res.setHeader("content-type", "application/json");
  res.end(JSON.stringify(value));
};

async function tile(res, host, path) {
  const file = /\/map\/((?:tiles|terrain)\/\d+\/\d+\/\d+\.(?:pbf|png))$/.exec(path)?.[1];
  if (args.tiles) {
    const local = file && join(args.tiles, file);
    if (local && existsSync(local)) return res.end(readFileSync(local));
    res.statusCode = file && existsSync(args.tiles) ? 404 : 500;
    return res.end();
  }
  const answer = await fetch(`https://${host}${path}`);
  res.statusCode = answer.status;
  res.end(Buffer.from(await answer.arrayBuffer()));
}

createServer((req, res) => {
  const url = new URL(req.url, "http://mock");
  const [, host, ...rest] = url.pathname.split("/");
  const path = `/${rest.join("/")}`;
  if (path === "/ntp") {
    res.setHeader("x-ntp-t2", Date.now());
    res.setHeader("x-ntp-t3", Date.now());
    return res.end();
  }
  if (path === "/api/v1/sse") {
    res.writeHead(200, { "content-type": "text/event-stream" });
    const topics = url.searchParams.get("topics").split(",");
    res.write(`event: info\ndata: ${JSON.stringify({ location: "mock", topics, anonymous: true })}\n\n`);
    clients.add(res);
    req.on("close", () => clients.delete(res));
    return begin();
  }
  const model = /\/models\/(\w+\.onnx)$/.exec(path)?.[1];
  if (model) {
    const dir = resolve(import.meta.dirname, "../../packages/core/static/models");
    return res.end(readFileSync(join(dir, model)));
  }
  if (path.includes("/map/")) {
    return void tile(res, host, path).catch((e) => {
      console.error(path, e.message);
      res.statusCode = 502;
      res.end();
    });
  }
  if (path === "/resource/station") {
    const rows = stations.map((s) => `${s.code},${s.id},${s.lat},${s.lon},1,${s.code},MOCK,2026-01-01,1`);
    return res.end(["loc_code,id,lat,lon,floor,code,net,time,work", ...rows].join("\n"));
  }
  if (path === "/api/v1/trem/station") return json(res, {});
  if (path === "/api/v2/eq/eew") return json(res, []);
  if (path === "/api/v2/eq/report") return json(res, reports);
  const one = /^\/api\/v2\/eq\/report\/(.+)$/.exec(path)?.[1];
  if (one) return json(res, reports.find((r) => r.id === one) ?? {});
  console.log("404", host, path + url.search);
  res.statusCode = 404;
  res.end();
}).listen(Number(args.port), "127.0.0.1", () => console.log(`http://127.0.0.1:${args.port}`));
