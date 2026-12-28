export function formatMillions(pixels: number): string {
  return `${(pixels / 1_000_000).toFixed(2)}M px`;
}

export function formatTimestamp(secs: number): string {
  return new Date(secs * 1000).toTimeString().slice(0, 8);
}

export function computeGammaPath(contrast: number): string {
  const cNorm = (contrast - 80) / 50;
  return `M 96 96 C 134 ${Math.round(96 - cNorm * 14)}, 152 ${Math.round(30 + cNorm * 14)}, 194 30`;
}

export function computeMonitorFilter(
  brightness: number,
  warmthK: number,
  contrast: number,
): string {
  const bright = (0.55 + (brightness / 100) * 0.55).toFixed(2);
  const sepia = (((6500 - warmthK) / 2700) * 0.35).toFixed(2);
  const c = (contrast / 100).toFixed(2);
  return `brightness(${bright}) sepia(${sepia}) contrast(${c}) drop-shadow(0 0 18px rgba(0,224,255,0.22))`;
}
