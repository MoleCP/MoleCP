// OS-dependent words and shortcuts (macOS vs. Linux; Windows prepared).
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
/** Secret store name in UI texts ("Remember in Keychain"). */
export const storeName = () => (isMac() ? "Keychain" : "secret store");
/** Settings tab title. */
export const storeTab = () => (isMac() ? "Keychain" : "Secrets");
export const fileManager = () => (isMac() ? "Finder" : "the file manager");
/** "this Mac" / "this computer" – device settings, write access (a Linux PC is no Mac, 2026-11-25). */
export const thisDevice = () => (isMac() ? "this Mac" : "this computer");
export const otherDevice = () => (isMac() ? "your other Mac" : "your other computer");
export const unlockWith = () => (isMac() ? "Touch ID / Mac password" : "your password");
/** "⌘1" on macOS, "Ctrl+1" elsewhere. */
export const shortcut = (key: string) => (isMac() ? `⌘${key.toUpperCase()}` : `Ctrl+${key.toUpperCase()}`);
/** Primary modifier pressed (⌘ on macOS, Ctrl elsewhere). */
export const primaryMod = (e: KeyboardEvent | MouseEvent) => (isMac() ? e.metaKey : e.ctrlKey);
