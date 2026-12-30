// Why a call did not run, in words (ADR 0087) – from what the app recorded, never guessed from the error text.
import type { IconName } from "../components/ui/Icon.vue";
import type { McpLogEntry } from "./api";

export interface Reason {
  icon: IconName;
  title: string;
  text: string;
  /** The button that belongs to it. */
  action?: "rule" | "review" | "askAgain" | "block";
}

export function reasonOf(e: McpLogEntry): Reason | null {
  const d = e.details ?? {};
  switch (e.status) {
    case "excluded":
      return e.kind === "database"
        ? {
            icon: "eyeOff",
            title: "Refused by a data rule",
            text: `${d.excluded ? `${d.excluded}. ` : ""}The assistant was only told that it is not available.`,
            action: "rule",
          }
        : {
            icon: "eyeOff",
            title: "Excluded for AI assistants",
            text: `${d.excluded ? `Reason: ${d.excluded}. ` : ""}The assistant was only told that it is not available.`,
            action: "review",
          };
    case "denied":
      if (e.kind === "config") {
        return d.outcome === "expired"
          ? { icon: "shield", title: "No answer", text: "The proposal waited 10 minutes for your decision. Nothing was changed." }
          : { icon: "shield", title: "You declined the change", text: "Nothing was changed." };
      }
      if (d.write === "denied") return { icon: "shield", title: "You did not allow this write call", text: "Nothing was sent." };
      if (d.refusal === "blocked") {
        return { icon: "lock", title: "The connection was blocked for AI assistants", text: "It was refused without asking you." };
      }
      if (d.refusal === "session") {
        return { icon: "shield", title: "You did not allow the access", text: "Your answer holds for this session of the assistant.", action: "askAgain" };
      }
      return { icon: "shield", title: "You did not allow the access", text: "The assistant may ask again with your next message, or after a minute.", action: "block" };
    case "rejected":
      return e.kind === "config"
        ? { icon: "shield", title: "The proposal was not valid", text: "It was refused without a dialog. Nothing was changed." }
        : { icon: "shield", title: "Refused by the read-only check", text: "Nothing was sent to the database." };
    case "cancelled":
      return { icon: "stop", title: "Stopped by you", text: "The assistant got “Cancelled by the user”." };
    default:
      return null;
  }
}
