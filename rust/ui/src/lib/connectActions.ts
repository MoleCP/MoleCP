// What the parts of the Connect page ask the page to show – sheets, the log, the details pane. Provided once by
// ConnectTab, so chips, rows, "Running now" and the details pane need no chain of events (ADR 0072).
import { inject, type InjectionKey } from "vue";
import type { LogChannel } from "./api";

export interface ConnectActions {
  log: (server: string, channel: LogChannel) => void;
  /** Sheet "Local port of …" (module index). */
  port: (server: string, index: number) => void;
  /** The login window of a database module (index), ADR 0077. */
  login: (server: string, index: number) => void;
  /** Sheet "User and Mount Point". */
  mountSettings: (server: string) => void;
  /** Shows the connection in the details pane (opens it). */
  details: (server: string) => void;
  /** Click on a row: shows the connection's details, a second click on the same one hides them. */
  toggleDetails: (server: string) => void;
}

export const connectActionsKey: InjectionKey<ConnectActions> = Symbol("connectActions");

export function useConnectActions(): ConnectActions {
  const actions = inject(connectActionsKey);
  if (!actions) throw new Error("Connect parts need the Connect page around them");
  return actions;
}
