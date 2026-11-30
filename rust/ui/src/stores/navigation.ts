// Jumps inside the Settings window: Settings → Connections (MCP module) ↔ Settings → MCP → Remote Servers / File
// Sources, both ways – the same MCP server or folder is set up in both places (user's wish, 2026-11-26; both are
// Settings tabs since 2026-11-30, ADR 0045).
import { useConnections } from "./connections";
import { useMcpCatalog } from "./mcpCatalog";
import { useSettings } from "./settings";

/** Settings → MCP → Remote Servers, scrolled to the server with this endpoint key. */
export function showRemoteMcpServer(key: string): void {
  useMcpCatalog().remoteFocus = key;
  const st = useSettings();
  st.setUi("mcpSection", "remote");
  st.setUi("settingsTab", "mcp");
}

/** Settings → Connections with this saved connection selected. */
export function showConnection(name: string): void {
  useConnections().show(name);
  const st = useSettings();
  st.setUi("serversSection", "servers");
  st.setUi("settingsTab", "connections");
}
