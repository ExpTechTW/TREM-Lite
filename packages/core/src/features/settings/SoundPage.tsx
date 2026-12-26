import { Play } from "lucide-react";

import { preview } from "@/features/alert/audio";
import { AUDIO } from "@/lib/constants";

import { Group, Toggle } from "./controls";
import type { Settings } from "./settings";

/** The sound effects by group. */
const SOUNDS: [group: string, sounds: [key: string, name: string, when: string, clip: string][]][] = [
  [
    "地震預警",
    [
      ["sound-effects-EEW", "地震預警", "收到地震預警時", AUDIO.EEW],
      ["sound-effects-EEW2", "緊急地震速報", "預警升級為警報時", AUDIO.ALERT],
      ["sound-effects-Update", "預警更新", "預警內容更新時", AUDIO.UPDATE],
    ],
  ],
  [
    "地震檢知",
    [
      ["sound-effects-Shindo0", "檢知・弱", "測站偵測到搖晃", AUDIO.SHINDO0],
      ["sound-effects-Shindo1", "檢知・中", "測站震度 2 以上", AUDIO.SHINDO1],
      ["sound-effects-Shindo2", "檢知・強", "測站震度 4 以上", AUDIO.SHINDO2],
      ["sound-effects-PGA1", "加速度・中", "測站加速度超過 8 gal", AUDIO.PGA1],
      ["sound-effects-PGA2", "加速度・強", "測站加速度超過 200 gal", AUDIO.PGA2],
    ],
  ],
  [
    "報告",
    [
      ["sound-effects-PAlert", "震度速報", "收到震度速報或長週期地震動時", AUDIO.INTENSITY],
      ["sound-effects-Report", "地震報告", "收到地震報告時", AUDIO.REPORT],
    ],
  ],
];

/** 音效: each sound effect, on or off, and what it sounds like. */
export function SoundPage({ box }: Settings) {
  return SOUNDS.map(([group, sounds]) => (
    <Group key={group} title={group}>
      {sounds.map(([key, name, when, clip]) => (
        <Toggle key={key} label={name} hint={when} {...box(key)} extra={<PreviewButton sound={clip} />} />
      ))}
    </Group>
  ));
}

/** 試聽: plays the clip once; a second press cuts the first off. */
function PreviewButton({ sound }: { sound: string }) {
  return (
    <button type="button" className="settings-preview" onClick={() => preview(sound)}>
      <Play aria-hidden />
      試聽
    </button>
  );
}
