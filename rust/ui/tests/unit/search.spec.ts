import { expect, test } from "@playwright/test";
import { phraseQuery, wordsQuery } from "../../src/lib/search";

// Twin of the cases in rust/crates/core/src/search.rs – both sides must find the same.
test("| separates alternatives, empty ones do not count", () => {
  const q = phraseQuery("ar|az");
  expect(["bar", "BAZ", "foo"].map((t) => q.matches(t))).toEqual([true, true, false]);
  expect(phraseQuery("| ar |").matches("foo")).toBe(false);
  expect(phraseQuery(" | ").empty).toBe(true);
  expect(phraseQuery("").matches("anything")).toBe(true);
});

test("phrase = one substring, words = every word in any field", () => {
  expect(phraseQuery("shop db").matches("db shop")).toBe(false);
  expect(wordsQuery("db shop").matches("shop-replica", "db1")).toBe(true);
  expect(wordsQuery("db nope").matches("shop", "db1", null, undefined)).toBe(false);
});
