import { Portal } from "@solidjs/web";
import { createEffect, createMemo, createSignal, For, Show } from "solid-js";
import IconHeart from "~icons/tabler/heart";
import IconHeartFilled from "~icons/tabler/heart-filled";
import IconSend from "~icons/tabler/send";
import IconTrash from "~icons/tabler/trash";
import IconX from "~icons/tabler/x";

import Avatar from "../components/Avatar";
import { activities, type Activity, type Album } from "./api";

const timeFormat = new Intl.RelativeTimeFormat(undefined, { numeric: "auto" });

function ago(date: string) {
  const seconds = (Date.parse(date) - Date.now()) / 1000;
  const units: [Intl.RelativeTimeFormatUnit, number][] = [
    ["year", 31_536_000],
    ["month", 2_592_000],
    ["day", 86_400],
    ["hour", 3_600],
    ["minute", 60],
  ];
  for (const [unit, size] of units) {
    if (Math.abs(seconds) >= size) return timeFormat.format(Math.round(seconds / size), unit);
  }
  return timeFormat.format(0, "second");
}

/** comments and likes of an album, in a side panel. */
export default function ActivityPanel(props: { album: Album; userId: string; isOwner: boolean; onClose: () => void }) {
  const [list, setList] = createSignal<Activity[]>([]);
  const [comment, setComment] = createSignal("");
  const [busy, setBusy] = createSignal(false);

  const load = (albumId: string) =>
    activities
      .list(albumId)
      .then(setList)
      .catch(() => setList([]));
  const reload = () => load(props.album.id);
  createEffect(
    () => props.album.id,
    (albumId) => void load(albumId),
  );

  // likes on the album itself, not on one of its assets.
  const myLike = createMemo(() => list().find((a) => a.type === "like" && !a.assetId && a.user.id === props.userId));
  const likes = createMemo(() => list().filter((a) => a.type === "like" && !a.assetId).length);

  const run = async (task: () => Promise<unknown>) => {
    setBusy(true);
    try {
      await task();
      await reload();
    } finally {
      setBusy(false);
    }
  };

  const send = (event: SubmitEvent) => {
    event.preventDefault();
    const text = comment().trim();
    if (!text) return;
    run(async () => {
      await activities.comment(props.album.id, text);
      setComment("");
    });
  };

  return (
    <Portal>
      <aside class="fixed bottom-0 right-0 top-14 z-20 flex w-full max-w-sm flex-col border-l border-hairline bg-card shadow-2xl shadow-black/10 dark:(border-hairline-dark bg-panel shadow-black/60)">
        <header class="flex items-center justify-between px-5 py-4">
          <h2 class="display text-xl">Activity</h2>
          <button class="btn-quiet -mr-2 size-9 px-0" aria-label="Close activity" onClick={() => props.onClose()}>
            <IconX class="size-5" />
          </button>
        </header>

        <div class="min-h-0 flex-1 overflow-y-auto px-5">
          <Show
            when={list().length > 0}
            fallback={<p class="py-10 text-center text-sm muted">No comments yet, start the conversation.</p>}
          >
            <ul class="flex flex-col gap-4 pb-4">
              <For each={list()} keyed={(activity) => activity.id}>
                {(activity) => (
                  <li class="group flex gap-3">
                    <Avatar user={activity().user} size={32} />
                    <div class="min-w-0 flex-1">
                      <p class="text-[13px]">
                        <span class="font-semibold">{activity().user.name}</span>{" "}
                        <span class="muted">{ago(activity().createdAt)}</span>
                      </p>
                      <Show
                        when={activity().type === "comment"}
                        fallback={
                          <p class="flex items-center gap-1.5 text-sm muted">
                            <IconHeartFilled class="size-3.5 text-danger dark:text-danger-dark" />
                            {activity().assetId ? "liked a photo" : "liked the album"}
                          </p>
                        }
                      >
                        <p class="whitespace-pre-wrap break-words text-[15px]">{activity().comment}</p>
                      </Show>
                    </div>
                    <Show when={activity().user.id === props.userId || props.isOwner}>
                      <button
                        class="btn-danger size-8 shrink-0 px-0 opacity-0 transition group-hover:opacity-100 focus-visible:opacity-100"
                        aria-label="Delete"
                        disabled={busy()}
                        onClick={() => run(() => activities.remove(activity().id))}
                      >
                        <IconTrash class="size-4" />
                      </button>
                    </Show>
                  </li>
                )}
              </For>
            </ul>
          </Show>
        </div>

        <Show
          when={props.album.isActivityEnabled}
          fallback={
            <p class="border-t border-hairline px-5 py-4 text-center text-sm muted dark:border-hairline-dark">
              Comments and likes are turned off.
            </p>
          }
        >
          <form
            class="flex items-center gap-2 border-t border-hairline px-4 py-3 dark:border-hairline-dark"
            onSubmit={send}
          >
            <button
              type="button"
              class={["btn-quiet size-10 shrink-0 px-0", { "text-danger! dark:text-danger-dark!": !!myLike() }]}
              aria-label={myLike() ? "Unlike" : "Like"}
              disabled={busy()}
              onClick={() => run(() => (myLike() ? activities.remove(myLike()!.id) : activities.like(props.album.id)))}
            >
              <Show when={myLike()} fallback={<IconHeart class="size-5" />}>
                <IconHeartFilled class="size-5" />
              </Show>
            </button>
            <Show when={likes() > 0}>
              <span class="-ml-1 text-[13px] tabular-nums muted">{likes()}</span>
            </Show>
            <input
              class="field py-2.5"
              placeholder="Say something"
              value={comment()}
              onInput={(event) => setComment(event.currentTarget.value)}
            />
            <button class="btn-quiet size-10 shrink-0 px-0" aria-label="Send" disabled={busy() || !comment().trim()}>
              <IconSend class="size-5" />
            </button>
          </form>
        </Show>
      </aside>
    </Portal>
  );
}
