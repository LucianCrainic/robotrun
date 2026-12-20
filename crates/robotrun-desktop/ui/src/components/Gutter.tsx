import { useRef, useState } from "react";

/** A drag handle between panels; reports movement since the last event. */
export function Gutter({ horizontal, onDrag }: { horizontal?: boolean; onDrag: (delta: number) => void }) {
  const last = useRef(0);
  const [dragging, setDragging] = useState(false);
  // The latest callback, so a drag survives re-renders with new sizes.
  const drag = useRef(onDrag);
  drag.current = onDrag;
  return (
    <div
      className={`gutter ${horizontal ? "h" : ""} ${dragging ? "dragging" : ""}`}
      onPointerDown={(event) => {
        event.currentTarget.setPointerCapture(event.pointerId);
        last.current = horizontal ? event.clientY : event.clientX;
        setDragging(true);
        document.body.style.cursor = horizontal ? "row-resize" : "col-resize";
        document.body.style.userSelect = "none";
      }}
      onPointerMove={(event) => {
        if (!dragging) return;
        const position = horizontal ? event.clientY : event.clientX;
        const delta = position - last.current;
        if (delta !== 0) {
          last.current = position;
          drag.current(delta);
        }
      }}
      onPointerUp={() => {
        setDragging(false);
        document.body.style.cursor = "";
        document.body.style.userSelect = "";
      }}
    />
  );
}
