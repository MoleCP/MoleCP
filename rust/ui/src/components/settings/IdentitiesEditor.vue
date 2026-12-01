<script setup lang="ts">
// SSH identities (ADR 0030) as a compact list: name, default badge, login summary and how many servers use it.
// Adding/editing happens in IdentityModal, the server list (by group) in IdentityUsageModal.
// Every change sends the whole list (applied immediately).
import { computed, ref } from "vue";
import type { IdentityStatus, SshIdentity } from "../../lib/api";
import { useSettings } from "../../stores/settings";
import Icon from "../ui/Icon.vue";
import IdentityModal from "./IdentityModal.vue";
import IdentityUsageModal from "./IdentityUsageModal.vue";

const st = useSettings();
const identities = computed<IdentityStatus[]>(() => st.status?.identities ?? []);
const defaultId = computed(() => identities.value.find((i) => i.isDefault)?.id ?? "");

/** null = closed, "new" = add, else the edited identity's id. */
const editing = ref<string | null>(null);
const usageOf = ref<IdentityStatus | null>(null);
const edited = computed(() => identities.value.find((i) => i.id === editing.value) ?? null);

const plain = (i: SshIdentity): SshIdentity => ({ id: i.id, name: i.name, user: i.user, auth: i.auth, key: i.key, addToAgent: i.addToAgent });

function summary(i: IdentityStatus): string {
  const user = i.user.trim() || "local user";
  if (i.auth === "password") return `${user} · password`;
  return `${user} · ${i.key.trim() || "ssh's default keys"}${i.addToAgent && !i.securityKey ? " · ssh-agent" : ""}`;
}

function persist(list: SshIdentity[], defaultIdentity: string) {
  void st.patch({ sshIdentities: list, defaultIdentity });
}

function save(identity: SshIdentity, makeDefault: boolean) {
  const list = identities.value.map(plain);
  const index = list.findIndex((i) => i.id === identity.id);
  if (index >= 0) list[index] = identity;
  else list.push(identity);
  persist(list, makeDefault || !defaultId.value ? identity.id : defaultId.value);
  editing.value = null;
}

function remove() {
  const id = editing.value;
  const list = identities.value.map(plain).filter((i) => i.id !== id);
  // the last one may go too: no identity = ssh's own user name and default keys
  persist(list, defaultId.value === id ? (list[0]?.id ?? "") : defaultId.value);
  editing.value = null;
}
</script>

<template>
  <div class="identities">
    <div class="list">
      <div v-if="!identities.length" class="item muted small">No identity – ssh uses your local user name and its default keys.</div>
      <div v-for="i in identities" :key="i.id" class="item" @dblclick="editing = i.id">
        <Icon :name="i.auth === 'password' ? 'lock' : 'key'" class="kind" />
        <div class="text">
          <div class="title">
            <span class="name">{{ i.name || i.user || "Identity" }}</span>
            <span v-if="i.isDefault" class="badge" v-tip="'Used by servers that have neither their own login in the connection nor a personal identity'">Default</span>
            <Icon v-if="i.keyWarning" name="warning" class="orange" v-tip="`${i.key}: ${i.keyWarning}`" />
          </div>
          <div class="muted small sub">{{ summary(i) }}</div>
        </div>
        <button class="link usage" v-tip="i.usedBy.length ? 'Show the servers' : 'Not used by any server'" @click="usageOf = i">
          {{ i.usedBy.length }} {{ i.usedBy.length === 1 ? "server" : "servers" }}
        </button>
        <button class="link" @click="editing = i.id">Edit</button>
      </div>
    </div>
    <div class="actions">
      <button class="link" @click="editing = 'new'"><Icon name="plus" /> Add Identity</button>
      <span class="muted small">To assign one to a connection: Settings → Connections → connection → Personal settings.</span>
    </div>
  </div>

  <IdentityModal
    v-if="editing"
    :identity="edited ? plain(edited) : null"
    :is-default="!!edited?.isDefault"
    :only="!!edited && identities.length === 1"
    :used-count="edited?.usedBy.length ?? 0"
    :security-key="!!edited?.securityKey"
    :keys="st.status?.availableKeys ?? []"
    :taken-names="identities.filter((i) => i.id !== editing).map((i) => i.name)"
    @close="editing = null"
    @save="save"
    @remove="remove"
  />
  <IdentityUsageModal v-if="usageOf" :identity="usageOf" @close="usageOf = null" />
</template>

<style scoped>
.identities { display: flex; flex-direction: column; gap: 8px; width: 100%; max-width: 560px; }
.list { border: 1px solid var(--line); border-radius: 8px; background: var(--field); overflow: hidden; }
.item { display: flex; align-items: center; gap: 10px; padding: 7px 10px; }
.item + .item { border-top: 1px solid var(--line); }
.item:hover { background: var(--row-hover); }
.kind { color: var(--muted); flex: none; }
.text { flex: 1; min-width: 0; }
.title { display: flex; align-items: center; gap: 6px; }
.name { font-weight: 500; }
.sub { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.badge { font-size: 10.5px; padding: 1px 6px; border-radius: 9px; background: var(--accent-soft); color: var(--accent); }
.usage { min-width: 64px; text-align: right; }
.actions { display: flex; align-items: center; gap: 10px; }
</style>
