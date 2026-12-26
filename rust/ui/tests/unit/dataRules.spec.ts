import { expect, test } from "@playwright/test";
import { canExcludeColumn, canExcludeTable, columnOf, inEveryTable, isRule, onlyHere, ruleTable, suggestedRule } from "../../src/lib/dataRules";

test("PostgreSQL catalogs put the database first, rules do not", () => {
  expect(ruleTable("app.shop.customers", "postgresql")).toBe("shop.customers");
  expect(ruleTable("shop.customers", "postgresql")).toBe("shop.customers");
  expect(ruleTable("shop.customers", "mysql")).toBe("shop.customers");
});

test("a column is excluded in every table first, very common names only here", () => {
  expect(suggestedRule("shop.customers", "email")).toBe("*.*.email");
  expect(suggestedRule("shop.customers", "Name")).toBe("shop.customers.Name");
  expect(inEveryTable("iban")).toBe("*.*.iban");
  expect(columnOf("app.shop.customers.email")).toBe("email");
});

test("Redis: key patterns without the database, hash fields with an arrow", () => {
  expect(ruleTable("db0.user:*", "redis")).toBe("user:*");
  expect(suggestedRule("user:*", "password", "redis")).toBe("*->password");
  expect(suggestedRule("user:*", "name", "redis")).toBe("user:*->name");
  expect(inEveryTable("a.b", "redis")).toBe("*->a.b");
  expect(columnOf("user:*->a.b")).toBe("a.b");
  // everything = ai: off, and key, type or value are no hash fields
  expect(canExcludeTable("*", "redis")).toBe(false);
  expect(canExcludeColumn("string", "redis")).toBe(false);
  expect(canExcludeColumn("hash field", "redis")).toBe(true);
});

test("a nested column of ClickHouse goes by its own name", () => {
  expect(suggestedRule("shop.people", "contact.email", "clickhouse")).toBe("*.*.email");
  expect(onlyHere("shop.people", "contact.email", "clickhouse")).toBe("shop.people.email");
});

test("MongoDB: a nested field goes by its name, a rule has at most three parts", () => {
  expect(suggestedRule("shop.reviews", "author.email", "mongodb")).toBe("*.*.email");
  expect(isRule("shop.fs.files", "mongodb")).toBe(true);
  expect(isRule(onlyHere("shop.fs.files", "filename", "mongodb"), "mongodb")).toBe(false);
  expect(isRule("a.b.c.d", "redis")).toBe(true);
});
