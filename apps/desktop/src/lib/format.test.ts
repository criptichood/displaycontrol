import assert from "node:assert/strict";
import test from "node:test";
import { computeGammaPath, computeMonitorFilter, formatHotkey, formatMillions } from "./format.ts";

test("formatMillions formats pixel loads with two decimals", () => {
  assert.equal(formatMillions(8_260_000), "8.26M px");
  assert.equal(formatMillions(2_359_296), "2.36M px");
});

test("computeGammaPath responds to contrast values", () => {
  assert.equal(computeGammaPath(80), "M 96 96 C 134 96, 152 30, 194 30");
  assert.equal(computeGammaPath(130), "M 96 96 C 134 82, 152 44, 194 30");
});

test("computeMonitorFilter encodes brightness, warmth, and contrast", () => {
  const filter = computeMonitorFilter(100, 6500, 100);
  assert.ok(filter.includes("brightness(1.10)"));
  assert.ok(filter.includes("sepia(0.00)"));
  assert.ok(filter.includes("contrast(1.00)"));
});

test("formatHotkey renders macOS glyphs", () => {
  assert.equal(formatHotkey("Option+P"), "⌥P");
  assert.equal(formatHotkey("Cmd+Option+Shift+R"), "⌘⌥⇧R");
  assert.equal(formatHotkey(""), "Disabled");
});
