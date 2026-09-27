import { useNavigate } from "@solidjs/router";
import { createEffect, createMemo, createSignal, Show } from "solid-js";
import IconRestore from "~icons/tabler/restore";
import IconTrash from "~icons/tabler/trash";
import IconTrashX from "~icons/tabler/trash-x";

import ConfirmDialog from "../components/ConfirmDialog";
import { toast } from "../components/Toast";
import { getFeatures, getServerConfig } from "../queries";
import LibraryPage from "../timeline/LibraryPage";
import { assetCount } from "../trash";
import { assets } from "../viewer/api";

/** gallery's trash page, only there while the server keeps a trash. */
export default function Trash() {
  const navigate = useNavigate();
  const features = createMemo(() => getFeatures());
  createEffect(
    () => features()?.trash,
    (enabled) => {
      if (enabled === false) navigate("/photos", { replace: true });
    },
  );
  const config = createMemo(() => getServerConfig());
  const [asking, setAsking] = createSignal<"empty" | "restore">();
  // emptying or restoring everything starts the timeline over.
  const [version, setVersion] = createSignal(0);

  const run = async () => {
    const action = asking();
    try {
      const { count } = action === "empty" ? await assets.emptyTrash() : await assets.restoreAll();
      toast(action === "empty" ? `Permanently deleted ${assetCount(count)}` : `Restored ${assetCount(count)}`);
      setAsking(undefined);
      setVersion((v) => v + 1);
    } catch (error) {
      toast((error as Error).message);
    }
  };

  const days = () => config()?.trashDays ?? 30;

  return (
    <Show when={features()?.trash}>
      <Show when={version() + 1} keyed>
        <LibraryPage
          title="Trash"
          base="/trash"
          mode="trash"
          options={() => ({ isTrashed: true })}
          leaves={(change) => change === "restore" || change === "delete"}
          heading={(total) => (
            <div class="flex flex-wrap items-start justify-between gap-4 pb-2 pl-3 pr-8 pt-6 sm:(pl-7 pr-18)">
              <div>
                <h1 class="display text-3xl">Trash</h1>
                <p class="mt-1 text-[15px] muted">
                  Trashed items will be permanently deleted after {days()} {days() === 1 ? "day" : "days"}.
                </p>
              </div>
              <Show when={(total() ?? 0) > 0}>
                <div class="flex shrink-0 gap-2">
                  <button class="btn-secondary px-4 py-2 text-sm" onClick={() => setAsking("restore")}>
                    <IconRestore class="size-4.5" />
                    Restore all
                  </button>
                  <button
                    class="btn-danger border border-danger/40 px-4 py-2 dark:border-danger-dark/40"
                    onClick={() => setAsking("empty")}
                  >
                    <IconTrashX class="size-4.5" />
                    Empty trash
                  </button>
                </div>
              </Show>
            </div>
          )}
          empty={
            <div class="mx-auto mt-16 max-w-sm px-4 text-center">
              <IconTrash class="mx-auto size-12 muted" />
              <p class="mt-4 text-[15px] leading-relaxed muted">Trashed photos and videos will show up here.</p>
            </div>
          }
        />
      </Show>
      <ConfirmDialog
        open={!!asking()}
        title={asking() === "empty" ? "Empty trash" : "Restore all"}
        confirm={asking() === "empty" ? "Empty trash" : "Restore all"}
        danger={asking() === "empty"}
        onConfirm={run}
        onClose={() => setAsking(undefined)}
      >
        {asking() === "empty"
          ? "Are you sure you want to empty the trash? This will remove all the assets in trash permanently from Imora. You cannot undo this action!"
          : "Are you sure you want to restore all your trashed assets? You cannot undo this action! Note that any offline assets cannot be restored this way."}
      </ConfirmDialog>
    </Show>
  );
}
