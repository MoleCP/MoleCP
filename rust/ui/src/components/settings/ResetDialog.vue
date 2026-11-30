<script setup lang="ts">
// Settings → General → Reset (ADR 0039): lists what the level removes on this computer (with sizes), runs it and
// shows the outcome. "Clear Cache & Config" ends every connection, removes all data, settings, secrets and the
// entries in other programs' files, then MoleCP quits – the dialog says how to remove the app itself afterwards.
// No Return/Escape shortcut on the decision (rule from the askpass dialogs).
import { computed, onMounted, ref } from "vue";
import { api, type ResetLevel, type ResetPreview, type ResetResult } from "../../lib/api";
import Icon from "../ui/Icon.vue";
import Modal from "../ui/Modal.vue";
import CopyCommandButton from "./CopyCommandButton.vue";

const props = defineProps<{ level: ResetLevel }>();
const emit = defineEmits<{ close: [] }>();

const preview = ref<ResetPreview | null>(null);
const result = ref<ResetResult | null>(null);
const running = ref(false);
const error = ref<string | null>(null);
const all = computed(() => props.level === "all");
const total = computed(() => (preview.value?.steps ?? []).reduce((sum, s) => sum + s.bytes, 0));
const failed = computed(() => (result.value?.outcomes ?? []).filter((o) => o.error));
const sizeText = (n: number) => (n < 1024 ? `${n} B` : n < 1048576 ? `${(n / 1024).toFixed(1)} KB` : `${(n / 1048576).toFixed(1)} MB`);

onMounted(async () => {
  try {
    preview.value = await api.resetPreview(props.level);
  } catch (e) {
    error.value = String(e);
  }
});

async function run() {
  running.value = true;
  error.value = null;
  try {
    result.value = await api.resetRun(props.level);
  } catch (e) {
    error.value = String(e);
  } finally {
    running.value = false;
  }
}
</script>

<template>
  <Modal :title="all ? 'Clear Cache & Config' : 'Clear Cache'" :width="560" @close="emit('close')">
    <template v-if="!result">
      <p class="muted intro">
        <template v-if="all">
          Removes <b>everything MoleCP wrote on this computer</b>: your connections, settings, saved passwords and PINs, the
          data catalog, logs and its entries in other programs. Every tunnel, mount and terminal session ends; then MoleCP
          quits. This cannot be undone.
        </template>
        <template v-else>
          Removes what MoleCP rebuilds by itself. Your connections, settings and saved passwords stay; tunnels and mounts stay
          connected.
        </template>
      </p>
      <div v-if="!preview && !error" class="muted">Looking at what is there…</div>
      <div v-else-if="preview && !preview.steps.length" class="muted">Nothing to remove.</div>
      <div v-else-if="preview" class="steps">
        <div v-for="s in preview.steps" :key="s.title" class="step">
          <div class="row">
            <span class="ellipsis grow">{{ s.title }}</span>
            <span v-if="s.bytes" class="muted small num">{{ sizeText(s.bytes) }}</span>
          </div>
          <span class="muted small selectable detail">{{ s.detail }}</span>
        </div>
        <div v-if="total" class="row total muted small"><span class="grow">Together</span><span class="num">{{ sizeText(total) }}</span></div>
      </div>
      <template v-if="all && preview">
        <div v-for="m in preview.manual" :key="m.command" class="manual">
          <span class="small">{{ m.title }}</span>
          <div class="row"><code class="mono small selectable grow">{{ m.command }}</code><CopyCommandButton :command="m.command" /></div>
        </div>
        <div class="note small">
          <Icon name="warning" class="orange" />
          <span>
            Keep a copy of your connections first: Settings → Connections → <b>Export…</b> → Complete.
            <button class="link" @click="api.openSettings('connections', 'servers')">Open Connections</button>
          </span>
        </div>
        <div class="note small muted">
          <Icon name="trash" />
          <span>
            Not removed: the app itself, <code>~/.ssh/known_hosts</code>, the mount folder, a glossary file you chose elsewhere and
            files you exported. {{ preview.uninstall.text }}
            <code v-if="preview.uninstall.path" class="selectable">{{ preview.uninstall.path }}</code>
          </span>
        </div>
        <div v-if="preview.uninstall.command" class="row">
          <code class="mono small selectable grow">{{ preview.uninstall.command }}</code><CopyCommandButton :command="preview.uninstall.command" />
        </div>
      </template>
    </template>

    <template v-else>
      <div v-if="result.quitting" class="done">
        <Icon name="checkCircle" class="green" :size="20" />
        <div>
          <b>Everything was removed – MoleCP quits now.</b>
          <p class="muted small">{{ preview?.uninstall.text }} <code v-if="preview?.uninstall.path" class="selectable">{{ preview.uninstall.path }}</code></p>
          <div v-if="preview?.uninstall.command" class="row">
            <code class="mono small selectable grow">{{ preview.uninstall.command }}</code><CopyCommandButton :command="preview.uninstall.command" />
          </div>
        </div>
      </div>
      <div v-else-if="!failed.length" class="done">
        <Icon name="checkCircle" class="green" :size="20" />
        <b>Cache cleared.</b>
      </div>
      <div v-else class="steps">
        <p class="red">Not everything could be removed:</p>
        <div v-for="o in result.outcomes" :key="o.title" class="step">
          <div class="row">
            <Icon :name="o.error ? 'xCircle' : 'check'" :class="o.error ? 'red' : 'green'" />
            <span class="grow">{{ o.title }}</span>
          </div>
          <span v-if="o.error" class="small red selectable detail">{{ o.error }}</span>
        </div>
        <p v-if="all" class="muted small">Settings are no longer saved. Quit MoleCP and remove what is left by hand, or run
          <code>molecp-cli --reset all</code> once the app is closed.</p>
      </div>
    </template>
    <p v-if="error" class="red small">{{ error }}</p>

    <template #footer>
      <template v-if="!result">
        <button class="btn" :disabled="running" @click="emit('close')">Cancel</button>
        <button
          class="btn"
          :class="all ? 'danger' : 'primary'"
          :disabled="running || !preview || !preview.steps.length"
          @click="run"
        >
          {{ running ? (all ? "Ending connections…" : "Clearing…") : all ? "Remove Everything and Quit" : "Clear Cache" }}
        </button>
      </template>
      <button v-else-if="all && !result.quitting" class="btn danger" @click="api.resetQuit()">Quit MoleCP</button>
      <button v-else-if="!all" class="btn primary" @click="emit('close')">Done</button>
    </template>
  </Modal>
</template>

<style scoped>
.intro { margin: 0 0 10px; line-height: 1.45; }
.steps { display: flex; flex-direction: column; gap: 6px; margin-bottom: 10px; }
.step { display: flex; flex-direction: column; gap: 1px; padding: 5px 0; border-bottom: 1px solid var(--line, rgba(127, 127, 127, 0.2)); }
.detail { word-break: break-all; }
.row { display: flex; align-items: center; gap: 8px; }
.grow { flex: 1; min-width: 0; }
.num { font-variant-numeric: tabular-nums; }
.total { padding-top: 2px; }
.manual { display: flex; flex-direction: column; gap: 4px; margin: 6px 0; }
.note { display: flex; gap: 8px; align-items: flex-start; margin: 8px 0; line-height: 1.4; }
.done { display: flex; gap: 10px; align-items: flex-start; padding: 6px 0; }
.done p { margin: 4px 0; }
.selectable { user-select: text; }
</style>
