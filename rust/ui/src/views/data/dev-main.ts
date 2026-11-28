// Dev-only entry of data-dev.html: mounts DevHarness with the browser mock (no Tauri). Not referenced by the app.
import { createApp } from "vue";
import { createPinia } from "pinia";
import DevHarness from "./DevHarness.vue";

createApp(DevHarness).use(createPinia()).mount("#app");
