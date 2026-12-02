<script setup lang="ts">
// SQL with token colors for one line of text (footer): the same lang-sql parser and classes as the editor.
import { computed } from "vue";
import { sql as sqlLanguage, MySQL, PostgreSQL } from "@codemirror/lang-sql";
import { classHighlighter, highlightTree } from "@lezer/highlight";
import { isNoSql, type Engine } from "../../lib/api-data";

const props = defineProps<{ sql: string; engine: Engine }>();
const mysql = sqlLanguage({ dialect: MySQL });
const postgres = sqlLanguage({ dialect: PostgreSQL });

const parts = computed(() => {
  const text = props.sql.replace(/\s*\n\s*/g, " ").slice(0, 4000);
  // MongoDB requests / Redis commands (ADR 0054): no SQL colors
  if (isNoSql(props.engine)) return [{ text, cls: "" }];
  const language = (props.engine === "postgresql" ? postgres : mysql).language;
  const tree = language.parser.parse(text);
  const out: { text: string; cls: string }[] = [];
  let pos = 0;
  highlightTree(tree, classHighlighter, (from, to, classes) => {
    if (from > pos) out.push({ text: text.slice(pos, from), cls: "" });
    out.push({ text: text.slice(from, to), cls: classes });
    pos = to;
  });
  if (pos < text.length) out.push({ text: text.slice(pos), cls: "" });
  return out;
});
</script>

<template>
  <span class="d-sqltext"><span v-for="(part, i) in parts" :key="i" :class="part.cls">{{ part.text }}</span></span>
</template>

<style>
.d-sqltext {
  font-family: var(--d-mono);
  font-size: 11px;
  color: var(--d-muted);
  white-space: pre;
}
</style>
