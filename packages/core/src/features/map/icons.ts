/** The marker images: intensity and long-period levels drawn here, the crosses bundled. */
import type { Map as MlMap } from "maplibre-gl";

import cross1Png from "@/assets/map/cross1.png";
import cross2Png from "@/assets/map/cross2.png";
import cross3Png from "@/assets/map/cross3.png";
import cross4Png from "@/assets/map/cross4.png";
import crossPng from "@/assets/map/cross.png";
import gpsPng from "@/assets/map/gps.png";
import { COLOR, INTENSITY_LIST } from "@/lib/constants";
import { createLogger } from "@/lib/logger";

const log = createLogger("map");

const CIRCLE = `<circle cx="30" cy="30" r="28"`;
const SQUARE = `<rect x="2" y="2" width="56" height="56" rx="10" ry="10"`;

/** Draw a level's icon and add it to the map as `id` once it has decoded. */
function addLevelIcon(map: MlMap, id: string, shape: string, label: string, fill: string, text: string): void {
  const image = new Image();
  image.onload = () => {
    if (!map.hasImage(id)) map.addImage(id, image);
  };
  image.src =
    "data:image/svg+xml;charset=utf-8," +
    encodeURIComponent(`
    <svg width="60" height="60" xmlns="http://www.w3.org/2000/svg">
      ${shape}
        fill="${fill}" stroke="${text}" stroke-width="3" />
      <text x="30" y="35" font-size="36" font-weight="bold" fill="${text}"
        text-anchor="middle" dominant-baseline="middle"
        font-family="Manrope, Noto Sans TC, sans-serif">${label}</text>
    </svg>
  `);
}

async function addPng(map: MlMap, id: string, url: string): Promise<void> {
  try {
    const img = await map.loadImage(url);
    if (!map.hasImage(id)) map.addImage(id, img.data);
  } catch (e) {
    log.debug(`地圖圖示 ${id} 載入失敗：`, e);
  }
}

export async function addImages(map: MlMap): Promise<void> {
  INTENSITY_LIST.forEach((label, level) => {
    const fill = COLOR.INTENSITY[level];
    const text = COLOR.INTENSITY_TEXT[level];
    addLevelIcon(map, `intensity-${level}`, CIRCLE, label, fill, text);
    addLevelIcon(map, `intensity-square-${level}`, SQUARE, label, fill, text);
  });
  for (const level of [1, 2, 3, 4]) {
    addLevelIcon(map, `lpgm-${level}`, SQUARE, String(level), COLOR.LPGM[level], COLOR.LPGM_TEXT[level]);
  }

  await addPng(map, "gps", gpsPng);
  await addPng(map, "cross", crossPng);
  await addPng(map, "cross1", cross1Png);
  await addPng(map, "cross2", cross2Png);
  await addPng(map, "cross3", cross3Png);
  await addPng(map, "cross4", cross4Png);
}
