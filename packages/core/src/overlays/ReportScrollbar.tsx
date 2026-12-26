import { useEffect, useRef, useState, type RefObject } from "react";

const SHOWN = { opacity: 1, pointerEvents: "auto" } as const;
const HIDDEN = { opacity: 0, pointerEvents: "none" } as const;

/** The thumb's height for what the list holds; 0 when all of it is in sight. */
function thumbHeight(list: HTMLElement): number {
  return list.scrollHeight > list.clientHeight
    ? Math.max(20, (list.clientHeight / list.scrollHeight) * list.clientHeight)
    : 0;
}

/**
 * The report list's own scrollbar, over its right edge while the pointer is
 * on the list. Next to ReportPanel rather than in it, so that showing it does
 * not render the list again.
 */
export function ReportScrollbar({ list: listRef }: { list: RefObject<HTMLDivElement | null> }) {
  const trackRef = useRef<HTMLDivElement>(null);
  const thumbRef = useRef<HTMLDivElement>(null);
  const [hovered, setHovered] = useState(false);
  const [canScroll, setCanScroll] = useState(false);
  const updateRef = useRef<() => void>(() => {});

  useEffect(() => {
    const list = listRef.current;
    const track = trackRef.current;
    const thumb = thumbRef.current;
    if (!list || !track || !thumb) return;
    let dragging = false;

    const update = () => {
      const height = thumbHeight(list);
      const maxTop = list.clientHeight - height;
      const top = height && maxTop > 0 ? (list.scrollTop / (list.scrollHeight - list.clientHeight)) * maxTop : 0;
      thumb.style.height = `${height}px`;
      thumb.style.transform = `translateY(${top}px)`;
      setCanScroll(height > 0);
    };
    const enter = () => setHovered(true);
    const leave = () => {
      if (!dragging) setHovered(false);
    };
    const startDragging = (event: PointerEvent) => {
      event.preventDefault();
      dragging = true;
      document.body.style.userSelect = "none";
      setHovered(true);
    };
    const drag = (event: PointerEvent) => {
      if (!dragging) return;
      const rect = track.getBoundingClientRect();
      const height = thumbHeight(list);
      const maxTop = rect.height - height;
      if (maxTop <= 0) return;
      const top = Math.max(0, Math.min(maxTop, event.clientY - rect.top - height / 2));
      list.scrollTop = (top / maxTop) * (list.scrollHeight - list.clientHeight);
    };
    const stopDragging = (event: PointerEvent) => {
      if (!dragging) return;
      dragging = false;
      document.body.style.userSelect = "";
      const under = document.elementFromPoint(event.clientX, event.clientY);
      setHovered(list.contains(under) || track.contains(under));
    };

    updateRef.current = update;
    const listening = new AbortController();
    const { signal } = listening;
    list.addEventListener("mouseenter", update, { signal });
    list.addEventListener("scroll", update, { signal });
    window.addEventListener("resize", update, { signal });
    for (const area of [list, track]) {
      area.addEventListener("mouseenter", enter, { signal });
      area.addEventListener("mouseleave", leave, { signal });
    }
    track.addEventListener("pointerdown", startDragging, { signal });
    window.addEventListener("pointermove", drag, { signal });
    window.addEventListener("pointerup", stopDragging, { signal });
    window.addEventListener("pointercancel", stopDragging, { signal });
    return () => listening.abort();
  }, [listRef]);

  // Each render of the panel brings this one with it: the rows may have changed.
  useEffect(() => {
    updateRef.current();
  });

  return (
    <div
      ref={trackRef}
      className="legacy-report-scrollbar-wrapper"
      aria-hidden="true"
      style={hovered && canScroll ? SHOWN : HIDDEN}
    >
      <div ref={thumbRef} className="legacy-report-scrollbar" />
    </div>
  );
}
