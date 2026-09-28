import { Title } from "@solidjs/meta";
import { useNavigate } from "@solidjs/router";
import { createMemo, createSignal, For, onSettled, Show } from "solid-js";
import IconAlbum from "~icons/tabler/library-photo";
import IconPlus from "~icons/tabler/plus";
import IconUsers from "~icons/tabler/users";

import { albums, albumDates, coverUrl, type Album } from "../albums/api";
import Alert from "../components/Alert";
import Dialog from "../components/Dialog";
import Spinner from "../components/Spinner";
import { getMe } from "../queries";

type Filter = "all" | "owned" | "shared";
type Sort = "recent" | "name" | "newest" | "oldest";

const sorters: Record<Sort, (a: Album, b: Album) => number> = {
  recent: (a, b) => b.updatedAt.localeCompare(a.updatedAt),
  name: (a, b) => a.albumName.localeCompare(b.albumName, undefined, { sensitivity: "base" }),
  newest: (a, b) => (b.endDate ?? "").localeCompare(a.endDate ?? ""),
  oldest: (a, b) => (a.startDate ?? "￿").localeCompare(b.startDate ?? "￿"),
};

/** an album's cover, name and dates. `showOwner` names the owner, like gallery's sharing page. */
export function AlbumCard(props: { album: Album; showOwner?: boolean }) {
  const owner = () => props.album.albumUsers.find((member) => member.role === "owner")?.user.name;
  return (
    <a class="group flex flex-col gap-2.5" href={`/albums/${props.album.id}`}>
      <span class="relative block aspect-square overflow-hidden rounded-[22px] bg-well ring-1 ring-black/5 dark:(bg-panel-raised ring-white/8)">
        <Show
          when={coverUrl(props.album)}
          fallback={
            <span class="grid size-full place-items-center text-graphite">
              <IconAlbum class="size-10" />
            </span>
          }
        >
          {(src) => (
            <img
              class="size-full object-cover transition duration-300 group-hover:scale-[1.03]"
              src={src()}
              alt=""
              loading="lazy"
            />
          )}
        </Show>
        <Show when={props.album.shared}>
          <span class="tile-badge right-2.5 top-2.5 px-1.5 py-1">
            <IconUsers class="size-3.5" />
          </span>
        </Show>
      </span>
      <span class="min-w-0 px-1">
        <span class="block truncate text-[15px] font-semibold">{props.album.albumName || "Untitled"}</span>
        <span class="block truncate text-[13px] muted">
          {props.album.assetCount} {props.album.assetCount === 1 ? "item" : "items"}
          {albumDates(props.album) ? ` · ${albumDates(props.album)}` : ""}
        </span>
        <Show when={props.showOwner && owner()}>
          <span class="block truncate text-[13px] muted">Shared by {owner()}</span>
        </Show>
      </span>
    </a>
  );
}

export default function Albums() {
  const navigate = useNavigate();
  const me = createMemo(() => getMe());
  const [list, setList] = createSignal<Album[]>();
  const [error, setError] = createSignal<string>();
  const [filter, setFilter] = createSignal<Filter>("all");
  const [sort, setSort] = createSignal<Sort>("recent");
  const [creating, setCreating] = createSignal(false);
  const [name, setName] = createSignal("");

  onSettled(() => {
    albums
      .list()
      .then(setList)
      .catch((error) => setError(error.message));
  });

  const visible = createMemo(() => {
    const userId = me()?.id;
    const isOwner = (album: Album) => album.albumUsers.some((u) => u.user.id === userId && u.role === "owner");
    return (list() ?? [])
      .filter((album) => filter() === "all" || (filter() === "owned") === isOwner(album))
      .toSorted(sorters[sort()]);
  });

  const create = async (event: SubmitEvent) => {
    event.preventDefault();
    const album = await albums.create(name().trim());
    navigate(`/albums/${album.id}`);
  };

  return (
    <div class="mx-auto flex max-w-6xl flex-col gap-7">
      <Title>Albums · Imora</Title>
      <div class="flex flex-wrap items-end justify-between gap-4 px-1">
        <h1 class="display text-4xl">Albums</h1>
        <button class="btn-primary py-2.5" onClick={() => setCreating(true)}>
          <IconPlus class="size-4.5" />
          New album
        </button>
      </div>

      <div class="flex flex-wrap items-center justify-between gap-3">
        <div class="flex rounded-full bg-well p-1 dark:bg-panel-raised" role="tablist">
          <For
            each={
              [
                ["all", "All"],
                ["owned", "My albums"],
                ["shared", "Shared with me"],
              ] as const
            }
          >
            {([value, label]) => (
              <button
                role="tab"
                aria-selected={filter() === value ? "true" : "false"}
                class={[
                  "rounded-full px-4 py-1.5 text-[13px] font-medium transition",
                  filter() === value ? "bg-card shadow-sm dark:bg-panel" : "muted hover:text-ink dark:hover:text-snow",
                ]}
                onClick={() => setFilter(value)}
              >
                {label}
              </button>
            )}
          </For>
        </div>
        <label class="flex items-center gap-2 text-[13px] muted">
          Sort by
          <select
            class="rounded-full bg-well px-3 py-1.5 text-[13px] font-medium text-ink outline-none dark:(bg-panel-raised text-snow)"
            value={sort()}
            onChange={(event) => setSort(event.currentTarget.value as Sort)}
          >
            <option value="recent">Recently updated</option>
            <option value="name">Name</option>
            <option value="newest">Newest photo</option>
            <option value="oldest">Oldest photo</option>
          </select>
        </label>
      </div>

      <Show when={error()}>{(message) => <Alert message={message()} />}</Show>

      <Show
        when={list()}
        fallback={
          <div class="grid h-64 place-items-center">
            <Spinner />
          </div>
        }
      >
        <Show
          when={visible().length > 0}
          fallback={
            <div class="flex flex-col items-center gap-3 py-24 text-center muted">
              <IconAlbum class="size-12" />
              <p class="text-[15px]">
                {filter() === "shared" ? "Nobody shared an album with you yet." : "No albums yet."}
              </p>
            </div>
          }
        >
          <div class="grid grid-cols-2 gap-x-4 gap-y-7 sm:grid-cols-3 lg:grid-cols-4 xl:grid-cols-5">
            <For each={visible()} keyed={(album) => album.id}>
              {(album) => <AlbumCard album={album()} />}
            </For>
          </div>
        </Show>
      </Show>

      <Dialog
        open={creating()}
        title="New album"
        onClose={() => setCreating(false)}
        footer={
          <>
            <button class="btn-quiet" onClick={() => setCreating(false)}>
              Cancel
            </button>
            <button class="btn-primary py-2" type="submit" form="new-album">
              Create
            </button>
          </>
        }
      >
        <form id="new-album" onSubmit={create}>
          <input
            class="field"
            placeholder="Album name"
            value={name()}
            onInput={(event) => setName(event.currentTarget.value)}
            autofocus
          />
        </form>
      </Dialog>
    </div>
  );
}
