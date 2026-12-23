// The Data browser of the surrounding Data tab (`DataTabScope.vue`) for its sidebar and panes.
import { inject, type InjectionKey } from "vue";
import type { DataBrowser } from "../../stores/dataBrowser";

export const browserKey: InjectionKey<DataBrowser> = Symbol("data-browser");

export function useBrowser(): DataBrowser {
  const browser = inject(browserKey);
  if (!browser) throw new Error("DataTabScope must provide the Data browser"); // programmer invariant
  return browser;
}
