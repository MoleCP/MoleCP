<script setup lang="ts">
// File browser window (#/browser/<id>[/sftp]): path bar, virtualized list, transfers with
// progress + cancel, rename / new folder / delete, drop from the OS file manager, drag to another file browser (copy, nothing downloaded while dragging).
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { api, type BrowserRef, type BrowserState } from "../lib/api";
import { listenFileDrop } from "../lib/backend";
import { showContextMenu } from "../lib/contextMenu";
import { plural } from "../lib/format";
import { fileManager, primaryMod, shortcut } from "../lib/platform";
import { onEvent, throttle } from "../stores/events";
import { useSettings } from "../stores/settings";
import FileTable, { type SortKey } from "../components/browser/FileTable.vue";
import NameModal from "../components/browser/NameModal.vue";
import type { MenuItem } from "../components/ui/MenuButton.vue";
import Icon from "../components/ui/Icon.vue";
import Modal from "../components/ui/Modal.vue";
import Spinner from "../components/ui/Spinner.vue";

const props = defineProps<{ server: string; sftp: boolean }>();
const ref_: BrowserRef = { server: props.server, sftp: props.sftp };
const st = useSettings();
st.start();

const state = ref<BrowserState | null>(null);
const error = ref<string | null>(null);
const pathText = ref("");
const selection = ref(new Set<string>());
const sort = ref<{ key: SortKey; asc: boolean }>({ key: "name", asc: true });
const prompt = ref<{ kind: "mkdir" } | { kind: "rename"; from: string } | null>(null);
const dropDir = ref<string | null>(null);
const dropping = ref(false);

const showHidden = computed({
  get: () => st.ui("sftpBrowserShowHidden") ?? false,
  set: (v: boolean) => st.setUi("sftpBrowserShowHidden", v),
});
const connected = computed(() => state.value?.state === "ready");
const visible = computed(() => {
  const list = (state.value?.entries ?? []).filter((f) => showHidden.value || !f.name.startsWith("."));
  const { key, asc } = sort.value;
  const dir = asc ? 1 : -1;
  return [...list].sort((a, b) => {
    // folders first, like the Finder's list with "Keep folders on top"
    if ((a.kind === "directory") !== (b.kind === "directory")) return a.kind === "directory" ? -1 : 1;
    if (key === "size") return ((a.size ?? 0) - (b.size ?? 0)) * dir;
    if (key === "modified") return ((a.modified ?? 0) - (b.modified ?? 0)) * dir;
    return a.name.localeCompare(b.name, undefined, { numeric: true, sensitivity: "base" }) * dir;
  });
});
const hiddenCount = computed(() => (state.value?.entries ?? []).filter((f) => f.name.startsWith(".")).length);
const itemCount = computed(() => {
  if (!connected.value || !state.value) return "";
  let text = plural(visible.value.length, "item");
  if (!showHidden.value && hiddenCount.value) text += ` · ${hiddenCount.value} hidden`;
  if (state.value.skippedNames) text += ` · ${state.value.skippedNames} with non-UTF-8 names not shown`;
  if (selection.value.size) text += ` · ${selection.value.size} selected`;
  return text;
});

async function load() {
  try {
    const s = await api.browserState(ref_);
    if (state.value?.path !== s.path) selection.value = new Set();
    state.value = s;
    if (document.activeElement?.id !== "path") pathText.value = s.path;
    document.title = `${s.serverId} – ${s.path || s.hostName}`;
    error.value = null;
  } catch (e) {
    error.value = String(e);
  }
}
const reload = throttle(() => void load(), 100);
const off = onEvent((e) => {
  if ((e.kind === "status" && e.server === props.server) || e.kind === "stateChanged") reload();
  if (e.kind === "progress" && e.id.startsWith(`browser:${props.server}`)) reload();
});

async function act(f: () => Promise<unknown>) {
  try {
    await f();
  } catch (e) {
    error.value = String(e);
  }
  reload();
}
const go = (path: string) => act(() => api.browserNavigate(ref_, path));
function open(name: string) {
  void act(() => api.browserOpen(ref_, name));
}
function setSort(key: SortKey) {
  sort.value = sort.value.key === key ? { key, asc: !sort.value.asc } : { key, asc: true };
}
function remotePath(name: string) {
  const base = state.value?.path ?? "";
  return base.endsWith("/") ? base + name : `${base}/${name}`;
}
function context(e: MouseEvent, names: string[]) {
  if (!connected.value) return;
  const items: MenuItem[] = [];
  if (!names.length) {
    items.push({ label: "New Folder…", action: () => (prompt.value = { kind: "mkdir" }) });
    items.push({ label: "Upload…", action: () => void act(() => api.browserUploadChoose(ref_)) });
    items.push({ label: "Copy Path", action: () => void api.copyText(state.value?.path ?? "") });
  } else {
    if (names.length === 1) items.push({ label: "Open", action: () => open(names[0]!) });
    items.push({ label: "Download…", action: () => void act(() => api.browserDownload(ref_, names)) });
    const targets = state.value?.copyTargets ?? [];
    if (targets.length) {
      for (const t of targets) items.push({ label: `Copy to ${t.label}`, action: () => void act(() => api.browserCopyTo(ref_, names, t)) });
    } else items.push({ label: "Copy to … (open another server's file browser first)", disabled: true });
    if (names.length === 1) items.push({ label: "Rename…", action: () => (prompt.value = { kind: "rename", from: names[0]! }) });
    items.push({ label: "Copy Path", action: () => void api.copyText(names.map(remotePath).join("\n")) });
    items.push({ divider: true });
    items.push({ label: "Delete…", danger: true, action: () => void doDelete(names) });
  }
  showContextMenu(e, items);
}
/** Drag to another file browser = copy there (Rust remembers the names; nothing is downloaded while dragging). */
function dragStart(names: string[]) {
  void api.browserDragBegin(ref_, names).catch(() => undefined);
}
function dragEnd() {
  void api.browserDragEnd().catch(() => undefined);
}
async function promptOk(name: string) {
  const p = prompt.value;
  prompt.value = null;
  if (!p) return;
  if (p.kind === "mkdir") await act(() => api.browserMkdir(ref_, name));
  else await act(() => api.browserRename(ref_, p.from, name));
}
/** Rust plans the delete (counts files in folders, links not followed) and asks with the counts – one dialog. */
async function doDelete(names: string[]) {
  await act(() => api.browserDelete(ref_, names));
}

function key(e: KeyboardEvent) {
  if (!primaryMod(e)) return;
  if (e.key === "ArrowUp") {
    e.preventDefault();
    if (connected.value && state.value?.path !== "/") void act(() => api.browserUp(ref_));
  } else if (e.key.toLowerCase() === "r") {
    e.preventDefault();
    if (connected.value) void act(() => api.browserRefresh(ref_));
  }
}

// Files dropped from the OS file manager: into the folder row under the pointer, else the current folder.
let unlistenDrop: (() => void) | null = null;
function dirAt(x: number, y: number): string | null {
  return document.elementFromPoint(x, y)?.closest("[data-dir]")?.getAttribute("data-dir") ?? null;
}
onMounted(async () => {
  window.addEventListener("keydown", key);
  await load();
  if (state.value?.state === "idle" && state.value.alreadyLoggedIn) void act(() => api.browserConnect(ref_));
  unlistenDrop = await listenFileDrop((e) => {
    if (!connected.value) return;
    if (e.type === "leave") ((dropping.value = false), (dropDir.value = null));
    else if (e.type === "over" || e.type === "enter") ((dropping.value = true), (dropDir.value = dirAt(e.x, e.y)));
    else if (e.type === "drop") {
      const dir = dirAt(e.x, e.y);
      dropping.value = false;
      dropDir.value = null;
      if (e.paths.length) void act(() => api.browserUploadPaths(ref_, e.paths, dir ?? undefined));
      else void act(() => api.browserDragDrop(ref_, dir ?? undefined)); // from another file browser (or nothing)
    }
  });
});
onBeforeUnmount(() => {
  off();
  unlistenDrop?.();
  window.removeEventListener("keydown", key);
});
watch(selection, (s) => void api.browserSetSelection(ref_, [...s]).catch(() => undefined));
</script>

<template>
  <div class="browser">
    <header class="row bar">
      <button class="icon-btn" :disabled="!connected || !state?.canGoBack" v-tip="'Back'" @click="act(() => api.browserBack(ref_))"><Icon name="chevronLeft" /></button>
      <button class="icon-btn" :disabled="!connected || state?.path === '/'" v-tip="`Enclosing folder (${shortcut('↑')})`" @click="act(() => api.browserUp(ref_))">
        <Icon name="arrowUp" />
      </button>
      <input
        id="path"
        v-model="pathText"
        class="path mono grow"
        :disabled="!connected"
        v-tip="'Remote folder – type a path (absolute, ~ or relative) and press Return'"
        @keydown.enter="go(pathText)"
      />
      <button class="icon-btn" :disabled="!connected" v-tip="`Refresh (${shortcut('r')})`" @click="act(() => api.browserRefresh(ref_))">
        <Spinner v-if="state?.loading" /><Icon v-else name="refresh" />
      </button>
      <span class="vdivider" />
      <button class="icon-btn" :disabled="!connected" v-tip="'New folder'" @click="prompt = { kind: 'mkdir' }"><Icon name="folderPlus" /></button>
      <button class="icon-btn" :disabled="!connected" v-tip="`Upload files or folders – or drop them from ${fileManager()}`" @click="act(() => api.browserUploadChoose(ref_))">
        <Icon name="upload" />
      </button>
      <button
        class="icon-btn"
        :disabled="!connected || !selection.size"
        v-tip="`Download the selected items to your Downloads folder. To copy them to another server, drag them to its file browser.`"
        @click="act(() => api.browserDownload(ref_, [...selection]))"
      ><Icon name="download" /></button>
      <button class="icon-btn" :class="{ grey: !showHidden }" v-tip="showHidden ? 'Hide hidden files' : 'Show hidden files'" @click="showHidden = !showHidden">
        <Icon :name="showHidden ? 'eye' : 'eyeOff'" />
      </button>
    </header>
    <div class="divider" />

    <div class="content" :class="{ dropping }">
      <div v-if="!state" class="center"><Spinner :size="18" /></div>
      <div v-else-if="state.state === 'idle'" class="center col">
        <Icon name="drive" :size="34" class="muted" />
        <strong class="big">{{ state.serverId }}</strong>
        <span class="muted">{{ state.user }}@{{ state.hostName }}</span>
        <span v-if="state.startPath" class="muted mono small">{{ state.startPath }}</span>
        <button class="btn primary large" @click="act(() => api.browserConnect(ref_))">Connect</button>
        <span class="muted small note">{{
          state.alreadyLoggedIn
            ? "Already logged in – opens right away."
            : "Logs in with your key (PIN / touch). The login ends when you close the file browser, unless a terminal is using it."
        }}</span>
      </div>
      <div v-else-if="state.state === 'connecting'" class="center col">
        <Spinner :size="18" />
        <span class="muted">{{ state.message ?? "Connecting…" }}</span>
      </div>
      <div v-else-if="state.state === 'disconnected'" class="center col">
        <Icon name="xCircle" :size="34" class="muted" />
        <span class="selectable note">{{ state.message }}</span>
        <button class="btn" @click="act(() => api.browserConnect(ref_))">Reconnect</button>
      </div>
      <template v-else>
        <FileTable
          :entries="visible"
          :selection="selection"
          :sort="sort"
          :drop-dir="dropDir"
          @select="selection = $event"
          @open="open"
          @sort="setSort"
          @context="context"
          @drag-start="dragStart"
          @drag-end="dragEnd"
        />
        <div v-if="!visible.length && !state.loading" class="overlay muted">
          {{ state.entries.length ? "Only hidden files" : "Empty folder – drop files here to upload" }}
        </div>
      </template>
    </div>

    <div class="divider" />
    <footer class="row bar">
      <template v-if="state?.transfer">
        <div class="col grow">
          <span class="small ellipsis">{{ state.transfer.title }}</span>
          <span v-if="state.transfer.detail" class="small muted ellipsis">{{ state.transfer.detail }}</span>
        </div>
        <progress v-if="state.transfer.fraction !== null" :value="state.transfer.fraction" max="1" class="progress" />
        <Spinner v-else />
        <button class="link" @click="act(() => api.browserCancel(ref_))">Cancel</button>
      </template>
      <template v-else-if="error || state?.notice">
        <Icon :name="error || state?.notice?.failed ? 'xOctagon' : 'checkCircle'" :class="error || state?.notice?.failed ? 'red' : 'green'" />
        <span class="small grow selectable two" :class="{ red: error || state?.notice?.failed }">{{ error ?? state?.notice?.text }}</span>
        <button v-if="!error && state?.notice?.revealable" class="link" @click="act(() => api.browserReveal(ref_))">Show in {{ fileManager() }}</button>
        <button class="icon-btn grey" v-tip="'Dismiss'" @click="error ? (error = null) : act(() => api.browserDismissMessage(ref_))"><Icon name="x" /></button>
      </template>
      <span v-else class="small muted">{{ itemCount }}</span>
    </footer>

    <NameModal
      v-if="prompt"
      :title="prompt.kind === 'mkdir' ? 'New Folder' : 'Rename'"
      :message="prompt.kind === 'mkdir' ? `In ${state?.path ?? ''}` : `New name for “${prompt.from}”`"
      :value="prompt.kind === 'mkdir' ? 'untitled folder' : prompt.from"
      :button="prompt.kind === 'mkdir' ? 'Create' : 'Rename'"
      @ok="promptOk"
      @cancel="prompt = null"
    />
  </div>
</template>

<style scoped>
.browser { display: flex; flex-direction: column; height: 100vh; background: var(--bg); }
.bar { padding: 6px 10px; gap: 4px; flex: none; }
footer.bar { height: 40px; gap: 8px; }
.path { height: 24px; }
.content { flex: 1; min-height: 0; position: relative; display: flex; flex-direction: column; }
.content > :first-child { flex: 1; min-height: 0; }
.content.dropping { box-shadow: inset 0 0 0 2px var(--accent); }
.center { display: flex; align-items: center; justify-content: center; gap: 8px; text-align: center; padding: 20px; }
.big { font-size: 15px; }
.large { height: 28px; padding: 0 18px; font-size: 13px; }
.note { max-width: 460px; }
.overlay { position: absolute; inset: 24px 0 0; display: flex; align-items: center; justify-content: center; pointer-events: none; }
.progress { width: 160px; accent-color: var(--accent); }
.two { display: -webkit-box; -webkit-line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden; }
</style>
