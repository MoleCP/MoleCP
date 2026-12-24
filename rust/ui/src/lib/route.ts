// Hash routes: one bundle for every window (Rust loads index.html#/<route> per window).
//   #/                   main window (optional ?tab=<MainPage>, Sources: &section=remote|apis|files, Connections:
//                        &connection=<id>&focus=hostKey|endpointHostKey&n=<nonce> – a host key pin, ADR 0050 – or &focus=login&module=<name>, ADR 0077)
//   #/panel              menu bar panel (macOS)
//   #/settings[/<tab>]   settings window (general|logins|network|tools – ADR 0061; older tab ids are mapped)
//   #/browser/<id>[/sftp] file browser window
//   #/dialog/<id>        askpass / approval dialog window
//   #/activity           MCP activity in its own window (ADR 0040)
//   #/page/<page>        a sidebar page in its own window (ADR 0061 addendum; not data / activity)
//   #/setup              setup wizard (first start, Settings → General → Run Setup Again)
//   #/update             What's new window of a newer version (app start, panel link, Settings → General)
import { ref } from "vue";
import type { MainPage, SettingsTab, SourcesSection } from "./api";

/** The Connections page opened at a host key pin (refused host key, known_hosts conflict – ADR 0050) or at the login of
 *  a database module (ADR 0077). */
export interface ConnectionTarget {
  connection: string;
  field: "hostKey" | "endpointHostKey" | "login";
  /** field "login": the database module whose login is shown (ADR 0077). */
  module: string | null;
  /** Changes with every request, so the same target twice still navigates. */
  nonce: string;
}

export type Route =
  | { name: "main"; tab: MainPage | null; section: SourcesSection | null; pin: ConnectionTarget | null }
  | { name: "panel" }
  | { name: "settings"; tab: SettingsTab | null }
  | { name: "browser"; server: string; sftp: boolean }
  | { name: "dialog"; id: number }
  | { name: "data"; windowId: string }
  | { name: "activity" }
  | { name: "page"; page: MainPage }
  | { name: "setup" }
  | { name: "update" };

export const MAIN_PAGES: MainPage[] = [
  "connect",
  "data",
  "monitor",
  "activity",
  "glossary",
  "catalog",
  "sources",
  "access",
  "connections",
  "export",
  "requirements",
];
const sourcesSections: SourcesSection[] = ["review", "remote", "apis", "files", "logs"];
export const SETTINGS_TABS: SettingsTab[] = ["general", "logins", "network", "tools"];

/** A settings tab id – also the ids of builds before ADR 0061 (stored `ui.settingsTab`, old links): their content
 *  moved into one of the four tabs (or to the main window – then General). */
export function settingsTabOf(id: string | null | undefined): SettingsTab | null {
  if (!id) return null;
  if ((SETTINGS_TABS as string[]).includes(id)) return id as SettingsTab;
  if (id === "ssh" || id === "secrets" || id === "databases") return "logins";
  if (id === "sftp") return "network";
  return null;
}

/** A main window page id – also the tabs / Data sections of builds before ADR 0061. */
export function mainPageOf(id: string | null | undefined): MainPage | null {
  if (!id) return null;
  if ((MAIN_PAGES as string[]).includes(id)) return id as MainPage;
  if (id === "servers") return "connections";
  if (id === "mcp") return "access";
  return null;
}

export function parse(hash: string): Route {
  const [path = "", query = ""] = hash.replace(/^#/, "").split("?");
  const parts = path.split("/").filter(Boolean).map(decodeURIComponent);
  switch (parts[0]) {
    case "panel":
      return { name: "panel" };
    case "setup":
      return { name: "setup" };
    case "update":
      return { name: "update" };
    case "settings":
      return { name: "settings", tab: settingsTabOf(parts[1]) };
    case "browser":
      return { name: "browser", server: parts[1] ?? "", sftp: parts[2] === "sftp" };
    case "dialog":
      return { name: "dialog", id: Number(parts[1] ?? 0) };
    case "data":
      return { name: "data", windowId: parts[1] ?? "" };
    case "activity":
      return { name: "activity" };
    case "page": {
      const page = mainPageOf(parts[1]);
      if (page === "activity") return { name: "activity" };
      if (page && page !== "data") return { name: "page", page };
      return { name: "main", tab: page, section: null, pin: null };
    }
    default: {
      const params = new URLSearchParams(query);
      const tab = mainPageOf(params.get("tab"));
      const s = params.get("section") as SourcesSection | null;
      const connection = params.get("connection");
      const focus = params.get("focus");
      const field: ConnectionTarget["field"] | null = focus === "hostKey" || focus === "endpointHostKey" || focus === "login" ? focus : null;
      return {
        name: "main",
        tab,
        section: tab === "sources" && s && sourcesSections.includes(s) ? s : null,
        pin: tab === "connections" && connection && field ? { connection, field, module: params.get("module"), nonce: params.get("n") ?? "" } : null,
      };
    }
  }
}

export const route = ref<Route>(parse(window.location.hash));
window.addEventListener("hashchange", () => {
  route.value = parse(window.location.hash);
});

/** The main window's `?tab=…&section=…` is a one-time request (panel buttons, "Open in Query", "Show…" in Settings):
 *  once applied it leaves the URL. It stayed before, and a reload (right click → Reload) switched back to that tab –
 *  e.g. from Activity to Data (user 2026-12-02). Without it the next request for the same tab is a hash change again. */
export function consumeMainQuery() {
  if (route.value.name !== "main" || !window.location.hash.includes("?")) return;
  history.replaceState(history.state, "", `${window.location.pathname}${window.location.search}#/`);
  route.value = { name: "main", tab: null, section: null, pin: null };
}
