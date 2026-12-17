/** Small sRGB helpers for building themes: parse, mix, contrast. */

export type Rgb = [number, number, number];

/** `#rgb`, `#rrggbb`, `#rrggbbaa` (alpha dropped), `rrggbb`, `0xrrggbb`. */
export function parseHex(input: string): Rgb | null {
  let hex = input.trim().replace(/^(#|0x)/i, "");
  if (/^[0-9a-f]{3}$/i.test(hex)) hex = hex.replace(/./g, (c) => c + c);
  if (/^[0-9a-f]{8}$/i.test(hex)) hex = hex.slice(0, 6);
  if (!/^[0-9a-f]{6}$/i.test(hex)) return null;
  return [0, 2, 4].map((i) => parseInt(hex.slice(i, i + 2), 16)) as Rgb;
}

/** Any hex form `parseHex` reads, as lowercase `#rrggbb`. */
export function normalize(input: string): string | null {
  const rgb = parseHex(input);
  return rgb ? toHex(rgb) : null;
}

export function toHex([r, g, b]: Rgb): string {
  const part = (n: number) => Math.round(Math.min(255, Math.max(0, n))).toString(16).padStart(2, "0");
  return `#${part(r)}${part(g)}${part(b)}`;
}

/** `a` moved toward `b` by `amount` (0 = a, 1 = b). */
export function mix(a: string, b: string, amount: number): string {
  const x = parseHex(a) ?? [0, 0, 0];
  const y = parseHex(b) ?? [0, 0, 0];
  return toHex([0, 1, 2].map((i) => x[i] + (y[i] - x[i]) * amount) as Rgb);
}

export function alpha(color: string, opacity: number): string {
  const [r, g, b] = parseHex(color) ?? [0, 0, 0];
  return `rgb(${r} ${g} ${b} / ${opacity})`;
}

/** WCAG relative luminance. */
export function luminance(color: string): number {
  const [r, g, b] = (parseHex(color) ?? [0, 0, 0]).map((c) => {
    const s = c / 255;
    return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

/** WCAG contrast ratio, 1 to 21. */
export function contrast(a: string, b: string): number {
  const [x, y] = [luminance(a), luminance(b)].sort((p, q) => q - p);
  return (x + 0.05) / (y + 0.05);
}

/** Chroma-ish saturation, 0 (grey) to 1. */
export function saturation(color: string): number {
  const [r, g, b] = (parseHex(color) ?? [0, 0, 0]).map((c) => c / 255);
  return Math.max(r, g, b) - Math.min(r, g, b);
}

export function isDark(color: string): boolean {
  return luminance(color) < 0.2;
}

/** Whichever of `candidates` reads best on `background`. */
export function readable(background: string, candidates: string[]): string {
  return candidates.reduce((best, c) => (contrast(c, background) > contrast(best, background) ? c : best));
}
