import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { applyTheme, contrast, isLight, menuColors, mix, readable, themeVariables } from "./theme.js";

const themes = JSON.parse(readFileSync(
  new URL("../src-tauri/tests/fixtures/omarchy-themes.json", import.meta.url), "utf8"));
const css = readFileSync(new URL("./styles.css", import.meta.url), "utf8");

const over = (wash, base) => {
  const [r, g, b, a] = wash.match(/[\d.]+/g).map(Number);
  const color = `#${[r, g, b].map((v) => v.toString(16).padStart(2, "0")).join("")}`;
  return mix(base, color, a);
};

test("a theme sets every color the light and dark palettes set", () => {
  const root = css.slice(css.indexOf(":root {"), css.indexOf("html,\nbody"));
  const names = new Set([...root.matchAll(/(--[\w-]+):/g)].map(([, name]) => name));
  for (const name of ["--radius", "--radius-lg", "--shadow-sm", "--shadow-md", "--shadow-lg", "--sidebar-w", "--mono"]) {
    names.delete(name);
  }
  names.add("--chip-wash"); // Has no value outside a theme.
  const set = Object.keys(themeVariables(themes["tokyo-night"]));
  assert.deepEqual(set.sort(), [...names].sort());
});

test("text keeps 4.5:1 in every stock Omarchy theme", () => {
  assert.ok(Object.keys(themes).length >= 31);
  // The selected row, and the same row under the pointer.
  const rowTints = [...css.matchAll(/var\(--state-active\) (\d+)%, var\(--bg\)/g)].map((m) => m[1] / 100);
  assert.equal(rowTints.length, 2);
  for (const [name, colors] of Object.entries(themes)) {
    const v = themeVariables(colors);
    const tint = (amount) => mix(v["--bg"], v["--state-active"], amount);
    const surfaces = [v["--bg"], v["--sidebar-bg"], v["--surface"],
      ...rowTints.map(tint), over(v["--tint"], v["--bg"])];
    const washed = (wash, under = surfaces) => under.map((s) => over(v[wash], s));
    const plain = surfaces.slice(0, 3);
    const chip = parseInt(v["--chip-wash"], 10) / 100;
    const chips = ["--muted", "--text", "--accent"]
      .flatMap((c) => surfaces.map((s) => mix(s, v[c], chip)));
    const pairs = {
      "--text": [...surfaces, ...["--accent-soft", "--warning-soft", "--tint-strong"].flatMap((w) => washed(w, plain))],
      "--muted": [...surfaces, ...chips, ...washed("--accent-soft", plain)],
      "--accent-text": [...surfaces, ...washed("--accent-soft")],
      "--brand": [...surfaces, ...washed("--brand-soft")],
      "--success": [...surfaces, ...washed("--success-soft")],
      "--warning": [...surfaces, ...washed("--warning-soft")],
      "--danger": [...surfaces, ...washed("--danger-soft")],
      "--state-active-text": surfaces,
      "--state-queued": surfaces,
      "--state-done": surfaces,
      "--state-failed": surfaces,
      "--on-accent": ["--accent-fill", "--accent-fill-hover", "--danger", "--danger-hover"].map((s) => v[s]),
    };
    assert.ok(contrast(v["--muted"], v["--bg"]) <= contrast(v["--text"], v["--bg"]),
      `${name}: muted text is stronger than text`);
    for (const [text, surfaces] of Object.entries(pairs)) {
      for (const surface of surfaces) {
        const ratio = contrast(v[text], surface);
        assert.ok(ratio >= 4.5, `${name}: ${text} ${v[text]} on ${surface} is ${ratio.toFixed(2)}`);
      }
    }
  }
});

test("menu text keeps 4.5:1 in every stock Omarchy theme", () => {
  for (const [name, colors] of Object.entries(themes)) {
    const m = menuColors(colors);
    for (const [text, surface] of [
      ["text", "bar"], ["text", "menu"], ["disabled", "menu"], ["selectedText", "selected"],
    ]) {
      const ratio = contrast(m[text], m[surface]);
      assert.ok(ratio >= 4.5, `${name}: menu ${text} on ${surface} is ${ratio.toFixed(2)}`);
    }
  }
});

test("a color that already reads is left as the theme has it", () => {
  assert.equal(readable("#c0caf5", ["#1a1b26"]), "#c0caf5");
  assert.equal(themeVariables(themes["tokyo-night"])["--accent"], "#7aa2f7");
});

test("light or dark is what the colors are, not what the theme says", () => {
  assert.equal(isLight(themes["catppuccin-latte"]), true);
  assert.equal(isLight(themes["omiga-workbench"]), false);
});

test("a palette with only the three required colors is enough", () => {
  const values = themeVariables({
    background: "#101010", foreground: "#eeeeee", accent: "#ff8800",
  });
  for (const [name, value] of Object.entries(values)) {
    assert.match(value, /^(#[0-9a-f]{6}|rgba\([\d., ]+\)|\d+%)$/, name);
  }
});

test("leaving a theme gives the page its own colors back", () => {
  const props = new Map();
  const root = { style: {
    setProperty: (k, v) => props.set(k, v),
    removeProperty: (k) => props.delete(k),
  } };
  applyTheme(themes["catppuccin-latte"], root);
  assert.equal(props.get("--bg"), "#eff1f5");
  assert.equal(props.get("color-scheme"), "light");
  applyTheme(null, root);
  assert.equal(props.size, 0);
});

test("both windows load the theme", () => {
  for (const page of ["index.html", "settings.html"]) {
    const html = readFileSync(new URL(`./${page}`, import.meta.url), "utf8");
    assert.match(html, /<script type="module" src="theme\.js"><\/script>/, page);
  }
});
