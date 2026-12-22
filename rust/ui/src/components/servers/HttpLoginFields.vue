<script setup lang="ts">
// Login fields of an API or MCP module (ADR 0060, ADR 0034 addendum 2026-12-15) – what the connection file says about
// the login. The values (keys, tokens, passwords, secrets) are never part of it: each user enters them in Your settings
// of the module, stored only in this device's secret store.
import type { ApiDraft } from "../../lib/api";
import { authOptions, useConnections } from "../../stores/connections";
import FormRow from "../ui/FormRow.vue";

defineProps<{ login: ApiDraft; mcp?: boolean }>();
const cs = useConnections();
/** Login kind and certificate apply at once (Your settings → Login works on the saved module) – when valid. */
function apply() {
  cs.touch();
  void cs.saveIfValid();
}
</script>

<template>
      <FormRow label="Login">
        <select v-model="login.auth" @change="apply()">
          <option v-for="a in authOptions(!!mcp)" :key="a.value" :value="a.value">{{ a.label }}</option>
        </select>
        <label class="row small" v-tip="'A client certificate, with any login – each user chooses the file in Your settings of this module'"><input v-model="login.mtls" type="checkbox" @change="apply()" />client certificate</label>
      </FormRow>
      <template v-if="login.auth === 'api-key'">
        <FormRow label="Key">
          <select v-model="login.keyIn" class="short" @change="cs.touch()">
            <option value="">in a header</option>
            <option value="query">in the query</option>
            <option value="cookie">in a cookie</option>
          </select>
          <input v-model="login.keyName" placeholder="name, e.g. X-Api-Key" />
        </FormRow>
      </template>
      <FormRow v-if="login.auth === 'basic' || login.auth === 'digest' || login.auth === 'ntlm'" label="User">
        <input v-model="login.user" placeholder="user name" />
      </FormRow>
      <template v-if="login.auth === 'oauth-client' || login.auth === 'oauth-code' || login.auth === 'oauth-device' || login.auth === 'oidc'">
        <FormRow label="Client id"><input v-model="login.clientId" placeholder="client id" /></FormRow>
        <FormRow v-if="login.auth === 'oidc' || login.auth === 'oauth-code'" label="Discovery URL"><input v-model="login.discoveryUrl" placeholder="https://login.example.com/.well-known/openid-configuration" /></FormRow>
        <FormRow v-if="login.auth === 'oauth-code'" label="Authorization URL"><input v-model="login.authorizationUrl" placeholder="https://login.example.com/authorize (or the discovery URL)" /></FormRow>
        <FormRow v-if="login.auth === 'oauth-device'" label="Device URL"><input v-model="login.deviceUrl" placeholder="https://login.example.com/device" /></FormRow>
        <FormRow v-if="login.auth !== 'oidc'" label="Token URL"><input v-model="login.tokenUrl" placeholder="https://login.example.com/token" /></FormRow>
        <FormRow label="Scopes"><input v-model="login.scopes" placeholder="optional, e.g. read invoices" /></FormRow>
      </template>
      <template v-if="login.auth === 'oauth'">
        <FormRow label="Client id" hint="optional"><input v-model="login.clientId" placeholder="registered for MoleCP – else MoleCP registers itself" v-tip="'Like --client-id of claude mcp add: a client the login server knows. Empty = MoleCP registers itself (dynamic client registration)'" /></FormRow>
        <FormRow label="Scopes" hint="optional"><input v-model="login.scopes" placeholder="else the ones the server lists, e.g. openid" /></FormRow>
      </template>
      <FormRow v-if="login.auth === 'oauth' || login.auth === 'oauth-code' || login.auth === 'oidc'" label="Callback port" hint="optional">
        <input v-model="login.callbackPort" placeholder="any free port" class="short" v-tip="'Like --callback-port of claude mcp add: the login answers to http://localhost:<port>/callback – for a client registered with exactly that address. Empty = any free port on 127.0.0.1 (the login server must allow every port)'" />
      </FormRow>
      <template v-if="login.auth === 'aws-sigv4'">
        <FormRow label="Region"><input v-model="login.region" placeholder="eu-central-1" class="short" /></FormRow>
        <FormRow label="Service"><input v-model="login.service" placeholder="execute-api" class="short" /></FormRow>
      </template>
</template>
