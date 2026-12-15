// Index hints of the WHERE filter and the Query editor (`data_index_hints`, logic in `molecp_sql::index_use`): asked a
// moment after the text stops changing, only from structures the engine already read – `refresh(true)` (after a query
// ran) lets it read the missing ones of the statement's tables.
import { computed, onBeforeUnmount, ref, watch } from "vue";
import { dataApi, isNoSql, type Engine, type IndexHint, type IndexHintSet } from "../../lib/api-data";

export interface IndexHintRequest {
  serverId: string;
  engine: Engine;
  text: string;
  /** The text is a WHERE condition on `contextTable` (Data pane) */
  filter: boolean;
  database: string | null;
  contextTable: string | null;
}

const DELAY_MS = 400;

export function useIndexHints(request: () => IndexHintRequest | null, alsoWhen: () => unknown = () => null) {
  const hints = ref<IndexHintSet | null>(null);
  let timer: number | undefined;
  let sequence = 0;

  async function ask(load: boolean) {
    window.clearTimeout(timer);
    const r = request();
    const n = ++sequence;
    if (!r || isNoSql(r.engine) || !r.text.trim()) {
      hints.value = r ? { text: r.text, hints: [] } : null;
      return;
    }
    let list: IndexHint[] = [];
    try {
      list = await dataApi.indexHints({ serverId: r.serverId, text: r.text, filter: r.filter, load, database: r.database, contextTable: r.contextTable });
    } catch {
      /* hints are optional */
    }
    if (n === sequence) hints.value = { text: r.text, hints: list };
  }

  watch(
    () => [request(), alsoWhen()],
    () => {
      window.clearTimeout(timer);
      timer = window.setTimeout(() => void ask(false), DELAY_MS);
    },
    { deep: true, immediate: true },
  );
  onBeforeUnmount(() => window.clearTimeout(timer));

  /** The hints of the text shown now (an answer for an older text counts as none) */
  const current = computed(() => {
    const r = request();
    return hints.value && r && hints.value.text === r.text ? hints.value.hints : [];
  });
  return { hints, current, refresh: (load: boolean) => ask(load) };
}

/** Text of the warning chip next to the field. */
export function hintLabel(list: IndexHint[]): string {
  const first = list[0];
  if (!first) return "";
  if (list.length > 1) return `${list.length} index warnings`;
  return first.kind === "function" || first.kind === "leadingWildcard" ? `Index unused: ${first.column}` : `No index: ${first.column}`;
}

/** Tooltip of the chip: every message once. */
export function hintTip(list: IndexHint[]): string {
  return [...new Set(list.map((h) => h.message))].join("\n\n");
}
