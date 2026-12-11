<script setup lang="ts">
// Database settings in two parts (ADR 0061): `logins` (Settings → Logins & Keychain) – the personal database logins (ADR 0019 – name, user, default database; the password only in the
// secret store) with the databases that use them; `tools` (Settings → Tools) – the database clients. Assigning a login to a database happens
// in Connections, in the database module ("Your settings", ADR 0035), one per MySQL/PostgreSQL module (ADR 0031).
import { computed, ref } from "vue";
import type { DatabaseLogin } from "../../lib/api";
import { sourceTitle } from "../../lib/format";
import { storeName } from "../../lib/platform";
import { useSettings } from "../../stores/settings";
import DatabaseLoginModal from "../servers/DatabaseLoginModal.vue";
import Icon from "../ui/Icon.vue";
import SettingsRow from "./SettingsRow.vue";
import ToolPathField from "./ToolPathField.vue";

defineProps<{ part: "logins" | "tools" }>();
const st = useSettings();
const s = computed(() => st.settings);
const status = computed(() => st.status);

/** null = closed, "new" = add, else the edited login. */
const editing = ref<DatabaseLogin | "new" | null>(null);

function usedBy(login: DatabaseLogin): string[] {
  return Object.entries(s.value?.databaseLoginAssignments ?? {})
    .filter(([, id]) => id === login.id)
    .map(([source]) => sourceTitle(source));
}

function close() {
  editing.value = null;
  void st.load();
}
</script>

<template>
  <template v-if="s && status && part === 'logins'">
    <SettingsRow label="Database logins">
      <div class="logins">
        <div v-if="s.databaseLogins.length" class="list">
          <div v-for="l in s.databaseLogins" :key="l.id" class="item" @dblclick="editing = l">
            <Icon name="database" class="kind" />
            <div class="text">
              <span class="name">{{ l.name || l.user }}</span>
              <div class="muted small sub">{{ l.user }}{{ l.database ? ` · database ${l.database}` : "" }}</div>
            </div>
            <span
              class="muted small usage"
              v-tip="usedBy(l).length ? usedBy(l).join(', ') : 'Not assigned – Connections → connection → database module → Your settings'"
            >{{ usedBy(l).length }} {{ usedBy(l).length === 1 ? "database" : "databases" }}</span>
            <button class="link" @click="editing = l">Edit</button>
          </div>
        </div>
        <span v-else class="muted">No logins yet – databases use your SSH user without a password (MySQL auth_socket).</span>
        <div class="actions">
          <button class="link" @click="editing = 'new'"><Icon name="plus" /> Add Login</button>
        </div>
        <span class="muted small">
          Used by the Data tab, AI assistants (MCP) and the data catalog. Assign a login per database: Connections → connection →
          database module → Your settings. Passwords are saved in the {{ storeName() }} and never shown again.
        </span>
      </div>
    </SettingsRow>
  </template>
  <template v-if="s && status && part === 'tools'">
    <!-- only the clients your connections need (user, 2026-12-01) -->
    <SettingsRow v-if="status.hasMysqlServers" label="MySQL / MariaDB client">
      <ToolPathField
        field="mysqlPath"
        placeholder="/opt/homebrew/bin/mysql"
        :found="status.tools.mysql.found"
        missing="not found – your MySQL / MariaDB databases need the mysql or mariadb client"
        :install="status.tools.mysql.install"
      />
    </SettingsRow>
    <SettingsRow v-if="status.hasClickhouseServers" label="ClickHouse client">
      <ToolPathField
        field="clickhousePath"
        placeholder="/opt/homebrew/bin/clickhouse"
        :found="status.tools.clickhouse.found"
        missing="not found – your ClickHouse databases need clickhouse-client"
        :install="status.tools.clickhouse.install"
      />
    </SettingsRow>
    <SettingsRow v-if="status.hasMongodbServers" label="MongoDB Shell">
      <ToolPathField
        field="mongoshPath"
        placeholder="/opt/homebrew/bin/mongosh"
        :found="status.tools.mongosh.found"
        missing="not found – your MongoDB databases need mongosh"
        :install="status.tools.mongosh.install"
      />
    </SettingsRow>
    <SettingsRow v-if="status.hasRedisServers" label="Redis client">
      <ToolPathField
        field="redisCliPath"
        placeholder="/opt/homebrew/bin/redis-cli"
        :found="status.tools.redis.found"
        missing="not found – your Redis databases need redis-cli"
        :install="status.tools.redis.install"
      />
    </SettingsRow>
    <SettingsRow v-if="status.hasLocalSqlite" label="sqlite3">
      <ToolPathField
        field="sqlitePath"
        placeholder="/opt/homebrew/opt/sqlite/bin/sqlite3"
        :found="status.tools.sqlite.found"
        missing="not found – SQLite copies read on this computer need sqlite3"
        :install="status.tools.sqlite.install"
      />
    </SettingsRow>
    <SettingsRow v-if="status.hasPostgresServers" label="psql client">
      <ToolPathField
        field="psqlPath"
        placeholder="/opt/homebrew/opt/libpq/bin/psql"
        :found="status.tools.psql.found"
        missing="not found – your PostgreSQL databases need the psql client"
        :install="status.tools.psql.install"
      />
    </SettingsRow>
  </template>
  <DatabaseLoginModal
    v-if="editing"
    :login="editing === 'new' ? null : editing"
    :server="null"
    :engine="null"
    @close="close"
  />
</template>

<style scoped>
.logins { display: flex; flex-direction: column; gap: 8px; width: 100%; max-width: 560px; }
.list { border: 1px solid var(--line); border-radius: 8px; background: var(--field); overflow: hidden; }
.item { display: flex; align-items: center; gap: 10px; padding: 7px 10px; }
.item + .item { border-top: 1px solid var(--line); }
.item:hover { background: var(--row-hover); }
.kind { color: var(--muted); flex: none; }
.text { flex: 1; min-width: 0; display: flex; flex-direction: column; }
.name { font-weight: 500; }
.sub { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.usage { min-width: 80px; text-align: right; }
.actions { display: flex; align-items: center; gap: 10px; }
</style>
