/**
 * Inline styles several overlays use, each made once: the overlays re-render
 * on station frames, once a second, and pass the same object every time.
 */
import { INTENSITY_LIST } from "@/lib/constants";

export const LIGHT_TEXT = { color: "var(--light)" };

/** Each intensity level's colors, by index (0..9 as in INTENSITY_LIST). */
export const LEVEL_STYLE = INTENSITY_LIST.map((_, n) => ({
  backgroundColor: `var(--intensity-${n})`,
  color: `var(--intensity-text-${n})`,
}));
