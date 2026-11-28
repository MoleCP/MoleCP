import { createApp } from "vue";
import { createPinia } from "pinia";
import App from "./App.vue";
import { vTip } from "./lib/tip";
import { startTheme } from "./lib/theme";
import "./style.css";

startTheme();
createApp(App).use(createPinia()).directive("tip", vTip).mount("#app");
