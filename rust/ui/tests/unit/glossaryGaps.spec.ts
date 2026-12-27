import { expect, test } from "@playwright/test";
import type { GlossaryGap } from "../../src/lib/api-data";
import { dayChoices, openGaps, sortGaps, withAlias } from "../../src/lib/glossaryGaps";

const gap = (word: string, count: number, at: number): GlossaryGap => ({ word, count, at, client: null, texts: [], namedTables: 0, tables: [], guess: null });

test("unsaved terms and aliases explain a word", () => {
  const words = [gap("Churn", 3, 1), gap("MRR", 2, 2)];
  expect(openGaps(words, [{ term: "Cancellation", aliases: "churn rate" }]).map((w) => w.word)).toEqual(["MRR"]);
  expect(openGaps(words, [{ term: "", aliases: "" }])).toHaveLength(2);
});

test("order", () => {
  const words = [gap("a", 1, 9), gap("b", 5, 1), gap("c", 5, 3)];
  expect(sortGaps(words, "most").map((w) => w.word)).toEqual(["c", "b", "a"]);
  expect(sortGaps(words, "latest").map((w) => w.word)).toEqual(["a", "c", "b"]);
});

test("an alias is added once", () => {
  expect(withAlias("", "churn")).toBe("churn");
  expect(withAlias("OP, offen", "Mahnung")).toBe("OP, offen, Mahnung");
  expect(withAlias("OP, mahnung", "Mahnung")).toBe("OP, mahnung");
});

test("an own number of days stays selectable", () => {
  expect(dayChoices(30)).toEqual([7, 14, 30, 90, 365]);
  expect(dayChoices(60)).toEqual([7, 14, 30, 60, 90, 365]);
});
