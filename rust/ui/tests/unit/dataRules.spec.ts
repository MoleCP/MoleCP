import { expect, test } from "@playwright/test";
import { columnOf, inEveryTable, ruleTable, suggestedRule } from "../../src/lib/dataRules";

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
