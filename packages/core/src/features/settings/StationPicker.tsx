import { useRef, useState } from "react";
import { ChevronDown } from "lucide-react";

import { StationMenu, type Place } from "./StationMenu";
import { listedUnder, type CityStations } from "./stations";

/** Between the field and the menu, and between the menu and the screen's edge. */
const GAP = 6;
const MARGIN = 8;
const MAX_HEIGHT = 340;
const MAX_COLUMN = 150;

/**
 * Under the field, or over it when there is more room there. Its left edge
 * is the field's, moved left where three columns would run off the screen,
 * so the columns opening on the right never shift the menu.
 */
function placeBy(field: HTMLElement): Place {
  const at = field.getBoundingClientRect();
  const column = Math.min(MAX_COLUMN, Math.floor((innerWidth - 2 * MARGIN - 2) / 3));
  const left = Math.max(MARGIN, Math.min(at.left, innerWidth - MARGIN - 3 * column - 2));
  const below = innerHeight - at.bottom - GAP - MARGIN;
  const above = at.top - GAP - MARGIN;
  return below >= Math.min(MAX_HEIGHT, 240) || below >= above
    ? { left, top: at.bottom + GAP, height: Math.min(MAX_HEIGHT, below), column }
    : { left, bottom: innerHeight - at.top + GAP, height: Math.min(MAX_HEIGHT, above), column };
}

/** The field that shows the station in use; a press opens the menu to change it. */
export function StationPicker({
  tree,
  value,
  onPick,
}: {
  tree: CityStations[];
  value: string;
  onPick: (id: string) => void;
}) {
  const [place, setPlace] = useState<Place | null>(null);
  const field = useRef<HTMLButtonElement>(null);

  if (!tree.length) {
    return (
      <div className="settings-row">
        <span className="settings-label">測站清單載入中，請稍後再開啟設定</span>
      </div>
    );
  }

  const here = listedUnder(tree, value);
  const path = here ? [here.city, here.town, ...(here.ids.length > 1 ? [value] : [])] : [];
  const close = (refocus: boolean) => {
    setPlace(null);
    if (refocus) field.current?.focus();
  };

  return (
    <div className="settings-row station-row">
      <span className="settings-label">測站</span>
      <button
        ref={field}
        type="button"
        className="station-field"
        aria-haspopup="dialog"
        aria-expanded={!!place}
        onClick={(event) => setPlace(place ? null : placeBy(event.currentTarget))}
      >
        <span>{path.length ? path.join(" › ") : "請選擇"}</span>
        <ChevronDown aria-hidden />
      </button>
      {place && (
        <StationMenu
          field={field}
          place={place}
          tree={tree}
          value={value}
          onPick={(id) => {
            close(true);
            if (id !== value) onPick(id);
          }}
          onClose={close}
        />
      )}
    </div>
  );
}
