// The current Omarchy theme as this page's CSS variables. Both windows load
// this. Away from Omarchy there is no theme, and styles.css is left alone.

const rgb = (hex) => [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16));
const hex = (parts) => `#${parts.map((v) => Math.round(v).toString(16).padStart(2, "0")).join("")}`;

/** `amount` of b over a, the way a translucent b would look on a. */
export function mix(a, b, amount) {
  const over = rgb(b);
  return hex(rgb(a).map((v, i) => v + (over[i] - v) * amount));
}

function luminance(color) {
  const [r, g, b] = rgb(color).map((v) => {
    const c = v / 255;
    return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

export function contrast(a, b) {
  const [high, low] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (high + 0.05) / (low + 0.05);
}

const worst = (color, surfaces) => Math.min(...surfaces.map((s) => contrast(color, s)));

/** The rule is 4.5:1. Screens round colors, so aim a little above it. */
const LEAST = 4.6;

/** The nearest shade of `color` that reads as small text on every surface. */
export function readable(color, surfaces, least = LEAST) {
  const end = worst("#ffffff", surfaces) > worst("#000000", surfaces) ? "#ffffff" : "#000000";
  for (let amount = 0; amount < 1; amount += 0.05) {
    const shade = mix(color, end, amount);
    if (worst(shade, surfaces) >= least) return shade;
  }
  return end;
}

const alpha = (color, amount) => `rgba(${rgb(color).join(", ")}, ${amount})`;

/** Whether text is darker than the page. Not the theme's own word for it:
    Omiga Workbench calls itself light and writes white on blue. */
export const isLight = ({ background, foreground }) => luminance(foreground) < luminance(background);

/** Every color in styles.css's :root, from a palette with at least a
    background, a foreground, and an accent. */
export function themeVariables(colors) {
  const light = isLight(colors);
  const { background: bg, foreground, accent } = colors;
  const red = colors.red || accent;
  const green = colors.green || accent;
  const yellow = colors.yellow || accent;
  const orange = colors.orange || yellow;
  const blue = colors.blue || accent;
  const cyan = colors.cyan || blue;

  // A panel is a step away from the background. Some themes name a gray here
  // that is most of the way to the text.
  const panel = (color, step) =>
    color && contrast(color, bg) < 1.4 ? color : mix(bg, foreground, step);
  const sidebar = panel(colors.dark_background, 0.03);
  const surface = panel(colors.lighter_background, 0.07);

  const plain = [bg, sidebar, surface];
  const extreme = light ? "#000000" : "#ffffff";
  // The selected row, and the same row under the pointer, as in styles.css.
  // Bars are this color too, so it stands out from the page.
  const active = readable(blue, plain, 3);
  const rows = [mix(bg, active, 0.14), mix(bg, active, 0.18)];
  // A badge can sit on any of these, or on a row under the pointer.
  const surfaces = [...plain, ...rows, mix(bg, foreground, 0.06)];
  const washed = (color, amount, under = surfaces) => under.map((s) => mix(s, color, amount));
  const ink = readable(foreground, [...surfaces, ...washed(foreground, 0.1, plain)]);
  // On a mid-tone page a full wash leaves no shade that reads, so it fades.
  const fade = (amount, fails) => {
    while (amount > 0 && fails(amount)) amount = Math.max(0, Number((amount - 0.02).toFixed(2)));
    return amount;
  };
  // A wash holds text of its own color, and on the page itself plain text too:
  // a chosen option, a banner.
  const soft = (color) => fade(light ? 0.12 : 0.18, (amount) =>
    worst(extreme, washed(color, amount)) < LEAST || worst(ink, washed(color, amount, plain)) < LEAST);
  const mid = light ? 0.2 : 0.3;
  const text = (color) => readable(color, [...surfaces, ...washed(color, soft(color))]);

  // Gray chips: washes of the text, the accent, and the gray itself. They fade
  // until the text color reads on them, so gray is never stronger than text.
  const chip = fade(0.12, (amount) =>
    worst(ink, [...washed(ink, amount), ...washed(accent, amount)]) < LEAST);
  const gray = readable(mix(foreground, bg, 0.25),
    [...surfaces, ...washed(ink, chip), ...washed(accent, chip), ...washed(accent, soft(accent), plain)]);
  const muted = contrast(gray, bg) > contrast(ink, bg) ? ink : gray;

  // One label color for the accent and the danger fill, so both fills give way.
  const onAccent = light ? "#ffffff" : mix(bg, "#000000", 0.4);
  const accentFill = readable(accent, [onAccent]);
  const danger = readable(red, [...surfaces, onAccent, ...washed(red, soft(red))]);
  const accentText = text(accent);

  return {
    "--bg": bg,
    "--sidebar-bg": sidebar,
    "--surface": surface,
    "--border": mix(bg, foreground, 0.16),
    "--border-strong": mix(bg, foreground, 0.28),
    "--text": ink,
    "--muted": muted,
    "--chip-wash": `${Math.round(chip * 100)}%`,
    "--brand": text(cyan),
    "--accent": accent,
    "--accent-fill": accentFill,
    "--accent-fill-hover": mix(accentFill, extreme, 0.15),
    "--on-accent": onAccent,
    "--accent-soft": alpha(accent, soft(accent)),
    "--accent-mid": alpha(accent, mid),
    "--accent-text": accentText,
    "--bar-end": mix(accent, foreground, 0.25),
    "--success": text(green),
    "--warning": text(yellow),
    "--danger": danger,
    "--danger-hover": mix(danger, extreme, 0.15),
    "--success-soft": alpha(green, soft(green)),
    "--success-mid": alpha(green, mid),
    "--warning-soft": alpha(yellow, soft(yellow)),
    "--danger-soft": alpha(red, soft(red)),
    "--brand-soft": alpha(cyan, soft(cyan)),
    "--state-active": active,
    "--state-active-text": text(blue),
    "--state-queued": text(colors.muted || mix(foreground, bg, 0.4)),
    "--state-done": text(green),
    "--state-failed": text(red),
    "--tint": alpha(foreground, 0.06),
    "--tint-strong": alpha(foreground, 0.1),
    "--overlay": alpha(mix(bg, "#000000", light ? 0.8 : 0.5), light ? 0.35 : 0.55),
    "--drop-fill": alpha(bg, 0.72),
    "--wash-green": alpha(green, 0.12),
    "--wash-orange": alpha(orange, 0.12),
  };
}

/** The menu bar and its menus, which GTK draws: page colors whose pairs
    themeVariables already made readable. */
export function menuColors(colors) {
  const v = themeVariables(colors);
  return {
    bar: v["--sidebar-bg"],
    menu: v["--surface"],
    text: v["--text"],
    disabled: v["--muted"],
    border: v["--border"],
    selected: v["--accent-fill"],
    selectedText: v["--on-accent"],
  };
}

let applied = [];

export function applyTheme(colors, root = document.documentElement) {
  for (const name of applied) root.style.removeProperty(name);
  const values = colors
    ? { "color-scheme": isLight(colors) ? "light" : "dark", ...themeVariables(colors) }
    : {};
  for (const [name, value] of Object.entries(values)) root.style.setProperty(name, value);
  applied = Object.keys(values);
}

const tauri = globalThis.window?.__TAURI__;
if (tauri?.core && tauri.event) {
  const follow = (colors) => {
    applyTheme(colors);
    return tauri.core.invoke("color_menus", { colors: colors ? menuColors(colors) : null });
  };
  // Listen first: a switch between the two calls is then not missed.
  tauri.event
    .listen("omarchy-theme", ({ payload }) =>
      follow(payload).catch((err) => console.error("Could not color the menus:", err)))
    .then(() => tauri.core.invoke("omarchy_theme"))
    .then(follow)
    .catch((err) => console.error("Could not follow the Omarchy theme:", err));
}
