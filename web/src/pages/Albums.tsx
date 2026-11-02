import { Title } from "@solidjs/meta";
import { useNavigate } from "@solidjs/router";
import { createMemo, createSignal, For, onSettled, Show, untrack } from "solid-js";
import IconDots from "~icons/tabler/dots";
import IconLeave from "~icons/tabler/door-exit";
import IconDownload from "~icons/tabler/download";
import IconAlbum from "~icons/tabler/library-photo";
import IconPlus from "~icons/tabler/plus";
import IconShare from "~icons/tabler/share";
import IconTrash from "~icons/tabler/trash";
import IconUsers from "~icons/tabler/users";

import { albums, albumDates, coverUrl, type Album } from "../albums/api";
import ShareDialog from "../albums/ShareDialog";
import Alert from "../components/Alert";
import ConfirmDialog from "../components/ConfirmDialog";
import Dialog from "../components/Dialog";
import { toast } from "../components/Toast";
import { getMe } from "../queries";
import { downloadArchive, formatBytes } from "../sharing/api";

type Filter = "all" | "owned" | "shared";
type Sort = "recent" | "name" | "newest" | "oldest";

const sorters: Record<Sort, (a: Album, b: Album) => number> = {
  recent: (a, b) => b.updatedAt.localeCompare(a.updatedAt),
  name: (a, b) => a.albumName.localeCompare(b.albumName, undefined, { sensitivity: "base" }),
  newest: (a, b) => (b.endDate ?? "").localeCompare(a.endDate ?? ""),
  oldest: (a, b) => (a.startDate ?? "￿").localeCompare(b.startDate ?? "￿"),
};

/** an album's cover, name and dates. `showOwner` names the owner, like gallery's sharing page. */
export function AlbumCard(props: {
  album: Album;
  showOwner?: boolean;
  /** opens the album's actions at a point on screen, from its button or a right click. */
  onMenu?: (album: Album, x: number, y: number) => void;
}) {
  return (
    <div
      class="group relative"
      onContextMenu={(event) => {
        if (!props.onMenu) return;
        event.preventDefault();
        props.onMenu(props.album, event.clientX, event.clientY);
      }}
    >
      <AlbumLink album={props.album} showOwner={props.showOwner} menu={!!props.onMenu} />
      <Show when={props.onMenu}>
        {(open) => (
          <button
            class="absolute right-2 top-2 grid size-8 place-items-center rounded-full bg-black/45 text-white opacity-0 backdrop-blur-md transition hover:bg-black/60 focus-visible:opacity-100 group-hover:opacity-100 [@media(hover:none)]:opacity-100"
            aria-label="Album options"
            onClick={(event) => {
              const rect = event.currentTarget.getBoundingClientRect();
              open()(props.album, rect.right, rect.bottom + 6);
            }}
          >
            <IconDots class="size-4.5" />
          </button>
        )}
      </Show>
    </div>
  );
}

function AlbumLink(props: { album: Album; showOwner?: boolean; menu: boolean }) {
  const owner = () => props.album.albumUsers.find((member) => member.role === "owner")?.user.name;
  return (
    <a class="flex flex-col gap-2.5" href={`/albums/${props.album.id}`}>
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
          <span
            class={[
              "tile-badge right-2.5 top-2.5 px-1.5 py-1 transition",
              props.menu && "group-hover:opacity-0 [@media(hover:none)]:opacity-0",
            ]}
          >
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

// whole rows at two to five columns.
const CHUNK = 60;

/**
 * gallery's `LazyChunks`: a chunk of cards mounts once it nears the screen and keeps its estimated
 * height until then, so thousands of albums open at once.
 */
function AlbumChunk(props: {
  albums: Album[];
  eager: boolean;
  height: number;
  onHeight?: (height: number) => void;
  onMenu: (album: Album, x: number, y: number) => void;
}) {
  const [shown, setShown] = createSignal(untrack(() => props.eager));
  let element!: HTMLDivElement;
  onSettled(() => {
    const observers: { disconnect: () => void }[] = [];
    if (!shown()) {
      const near = new IntersectionObserver(
        (entries) => {
          if (!entries.some((entry) => entry.isIntersecting)) return;
          setShown(true);
          near.disconnect();
        },
        { rootMargin: "100% 0px" },
      );
      near.observe(element);
      observers.push(near);
    }
    if (props.onHeight) {
      const size = new ResizeObserver(() => shown() && props.onHeight?.(element.offsetHeight));
      size.observe(element);
      observers.push(size);
    }
    return () => observers.forEach((observer) => observer.disconnect());
  });
  const estimate = () => `${Math.ceil((props.height * props.albums.length) / CHUNK)}px`;
  return (
    <div
      ref={element}
      class="album-chunk"
      style={{ height: shown() ? void 0 : estimate(), "contain-intrinsic-size": `auto ${estimate()}` }}
    >
      <Show when={shown()}>
        <div class="grid grid-cols-2 gap-x-4 gap-y-7 sm:grid-cols-3 lg:grid-cols-4 xl:grid-cols-5">
          <For each={props.albums} keyed={(album) => album.id}>
            {(album) => <AlbumCard album={album()} onMenu={props.onMenu} />}
          </For>
        </div>
      </Show>
    </div>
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

  const chunks = createMemo(() => {
    const all = visible();
    return Array.from({ length: Math.ceil(all.length / CHUNK) }, (_, index) =>
      all.slice(index * CHUNK, (index + 1) * CHUNK),
    );
  });
  const [chunkHeight, setChunkHeight] = createSignal(4000);

  // one menu for every card, gallery's album actions with leave for albums shared with you.
  let menu!: HTMLDivElement;
  const [target, setTarget] = createSignal<Album>();
  const [sharing, setSharing] = createSignal<Album>();
  const [confirming, setConfirming] = createSignal<{ album: Album; leave: boolean }>();
  const owns = (album: Album) => album.albumUsers.some((u) => u.user.id === me()?.id && u.role === "owner");
  const openMenu = (album: Album, x: number, y: number) => {
    setTarget(album);
    menu.showPopover();
    const left = Math.min(x - menu.offsetWidth, window.innerWidth - menu.offsetWidth - 8);
    const top = y + menu.offsetHeight > window.innerHeight - 8 ? y - menu.offsetHeight - 6 : y;
    menu.style.left = `${Math.max(8, left)}px`;
    menu.style.top = `${Math.max(8, top)}px`;
  };
  const act = (action: (album: Album) => unknown) => {
    const album = target();
    menu.hidePopover();
    if (album) action(album);
  };
  const download = async (album: Album) => {
    try {
      const info = await downloadArchive(album.albumName || "album", { albumId: album.id });
      if (!info.archives.length) return toast("Nothing to download");
      const parts = info.archives.length > 1 ? ` in ${info.archives.length} archives` : "";
      toast(`Downloading ${formatBytes(info.totalSize)}${parts}`);
    } catch (error) {
      toast((error as Error).message);
    }
  };
  const drop = async () => {
    const pending = confirming();
    if (!pending) return;
    try {
      if (pending.leave) await albums.removeUser(pending.album.id, "me");
      else await albums.remove(pending.album.id);
      setList((current) => current?.filter((album) => album.id !== pending.album.id));
      setConfirming(void 0);
    } catch (error) {
      toast((error as Error).message);
    }
  };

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
          <div class="grid grid-cols-2 gap-x-4 gap-y-7 sm:grid-cols-3 lg:grid-cols-4 xl:grid-cols-5" aria-busy="true">
            <For each={Array.from({ length: 10 }, (_, index) => index)}>
              {() => (
                <div class="flex flex-col gap-2.5">
                  <span class="skeleton block aspect-square rounded-[22px]" />
                  <span class="skeleton mx-1 block h-4 w-3/4 rounded-full" />
                  <span class="skeleton mx-1 block h-3 w-1/2 rounded-full" />
                </div>
              )}
            </For>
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
          <div class="flex flex-col gap-y-7">
            <For each={chunks()} keyed={false}>
              {(chunk, index) => (
                <AlbumChunk
                  albums={chunk()}
                  eager={index === 0}
                  height={chunkHeight()}
                  onHeight={index === 0 ? (height) => chunk().length === CHUNK && setChunkHeight(height) : void 0}
                  onMenu={openMenu}
                />
              )}
            </For>
          </div>
        </Show>
      </Show>

      <div
        ref={menu}
        id="album-card-menu"
        popover="auto"
        class="surface w-56 border border-hairline p-2 text-ink shadow-xl shadow-black/10 dark:(border-hairline-dark text-snow shadow-black/60)"
      >
        <Show when={target()}>
          {(album) => (
            <>
              <button class="menu-item" onClick={() => act(setSharing)}>
                <IconShare class="size-4.5 muted" />
                Share
              </button>
              <Show when={album().assetCount > 0}>
                <button class="menu-item" onClick={() => act((album) => void download(album))}>
                  <IconDownload class="size-4.5 muted" />
                  Download
                </button>
              </Show>
              <Show
                when={owns(album())}
                fallback={
                  <button
                    class="menu-item text-danger dark:text-danger-dark"
                    onClick={() => act((album) => setConfirming({ album, leave: true }))}
                  >
                    <IconLeave class="size-4.5" />
                    Leave album
                  </button>
                }
              >
                <button
                  class="menu-item text-danger dark:text-danger-dark"
                  onClick={() => act((album) => setConfirming({ album, leave: false }))}
                >
                  <IconTrash class="size-4.5" />
                  Delete album
                </button>
              </Show>
            </>
          )}
        </Show>
      </div>

      <Show when={sharing()}>
        {(album) => (
          <ShareDialog
            album={album()}
            userId={me()?.id ?? ""}
            open
            onClose={() => setSharing(void 0)}
            onChange={() =>
              void albums.get(album().id).then((fresh) => {
                setList((current) => current?.map((item) => (item.id === fresh.id ? fresh : item)));
                setSharing(fresh);
              })
            }
          />
        )}
      </Show>

      <ConfirmDialog
        open={!!confirming()}
        title={confirming()?.leave ? "Leave album" : "Delete album"}
        confirm={confirming()?.leave ? "Leave" : "Delete"}
        danger
        onConfirm={drop}
        onClose={() => setConfirming(void 0)}
      >
        {confirming()?.leave
          ? `Leave "${confirming()?.album.albumName || "Untitled"}"? You will lose access to it.`
          : `Delete "${confirming()?.album.albumName || "Untitled"}"? The photos stay in your library.`}
      </ConfirmDialog>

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
