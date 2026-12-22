// State of the pane beside the list of the Connect page: the details of a connection (ADR 0072) or the favorite being
// edited (ADR 0074). It is an extra next to the list: the window gets wider by the pane when it opens and narrower again
// when it closes, so the rows keep their width. Module state – it survives a switch to another page of the window.
import { ref } from "vue";
import { restoreCurrentWindow, widenCurrentWindow, type Widened } from "./backend";

export const PANE_WIDTH = 330;
/** Narrower than this the list is not squeezed further: the pane lies over it instead. */
export const LIST_MIN = 680;

export const detailsOpen = ref(false);
export const detailsServer = ref<string | null>(null);
/** Id of the favorite being edited; the details wait behind it. */
export const editedFavorite = ref<string | null>(null);
/** It was created for this editing – Cancel deletes it. */
export const editedIsNew = ref(false);

let wide = false;
let widened: Widened | null = null;
// open / close quickly after each other: one window change after the other
let queue: Promise<void> = Promise.resolve();
function fitWindow(): void {
  queue = queue.then(async () => {
    const open = detailsOpen.value || editedFavorite.value !== null;
    if (open === wide) return;
    wide = open;
    if (open) {
      widened = await widenCurrentWindow(PANE_WIDTH);
      return;
    }
    const was = widened;
    widened = null;
    if (was) await restoreCurrentWindow(was);
  });
}

export function openDetails(server?: string): void {
  if (server) detailsServer.value = server;
  detailsOpen.value = true;
  editedFavorite.value = null;
  fitWindow();
}

export function closeDetails(): void {
  detailsOpen.value = false;
  fitWindow();
}

export function editFavorite(id: string, isNew = false): void {
  editedFavorite.value = id;
  editedIsNew.value = isNew;
  fitWindow();
}

export function closeEditor(): void {
  editedFavorite.value = null;
  editedIsNew.value = false;
  fitWindow();
}
