import { Portal } from "@solidjs/web";
import { createSignal } from "solid-js";
import IconX from "~icons/tabler/x";

import { createSelection } from "../timeline/selection";
import Timeline from "../timeline/Timeline";

/** the user's own timeline in a full screen layer, to pick photos for an album. */
export default function AddPhotos(props: {
  albumName: string;
  userId: string;
  onClose: () => void;
  onAdd: (ids: string[]) => Promise<void>;
}) {
  const picked = createSelection();
  const [busy, setBusy] = createSignal(false);

  const add = async () => {
    setBusy(true);
    try {
      await props.onAdd(picked.ids());
    } finally {
      setBusy(false);
    }
  };

  return (
    <Portal>
      <div class="fixed inset-0 z-30 flex flex-col bg-canvas dark:bg-night">
        <header class="flex h-14 shrink-0 items-center gap-3 border-b border-hairline px-4 dark:border-white/10">
          <button class="btn-quiet size-9 px-0" aria-label="Cancel" onClick={() => props.onClose()}>
            <IconX class="size-5" />
          </button>
          <p class="min-w-0 flex-1 truncate text-[15px] font-semibold">
            {picked.count() ? `${picked.count()} selected` : `Add to ${props.albumName || "album"}`}
          </p>
          <button class="btn-primary py-2" disabled={!picked.count() || busy()} onClick={add}>
            Add
          </button>
        </header>
        <div class="relative min-h-0 flex-1">
          <Timeline
            selection={{ ...picked.selection, active: () => true }}
            options={{ userId: props.userId, visibility: "timeline", withStacked: true }}
          />
        </div>
      </div>
    </Portal>
  );
}
