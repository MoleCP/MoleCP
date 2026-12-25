// Tabs of the Data page (ADR 0075), one store per Data window: every tab has its own Data browser (`useDataBrowser` with
// the tab's id) and so its own connection, table, query and results. A tab starts when it is shown for the first time –
// the tabs restored after a restart cost nothing until then and never ask to connect. The main window remembers its
// tabs in the settings (names only); what a closed tab had filtered or typed stays in memory.
import { defineStore, getActivePinia } from "pinia";
import { computed, nextTick, ref, watch } from "vue";
import { dataApi, errorText, type DataPaneKind, type DataTabState, type SavedDataTabs, type SourceKind, type TunnelStatus } from "../lib/api-data";
import { useDataBrowser, type DataBrowser } from "./dataBrowser";
import { useDataShared } from "./dataShared";
import { useMcpTools } from "./mcpTools";
import { useSettings } from "./settings";

export interface DataTab {
  id: string;
  /** How it starts – and what it shows as long as it was not opened */
  initial: DataTabState;
  /** Restored: reads only over a tunnel that is up, never asks to connect */
  quiet: boolean;
}

export interface TabLabel {
  name: string;
  /** Nothing chosen yet ("No table") */
  empty: boolean;
  connection: string;
  kind: SourceKind;
  tunnel: TunnelStatus["state"];
  icon: string;
}

/** Closed tabs "Reopen Closed Tab" can bring back. */
const REOPEN_AT_MOST = 10;
const EMPTY: DataTabState = { serverId: null, table: null, pane: "data" };

export function useDataTabs(host: string) {
  return defineStore(`data-tabs-${host}`, () => {
    const shared = useDataShared();
    const settings = useSettings();
    const persistent = host === "main";

    const tabs = ref<DataTab[]>([]);
    const activeId = ref("");
    /** Tabs shown at least once – only they have a view and a running browser */
    const opened = ref<string[]>([]);
    /** Two tabs side by side; another active tab is shown alone, coming back to one of them shows both again */
    const split = ref<{ left: string; right: string } | null>(null);
    const closed = ref<DataTabState[]>([]);
    let counter = 0;
    let started = false;

    const active = computed(() => tabs.value.find((t) => t.id === activeId.value) ?? null);
    const visible = computed(() => {
      const s = split.value;
      return s && (s.left === activeId.value || s.right === activeId.value) ? [s.left, s.right] : [activeId.value];
    });

    const browser = (id: string): DataBrowser => useDataBrowser(id, host);
    const isOpened = (id: string) => opened.value.includes(id);

    async function start() {
      if (started) return;
      started = true;
      await Promise.all([shared.start(), settings.settings ? undefined : settings.load()]);
      const saved = persistent ? restored() : null;
      if (saved) {
        for (const state of saved.tabs) add(state, true);
        activate(tabs.value[saved.active]?.id ?? tabs.value[0]?.id ?? "");
      } else {
        const state = await dataApi.windowState(host).catch(() => null);
        activate(add({ ...(state ?? EMPTY), ...state?.start }, persistent));
      }
      if (!persistent) return;
      watch(saveable, (text) => remember(text), { flush: "post" });
      watch(() => shared.openRequest, () => void takeQuery(), { immediate: true });
      watch(() => shared.openTableRequest, () => void takeTable(), { immediate: true });
      watch(() => shared.openTabRequest, () => void takeTab(), { immediate: true });
    }

    // MARK: Over a restart (main window)

    /** The saved tabs whose connection still exists. The settings file is the user's to edit – anything odd is skipped. */
    function restored(): SavedDataTabs | null {
      const saved = settings.ui("dataTabs");
      if (!saved || !Array.isArray(saved.tabs)) return null;
      const wanted = saved.tabs[saved.active];
      const list = saved.tabs.filter((t) => t && typeof t.serverId === "string" && shared.server(t.serverId));
      return list.length ? { tabs: list, active: Math.max(0, wanted ? list.indexOf(wanted) : 0) } : null;
    }

    const saveable = computed(() => {
      const list = tabs.value.map((t) => {
        const s = stateOf(t);
        return { serverId: s.serverId, table: s.table, pane: s.pane, query: s.query ?? null, tool: s.tool ?? null };
      });
      return JSON.stringify({ active: tabs.value.findIndex((t) => t.id === activeId.value), tabs: list } satisfies SavedDataTabs);
    });

    let saveTimer = 0;
    function remember(text: string) {
      window.clearTimeout(saveTimer);
      saveTimer = window.setTimeout(() => settings.setUi("dataTabs", JSON.parse(text) as SavedDataTabs), 500);
    }

    // MARK: Tabs

    function stateOf(tab: DataTab): DataTabState {
      // a browser that is still starting has nothing to tell yet
      return isOpened(tab.id) && browser(tab.id).serverId ? browser(tab.id).snapshot() : tab.initial;
    }

    /** `after`: the tab it stands next to (default: last). */
    function add(initial: DataTabState, quiet: boolean, after?: string): string {
      const id = counter === 0 ? host : `${host}-t${counter}`;
      counter++;
      const index = after ? tabs.value.findIndex((t) => t.id === after) : -1;
      tabs.value.splice(index >= 0 ? index + 1 : tabs.value.length, 0, { id, initial, quiet });
      return id;
    }

    function activate(id: string) {
      if (!tabs.value.some((t) => t.id === id)) return;
      activeId.value = id;
      shared.activeTab[host] = id;
      for (const shown of visible.value) {
        if (isOpened(shown)) continue;
        opened.value.push(shown);
        void startOf(shown);
      }
      // the window title follows; a tab that just starts reports itself
      if (browser(id).serverId) browser(id).rememberWindow();
    }

    /** A new tab next to the active one, shown at once. */
    function open(state: DataTabState): string {
      const id = add(state, false, activeId.value);
      activate(id);
      return id;
    }

    /** The picker, a connection: not connected → asks to connect, like choosing it in the tab (user 2026-12-16). */
    async function openConnection(serverId: string) {
      const id = open({ ...EMPTY, serverId });
      await startOf(id);
      browser(id).askToConnect();
    }

    function close(id: string) {
      const index = tabs.value.findIndex((t) => t.id === id);
      const tab = tabs.value[index];
      if (!tab || tabs.value.length < 2) return;
      shared.flush();
      closed.value = [...closed.value, stateOf(tab)].slice(-REOPEN_AT_MOST);
      const partner = split.value && [split.value.left, split.value.right].includes(id) ? (split.value.left === id ? split.value.right : split.value.left) : null;
      if (partner) split.value = null;
      tabs.value.splice(index, 1);
      if (activeId.value === id) activate(partner ?? (tabs.value[index] ?? tabs.value[index - 1])?.id ?? "");
      opened.value = opened.value.filter((o) => o !== id);
      void nextTick(() => dispose(id));
    }

    /** The tab's stores go with it – results can be big. */
    function dispose(id: string) {
      const stores = [browser(id), useMcpTools(id)];
      browser(id).stop();
      const state = getActivePinia()?.state.value;
      for (const store of stores) {
        store.$dispose();
        if (state) delete state[store.$id];
      }
    }

    function closeOthers(id: string) {
      activate(id);
      for (const tab of tabs.value.filter((t) => t.id !== id)) close(tab.id);
    }

    function reopen() {
      const state = closed.value.at(-1);
      if (!state) return;
      closed.value = closed.value.slice(0, -1);
      open(state);
    }

    function duplicate(id: string): string | null {
      const tab = tabs.value.find((t) => t.id === id);
      return tab ? open(stateOf(tab)) : null;
    }

    function step(by: number) {
      const index = tabs.value.findIndex((t) => t.id === activeId.value);
      const next = tabs.value[(index + by + tabs.value.length) % tabs.value.length];
      if (next) activate(next.id);
    }

    /** Side by side: the active tab and `id`; for the active one itself its neighbor, or a copy when it is alone. */
    function showBeside(id: string) {
      let other = id;
      const first = activeId.value;
      if (id === first) {
        const index = tabs.value.findIndex((t) => t.id === id);
        other = (tabs.value[index + 1] ?? tabs.value[index - 1])?.id ?? "";
        if (!other) {
          const tab = tabs.value[index];
          if (!tab) return;
          other = add(stateOf(tab), false, id);
        }
      }
      const order = tabs.value.map((t) => t.id);
      split.value = order.indexOf(first) < order.indexOf(other) ? { left: first, right: other } : { left: other, right: first };
      activate(first);
    }

    function endSplit() {
      split.value = null;
    }

    // MARK: Windows

    async function openInWindow(state: DataTabState): Promise<boolean> {
      const { serverId, table, pane, query, tool, values, filter, order } = state;
      try {
        await dataApi.openWindow({ serverId, table, pane, start: { query, tool, values, filter, order } });
        return true;
      } catch (e) {
        browser(activeId.value).message = errorText(e);
        return false;
      }
    }

    /** "Move to New Window"; the only tab of a window is copied. */
    async function moveToWindow(id: string) {
      const tab = tabs.value.find((t) => t.id === id);
      if (!tab) return;
      shared.flush();
      if ((await openInWindow(stateOf(tab))) && tabs.value.length > 1) {
        close(id);
        closed.value = closed.value.slice(0, -1); // it is not closed – it is in the other window
      }
    }

    // MARK: MCP activity → "Open in Query" / "Open in Data" (main window)

    /** Is it a source of the Data page? If not, the active tab says why. */
    async function known(serverId: string, what: string): Promise<boolean> {
      // the list may lag behind (server just connected) – read it again before giving up
      if (!shared.server(serverId)) await shared.loadServers();
      if (shared.server(serverId)) return true;
      // never leave the user on another connection without a word (data_tab off, not selected for Connect)
      browser(activeId.value).message = `“${serverId}” is not in the Data tab – select it for Connect (or turn on its Data tab) to open ${what}.`;
      return false;
    }

    /** The tab to show it in: the active one or another on that connection, else a new one – the tabs that are there
     *  keep their connection. `null`: not a source of the Data page. */
    async function tabFor(serverId: string, fresh: DataTabState, what: string): Promise<string | null> {
      if (!(await known(serverId, what))) return null;
      const on = (t: DataTab) => stateOf(t).serverId === serverId;
      const found = tabs.value.find((t) => t.id === activeId.value && on(t)) ?? tabs.value.find(on);
      if (!found) return open(fresh);
      activate(found.id);
      return found.id;
    }

    async function takeQuery() {
      const request = shared.openRequest;
      if (!request) return;
      shared.openRequest = null;
      const id = await tabFor(request.serverId, { ...EMPTY, serverId: request.serverId }, "the query");
      if (!id) return;
      await startOf(id);
      browser(id).showQuery(request.query);
    }

    async function takeTable() {
      const request = shared.openTableRequest;
      if (!request) return;
      shared.openTableRequest = null;
      const id = await tabFor(request.serverId, { ...EMPTY, serverId: request.serverId }, "it");
      if (!id) return;
      await startOf(id);
      browser(id).showTable(request.table, request.filter);
    }

    /** A table or saved query from the command palette: the tab that shows it already, else a new one. */
    async function takeTab() {
      const request = shared.openTabRequest;
      if (!request) return;
      shared.openTabRequest = null;
      const { serverId, table, pane, query } = request;
      if (!serverId || !(await known(serverId, table ? "the table" : "the query"))) return;
      const shows = (t: DataTab) => {
        const s = stateOf(t);
        // the index names PostgreSQL tables without their database (like the browser's start)
        const same = pane === "query" ? s.query === query : s.table === table || !!s.table?.endsWith(`.${table}`);
        return s.serverId === serverId && s.pane === pane && same;
      };
      const found = tabs.value.find((t) => t.id === activeId.value && shows(t)) ?? tabs.value.find(shows);
      if (found) activate(found.id);
      else open(request);
    }

    /** Runs the tab's browser (once) and waits until it shows its connection. */
    function startOf(id: string): Promise<void> {
      const tab = tabs.value.find((t) => t.id === id);
      return tab ? browser(id).start(tab.initial, tab.quiet) : Promise.resolve();
    }

    // MARK: Labels

    const ICONS: Record<DataPaneKind, string> = { data: "table", structure: "table", query: "cursor", tools: "wrench" };

    function label(id: string): TabLabel {
      const tab = tabs.value.find((t) => t.id === id);
      const state = tab ? stateOf(tab) : EMPTY;
      const server = shared.server(state.serverId);
      const base = {
        connection: server?.title ?? state.serverId ?? "",
        kind: server?.kind ?? ("sql" as const),
        tunnel: server?.tunnel.state ?? ("disconnected" as const),
        icon: ICONS[state.pane],
        empty: false,
      };
      if (!state.serverId) return { ...base, name: "New Tab", empty: true };
      if (server?.kind === "log") return { ...base, name: "Log", icon: "lines" };
      if (state.pane === "query") {
        const query = shared.list(state.serverId).find((q) => q.id === state.query) ?? shared.list(state.serverId)[0];
        return { ...base, name: query?.name ?? "Query" };
      }
      if (state.pane === "tools") return { ...base, name: state.tool ?? "No tool", empty: !state.tool };
      const schema = isOpened(id) ? browser(id).schemaId : null;
      if (schema) return { ...base, name: schema, icon: "cylinder" };
      const name = state.table?.slice(state.table.lastIndexOf(".") + 1);
      return { ...base, name: name || "No table", empty: !name };
    }

    return {
      tabs,
      activeId,
      active,
      opened,
      split,
      visible,
      closed,
      start,
      startOf,
      activate,
      open,
      openConnection,
      openInWindow,
      close,
      closeOthers,
      reopen,
      duplicate,
      step,
      showBeside,
      endSplit,
      moveToWindow,
      label,
    };
  })();
}

export type DataTabs = ReturnType<typeof useDataTabs>;
