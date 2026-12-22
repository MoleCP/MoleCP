// Changes to favorites from the Connect page (ADR 0073) – one place for the tiles, the ☆, dragging and the edit pane.
import { useOverview } from "../stores/overview";
import { useSettings } from "../stores/settings";
import { api, type FavoriteGroup } from "./api";
import { editFavorite } from "./connectDetails";
import { coveringEntry, type FavModule, type WindowKind } from "./favorites";

export const NEW_NAME = "New favorite";
const TITLE = "Could not change the favorite";

interface Item {
  entry: string;
  window: WindowKind | null;
  always: boolean;
}

/** `open`: its window opens after connecting – only for entries where that is a choice. */
export function addToFavorite(group: string, item: Item, change: { open?: boolean; index?: number } = {}): Promise<void> {
  const choice = item.window !== null && !item.always;
  return useOverview().run(() => api.favoritePut(group, item.entry, { ...change, open: choice ? change.open : undefined }), TITLE);
}

export const removeFromFavorite = (group: string, entry: string) => useOverview().run(() => api.favoriteRemove(group, entry), TITLE);

export function toggleInFavorite(g: FavoriteGroup, item: Item, open?: boolean): Promise<void> {
  return coveringEntry(g, item.entry) === undefined ? addToFavorite(g.id, item, { open }) : removeFromFavorite(g.id, item.entry);
}

/** Opens the editor with a new favorite – with `first` as its first member. */
export function newFavorite(first?: Item): Promise<void> {
  const o = useOverview();
  return o.run(async () => {
    const g = await api.favoriteCreate(NEW_NAME);
    if (first) await api.favoritePut(g.id, first.entry, { open: first.window !== null && !first.always });
    await o.refresh();
    showEditor(g.id, true);
  }, TITLE);
}

export function showEditor(id: string, isNew = false): void {
  // the map has no chips to add
  useSettings().setUi("connectView", "list");
  editFavorite(id, isNew);
}

/** Everything that is up right now, in list order. */
export const runningModules = (modules: FavModule[]) => modules.filter((m) => m.state === "on");
