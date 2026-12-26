/**
 * A file replay's frames: `<appData>/replay/<unix ms>.json`, one second of
 * data each. Read with tauri-plugin-fs, so there are none in a browser.
 */
import { BaseDirectory, readDir, readTextFile } from "@tauri-apps/plugin-fs";

const FOLDER = "replay";
const IN_APP_DATA = { baseDir: BaseDirectory.AppData };

export interface ReplayFrame {
  name: string;
  /** Unix ms, from the name. */
  time: number;
}

/** The frames among a folder's file names, oldest first. */
export function framesIn(names: string[]): ReplayFrame[] {
  return names
    .filter((name) => /^\d+\.json$/.test(name))
    .map((name) => ({ name, time: Number(name.slice(0, -5)) }))
    .filter(({ time }) => Number.isSafeInteger(time) && time > 0)
    .sort((a, b) => a.time - b.time);
}

/** Every frame in the folder, oldest first; none when there is no folder. */
export async function listFrames(): Promise<ReplayFrame[]> {
  try {
    const entries = await readDir(FOLDER, IN_APP_DATA);
    return framesIn(entries.map((entry) => entry.name));
  } catch {
    return [];
  }
}

export function readFrame(frame: ReplayFrame): Promise<string> {
  return readTextFile(`${FOLDER}/${frame.name}`, IN_APP_DATA);
}
