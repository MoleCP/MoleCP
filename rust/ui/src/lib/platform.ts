// OS-dependent words and shortcuts (macOS vs. Linux and Windows – ADR 0064).
import { ref } from "vue";
import { api, type AppInfo } from "./api";

export const appInfo = ref<AppInfo>({ version: "", os: navigator.platform.toLowerCase().includes("mac") ? "macos" : "linux" });
let loaded: Promise<void> | null = null;
export function loadAppInfo(): Promise<void> {
  loaded ??= api.appInfo().then((info) => {
    appInfo.value = info;
  }).catch(() => undefined);
  return loaded;
}

export const isMac = () => appInfo.value.os === "macos";
export const isWindows = () => appInfo.value.os === "windows";
/** sshfs mounts exist on macOS and Linux; Windows has the file browser only for now (ADR 0064). */
export const mountsAvailable = () => !isWindows();
/** Secret store name in UI texts ("Remember in Keychain"). */
export const storeName = () => (isMac() ? "Keychain" : isWindows() ? "Credential Manager" : "secret store");
/** Settings tab title. */
export const storeTab = () => (isMac() ? "Keychain" : "Secrets");
export const fileManager = () => (isMac() ? "Finder" : isWindows() ? "File Explorer" : "the file manager");
/** "this Mac" / "this computer" – device settings, write access (a Linux PC is no Mac, 2026-11-25). */
export const thisDevice = () => (isMac() ? "this Mac" : "this computer");
export const otherDevice = () => (isMac() ? "your other Mac" : "your other computer");
export const unlockWith = () => (isMac() ? "Touch ID / Mac password" : "your password");
const MOD_NAMES: Record<string, string> = { "⌃": "Ctrl", "⌘": "Ctrl", "⌥": "Alt", "⇧": "Shift" };
const KEY_NAMES: Record<string, string> = { "↩": "Enter", "⌫": "Backspace", "⎋": "Esc" };
/** A shortcut written in macOS notation ("⌘S", "⇧⌘F", "⌘↩", "⇧") as this OS shows it: unchanged on macOS,
 *  "Ctrl+S" / "Ctrl+Shift+F" / "Ctrl+Enter" / "Shift" elsewhere (⌘ is Ctrl there – the handlers use `primaryMod`
 *  or CodeMirror's `Mod-`). Every shortcut shown in the UI goes through this, never a literal ⌘. */
export function keys(mac: string): string {
  if (isMac()) return mac;
  const mods = new Set<string>();
  let rest = mac;
  for (let mod = MOD_NAMES[rest.charAt(0)]; mod; mod = MOD_NAMES[rest.charAt(0)]) {
    mods.add(mod);
    rest = rest.slice(1);
  }
  const parts = ["Ctrl", "Alt", "Shift"].filter((m) => mods.has(m));
  if (rest) parts.push(KEY_NAMES[rest] ?? rest);
  return parts.join("+");
}
/** "⌘1" on macOS, "Ctrl+1" elsewhere. */
export const shortcut = (key: string) => keys(`⌘${key.toUpperCase()}`);
/** "⇧-click" on macOS, "Shift-click" elsewhere. */
export const shiftClick = () => `${keys("⇧")}-click`;
/** Primary modifier pressed (⌘ on macOS, Ctrl elsewhere). */
export const primaryMod = (e: KeyboardEvent | MouseEvent) => (isMac() ? e.metaKey : e.ctrlKey);
