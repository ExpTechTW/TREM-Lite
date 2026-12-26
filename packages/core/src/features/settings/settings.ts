import type { TremConfig } from "@/lib/types";

/** What the window hands each page. */
export interface Settings {
  config: TremConfig;
  /** Saved at once: there is no apply button. */
  save: (next: TremConfig) => void;
  /** An entry of the config's `check-box`, as the props of a Toggle. */
  box: (key: string) => { checked: boolean; onChange: (on: boolean) => void };
  /** The message at the bottom, gone after a few seconds. */
  say: (message: string) => void;
}
