<script setup lang="ts">
// The action next to an MCP login error (ADR 0036): "Log in…" runs the OAuth login in the browser right here,
// "Try again" reads once more when a saved login could not be read (unlock prompt cancelled, keychain denied).
import type { DataError } from "../../lib/api-data";
import { useBrowser } from "./browserKey";
import { vDtip } from "./tooltip";

defineProps<{ error: DataError | null | undefined; button?: boolean }>();
const browser = useBrowser();
</script>

<template>
  <template v-if="error?.kind === 'mcpLogin'">
    <button
      v-if="error.login === 'locked'"
      v-dtip="'Read the saved login again – confirm the unlock prompt'"
      :class="button ? 'd-btn' : 'd-link'"
      @click="browser.reloadMissing()"
    >
      Try again
    </button>
    <button
      v-dtip="'Opens the login page of the MCP server in your browser'"
      :class="button ? 'd-btn' : 'd-link'"
      :disabled="browser.mcpLoggingIn"
      @click="browser.mcpLogin()"
    >
      <span v-if="browser.mcpLoggingIn" class="d-spinner" style="width: 9px; height: 9px" />
      Log in…
    </button>
  </template>
</template>
