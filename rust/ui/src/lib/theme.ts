// Light / dark windows (Settings → General → Appearance). The colors live in CSS tokens under :root and
// :root[data-theme="dark"] (style.css, data.css); this sets data-theme on <html> from the setting – "system" follows
// prefers-color-scheme, also when the OS switches while the app runs. data-os lets the CSS fix platform quirks
// (WebKitGTK selects on Linux).
import { listenAppearance } from "./backend";
import { appInfo, loadAppInfo } from "./platform";
import type { Appearance } from "./api";

const media = window.matchMedia("(prefers-color-scheme: dark)");
let preference: Appearance = "system";

function render() {
  const dark = preference === "dark" || (preference === "system" && media.matches);
  document.documentElement.dataset.theme = dark ? "dark" : "light";
}

/** Applies a choice in this window at once (the other windows get the `appearance` event). */
export function applyAppearance(value: string | undefined) {
  preference = value === "light" || value === "dark" ? value : "system";
  render();
}

/** Before the app mounts: the system scheme right away (no light flash in dark mode), then the setting. */
export function startTheme() {
  document.documentElement.dataset.os = appInfo.value.os;
  render();
  media.addEventListener("change", render);
  void loadAppInfo().then(() => {
    document.documentElement.dataset.os = appInfo.value.os;
    applyAppearance(appInfo.value.appearance);
  });
  void listenAppearance(applyAppearance);
}
