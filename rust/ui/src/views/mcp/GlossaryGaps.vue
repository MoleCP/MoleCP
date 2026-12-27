<script setup lang="ts">
// AI Assistants → Glossary → "Asked, but not explained" (ADR 0084): words the assistants searched for without a term.
// Off by default – the start page says what is kept before anything is. Add as Alias / Add Term change the drafts of the
// edited glossary; nothing is written before Save.
// The rows wait for the glossary: a draft added before it is loaded would be replaced by it.
import { computed, onBeforeUnmount, onMounted, ref } from "vue";
import { agoText } from "../../lib/format";
import type { GlossaryEntry, GlossaryGap } from "../../lib/api-data";
import { dayChoices, openGaps, sortGaps, withAlias, type GapOrder } from "../../lib/glossaryGaps";
import { phraseQuery } from "../../lib/search";
import { useGlossaryGaps } from "../../stores/glossaryGaps";
import { titleOf, useGlossary } from "../../stores/mcpGlossary";
import DIcon from "../../components/data/DIcon.vue";
import DPopover from "../../components/data/DPopover.vue";
import { vDtip } from "../../components/data/tooltip";

const gaps = useGlossaryGaps();
const store = useGlossary();
const order = ref<GapOrder>("most");
const picking = ref<string | null>(null);
const filter = ref("");
const fold = ref<"once" | "ignored" | null>(null);
const switchingOff = ref(false);
/** The last change, to take back right here */
const note = ref<{ text: string; undo: () => void } | null>(null);

const now = ref(Date.now());
const timer = setInterval(() => (now.value = Date.now()), 60_000);
onMounted(() => void gaps.load());
onBeforeUnmount(() => clearInterval(timer));

const days = computed(() => gaps.state?.days ?? 30);
const open = computed(() => sortGaps(openGaps(gaps.state?.words ?? [], store.drafts), order.value));
const rows = computed(() => open.value.filter((w) => w.count > 1));
const once = computed(() => open.value.filter((w) => w.count === 1));
const ignored = computed(() => gaps.state?.ignored ?? []);
const shown = computed(() => (fold.value === "once" ? [...rows.value, ...once.value] : rows.value));
const picks = computed(() => {
  const query = phraseQuery(filter.value);
  return store.drafts.filter((d) => d.term.trim() && query.matches(d.term, d.aliases));
});
const daysText = (n: number) => (n === 1 ? "1 day" : `${n} days`);

/** The engine guesses over all glossary files; only a term of the edited one can take the alias here */
const guessOf = (word: GlossaryGap) => (word.guess ? store.drafts.find((d) => d.term.trim().toLowerCase() === word.guess?.trim().toLowerCase()) : undefined);
function foundText(word: GlossaryGap): string {
  if (!word.namedTables) return "No table with this name";
  return word.namedTables === 1 ? "1 table has it in its name" : `${word.namedTables} tables have it in their name`;
}

function pick(word: GlossaryGap) {
  filter.value = "";
  picking.value = picking.value === word.word ? null : word.word;
}
function addAlias(word: GlossaryGap, entry: GlossaryEntry) {
  const { id, aliases } = entry;
  entry.aliases = withAlias(aliases, word.word);
  const added = entry.aliases;
  picking.value = null;
  note.value = {
    text: `“${word.word}” is an alias of ${titleOf(entry)} – not saved yet`,
    undo: () => {
      const current = store.drafts.find((d) => d.id === id);
      if (current?.aliases === added) current.aliases = aliases;
    },
  };
}
function acceptGuess(word: GlossaryGap) {
  const entry = guessOf(word);
  if (entry) addAlias(word, entry);
}
function addTerm(word: GlossaryGap) {
  const id = store.addWord(word.word);
  gaps.origins[id] = word;
}
async function ignore(word: string) {
  await gaps.setIgnored(word, true);
  if (!gaps.error) note.value = { text: `“${word}” is ignored`, undo: () => void gaps.setIgnored(word, false) };
}
function undo() {
  note.value?.undo();
  note.value = null;
}
async function switchOff() {
  switchingOff.value = false;
  note.value = null;
  await gaps.setEnabled(false);
}
const setDays = (event: Event) => void gaps.setDays(Number((event.target as HTMLSelectElement).value));
</script>

<template>
  <div class="gaps">
    <div v-if="gaps.error" class="d-row gaps-note" role="alert">
      <span class="d-warn-text d-row"><DIcon name="warning" :size="12" /> {{ gaps.error }}</span>
      <button class="d-link" @click="gaps.clear()">Clear List</button>
    </div>

    <div v-if="gaps.state && !gaps.state.enabled" class="gaps-start">
      <h2>Find out which words are missing</h2>
      <p>
        MoleCP can note what your AI assistants search for when no glossary term explains a word. You then see here what to
        explain next. This is off until you switch it on.
      </p>
      <div class="gaps-kept">
        <div><b>Kept on this computer</b><span class="d-muted">The search text, time, assistant and the names of the tables it read next</span></div>
        <div><b>Never kept</b><span class="d-muted">Your chat, SQL statements, answers and rows</span></div>
      </div>
      <p class="d-muted">
        Search texts can contain personal data, for example a customer's name. Searches with an e-mail address, phone number, IBAN,
        card number or password are not kept. The list is never exported and AI assistants cannot read it. Switching it off removes it.
      </p>
      <div class="d-row" style="gap: 10px; flex-wrap: wrap">
        <label class="d-row">Keep for
          <select class="d-select" :value="days" aria-label="Days searches are kept" @change="setDays">
            <option v-for="d in dayChoices(days)" :key="d" :value="d">{{ daysText(d) }}</option>
          </select>
        </label>
        <button class="d-btn d-primary" @click="gaps.setEnabled(true)">Switch On</button>
      </div>
    </div>

    <template v-else-if="gaps.state && store.state">
      <div class="gaps-head">
        <div class="d-grow">
          <h2>Asked, but not explained</h2>
          <span class="d-muted">Your AI assistants searched for these words and no glossary term explains them.</span>
        </div>
        <div class="d-row" role="group" aria-label="Sort">
          <button class="d-btn" :class="{ 'gaps-on': order === 'most' }" :aria-pressed="order === 'most'" @click="order = 'most'">Most Asked</button>
          <button class="d-btn" :class="{ 'gaps-on': order === 'latest' }" :aria-pressed="order === 'latest'" @click="order = 'latest'">Latest</button>
        </div>
      </div>

      <div v-if="note" class="d-row gaps-note" role="status">
        <span>{{ note.text }}</span>
        <button class="d-link" @click="undo">Undo</button>
      </div>

      <div v-if="!shown.length" class="d-empty">
        <DIcon name="book" :size="34" />
        <h3>{{ gaps.state.words.length ? "Nothing asked repeatedly" : "No unexplained words" }}</h3>
        <p>A word appears here when an AI assistant searches for it and the glossary has no term for it.</p>
      </div>
      <div v-for="word in shown" :key="word.word.toLowerCase()" class="gaps-row" :aria-label="word.word" role="group">
        <span class="gaps-count d-num">{{ word.count }}×</span>
        <div class="d-grow gaps-text">
          <div><b>{{ word.word }}</b> <span class="d-muted d-caption">{{ agoText(word.at / 1000, now) }}{{ word.client ? `, ${word.client}` : "" }}</span></div>
          <span v-for="text in word.texts.slice(0, 1)" :key="text" v-dtip="word.texts.join('\n')" class="d-muted d-ellipsis">“{{ text }}”</span>
          <span class="d-caption" :class="word.namedTables ? 'd-muted' : 'd-warn-text'">{{ foundText(word) }}</span>
        </div>
        <div class="d-row gaps-actions">
          <button v-if="guessOf(word)" v-dtip="'Similar word, or the term with the table read most after this search'" class="d-btn gaps-guess" @click="acceptGuess(word)">
            <DIcon name="link" :size="11" /> Alias of {{ word.guess }}
          </button>
          <DPopover v-if="store.drafts.length" :open="picking === word.word" :width="300" align="right" @close="picking = null">
            <template #trigger>
              <button class="d-btn" :aria-expanded="picking === word.word" @click="pick(word)">{{ guessOf(word) ? "Other Term…" : "Add as Alias…" }}</button>
            </template>
            <div class="d-col" style="gap: 6px; max-height: 280px">
              <b>“{{ word.word }}” means the same as</b>
              <input v-model="filter" class="d-input" placeholder="Search terms" autofocus />
              <div class="d-col" style="overflow-y: auto; gap: 1px">
                <button v-for="entry in picks" :key="entry.id" class="g-pick" @click="addAlias(word, entry)">
                  <span>{{ titleOf(entry) }}</span>
                  <span class="d-muted d-caption d-ellipsis">{{ entry.aliases }}</span>
                </button>
                <span v-if="!picks.length" class="d-muted">No term matches.</span>
              </div>
            </div>
          </DPopover>
          <button class="d-btn d-primary" @click="addTerm(word)"><DIcon name="plus" :size="11" /> Add Term</button>
          <button v-dtip="'Ignore this word'" class="d-icon-btn" :aria-label="`Ignore ${word.word}`" @click="ignore(word.word)"><DIcon name="eye-off" /></button>
        </div>
      </div>

      <div class="d-row" style="gap: 16px">
        <button v-if="once.length" class="d-link" :aria-expanded="fold === 'once'" @click="fold = fold === 'once' ? null : 'once'">
          {{ fold === "once" ? "Hide words asked only once" : `Asked only once (${once.length})` }}
        </button>
        <button v-if="ignored.length" class="d-link" :aria-expanded="fold === 'ignored'" @click="fold = fold === 'ignored' ? null : 'ignored'">Ignored ({{ ignored.length }})</button>
      </div>
      <div v-if="fold === 'ignored' && ignored.length" class="d-row" style="flex-wrap: wrap">
        <span v-for="word in ignored" :key="word" class="g-chip">
          {{ word }}
          <button v-dtip="'Show it again'" class="g-chip-x" :aria-label="`Show ${word} again`" @click="gaps.setIgnored(word, false)"><DIcon name="x" :size="9" /></button>
        </span>
      </div>

      <div class="gaps-foot">
        <label class="d-row">Keep searches for
          <select v-dtip="'Fewer days remove older searches at once'" class="d-select" :value="days" aria-label="Days searches are kept" @change="setDays">
            <option v-for="d in dayChoices(days)" :key="d" :value="d">{{ daysText(d) }}</option>
          </select>
        </label>
        <span class="d-muted d-grow">Only on this computer – never exported, never shown to AI assistants. No answers or rows are kept.</span>
        <template v-if="switchingOff">
          <span class="d-warn-text d-row"><DIcon name="warning" :size="12" /> Removes the list and the ignored words.</span>
          <button class="d-btn" @click="switchOff">Switch Off and Remove</button>
          <button class="d-btn" @click="switchingOff = false">Cancel</button>
        </template>
        <template v-else>
          <button class="d-link" :disabled="!gaps.state.words.length" @click="gaps.clear()">Clear List</button>
          <button class="d-link" @click="switchingOff = true">Switch Off…</button>
        </template>
      </div>
    </template>
  </div>
</template>

<style scoped>
.gaps { padding: 14px 18px 24px; overflow-y: auto; display: flex; flex-direction: column; gap: 10px; flex: 1; min-height: 0; }
.gaps > * { flex: none; }
h2 { margin: 0 0 2px; font-size: 15px; }
p { margin: 0; line-height: 1.45; }
.gaps-start { max-width: 560px; margin: 28px auto; display: flex; flex-direction: column; gap: 14px; }
.gaps-kept { display: grid; grid-template-columns: 1fr 1fr; gap: 18px; padding: 12px 14px; border: 1px solid var(--d-line); border-radius: 9px; background: var(--d-bar); }
.gaps-kept > div { display: flex; flex-direction: column; gap: 3px; }
.gaps-head { display: flex; flex-wrap: wrap; align-items: flex-end; gap: 8px 16px; }
.gaps-on { background: var(--d-accent-soft); border-color: var(--d-accent); }
.gaps-note { gap: 10px; padding: 6px 10px; border-radius: 6px; background: var(--d-accent-soft); }
.gaps-row { display: flex; flex-wrap: wrap; align-items: center; gap: 6px 12px; padding: 8px 2px; border-bottom: 1px solid var(--d-line); }
.gaps-count { width: 38px; flex: none; text-align: right; font-size: 15px; font-weight: 600; }
.gaps-text { flex: 1 1 200px; display: flex; flex-direction: column; gap: 1px; }
.gaps-actions { flex: none; margin-left: auto; }
.gaps-actions .d-btn { display: inline-flex; align-items: center; gap: 4px; }
.gaps-guess { background: var(--d-accent-soft); border-color: var(--d-accent); }
.gaps-foot { display: flex; flex-wrap: wrap; align-items: center; gap: 6px 14px; margin-top: 6px; padding: 8px 12px; border-radius: 7px; background: var(--d-bar); }
.gaps-foot .d-grow { flex: 1 1 260px; }
</style>
