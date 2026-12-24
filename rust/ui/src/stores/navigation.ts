// Navigation inside the main window (ADR 0061): the sidebar's pages, and jumps between them – a connection's MCP /
// files / API module ↔ AI Assistants → Sources, both ways (the same server or folder is set up in both places, user's
// wish 2026-11-26). Other windows open the main window on a page with `api.openMainWindow(page, section)`; so does a
// page window (`#/page/<page>`) for every page but its own.
import { api, type MainPage, type SourcesSection } from "../lib/api";
import { useConnections } from "./connections";
import { useMcpCatalog } from "./mcpCatalog";
import { useSettings } from "./settings";

/** The page of a page window (`#/page/<page>`) – `null` in the main window. */
let windowPage: MainPage | null = null;
export function setWindowPage(page: MainPage): void {
  windowPage = page;
}

/** Shows a page of the main window (and a section of the Sources page). */
export function goTo(page: MainPage, section?: SourcesSection): void {
  const st = useSettings();
  if (windowPage !== null && page !== windowPage) {
    void api.openMainWindow(page, section);
    return;
  }
  if (section) st.setUi("mcpSection", section);
  if (windowPage === null) st.setUi("mainTab", page);
}

/** AI Assistants → Sources → Remote Servers, scrolled to the server with this endpoint key. */
export function showRemoteMcpServer(key: string): void {
  useMcpCatalog().remoteFocus = key;
  goTo("sources", "remote");
}

/** Connections → the database's module → Your settings → Login (ADR 0077). `source` = database source id. The main
 *  window does it itself; Data windows ask Rust, which opens the main window there. */
export function showDatabaseLogin(source: string): void {
  void api.openDatabaseLogin(source);
}

/** The Connections page with this saved connection selected. */
export function showConnection(name: string): void {
  useConnections().show(name);
  goTo("connections");
}
