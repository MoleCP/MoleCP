// "Asked, but not explained" on the Glossary page (ADR 0084): words AI assistants searched for that no glossary term
// explains. Shared by the page and the sidebar badge; the engine announces changes (`glossary-gaps-changed`).
import { defineStore } from "pinia";
import { computed, ref } from "vue";
import { errorText, mcpApi, onDataEvent, type GlossaryGap, type GlossaryGaps } from "../lib/api-data";
import { useSettings } from "./settings";

export const useGlossaryGaps = defineStore("glossary-gaps", () => {
  const st = useSettings();
  const state = ref<GlossaryGaps | null>(null);
  const error = ref<string | null>(null);
  /** The page shows the list instead of a term */
  const open = ref(false);
  /** New terms made from a word (entry id → word): the form shows how it was asked until the glossary is saved */
  const origins = ref<Record<string, GlossaryGap>>({});
  let started = false;
  let latest = 0;

  /** Asked more than once – a single search is often only a typo or a one-off */
  const repeated = computed(() => (state.value?.words ?? []).filter((w) => w.count > 1));

  function start() {
    if (started) return;
    started = true;
    onDataEvent("glossary-gaps-changed", () => void load());
    onDataEvent("glossary-file-changed", () => void load());
    void load();
  }
  async function load() {
    const call = ++latest;
    try {
      const next = await mcpApi.glossaryGaps();
      if (call !== latest) return;
      state.value = next;
      error.value = null;
    } catch (e) {
      if (call === latest) error.value = errorText(e);
    }
  }
  async function act(run: () => Promise<unknown>) {
    try {
      await run();
      await load();
    } catch (e) {
      error.value = errorText(e);
    }
  }
  const setIgnored = (word: string, ignored: boolean) => act(() => mcpApi.glossaryGapIgnore(word, ignored));
  const clear = () => act(() => mcpApi.glossaryGapsClear());
  const setEnabled = (on: boolean) => act(() => st.patch({ glossaryGaps: on }));
  const setDays = (days: number) => act(() => st.patch({ glossaryGapDays: days }));

  return { state, error, open, origins, repeated, start, load, setIgnored, clear, setEnabled, setDays };
});
