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

export function formatHotkey(accelerator: string): string {
  const trimmed = accelerator.trim();
  if (!trimmed) return "Disabled";
  const parts = trimmed.split("+").map((part) => part.trim());
  const key = parts[parts.length - 1] ?? "";
  const mods = parts.slice(0, -1);
  let prefix = "";
  for (const mod of mods) {
    switch (mod.toLowerCase()) {
      case "cmd":
      case "command":
      case "super":
      case "commandorcontrol":
      case "cmdorctrl":
        prefix += "⌘";
        break;
      case "opt":
      case "option":
      case "alt":
        prefix += "⌥";
        break;
      case "shift":
        prefix += "⇧";
        break;
      case "ctrl":
      case "control":
        prefix += "⌃";
        break;
      default:
        prefix += mod;
    }
  }
  return `${prefix}${key.length === 1 ? key.toUpperCase() : key}`;
}
