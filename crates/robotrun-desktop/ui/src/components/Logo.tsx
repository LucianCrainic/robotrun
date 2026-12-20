import { LOGO_HEIGHT, LOGO_PATH, LOGO_WIDTH } from "../logo";

/** The pixel robot head, in the current text color. `scale` is whole CSS
 * pixels per logo pixel, so its edges stay sharp. */
export function Logo({ scale = 1 }: { scale?: number }) {
  return (
    <svg
      width={LOGO_WIDTH * scale}
      height={LOGO_HEIGHT * scale}
      viewBox={`0 0 ${LOGO_WIDTH} ${LOGO_HEIGHT}`}
      shapeRendering="crispEdges"
      aria-hidden
      style={{ display: "block" }}
    >
      <path fill="currentColor" d={LOGO_PATH} />
    </svg>
  );
}
