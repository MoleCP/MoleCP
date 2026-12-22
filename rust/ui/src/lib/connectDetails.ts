// State of the details pane of the Connect page (ADR 0072). It is an extra next to the list: the window gets wider by
// the pane when it opens and narrower again when it closes, so the rows keep their width. Module state – it survives
// a switch to another page of the window.
import { ref } from "vue";
import { restoreCurrentWindow, widenCurrentWindow, type Widened } from "./backend";

export const PANE_WIDTH = 330;
/** Narrower than this the list is not squeezed further: the pane lies over it instead. */
export const LIST_MIN = 680;

export const detailsOpen = ref(false);
export const detailsServer = ref<string | null>(null);
let widened: Widened | null = null;
// open / close quickly after each other: one window change after the other
let queue: Promise<void> = Promise.resolve();

export function openDetails(server?: string): void {
  if (server) detailsServer.value = server;
  if (detailsOpen.value) return;
  detailsOpen.value = true;
  queue = queue.then(async () => {
    widened = await widenCurrentWindow(PANE_WIDTH);
  });
}

export function closeDetails(): void {
  if (!detailsOpen.value) return;
  detailsOpen.value = false;
  queue = queue.then(async () => {
    const was = widened;
    widened = null;
    if (was) await restoreCurrentWindow(was);
  });
}
