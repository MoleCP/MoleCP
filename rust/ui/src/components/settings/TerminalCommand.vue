<script setup lang="ts">
// A command to paste into a terminal, shown like one (dark block, "$" prompt) with a copy button inside and an "Open
// Terminal" link below that opens an empty terminal window – the app never runs the command itself (Requirements,
// user 2026-12-02). Remarks belong outside the block, so nothing in it looks like part of the command.
import { ref } from "vue";
import { api } from "../../lib/api";
import Icon from "../ui/Icon.vue";

const props = defineProps<{ command: string }>();
const emit = defineEmits<{ error: [message: string] }>();
const copied = ref(false);
let timer: number | undefined;
async function copy() {
  await api.copyText(props.command);
  copied.value = true;
  window.clearTimeout(timer);
  timer = window.setTimeout(() => (copied.value = false), 1500);
}
async function openTerminal() {
  try {
    await api.requirementTerminal();
  } catch (e) {
    emit("error", String(e));
  }
}
</script>

<template>
  <div class="term-wrap">
    <div class="term">
      <code class="selectable"><span class="prompt" aria-hidden="true">$ </span>{{ command }}</code>
      <button class="term-copy" v-tip="copied ? 'Copied' : 'Copy the command'" :aria-label="copied ? 'Copied' : 'Copy the command'" @click="copy">
        <Icon :name="copied ? 'check' : 'copy'" :size="13" />
      </button>
    </div>
    <button class="link row" v-tip="'Opens an empty terminal window – paste the command there (it may ask for your password)'" @click="openTerminal">
      <Icon name="terminal" :size="13" />Open Terminal
    </button>
  </div>
</template>

<style scoped>
.term-wrap { display: flex; flex-direction: column; align-items: flex-start; gap: 4px; max-width: 560px; }
/* a terminal looks the same in light and dark mode */
.term {
  position: relative; align-self: stretch; padding: 7px 34px 7px 10px; border-radius: 6px;
  background: #1c1c1e; color: #e8e8ea; border: 1px solid #000;
}
.term code { font-family: var(--mono); font-size: 11.5px; white-space: pre-wrap; word-break: break-all; }
.prompt { color: #8e8e93; user-select: none; }
.term-copy {
  position: absolute; top: 4px; right: 4px; display: inline-flex; padding: 3px; border: none; border-radius: 4px;
  background: none; color: #a1a1a6;
}
.term-copy:hover { background: rgba(255, 255, 255, 0.12); color: #fff; }
.link { gap: 4px; padding: 0; border: none; background: none; color: var(--accent); font-size: 12px; }
.link:hover { text-decoration: underline; }
</style>
