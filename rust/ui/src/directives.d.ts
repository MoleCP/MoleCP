// Type of the globally registered `v-tip` directive (main.ts).
import type { vTip } from "./lib/tip";

declare module "vue" {
  interface GlobalDirectives {
    vTip: typeof vTip;
  }
}
export {};
