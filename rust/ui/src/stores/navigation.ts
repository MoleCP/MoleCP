// Jumps between the main window's tabs: Connections tab (MCP module) ↔ MCP tab → Remote Servers, both ways – the
// same MCP server is set up in both places (user's wish, 2026-11-26).
import { useConnections } from "./connections";
import { useMcpCatalog } from "./mcpCatalog";
import { useSettings } from "./settings";

/** MCP tab → Remote Servers, scrolled to the server with this endpoint key. */
export function showRemoteMcpServer(key: string): void {
  const mcp = useMcpCatalog();
  mcp.section = "remote";
  mcp.remoteFocus = key;
  useSettings().setUi("mainTab", "mcp");
}

/** Connections tab with this saved connection selected. */
export function showConnection(name: string): void {
  useConnections().show(name);
  useSettings().setUi("mainTab", "servers");
}
