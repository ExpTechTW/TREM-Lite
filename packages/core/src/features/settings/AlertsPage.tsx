import { Group, Toggle } from "./controls";
import type { Settings } from "./settings";

/** 警報: speech announcements. */
export function AlertsPage({ box }: Settings) {
  return (
    <Group title="語音">
      <Toggle label="語音播報" hint="朗讀地震預警、震度速報與地震報告的內容" {...box("other-tts")} />
    </Group>
  );
}
