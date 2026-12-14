<script setup lang="ts">
// Dialog window (#/dialog/<id>): askpass passphrase / PIN / password / one-time code, host key, touch notice,
// MCP approval, overwrite. Decisions have no Return/Escape shortcut – the dialog pops up while the user types
// elsewhere (Return would accept, Escape interrupts Claude Code). Only inside the secret field Return submits.
// A typed secret goes to Rust once and is cleared here right after.
import { computed, nextTick, onBeforeUnmount, onMounted, ref } from "vue";
import { api, type Dialog, type DialogAnswer } from "../lib/api";
import { closeCurrentWindow, setCurrentWindowSize } from "../lib/backend";
import logoUrl from "../assets/logo.svg";
import { storeName } from "../lib/platform";
import { onEvent } from "../stores/events";
import Icon, { type IconName } from "../components/ui/Icon.vue";
import Spinner from "../components/ui/Spinner.vue";
import PasswordInput from "../components/ui/PasswordInput.vue";
import ConfigChangeDialog from "../components/mcp/ConfigChangeDialog.vue";

const props = defineProps<{ id: number }>();
const dialog = ref<Dialog | null>(null);
const loaded = ref(false);
const value = ref("");
const remember = ref(true);
const sending = ref(false);
const field = ref<{ focus(): void } | null>(null);
const root = ref<HTMLElement | null>(null);

/** The window opens at 440 × 230 and fits its content afterwards – a short question left a big empty area (Linux
 *  unlock dialog, 2026-11-25), a long message was cut off or needed scrolling. A proposed configuration change
 *  (ADR 0065) shows a diff: 560 wide (the backend opens it at that width) and taller. */
const width = () => (dialog.value?.kind === "configChange" ? 560 : 440);
const MIN_HEIGHT = 120;
const maxHeight = () => (dialog.value?.kind === "configChange" ? 760 : 640);

/** Height the content needs at the current width: the body with its natural height plus the buttons. Measuring the
 *  root with `height: auto` collapsed the flex body – the MCP approval measured 155 instead of 204 and lost its last
 *  lines (2026-11-27). */
function contentHeight(el: HTMLElement): number {
  const body = el.querySelector<HTMLElement>(".body");
  const buttons = el.querySelector<HTMLElement>(".buttons");
  if (!body) return el.scrollHeight;
  const previous = body.style.flex;
  body.style.flex = "none";
  const height = body.getBoundingClientRect().height + (buttons?.getBoundingClientRect().height ?? 0);
  body.style.flex = previous;
  return Math.ceil(height);
}

/** Sizes the window to its content. The size a window gets is checked in the window itself (`innerHeight`) and the
 *  difference asked for again: on macOS the size went to the frame (a title bar too short), and the inner size read
 *  right after the change was still the old one, so a correction based on it never happened. */
async function sizeToContent(extra = 0) {
  await nextTick();
  const el = root.value;
  if (!el) return;
  // +2: a body one pixel too short scrolls – with "always show scroll bars" the bar narrows the text, it wraps into
  // more lines and the last one was cut off (touch notice, 2026-11-27)
  const target = Math.min(Math.max(contentHeight(el) + 2 + extra, MIN_HEIGHT), maxHeight());
  let request = target;
  for (let attempt = 0; attempt < 3; attempt++) {
    const missing = target - window.innerHeight;
    if (Math.abs(missing) <= 1) break;
    if (attempt > 0) request += missing;
    const before = window.innerHeight;
    await setCurrentWindowSize(width(), request).catch(() => undefined);
    await resized(before);
  }
  // still overflowing (fonts, late layout): measure once more with what is missing
  const body = el.querySelector<HTMLElement>(".body");
  if (body && extra === 0 && target < maxHeight() && body.scrollHeight > body.clientHeight + 1) {
    await sizeToContent(body.scrollHeight - body.clientHeight);
  }
}

/** Runs one fit at a time – a dialog event and the first load can ask at once. */
let fitting: Promise<void> = Promise.resolve();
function fit(): Promise<void> {
  fitting = fitting.then(() => sizeToContent(), () => sizeToContent());
  return fitting;
}

/** Waits until the window's height changed (at most 500 ms, when the size stays the same) plus one frame for the
 *  layout. */
function resized(before: number): Promise<void> {
  return new Promise((resolve) => {
    const done = () => {
      window.removeEventListener("resize", check);
      clearTimeout(timer);
      requestAnimationFrame(() => resolve());
    };
    const check = () => {
      if (window.innerHeight !== before) done();
    };
    const timer = setTimeout(done, 500);
    window.addEventListener("resize", check);
  });
}

async function load() {
  try {
    dialog.value = await api.dialogGet(props.id);
  } catch {
    dialog.value = null;
  }
  loaded.value = true;
  await nextTick();
  field.value?.focus();
  await fit();
}
const off = onEvent((e) => {
  // a touch notice ends when the key was touched; an answered request disappears → close
  if (e.kind === "touch" || (e.kind === "dialog" && e.id === props.id)) void load().then(() => {
    if (!dialog.value) void closeCurrentWindow();
  });
});
onMounted(load);
onBeforeUnmount(off);

/** OK / Return in the secret field: an empty field with a saved value keeps the saved value (never sent to the UI). */
function submitSecret() {
  const d = dialog.value;
  if (!d || d.kind !== "secret") return;
  const keep = d.canRemember && remember.value;
  void answer(d.prefilled && value.value === "" ? { kind: "keep", remember: keep } : { kind: "secret", value: value.value, remember: keep });
}

/** The unlock password (ADR 0059): Return in the field or "Unlock". An empty field sends nothing. */
function submitUnlock() {
  if (value.value === "") return;
  void answer({ kind: "secret", value: value.value, remember: false });
}

async function answer(a: DialogAnswer) {
  if (sending.value) return;
  sending.value = true;
  try {
    await api.dialogAnswer(props.id, a);
  } finally {
    value.value = ""; // never keep the secret in the web view
    sending.value = false;
  }
  await closeCurrentWindow();
}

/** Refuse (the connection is refused either way) and lead to the pin in Connections (ADR 0050). */
async function showPin(host: string) {
  await api.openHostKeyPin({ host }).catch(() => undefined);
  await answer({ kind: "reject" });
}

const icon = computed<IconName>(() => {
  const d = dialog.value;
  if (!d) return "lock";
  switch (d.kind) {
    case "secret": return d.secretKind === "password" ? "person" : "key";
    case "code": return "key";
    case "hostKey": case "hostKeyMismatch": case "overwrite": return "warning";
    case "touch": return "hand";
    case "mcpApproval": return "database";
    case "mcpWrite": return "warning";
    case "mcpLogin": return "person";
    case "fileAccess": return "folder";
    case "logAccess": return "log";
    case "fileSummaries": return "log";
    default: return "lock";
  }
});
const critical = computed(() => dialog.value?.kind === "hostKeyMismatch");
const title = computed(() => {
  const d = dialog.value;
  if (!d) return "MoleCP";
  switch (d.kind) {
    case "secret": case "code": case "notice": return d.title;
    case "hostKey": return "Unknown host key";
    case "hostKeyMismatch": return "Host key does not match";
    case "touch": return "Touch your security key";
    case "mcpApproval": return "Allow database connection?";
    case "mcpWrite": return "Allow a write action?";
    case "mcpLogin": return "Log in to the MCP server?";
    case "fileAccess": return "Allow file access?";
    case "logAccess": return "Allow log access?";
    case "fileSummaries": return d.first ? "Store AI summaries of files?" : "Allow AI summaries in this session?";
    case "overwrite": return `“${d.name}” already exists ${d.location}.`;
    case "confirm": return "MoleCP";
    case "unlockPassword": return d.confirmOnly ? "Confirm with your unlock password" : "Unlock saved values";
  }
  return "MoleCP";
});
</script>

<template>
  <div ref="root" class="dlg" :class="{ critical }">
    <div v-if="!loaded" class="center"><Spinner /></div>
    <template v-else-if="!dialog">
      <div class="body">
        <Icon name="checkCircle" :size="30" class="muted" />
        <div class="col grow"><strong>Nothing to answer</strong><span class="muted">This request has already been answered or has expired.</span></div>
      </div>
      <div class="buttons"><button class="btn" @click="closeCurrentWindow()">Close</button></div>
    </template>
    <ConfigChangeDialog v-else-if="dialog.kind === 'configChange'" :dialog="dialog" :sending="sending" @answer="answer" @resize="fit" />
    <template v-else>
      <div class="body">
        <img v-if="dialog.kind === 'confirm' && dialog.icon === 'app'" :src="logoUrl" alt="" class="app-logo" />
        <Icon v-else :name="icon" :size="30" :class="critical ? 'red' : dialog.kind === 'hostKey' || dialog.kind === 'overwrite' ? 'orange' : 'accent'" />
        <div class="col grow text">
          <strong class="title">{{ title }}</strong>

          <!-- passphrase / PIN / password -->
          <template v-if="dialog.kind === 'secret'">
            <span v-if="dialog.headline" class="headline">{{ dialog.headline }}</span>
            <span class="msg selectable">{{ dialog.message }}</span>
            <PasswordInput
              ref="field"
              v-model="value"
              autocomplete="off"
              class="secret"
              :disabled="sending"
              :placeholder="dialog.prefilled ? 'Saved – leave empty to use it' : ''"
              @keydown.enter.prevent="submitSecret"
            />
            <label v-if="dialog.canRemember" class="check"><input v-model="remember" type="checkbox" /> Remember in {{ storeName() }}</label>
          </template>

          <!-- one-time code: visible input, never saved -->
          <template v-else-if="dialog.kind === 'code'">
            <span v-if="dialog.headline" class="headline">{{ dialog.headline }}</span>
            <span class="msg selectable">{{ dialog.message }}</span>
            <input ref="field" v-model="value" type="text" autocomplete="one-time-code" class="secret" @keydown.enter.prevent="answer({ kind: 'code', value: value.trim() })" />
          </template>

          <template v-else-if="dialog.kind === 'hostKey'">
            <span class="msg selectable">{{ dialog.message.replace(" (yes/no/[fingerprint])", "") }}</span>
          </template>

          <template v-else-if="dialog.kind === 'hostKeyMismatch'">
            <span class="msg selectable">The host key of {{ dialog.host }} does not match the one pinned in its connection, so the connection was refused.
              Someone may be intercepting it. If the server's key really changed, update the host key in Connections.</span>
            <span class="mono small selectable">Server: {{ dialog.fingerprint ?? "?" }}</span>
            <span class="mono small selectable pre">Expected: {{ dialog.expected.join("\n") }}</span>
          </template>

          <template v-else-if="dialog.kind === 'touch'">
            <span v-if="dialog.headline" class="headline">{{ dialog.headline }}</span>
            <span class="msg muted selectable">{{ dialog.text }}</span>
          </template>

          <template v-else-if="dialog.kind === 'mcpApproval'">
            <span class="msg">{{ dialog.requester ? `“${dialog.requester}”` : "An MCP client" }} wants to connect to {{ dialog.server }} ({{ dialog.group }})
              for read-only database queries.</span>
            <span class="msg">After that, you log in as usual.</span>
            <span v-if="dialog.note" class="msg orange">{{ dialog.note }}</span>
            <span v-else-if="dialog.notInConnect" class="msg orange">{{ dialog.server }} is not selected in the Connect tab, so you may not have access to it.</span>
          </template>

          <template v-else-if="dialog.kind === 'mcpWrite'">
            <span v-if="dialog.api" class="msg">{{ dialog.requester ? `“${dialog.requester}”` : "An MCP client" }} wants to call <b>{{ dialog.tool }}</b> of the API {{ dialog.server }}.</span>
            <span v-else class="msg">{{ dialog.requester ? `“${dialog.requester}”` : "An MCP client" }} wants to run <b>{{ dialog.tool }}</b> on the remote MCP server {{ dialog.server }}.</span>
            <span class="msg orange">You marked this {{ dialog.api ? "operation" : "tool" }} as writing, so it may change data.</span>
            <pre class="args selectable">{{ dialog.arguments }}</pre>
          </template>

          <template v-else-if="dialog.kind === 'mcpLogin'">
            <span class="msg">{{ dialog.requester ? `“${dialog.requester}”` : "An MCP client" }} wants to use <b>{{ dialog.server }}</b>, but you are not logged in.</span>
            <span class="msg">“Log in…” opens the login page in your browser. The request continues once you are logged in.</span>
          </template>

          <template v-else-if="dialog.kind === 'fileAccess'">
            <span class="msg">{{ dialog.requester ? `“${dialog.requester}”` : "An MCP client" }} wants to list folders and read files in <b>{{ dialog.source }}</b>. Nothing is changed.</span>
            <span class="msg">Remote folders log in like the file browser, possibly with your security key. You can end access in AI Assistants → Sources → File Sources.</span>
            <span v-if="dialog.note" class="msg orange">{{ dialog.note }}</span>
          </template>

          <template v-else-if="dialog.kind === 'logAccess'">
            <span class="msg">{{ dialog.requester ? `“${dialog.requester}”` : "An MCP client" }} wants to evaluate the server log <b>{{ dialog.source }}</b> – filtered and counted on the server where possible. Nothing is changed.</span>
            <span class="msg">Logs can contain personal data (addresses, user names). MoleCP logs in with the connection, possibly with your security key; access ends with “End Access” in AI Assistants → Sources → Logs, a network change or when MoleCP quits.</span>
            <span v-if="dialog.note" class="msg orange">{{ dialog.note }}</span>
          </template>

          <template v-else-if="dialog.kind === 'fileSummaries'">
            <span class="msg">{{ dialog.requester ? `“${dialog.requester}”` : "An MCP client" }} wants to save a short summary of a file in <b>{{ dialog.source }}</b> to your file catalog (kept only on this computer and tied to this version of the file).</span>
            <span class="msg orange">Summaries must not contain personal or confidential data (GDPR). The assistant is instructed accordingly, and summaries with email addresses, IBANs, phone numbers or secrets are rejected – but this is no guarantee.</span>
            <span v-if="dialog.first" class="msg muted">You only decide once. You can change this later in AI Assistants → Sources → File Sources, where you can also clear the summaries at any time.</span>
          </template>

          <template v-else-if="dialog.kind === 'overwrite'">
            <span class="msg">Replace it with the one you are copying?</span>
          </template>

          <template v-else-if="dialog.kind === 'confirm'">
            <span class="msg selectable">{{ dialog.message }}</span>
          </template>

          <template v-else-if="dialog.kind === 'notice'">
            <span class="msg selectable">{{ dialog.message }}</span>
          </template>

          <!-- unlock password (ADR 0059): account + current-password so a password manager can match and fill it -->
          <template v-else-if="dialog.kind === 'unlockPassword'">
            <span v-if="dialog.context" class="headline">{{ dialog.context }}</span>
            <span class="msg">{{ dialog.confirmOnly
              ? "Type your MoleCP unlock password to continue."
              : "Your saved passwords, passphrases and PINs are encrypted. Type your MoleCP unlock password to use them." }}</span>
            <form class="unlock-form" autocomplete="on" @submit.prevent="submitUnlock">
              <label class="field-label">Account <input type="text" name="username" autocomplete="username" value="MoleCP unlock" readonly tabindex="-1" class="secret account" /></label>
              <label class="field-label">Unlock password
                <PasswordInput
                  ref="field"
                  v-model="value"
                  name="password"
                  autocomplete="current-password"
                  class="secret"
                  :class="{ wrong: dialog.wrong }"
                  :disabled="sending"
                  @keydown.enter.prevent="submitUnlock"
                />
              </label>
            </form>
            <span v-if="dialog.wrong" class="msg red">This password does not open your saved values. Nothing was changed – try again.</span>
            <span v-if="!dialog.confirmOnly" class="links">
              <button v-if="dialog.keychain" class="link" :disabled="sending" @click="answer({ kind: 'choice', value: 'keychain' })">Use {{ storeName() }} instead</button>
              <button class="link" :disabled="sending" @click="answer({ kind: 'choice', value: 'without' })">Continue without saved values</button>
            </span>
          </template>
        </div>
      </div>

      <div class="buttons">
        <template v-if="dialog.kind === 'secret'">
          <button class="btn" :disabled="sending" @click="answer({ kind: 'cancel' })">Cancel</button>
          <button class="btn primary" :disabled="sending" @click="submitSecret">OK</button>
        </template>
        <template v-else-if="dialog.kind === 'code'">
          <button class="btn" @click="answer({ kind: 'cancel' })">Cancel</button>
          <button class="btn primary" @click="answer({ kind: 'code', value: value.trim() })">OK</button>
        </template>
        <template v-else-if="dialog.kind === 'hostKey'">
          <button class="btn" @click="answer({ kind: 'reject' })">Reject</button>
          <button class="btn" @click="answer({ kind: 'accept' })">Accept</button>
        </template>
        <template v-else-if="dialog.kind === 'hostKeyMismatch'">
          <button
            class="btn"
            v-tip="'Refuses the connection and opens the connection with its pinned host key in Settings'"
            @click="showPin(dialog.host)"
          >Show Pinned Key…</button>
          <button class="btn" @click="answer({ kind: 'reject' })">Reject</button>
        </template>
        <template v-else-if="dialog.kind === 'touch'">
          <button class="btn" v-tip="'Cancel this login so the security key stops waiting'" @click="answer({ kind: 'cancel' })">Cancel</button>
        </template>
        <template v-else-if="dialog.kind === 'mcpApproval'">
          <button class="btn" @click="answer({ kind: 'deny' })">Don't Allow</button>
          <button class="btn" @click="answer({ kind: 'allow' })">Connect</button>
        </template>
        <template v-else-if="dialog.kind === 'mcpWrite'">
          <button class="btn" @click="answer({ kind: 'deny' })">Don't Allow</button>
          <button class="btn" @click="answer({ kind: 'allow' })">Allow Once</button>
        </template>
        <template v-else-if="dialog.kind === 'mcpLogin'">
          <button class="btn" @click="answer({ kind: 'deny' })">Not Now</button>
          <button class="btn" @click="answer({ kind: 'allow' })"><Icon name="person" :size="12" />Log in…</button>
        </template>
        <template v-else-if="dialog.kind === 'fileAccess' || dialog.kind === 'logAccess'">
          <button class="btn" @click="answer({ kind: 'deny' })">Don't Allow</button>
          <button class="btn" @click="answer({ kind: 'allow' })"><Icon name="lockOpen" :size="12" />Allow Access</button>
        </template>
        <template v-else-if="dialog.kind === 'fileSummaries' && dialog.first">
          <button class="btn" @click="answer({ kind: 'choice', value: 'never' })">Never</button>
          <button class="btn" @click="answer({ kind: 'choice', value: 'session' })">Ask Each Session</button>
          <button class="btn" @click="answer({ kind: 'choice', value: 'always' })">Yes</button>
        </template>
        <template v-else-if="dialog.kind === 'fileSummaries'">
          <button class="btn" @click="answer({ kind: 'deny' })">Not Now</button>
          <button class="btn" @click="answer({ kind: 'allow' })">Allow This Session</button>
        </template>
        <template v-else-if="dialog.kind === 'overwrite'">
          <button class="btn" @click="answer({ kind: 'overwrite', decision: 'cancel' })">Cancel</button>
          <button class="btn" @click="answer({ kind: 'overwrite', decision: 'replaceAll' })">Replace All</button>
          <button class="btn" @click="answer({ kind: 'overwrite', decision: 'skip' })">Skip</button>
          <button class="btn" @click="answer({ kind: 'overwrite', decision: 'replace' })">Replace</button>
        </template>
        <template v-else-if="dialog.kind === 'unlockPassword'">
          <button class="btn" :disabled="sending" @click="answer({ kind: 'cancel' })">Cancel</button>
          <button class="btn primary" :disabled="sending || value === ''" @click="submitUnlock"><Icon name="lockOpen" :size="12" />{{ dialog.confirmOnly ? "Confirm" : "Unlock" }}</button>
        </template>
        <template v-else-if="dialog.kind === 'confirm'">
          <button class="btn" @click="answer({ kind: 'reject' })">No</button>
          <button class="btn" @click="answer({ kind: 'accept' })">Yes</button>
        </template>
        <template v-else>
          <button class="btn" @click="answer({ kind: 'ok' })">OK</button>
        </template>
      </div>
    </template>
  </div>
</template>

<style scoped>
.dlg { height: 100vh; display: flex; flex-direction: column; background: var(--pane); }
.app-logo { width: 44px; height: 44px; flex: none; object-fit: contain; }
.dlg.critical { box-shadow: inset 0 3px 0 var(--red); }
.center { flex: 1; display: flex; align-items: center; justify-content: center; }
.body { flex: 1; display: flex; gap: 14px; padding: 18px 18px 8px; min-height: 0; overflow: hidden auto; scrollbar-gutter: stable; }
/* fingerprints and key paths are one long word – wrap them anywhere instead of widening the column */
.text { gap: 6px; min-width: 0; overflow-wrap: anywhere; }
.title { font-size: 13.5px; }
.headline { font-weight: 600; }
.msg { white-space: pre-line; word-break: break-word; }
.pre { white-space: pre-line; }
.secret { width: 100%; height: 24px; margin-top: 4px; }
/* PasswordInput: the class goes to its inner input, which this scoped style reaches only through :deep */
.text :deep(input.secret) { width: 100%; height: 24px; }
.text :deep(.password-input) { margin-top: 4px; }
.accent { color: var(--accent); }
.unlock-form { display: flex; flex-direction: column; gap: 6px; margin-top: 2px; }
.field-label { display: flex; flex-direction: column; gap: 2px; font-size: 11.5px; color: var(--muted); }
.account { color: var(--muted); }
.secret.wrong, .text :deep(input.secret.wrong) { border-color: var(--red); }
.red { color: var(--red); }
.links { display: flex; flex-wrap: wrap; gap: 4px 14px; margin-top: 2px; }
.buttons { display: flex; justify-content: flex-end; gap: 8px; padding: 10px 18px 16px; flex: none; }
.buttons .btn { min-width: 72px; justify-content: center; }
.args { max-height: 160px; overflow: auto; font-size: 11px; background: var(--row-hover); padding: 6px; border-radius: 6px; white-space: pre-wrap; }
</style>
