<script setup lang="ts">
// What's new window (#/update – plan 2026-12-update-notice, ADR 0057 addendum): the release notes of every version
// newer than this build and "Download Update". At app start it appears unfocused while the user may be typing
// elsewhere – so no Return/Escape shortcuts on its buttons. The notes come from the release page (untrusted): Rust
// hands over plain blocks, rendered here with text interpolation only – never v-html.
import { computed, onMounted, ref } from "vue";
import { api, type NoteBlock } from "../lib/api";
import { closeCurrentWindow } from "../lib/backend";
import { useAppUpdate } from "../lib/appUpdate";
import logoUrl from "../assets/logo.svg";
import Icon from "../components/ui/Icon.vue";
import TerminalCommand from "../components/settings/TerminalCommand.vue";

const update = useAppUpdate();
const available = computed(() => update.value?.available ?? null);
/** "Don't show update notices in a popup" – the inverse of the setting `updatePopup`. */
const hidePopup = ref(false);
const error = ref<string | null>(null);

onMounted(() => {
  void api
    .updatePopup()
    .then((on) => {
      hidePopup.value = !on;
    })
    .catch(() => undefined);
});

const newer = computed(() => {
  const n = available.value?.notes.length ?? 0;
  return n > 1 ? ` – ${n} newer versions` : "";
});

async function setHidePopup(hide: boolean) {
  hidePopup.value = hide;
  error.value = null;
  try {
    await api.setUpdatePopup(!hide);
  } catch (e) {
    hidePopup.value = !hide;
    error.value = String(e);
  }
}

async function open(target: "download" | "release") {
  error.value = null;
  try {
    await api.openUpdate(target);
  } catch (e) {
    error.value = String(e);
  }
}

/** Indent of a list item by its depth (0–3). */
function indent(block: NoteBlock): string {
  return `${block.depth * 16}px`;
}
</script>

<template>
  <div class="upd">
    <div class="head">
      <img :src="logoUrl" alt="" />
      <div class="col">
        <template v-if="available">
          <span class="headline">MoleCP {{ available.version }} is available</span>
          <span class="muted">You have {{ update?.current }}{{ newer }}. What's new:</span>
        </template>
        <template v-else>
          <span class="headline">MoleCP is up to date</span>
          <span class="muted">You have {{ update?.current ?? "the newest version" }}.</span>
        </template>
      </div>
    </div>

    <div v-if="available" class="notes selectable">
      <div v-for="rel in available.notes" :key="rel.version" class="rel">
        <h3>
          MoleCP {{ rel.version }}
          <span v-if="rel.published" class="muted">published {{ rel.published }}</span>
        </h3>
        <template v-for="(block, i) in rel.blocks" :key="i">
          <h4 v-if="block.kind === 'heading'">
            <template v-for="(s, j) in block.spans" :key="j">
              <code v-if="s.kind === 'code'">{{ s.text }}</code><template v-else>{{ s.text }}</template>
            </template>
          </h4>
          <div v-else :class="block.kind === 'item' ? 'item' : 'para'" :style="block.kind === 'item' ? { marginLeft: indent(block) } : undefined">
            <template v-for="(s, j) in block.spans" :key="j">
              <strong v-if="s.kind === 'bold'">{{ s.text }}</strong>
              <code v-else-if="s.kind === 'code'">{{ s.text }}</code>
              <template v-else>{{ s.text }}</template>
            </template>
          </div>
        </template>
        <div v-if="!rel.blocks.length" class="muted">No notes for this version – see the release page.</div>
      </div>
      <div v-if="!available.notes.length" class="muted">No release notes – see the release page.</div>
    </div>

    <div v-if="available" class="hint">
      <template v-if="available.fileName">
        Your browser downloads <strong>{{ available.fileName }}</strong>. {{ available.installHint }}
      </template>
      <TerminalCommand v-if="available.fileName && available.quarantineCommand" :command="available.quarantineCommand" @error="error = $event" />
      <template v-else>This release has no file for this computer – the release page lists every file.</template>
    </div>

    <div class="bottom">
      <label class="check">
        <input type="checkbox" :checked="hidePopup" @change="setHidePopup(($event.target as HTMLInputElement).checked)" />
        Don't show update notices in a popup
      </label>
    </div>
    <div v-if="error" class="error red">{{ error }}</div>
    <div class="bottom buttons">
      <button v-if="available?.fileName" class="link icon-link" v-tip="'The release page on GitHub'" @click="open('release')">
        <Icon name="openExternal" :size="12" />Release Notes
      </button>
      <span class="spacer"></span>
      <button class="btn" @click="closeCurrentWindow()">Close</button>
      <button
        v-if="available?.fileName"
        class="btn primary"
        v-tip="available.fileName"
        @click="open('download')"
      >
        <Icon name="download" :size="12" />Download Update
      </button>
      <button v-else-if="available" class="btn primary" @click="open('release')">
        <Icon name="openExternal" :size="12" />Open Release Page
      </button>
    </div>
  </div>
</template>

<style scoped>
.upd { height: 100vh; display: flex; flex-direction: column; background: var(--pane); }
.head { display: flex; gap: 12px; padding: 16px 18px 12px; align-items: center; flex: none; }
.head img { width: 44px; height: 44px; flex: none; }
.headline { font-weight: 600; font-size: 14px; }
.notes {
  flex: 1 1 auto; min-height: 0; overflow: auto; margin: 0 18px; padding: 10px 12px; background: var(--bg);
  border: 0.5px solid var(--line-strong); border-radius: 7px;
}
.notes h3 { margin: 0 0 6px; font-size: 12.5px; display: flex; align-items: baseline; gap: 6px; }
.notes h3 .muted { font-weight: 400; font-size: 11.5px; }
.notes h4 { margin: 8px 0 3px; font-size: 12px; }
.notes .item { position: relative; padding-left: 14px; margin: 2px 0; }
.notes .item::before { content: "•"; position: absolute; left: 3px; }
.notes .para { margin: 4px 0; }
.notes code { font-family: var(--mono); font-size: 11.5px; background: var(--row-hover); padding: 0 3px; border-radius: 3px; }
.notes .rel + .rel { margin-top: 12px; padding-top: 10px; border-top: 0.5px solid var(--line); }
.hint { margin: 10px 18px 0; font-size: 11.5px; color: var(--muted); flex: none; }
.bottom { display: flex; align-items: center; gap: 8px; padding: 12px 18px 0; flex: none; }
.bottom.buttons { padding: 12px 18px 16px; }
.bottom .btn { min-width: 72px; justify-content: center; }
.icon-link { display: inline-flex; align-items: center; gap: 3px; }
.error { margin: 6px 18px 0; font-size: 11.5px; flex: none; }
</style>
