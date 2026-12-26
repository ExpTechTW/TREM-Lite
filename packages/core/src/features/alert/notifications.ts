/** Desktop notifications ported from legacy core/audio.js. */
import {
  isPermissionGranted,
  requestPermission,
  sendNotification,
} from "@tauri-apps/plugin-notification";

import { formatTimestamp, int_to_string } from "@/domain/utils";
import { inTauri } from "@/lib/env";
import { events } from "@/lib/events";
import { createLogger } from "@/lib/logger";
import type { EewData, ReportListItem } from "@/lib/types";
import { variable } from "@/lib/variable";

import { citiesOf, legacyStationPlace } from "./places";

let initialized = false;
let permission: boolean | null = null;

const log = createLogger("notify");

async function sendDesktopNotification(title: string, body: string): Promise<void> {
  if (!inTauri) return;
  try {
    if (permission == null) {
      permission = await isPermissionGranted();
      if (!permission) permission = (await requestPermission()) === "granted";
      if (!permission) log.warn("系統通知權限被拒：之後不會跳出系統通知");
    }
    if (permission) {
      log.info(`系統通知：${title}｜${body.replace(/\n/g, " ")}`);
      sendNotification({ title, body });
    } else {
      log.debug(`沒有通知權限，略過：${title}`);
    }
  } catch (e) {
    // Notifications are supplementary; a denied OS permission must not affect alerts.
    log.warn(`系統通知送不出去（${title}）：`, e);
  }
}

function reportMaximum(report: ReportListItem): { intensity: number; county: string } {
  let intensity = 0;
  let county = "";
  for (const [name, value] of Object.entries(report.list ?? {})) {
    if (value.int > intensity) {
      intensity = value.int;
      county = name;
    }
  }
  return { intensity, county };
}

/** The station alerts, by how strong they are. */
const RTS_NOTICE = {
  RtsShindo2: "🟥 強震檢測",
  RtsShindo1: "🟧 震動檢測",
  RtsShindo0: "🟩 弱反應",
} as const;

export function initNotifications(): void {
  if (initialized) return;
  initialized = true;

  const eewNotice = (data: EewData) => {
    const kind = data.status === 1 ? "🚨 緊急地震速報" : "⚠️ 地震速報";
    void sendDesktopNotification(
      `${kind} ${data.serial}報`,
      `${formatTimestamp(data.eq.time)} 最大預估 ${int_to_string(data.eq.max)}\n${data.eq.loc} M${data.eq.mag} ${data.eq.depth}km`,
    );
  };

  events.on("EewRelease", ({ data }) => eewNotice(data));
  events.on("EewUpdate", ({ data }) => eewNotice(data));
  events.on("EewCancel", ({ data }) => {
    void sendDesktopNotification(
      `⚠️ 地震速報 ${data.serial}報（取消）`,
      `${formatTimestamp(data.eq.time)} 最大預估不明\n${data.eq.loc}`,
    );
  });

  for (const [event, title] of Object.entries(RTS_NOTICE) as [keyof typeof RTS_NOTICE, string][]) {
    events.on(event, () => void sendDesktopNotification(title, "請注意今後的資訊。"));
  }

  events.on("ReportRelease", ({ data, update }) => {
    const maximum = reportMaximum(data);
    const id = data.id.split("-")[0];
    const label = id.includes("000") ? "小區域有感地震" : id;
    void sendDesktopNotification(
      `🔔 ${update ? "地震報告更新" : "地震報告"} [${label}]`,
      `${formatTimestamp(data.time)} ${data.loc} M${data.mag.toFixed(1)}，${maximum.county}最大震度${int_to_string(maximum.intensity)}。`,
    );
  });

  const intensityNotice = (data: { id: number; max: number; area: Record<number, number[]> }) => {
    if (variable.cache.intensity.max >= data.max) return;
    const level = Math.max(0, ...Object.keys(data.area).map(Number));
    void sendDesktopNotification(
      `📨 震度速報 [${formatTimestamp(data.id)}]`,
      `震度${int_to_string(level)} ${citiesOf(data.area[level]).join("、")}`,
    );
  };
  events.on("IntensityRelease", ({ data }) => intensityNotice(data));
  events.on("IntensityUpdate", ({ data }) => intensityNotice(data));

  events.on("LpgmRelease", ({ data }) => {
    let max = 0;
    let city = "";
    for (const item of data.list) {
      if (item.lpgm <= max) continue;
      max = item.lpgm;
      city = legacyStationPlace(item.id)?.city ?? city;
    }
    void sendDesktopNotification("🔔 長週期地震動", `${city}觀測到最大長週期地震動階級${max}。`);
  });
}
