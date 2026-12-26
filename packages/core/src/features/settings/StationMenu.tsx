import { useEffect, useLayoutEffect, useRef, useState, type CSSProperties, type ReactNode, type RefObject } from "react";
import { createPortal } from "react-dom";
import { ChevronRight } from "lucide-react";

import { listedUnder, type CityStations, type TownStations } from "./stations";

/** Where the menu sits, measured from the field as it opens. */
export interface Place {
  left: number;
  top?: number;
  bottom?: number;
  height: number;
  /** One column's width: three always fit on the screen. */
  column: number;
}

/**
 * The cascading menu: the cities; beside the city picked, its towns; beside
 * the town picked, only where a town has several, its stations. A town with
 * one station is that station, chosen as soon as the town is.
 *
 * Opens on the path of the station in use. Portalled to <body>, above the
 * web's settings modal, so the scrolling page cannot clip it.
 */
export function StationMenu({
  field,
  place,
  tree,
  value,
  onPick,
  onClose,
}: {
  field: RefObject<HTMLButtonElement | null>;
  place: Place;
  tree: CityStations[];
  value: string;
  onPick: (id: string) => void;
  onClose: (refocus: boolean) => void;
}) {
  const here = listedUnder(tree, value);
  const [city, setCity] = useState(here?.city ?? null);
  const [town, setTown] = useState(here && here.ids.length > 1 ? here.town : null);
  const menu = useRef<HTMLDivElement>(null);
  const onKeyDown = useColumnKeys(menu);
  useCloseOutside(menu, field, onClose);

  const towns = tree.find((c) => c.city === city)?.towns ?? [];
  const ids = towns.find((t) => t.town === town)?.ids ?? [];

  // On opening: the station in use, and each column's open item, in sight,
  // and focus on the deepest of them, for the keyboard.
  useLayoutEffect(() => {
    const marked = menu.current?.querySelectorAll<HTMLElement>("[aria-current='true'], [aria-expanded='true']");
    marked?.forEach((item) => item.scrollIntoView({ block: "nearest" }));
    (marked?.[marked.length - 1] ?? menu.current?.querySelector("button"))?.focus({ preventScroll: true });
  }, []);

  const pickCity = (next: string) => {
    if (next === city) return;
    setCity(next);
    setTown(null);
  };
  const pickTown = (next: TownStations) => {
    if (next.ids.length === 1) return onPick(next.ids[0]);
    setTown(next.town);
  };

  return createPortal(
    <div
      ref={menu}
      className="station-menu"
      role="dialog"
      aria-label="選擇測站"
      style={
        {
          left: place.left,
          top: place.top,
          bottom: place.bottom,
          maxHeight: place.height,
          "--station-column": `${place.column}px`,
        } as CSSProperties
      }
      onKeyDown={onKeyDown}
    >
      <Column title="縣市">
        {tree.map((c) => (
          <button
            key={c.city}
            type="button"
            data-col={0}
            className={c.city === city ? "is-open" : undefined}
            aria-expanded={c.city === city}
            aria-current={c.city === here?.city}
            onClick={() => pickCity(c.city)}
          >
            <span>{c.city}</span>
            <ChevronRight aria-hidden />
          </button>
        ))}
      </Column>
      {city && (
        <Column title="鄉鎮市區">
          {towns.map((t) => {
            const more = t.ids.length > 1;
            return (
              <button
                key={t.town}
                type="button"
                data-col={1}
                className={t.town === town ? "is-open" : undefined}
                aria-expanded={more ? t.town === town : undefined}
                aria-current={city === here?.city && t.town === here.town}
                onClick={() => pickTown(t)}
              >
                <span>{t.town}</span>
                {more && (
                  <small>
                    {t.ids.length} 站
                    <ChevronRight aria-hidden />
                  </small>
                )}
              </button>
            );
          })}
        </Column>
      )}
      {ids.length > 1 && (
        <Column title="測站">
          {ids.map((id) => (
            <button key={id} type="button" data-col={2} aria-current={id === value} onClick={() => onPick(id)}>
              <span>{id}</span>
            </button>
          ))}
        </Column>
      )}
    </div>,
    document.body,
  );
}

function Column({ title, children }: { title: string; children: ReactNode }) {
  return (
    <div className="station-menu-column" role="group" aria-label={title}>
      <h3>{title}</h3>
      {children}
    </div>
  );
}

/**
 * Up and down within a column (`data-col`); right into the next, opening the
 * item; left back to the column before. Returns the menu's keydown handler.
 */
function useColumnKeys(menu: RefObject<HTMLDivElement | null>) {
  /** The column to move focus into once it is drawn. */
  const focusNext = useRef<number | null>(null);

  const items = (col: number) => [
    ...(menu.current?.querySelectorAll<HTMLButtonElement>(`button[data-col="${col}"]`) ?? []),
  ];

  useEffect(() => {
    if (focusNext.current === null) return;
    const col = focusNext.current;
    focusNext.current = null;
    items(col)[0]?.focus();
  });

  return (event: React.KeyboardEvent) => {
    const item = (event.target as HTMLElement).closest<HTMLButtonElement>("button[data-col]");
    if (!item) return;
    const col = Number(item.dataset.col);
    const column = items(col);
    const i = column.indexOf(item);
    const expanded = item.getAttribute("aria-expanded");
    if (event.key === "ArrowDown") column[Math.min(i + 1, column.length - 1)]?.focus();
    else if (event.key === "ArrowUp") column[Math.max(i - 1, 0)]?.focus();
    else if (event.key === "Home") column[0]?.focus();
    else if (event.key === "End") column.at(-1)?.focus();
    else if (event.key === "ArrowRight" && expanded === "true") {
      const next = items(col + 1);
      (next.find((b) => b.getAttribute("aria-current") === "true") ?? next[0])?.focus();
    } else if (event.key === "ArrowRight" && expanded === "false") {
      focusNext.current = col + 1;
      item.click();
    } else if (event.key === "ArrowLeft" && col > 0) {
      const back = items(col - 1);
      (back.find((b) => b.getAttribute("aria-expanded") === "true") ?? back[0])?.focus();
    } else return;
    event.preventDefault();
  };
}

/**
 * Esc, Tab, a press or a scroll outside the menu, or a change of the window's
 * width close it, and nothing else: the settings stay open.
 */
function useCloseOutside(
  menu: RefObject<HTMLDivElement | null>,
  field: RefObject<HTMLButtonElement | null>,
  onClose: (refocus: boolean) => void,
): void {
  useEffect(() => {
    const inMenu = (target: EventTarget | null) => !!menu.current?.contains(target as Node);
    // A press outside only closes the menu, as Esc does: stopped before the
    // web's settings modal, which closes on a mousedown outside its panel.
    // Mousedown, then, which a tap sends as well: closing on pointerdown
    // would take this listener away before the modal's event arrives.
    const onPress = (event: MouseEvent) => {
      if (inMenu(event.target) || field.current?.contains(event.target as Node)) return;
      event.stopPropagation();
      onClose(false);
    };
    const onScroll = (event: Event) => {
      if (!inMenu(event.target)) onClose(false);
    };
    // A phone's address bar showing or hiding changes only the height.
    const width = innerWidth;
    const onResize = () => {
      if (innerWidth !== width) onClose(false);
    };
    const onKey = (event: KeyboardEvent) => {
      // Tab leaves from the field, on to whatever follows it.
      if (event.key === "Tab" && inMenu(event.target)) onClose(true);
      if (event.key !== "Escape") return;
      // Stopped here, in the capture phase: the web's settings modal closes
      // on Esc as well.
      event.stopPropagation();
      event.preventDefault();
      onClose(true);
    };
    document.addEventListener("mousedown", onPress, true);
    document.addEventListener("scroll", onScroll, true);
    window.addEventListener("resize", onResize);
    window.addEventListener("keydown", onKey, true);
    return () => {
      document.removeEventListener("mousedown", onPress, true);
      document.removeEventListener("scroll", onScroll, true);
      window.removeEventListener("resize", onResize);
      window.removeEventListener("keydown", onKey, true);
    };
  }, [menu, field, onClose]);
}
