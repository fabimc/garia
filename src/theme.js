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

/** The nearest shade of `color` that reads as small text on every surface. */
export function readable(color, surfaces, least = 4.5) {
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
  const washed = (color, amount) => plain.map((s) => mix(s, color, amount));
  // On a mid-tone page a full wash leaves no shade that reads, so it fades.
  const soft = (color) => {
    let amount = light ? 0.12 : 0.18;
    while (amount > 0 && worst(extreme, washed(color, amount)) < 4.5) amount -= 0.02;
    return Math.max(0, Number(amount.toFixed(2)));
  };
  const mid = light ? 0.2 : 0.3;
  // Text also sits on a wash of its color, and on a selected row.
  const selected = mix(bg, blue, 0.18);
  const text = (color) =>
    readable(color, [...plain, selected, ...washed(color, soft(color))]);

  // One label color for the accent and the danger fill, so both fills give way.
  const onAccent = light ? "#ffffff" : mix(bg, "#000000", 0.4);
  const accentFill = readable(accent, [onAccent]);
  const danger = readable(red, [...plain, selected, onAccent, ...washed(red, soft(red))]);
  const ink = readable(foreground, [...plain, selected]);
  const accentText = text(accent);

  return {
    "--bg": bg,
    "--sidebar-bg": sidebar,
    "--surface": surface,
    "--border": mix(bg, foreground, 0.16),
    "--border-strong": mix(bg, foreground, 0.28),
    "--text": ink,
    "--muted": text(mix(foreground, bg, 0.25)),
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
    "--state-active": text(blue),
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
  // Listen first: a switch between the two calls is then not missed.
  tauri.event
    .listen("omarchy-theme", ({ payload }) => applyTheme(payload))
    .then(() => tauri.core.invoke("omarchy_theme"))
    .then((colors) => applyTheme(colors))
    .catch((err) => console.error("Could not follow the Omarchy theme:", err));
}
