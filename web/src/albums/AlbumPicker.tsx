import { createEffect, createMemo, createSignal, For, Show } from "solid-js";
import IconPhoto from "~icons/tabler/photo";
import IconPlus from "~icons/tabler/plus";

import Dialog from "../components/Dialog";
import Spinner from "../components/Spinner";
import { albums, albumDates, type Album } from "./api";

/** picks an album to add assets to, or names a new one. */
export default function AlbumPicker(props: {
  userId: string;
  open: boolean;
  onClose: () => void;
  onPick: (album: Album) => void;
  onCreate: (name: string) => void;
}) {
  const [list, setList] = createSignal<Album[]>();
  const [search, setSearch] = createSignal("");

  // viewers cannot add assets, so only owned albums and those shared as editor are offered.
  const load = async () => {
    const [owned, shared] = await Promise.all([albums.list({ isOwned: true }), albums.list({ isOwned: false })]);
    const editable = shared.filter((album) =>
      album.albumUsers.some((u) => u.user.id === props.userId && u.role === "editor"),
    );
    setList([...owned, ...editable]);
  };

  createEffect(
    () => props.open,
    (open) => {
      if (!open) return;
      setSearch("");
      load().catch(() => setList([]));
    },
  );

  const filtered = createMemo(() => {
    const query = search().trim().toLowerCase();
    return (list() ?? []).filter((album) => album.albumName.toLowerCase().includes(query));
  });

  return (
    <Dialog open={props.open} title="Add to album" onClose={props.onClose}>
      <input
        class="field mb-3"
        placeholder="Search or name a new album"
        value={search()}
        onInput={(event) => setSearch(event.currentTarget.value)}
        autofocus
      />
      <button
        class="flex w-full items-center gap-3.5 rounded-2xl px-2 py-2 text-left transition hover:bg-well dark:hover:bg-panel-raised"
        onClick={() => props.onCreate(search().trim())}
      >
        <span class="tile bg-amethyst/12 text-grape dark:(bg-wisteria/15 text-wisteria)">
          <IconPlus class="size-5" />
        </span>
        <span class="font-medium">{search().trim() ? `New album "${search().trim()}"` : "New album"}</span>
      </button>
      <Show
        when={list()}
        fallback={
          <div class="grid h-32 place-items-center">
            <Spinner />
          </div>
        }
      >
        <For each={filtered()}>
          {(album) => (
            <button
              class="flex w-full items-center gap-3.5 rounded-2xl px-2 py-2 text-left transition hover:bg-well dark:hover:bg-panel-raised"
              onClick={() => props.onPick(album)}
            >
              <Show
                when={album.albumThumbnailAssetId}
                fallback={
                  <span class="tile bg-well text-graphite dark:bg-panel-raised">
                    <IconPhoto class="size-5" />
                  </span>
                }
              >
                <img
                  class="size-10 shrink-0 rounded-xl object-cover"
                  src={`/api/assets/${album.albumThumbnailAssetId}/thumbnail?size=thumbnail&edited=true`}
                  alt=""
                />
              </Show>
              <span class="min-w-0">
                <span class="block truncate font-medium">{album.albumName || "Untitled"}</span>
                <span class="block truncate text-[13px] muted">
                  {album.assetCount} {album.assetCount === 1 ? "item" : "items"}
                  {albumDates(album) ? ` · ${albumDates(album)}` : ""}
                </span>
              </span>
            </button>
          )}
        </For>
      </Show>
    </Dialog>
  );
}
