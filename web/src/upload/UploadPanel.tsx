import { Portal } from "@solidjs/web";
import { createEffect, createSignal, For, Show, untrack } from "solid-js";
import IconAlert from "~icons/tabler/alert-circle";
import IconDone from "~icons/tabler/circle-check";
import IconPending from "~icons/tabler/circle-dashed";
import IconUpload from "~icons/tabler/cloud-upload";
import IconOpen from "~icons/tabler/external-link";
import IconLoader from "~icons/tabler/loader-2";
import IconMinimize from "~icons/tabler/minus";
import IconRetry from "~icons/tabler/refresh";
import IconTrash from "~icons/tabler/trash";
import IconClose from "~icons/tabler/x";

import { formatBytes } from "../sharing/api";
import { dismiss, dismissFinished, remaining, reset, retry, uploads, uploadStats, type UploadItem } from "./uploads";

function StateIcon(props: { item: UploadItem }) {
  return (
    <>
      <Show when={props.item.state === "pending"}>
        <IconPending class="size-5 shrink-0 text-grape dark:text-wisteria" aria-label="Pending" />
      </Show>
      <Show when={props.item.state === "started"}>
        <IconLoader class="size-5 shrink-0 animate-spin text-grape dark:text-wisteria" aria-label="Uploading" />
      </Show>
      <Show when={props.item.state === "error"}>
        <IconAlert class="size-5 shrink-0 text-danger dark:text-danger-dark" aria-label="Error" />
      </Show>
      <Show when={props.item.state === "duplicated"}>
        <Show
          when={props.item.isTrashed}
          fallback={<IconAlert class="size-5 shrink-0 text-amber-500" aria-label="Skipped, already in your library" />}
        >
          <IconTrash class="size-5 shrink-0 muted" aria-label="Skipped, it is in the trash" />
        </Show>
      </Show>
      <Show when={props.item.state === "done"}>
        <IconDone class="size-5 shrink-0 text-emerald-500" aria-label="Uploaded" />
      </Show>
    </>
  );
}

function Row(props: { item: UploadItem }) {
  const item = () => props.item;
  return (
    <div class="flex flex-col gap-1.5 rounded-xl border border-hairline bg-well/60 p-2.5 text-xs dark:(border-hairline-dark bg-panel-raised/60)">
      <div class="flex items-center gap-2">
        <StateIcon item={item()} />
        <span class="min-w-0 grow break-all">{item().file.name}</span>
        <Show when={item().state === "duplicated" && item().assetId && !item().share}>
          <a
            class="muted transition hover:text-ink dark:hover:text-snow"
            href={`/photos/${item().assetId}`}
            target="_blank"
            rel="noopener noreferrer"
            aria-label="Open the existing photo"
          >
            <IconOpen class="size-4.5" />
          </a>
        </Show>
        <Show when={item().state === "error"}>
          <button
            class="muted transition hover:text-ink dark:hover:text-snow"
            aria-label="Retry"
            onClick={() => retry(item())}
          >
            <IconRetry class="size-4.5" />
          </button>
        </Show>
        <Show when={item().state === "error" || item().state === "duplicated"}>
          <button
            class="muted transition hover:text-ink dark:hover:text-snow"
            aria-label="Dismiss"
            onClick={() => dismiss(item().id)}
          >
            <IconClose class="size-4.5" />
          </button>
        </Show>
      </div>
      <Show when={item().state === "started"}>
        <div class="relative h-4.5 overflow-hidden rounded-md bg-hairline dark:bg-white/10">
          <div class="h-full bg-grape transition-all dark:bg-amethyst" style={{ width: `${item().progress}%` }} />
          <p class="absolute inset-0 grid place-items-center text-[10px] font-medium text-white mix-blend-difference">
            {item().message === "Uploading"
              ? `Uploading ${item().progress}% · ${formatBytes(item().speed)}/s · ${item().eta}s`
              : item().message}
          </p>
        </div>
      </Show>
      <Show when={item().state === "error"}>
        <p class="text-danger dark:text-danger-dark">{item().error}</p>
      </Show>
    </div>
  );
}

/** the progress of uploads, in the bottom corner while any are listed. */
export default function UploadPanel() {
  const [open, setOpen] = createSignal(true);
  const busy = () => uploads().length > 0;
  const dismissible = () => uploads().some((item) => item.state === "error" || item.state === "duplicated");

  // new uploads bring the details back, and an emptied list closes with a summary.
  createEffect(busy, (now, before) => {
    if (now && !before) setOpen(true);
    if (!now && before) untrack(reset);
  });

  return (
    <Show when={busy()}>
      <Portal>
        <div class="fixed bottom-6 right-4 z-40 sm:right-6">
          <Show
            when={open()}
            fallback={
              <div class="relative">
                <button
                  class="grid size-16 place-items-center rounded-full bg-canvas text-grape shadow-xl shadow-black/15 dark:(bg-panel text-wisteria)"
                  aria-label="Show uploads"
                  onClick={() => setOpen(true)}
                >
                  <IconUpload class="size-7 animate-pulse" />
                </button>
                <span class="absolute -left-3 -top-3 grid size-9 place-items-center rounded-full bg-grape text-xs font-semibold text-white dark:bg-amethyst">
                  {remaining()}
                </span>
                <Show when={uploadStats().errors > 0}>
                  <span class="absolute -right-3 -top-3 grid size-9 place-items-center rounded-full bg-danger text-xs font-semibold text-white">
                    {uploadStats().errors}
                  </span>
                </Show>
              </div>
            }
          >
            <section
              class="surface w-[calc(100vw-2rem)] max-w-81 border border-hairline p-4 text-sm shadow-xl shadow-black/10 dark:(border-hairline-dark shadow-black/50)"
              aria-label="Uploads"
            >
              <div class="mb-3 flex items-start justify-between gap-3">
                <div class="flex flex-col gap-0.5">
                  <p class="font-semibold">
                    {remaining() > 0 ? `Uploading ${remaining()} of ${uploadStats().total}` : "Uploads finished"}
                  </p>
                  <p class="text-xs muted">
                    <span class="text-emerald-600 dark:text-emerald-400">{uploadStats().success} uploaded</span>
                    {" · "}
                    <span class="text-danger dark:text-danger-dark">{uploadStats().errors} failed</span>
                    {" · "}
                    <span class="text-amber-600 dark:text-amber-400">{uploadStats().duplicates} skipped</span>
                  </p>
                </div>
                <div class="flex items-center gap-1">
                  <Show when={dismissible()}>
                    <button class="btn-quiet size-8 px-0" aria-label="Dismiss finished" onClick={dismissFinished}>
                      <IconClose class="size-4.5" />
                    </button>
                  </Show>
                  <button class="btn-quiet size-8 px-0" aria-label="Minimize" onClick={() => setOpen(false)}>
                    <IconMinimize class="size-4.5" />
                  </button>
                </div>
              </div>
              <div class="flex max-h-100 flex-col gap-2 overflow-y-auto">
                <For each={uploads()} keyed={(item) => item.id}>
                  {(item) => <Row item={item()} />}
                </For>
              </div>
            </section>
          </Show>
        </div>
      </Portal>
    </Show>
  );
}
