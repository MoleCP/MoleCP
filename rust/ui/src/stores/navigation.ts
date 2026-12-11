// Navigation inside the main window (ADR 0061): the sidebar's pages, and jumps between them – a connection's MCP /
// files / API module ↔ AI Assistants → Sources, both ways (the same server or folder is set up in both places, user's
// wish 2026-11-26). Other windows open the main window on a page with `api.openMainWindow(page, section)`.
import type { MainPage, SourcesSection } from "../lib/api";
import { useConnections } from "./connections";
import { useMcpCatalog } from "./mcpCatalog";
import { useSettings } from "./settings";

/** Shows a page of the main window (and a section of the Sources page). */
export function goTo(page: MainPage, section?: SourcesSection): void {
  const st = useSettings();
  if (section) st.setUi("mcpSection", section);
  st.setUi("mainTab", page);
}

/** AI Assistants → Sources → Remote Servers, scrolled to the server with this endpoint key. */
export function showRemoteMcpServer(key: string): void {
  useMcpCatalog().remoteFocus = key;
  goTo("sources", "remote");
}

/** The Connections page with this saved connection selected. */
export function showConnection(name: string): void {
  useConnections().show(name);
  goTo("connections");
}
