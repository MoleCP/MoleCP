// Hash routes: one bundle for every window (Rust loads index.html#/<route> per window).
//   #/                   main window (optional ?tab=connect|data|activity, Data: &section=databases|glossary|catalog)
//   #/panel              menu bar panel (macOS)
//   #/settings[/<tab>[/<section>]] settings window (Connections: servers|export, MCP: general|remote|files)
//   #/browser/<id>[/sftp] file browser window
//   #/dialog/<id>        askpass / approval dialog window
//   #/activity           MCP activity in its own window (ADR 0040)
import { ref } from "vue";
import type { DataSection, MainTab, SettingsSection, SettingsTab } from "./api";

export type Route =
  | { name: "main"; tab: MainTab | null; section: DataSection | null }
  | { name: "panel" }
  | { name: "settings"; tab: SettingsTab | null; section: SettingsSection | null }
  | { name: "browser"; server: string; sftp: boolean }
  | { name: "dialog"; id: number }
  | { name: "data"; windowId: string }
  | { name: "activity" };

const tabs: MainTab[] = ["connect", "data", "activity"];
const dataSections: DataSection[] = ["databases", "glossary", "catalog"];
const settingsTabs: SettingsTab[] = ["general", "ssh", "secrets", "sftp", "databases", "connections", "mcp", "requirements"];
/** Sections per settings tab – anything else is ignored. */
const settingsSections: Partial<Record<SettingsTab, SettingsSection[]>> = {
  connections: ["servers", "export"],
  mcp: ["general", "remote", "files"],
};

export function parse(hash: string): Route {
  const [path = "", query = ""] = hash.replace(/^#/, "").split("?");
  const parts = path.split("/").filter(Boolean).map(decodeURIComponent);
  switch (parts[0]) {
    case "panel":
      return { name: "panel" };
    case "settings": {
      const t = parts[1] as SettingsTab | undefined;
      const tab = t && settingsTabs.includes(t) ? t : null;
      const s = parts[2] as SettingsSection | undefined;
      const section = tab && s && settingsSections[tab]?.includes(s) ? s : null;
      return { name: "settings", tab, section };
    }
    case "browser":
      return { name: "browser", server: parts[1] ?? "", sftp: parts[2] === "sftp" };
    case "dialog":
      return { name: "dialog", id: Number(parts[1] ?? 0) };
    case "data":
      return { name: "data", windowId: parts[1] ?? "" };
    case "activity":
      return { name: "activity" };
    default: {
      const params = new URLSearchParams(query);
      const t = params.get("tab") as MainTab | null;
      const s = params.get("section") as DataSection | null;
      return {
        name: "main",
        tab: t && tabs.includes(t) ? t : null,
        section: t === "data" && s && dataSections.includes(s) ? s : null,
      };
    }
  }
}

export const route = ref<Route>(parse(window.location.hash));
window.addEventListener("hashchange", () => {
  route.value = parse(window.location.hash);
});
