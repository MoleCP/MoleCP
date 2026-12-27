// "Asked, but not explained" (ADR 0084): pure helpers of the list. The engine leaves out what the saved glossaries
// explain; unsaved changes of the edited one are only known here.
import type { GlossaryEntry, GlossaryGap } from "./api-data";

type Terms = Pick<GlossaryEntry, "term" | "aliases">[];

/** Rows still open with the unsaved terms: a word disappears once a term or alias has it (like `gaps::explains`). */
export function openGaps(words: GlossaryGap[], drafts: Terms): GlossaryGap[] {
  const names = drafts.map((d) => `${d.term}\n${d.aliases}`.toLowerCase());
  return words.filter((w) => !names.some((n) => n.includes(w.word.toLowerCase())));
}

export type GapOrder = "most" | "latest";

export function sortGaps(words: GlossaryGap[], order: GapOrder): GlossaryGap[] {
  return [...words].sort((a, b) => (order === "most" ? b.count - a.count || b.at - a.at : b.at - a.at));
}

/** The aliases of a term with one more. */
export function withAlias(aliases: string, word: string): string {
  const list = aliases.split(",").map((a) => a.trim()).filter(Boolean);
  return list.some((a) => a.toLowerCase() === word.toLowerCase()) ? aliases : [...list, word].join(", ");
}

/** Day choices of the select; an own value from the settings file stays selectable. */
export function dayChoices(days: number): number[] {
  const choices = [7, 14, 30, 90, 365];
  return choices.includes(days) ? choices : [...choices, days].sort((a, b) => a - b);
}
