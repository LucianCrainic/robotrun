// The app's popup menu and the choice list built on it. Lists of choices use
// `Select`, never the browser's own `<select>`: that one is drawn by the
// system, so on Linux it looked like a part of another app.
import { type CSSProperties, type ReactNode, type RefObject, useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { Check, ChevronDown } from "lucide-react";

const GAP = 4;
const EDGE = 8;

/** A small popup menu under `anchor`; closes on Escape, Tab, a click outside,
 * a scroll that moves the anchor, or a choice. The arrows, Home, End and the
 * first letters of an item move in it. */
export function Menu(props: {
  anchor: RefObject<HTMLElement | null>;
  onClose: () => void;
  children: ReactNode;
  align?: "left" | "right";
  /** A list of choices rather than of actions. */
  listbox?: { id: string; label: string };
}) {
  const { anchor, align, listbox } = props;
  const ref = useRef<HTMLDivElement>(null);
  const [position, setPosition] = useState<CSSProperties | null>(null);
  const close = useRef(props.onClose);
  close.current = props.onClose;
  const items = () => [...(ref.current?.querySelectorAll<HTMLButtonElement>("button:not(:disabled)") ?? [])];
  useLayoutEffect(() => {
    const at = anchor.current?.getBoundingClientRect();
    const menu = ref.current?.getBoundingClientRect();
    if (!at || !menu) return;
    const left = align === "left" ? Math.max(EDGE, Math.min(at.left, window.innerWidth - menu.width - EDGE)) : Math.max(EDGE, at.right - menu.width);
    const below = window.innerHeight - EDGE - (at.bottom + GAP);
    const above = at.top - GAP - EDGE;
    // On the side with room; when neither has enough, it scrolls in the larger one.
    const down = menu.height <= below || below >= above;
    const height = Math.min(menu.height, down ? below : above);
    setPosition({ left, top: down ? at.bottom + GAP : at.top - GAP - height, maxHeight: height });
  }, [anchor, align]);
  // Once it is in place: a hidden element cannot take the focus.
  const placed = position !== null;
  useEffect(() => {
    if (!placed) return;
    const chosen = ref.current?.querySelector<HTMLButtonElement>('[aria-checked="true"], [aria-selected="true"]');
    (chosen ?? items()[0])?.focus();
  }, [placed]);
  useEffect(() => {
    let typed = "";
    let typedAt = 0;
    const onDown = (event: PointerEvent) => {
      const target = event.target as Node;
      if (!ref.current?.contains(target) && !anchor.current?.contains(target)) close.current();
    };
    const onScroll = (event: Event) => {
      if ((event.target as Node).contains(anchor.current)) close.current();
    };
    const onKey = (event: KeyboardEvent) => {
      const all = items();
      const at = all.indexOf(document.activeElement as HTMLButtonElement);
      const go = (index: number) => {
        event.preventDefault();
        all[(index + all.length) % all.length]?.focus();
      };
      if (event.key === "Escape") {
        event.stopPropagation();
        close.current();
        anchor.current?.focus();
      } else if (event.key === "Tab") {
        // On from the button that opened it.
        close.current();
        anchor.current?.focus();
      } else if (event.key === "ArrowDown") go(at + 1);
      else if (event.key === "ArrowUp") go(at < 0 ? -1 : at - 1);
      else if (event.key === "Home") go(0);
      else if (event.key === "End") go(-1);
      else if (event.key.length === 1 && event.key !== " " && !event.metaKey && !event.ctrlKey && !event.altKey) {
        typed = event.timeStamp - typedAt > 700 ? event.key : typed + event.key;
        typedAt = event.timeStamp;
        const found = all.findIndex((item) => item.textContent?.trim().toLowerCase().startsWith(typed.toLowerCase()));
        if (found >= 0) go(found);
        // The app's own one-letter keys wait until the menu is closed.
        event.stopPropagation();
      }
    };
    window.addEventListener("pointerdown", onDown, true);
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("scroll", onScroll, true);
    return () => {
      window.removeEventListener("pointerdown", onDown, true);
      window.removeEventListener("keydown", onKey, true);
      window.removeEventListener("scroll", onScroll, true);
    };
  }, [anchor]);
  return (
    <div
      ref={ref}
      id={listbox?.id}
      className={listbox ? "menu choices" : "menu"}
      role={listbox ? "listbox" : "menu"}
      aria-label={listbox?.label}
      style={position ?? { visibility: "hidden", top: 0, left: 0 }}
      onClick={(event) => {
        if ((event.target as HTMLElement).closest("button")) close.current();
      }}
    >
      {props.children}
    </div>
  );
}

/** One of a list of choices: a button that shows the choice and opens the
 * list. `inline`: as part of a line of text, without a field around it. */
export function Select<T extends string>(props: {
  value: T;
  options: readonly (readonly [T, string])[];
  onChange: (value: T) => void;
  label: string;
  describedBy?: string;
  inline?: boolean;
}) {
  const [open, setOpen] = useState(false);
  const button = useRef<HTMLButtonElement>(null);
  const id = useId();
  const current = props.options.find(([value]) => value === props.value)?.[1] ?? props.value;
  return (
    <>
      <button
        ref={button}
        type="button"
        className={props.inline ? "select inline" : "field select"}
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-controls={open ? id : undefined}
        aria-label={`${props.label}: ${current}`}
        aria-describedby={props.describedBy}
        onClick={() => setOpen(!open)}
        onKeyDown={(event) => {
          if (open || (event.key !== "ArrowDown" && event.key !== "ArrowUp")) return;
          event.preventDefault();
          setOpen(true);
        }}
      >
        <span className="truncate">{current}</span>
        <ChevronDown size={props.inline ? 11 : 13} />
      </button>
      {open && (
        <Menu anchor={button} align="left" listbox={{ id, label: props.label }} onClose={() => setOpen(false)}>
          {props.options.map(([value, label]) => (
            <button
              key={value}
              type="button"
              role="option"
              tabIndex={-1}
              aria-selected={value === props.value}
              onClick={() => {
                button.current?.focus();
                if (value !== props.value) props.onChange(value);
              }}
            >
              <Check size={13} className={value === props.value ? "" : "blank"} />
              {label}
            </button>
          ))}
        </Menu>
      )}
    </>
  );
}
