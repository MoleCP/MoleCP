<script setup lang="ts">
// A drop-down with a search field (user, 2026-12-08): typing narrows the list, `|` separates alternatives
// (`lib/search.ts`). Keyboard: ↑/↓ move, Return picks, Escape closes. `modelValue` = the chosen option's value.
import { computed, nextTick, onBeforeUnmount, ref } from "vue";
import { phraseQuery } from "../../lib/search";
import Icon from "./Icon.vue";

export interface SearchOption {
  value: string;
  label: string;
  /** grey text after the label ("forward · 48300") */
  detail?: string;
  /** group heading */
  group?: string;
}

const props = defineProps<{ modelValue: string | null; options: SearchOption[]; placeholder?: string; emptyLabel?: string }>();
const emit = defineEmits<{ "update:modelValue": [value: string | null] }>();

const open = ref(false);
const text = ref("");
const active = ref(0);
const root = ref<HTMLElement | null>(null);
const field = ref<HTMLInputElement | null>(null);

const current = computed(() => props.options.find((o) => o.value === props.modelValue) ?? null);
const shown = computed(() => {
  const q = phraseQuery(text.value);
  return props.options.filter((o) => q.matches(o.label, o.detail, o.group));
});

function show() {
  open.value = true;
  text.value = "";
  active.value = Math.max(0, shown.value.findIndex((o) => o.value === props.modelValue));
  void nextTick(() => field.value?.focus());
  document.addEventListener("mousedown", outside, true);
}
function hide() {
  open.value = false;
  document.removeEventListener("mousedown", outside, true);
}
function outside(e: MouseEvent) {
  if (root.value && !root.value.contains(e.target as Node)) hide();
}
onBeforeUnmount(hide);

function pick(value: string | null) {
  emit("update:modelValue", value);
  hide();
}
function key(e: KeyboardEvent) {
  if (e.key === "ArrowDown") {
    e.preventDefault();
    active.value = Math.min(shown.value.length - 1, active.value + 1);
  } else if (e.key === "ArrowUp") {
    e.preventDefault();
    active.value = Math.max(0, active.value - 1);
  } else if (e.key === "Enter") {
    e.preventDefault();
    const o = shown.value[active.value];
    if (o) pick(o.value);
  } else if (e.key === "Escape") {
    e.preventDefault();
    e.stopPropagation();
    hide();
  }
}
const headingBefore = (i: number) => {
  const g = shown.value[i]?.group;
  return g && (i === 0 || shown.value[i - 1]?.group !== g) ? g : null;
};
</script>

<template>
  <div ref="root" class="ss">
    <button type="button" class="ss-btn" :class="{ placeholder: !current }" @click="open ? hide() : show()">
      <span class="ellipsis">{{ current ? current.label : (emptyLabel ?? "None") }}</span>
      <span v-if="current?.detail" class="muted small ellipsis">{{ current.detail }}</span>
      <span class="spacer" />
      <Icon name="chevronRight" :size="10" class="chev" />
    </button>
    <div v-if="open" class="ss-pop">
      <label class="ss-search row">
        <Icon name="search" class="muted" :size="12" />
        <input ref="field" v-model="text" :placeholder="placeholder ?? 'Search – a|b finds either'" @input="active = 0" @keydown="key" />
      </label>
      <div class="ss-list">
        <button v-if="emptyLabel !== undefined && !text.trim()" type="button" class="ss-item" :class="{ sel: modelValue === null }" @click="pick(null)">
          <span class="muted">{{ emptyLabel }}</span>
        </button>
        <template v-for="(o, i) in shown" :key="o.value">
          <div v-if="headingBefore(i)" class="ss-group muted small">{{ headingBefore(i) }}</div>
          <button type="button" class="ss-item" :class="{ active: i === active, sel: o.value === modelValue }" @mouseenter="active = i" @click="pick(o.value)">
            <span class="ellipsis">{{ o.label }}</span>
            <span v-if="o.detail" class="muted small ellipsis">{{ o.detail }}</span>
          </button>
        </template>
        <div v-if="!shown.length" class="muted small ss-none">No match for “{{ text }}”</div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.ss { position: relative; width: 100%; }
.ss-btn {
  display: flex; align-items: center; gap: 6px; width: 100%; height: 24px; padding: 0 8px; text-align: left;
  border: 0.5px solid var(--button-line); border-radius: 6px; background: var(--field); color: var(--fg);
}
.ss-btn.placeholder > span:first-child { color: var(--muted); }
.chev { transform: rotate(90deg); color: var(--muted); }
.ss-pop {
  position: absolute; z-index: 950; top: 27px; left: 0; right: 0; background: var(--pane); border-radius: 8px;
  box-shadow: var(--shadow); padding: 6px; display: flex; flex-direction: column; gap: 4px;
}
.ss-search { gap: 6px; padding: 0 8px; height: 24px; border-radius: 6px; background: var(--field); border: 0.5px solid var(--line); }
.ss-search input { border: none; background: none; box-shadow: none; padding: 0; height: 22px; flex: 1; outline: none; }
.ss-list { max-height: 230px; overflow: auto; display: flex; flex-direction: column; }
.ss-group { padding: 6px 8px 2px; }
.ss-item { display: flex; align-items: baseline; gap: 8px; border: none; background: none; text-align: left; padding: 4px 8px; border-radius: 5px; color: var(--fg); }
.ss-item.active { background: var(--row-hover); }
.ss-item.sel { color: var(--accent); }
.ss-none { padding: 6px 8px; }
</style>
