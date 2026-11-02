import { Title } from "@solidjs/meta";
import { useNavigate, useParams } from "@solidjs/router";
import { createEffect, createMemo, createSignal, For, onSettled, Show, untrack } from "solid-js";
import IconArrowLeft from "~icons/tabler/arrow-left";
import IconSort from "~icons/tabler/arrows-sort";
import IconDots from "~icons/tabler/dots";
import IconDownload from "~icons/tabler/download";
import IconLeave from "~icons/tabler/door-exit";
import IconMessage from "~icons/tabler/message-circle";
import IconPhoto from "~icons/tabler/photo";
import IconPhotoPlus from "~icons/tabler/photo-plus";
import IconShare from "~icons/tabler/share";
import IconTrash from "~icons/tabler/trash";
import IconUpload from "~icons/tabler/upload";

import ActivityPanel from "../albums/ActivityPanel";
import AddPhotos from "../albums/AddPhotos";
import { albums, albumDates, type Album as AlbumData } from "../albums/api";
import ShareDialog from "../albums/ShareDialog";
import Alert from "../components/Alert";
import Avatar from "../components/Avatar";
import SelectionBar from "../components/SelectionBar";
import Spinner from "../components/Spinner";
import { toast } from "../components/Toast";
import { downloadArchive, formatBytes } from "../sharing/api";
import { getMe } from "../queries";
import FavoriteButton from "../timeline/FavoriteButton";
import { createSelection } from "../timeline/selection";
import Timeline from "../timeline/Timeline";
import { albumUploaded, pickFiles, uploadFiles } from "../upload/uploads";
import { createViewerRoute } from "../viewer/route";
import Viewer from "../viewer/Viewer";

function AlbumHeader(props: {
  album: AlbumData;
  canEdit: boolean;
  onRename: (name: string) => void;
  onDescribe: (description: string) => void;
}) {
  let description!: HTMLTextAreaElement;
  const grow = () => {
    description.style.height = "auto";
    description.style.height = `${description.scrollHeight}px`;
  };

  return (
    <div class="flex max-w-4xl flex-col gap-3 px-3 pb-6 pt-8 sm:px-7">
      <a class="btn-quiet -ml-3.5 w-fit pr-12" href="/albums">
        <IconArrowLeft class="size-4" />
        Albums
      </a>
      <input
        class="display w-full bg-transparent text-4xl outline-none placeholder:text-graphite disabled:text-ink dark:disabled:text-snow sm:text-5xl"
        value={props.album.albumName}
        placeholder="Untitled"
        disabled={!props.canEdit}
        aria-label="Album name"
        onKeyDown={(event) => event.key === "Enter" && event.currentTarget.blur()}
        onBlur={(event) =>
          event.currentTarget.value !== props.album.albumName && props.onRename(event.currentTarget.value)
        }
      />
      <p class="text-[15px] muted">
        {albumDates(props.album) ? `${albumDates(props.album)} · ` : ""}
        {props.album.assetCount} {props.album.assetCount === 1 ? "item" : "items"}
      </p>
      <Show when={props.canEdit || props.album.description}>
        <textarea
          ref={(element) => {
            description = element;
            queueMicrotask(grow);
          }}
          class="w-full resize-none overflow-hidden bg-transparent text-[15px] leading-relaxed outline-none placeholder:text-graphite"
          rows={1}
          value={props.album.description}
          placeholder="Add a description"
          disabled={!props.canEdit}
          aria-label="Album description"
          onInput={grow}
          onBlur={(event) =>
            event.currentTarget.value !== props.album.description && props.onDescribe(event.currentTarget.value)
          }
        />
      </Show>
      <Show when={props.album.albumUsers.length > 1}>
        <div class="flex -space-x-2 pt-1">
          <For each={props.album.albumUsers.slice(0, 8)} keyed={(member) => member.user.id}>
            {(member) => (
              <span class="rounded-full ring-2 ring-canvas dark:ring-night" title={member().user.name}>
                <Avatar user={member().user} size={32} />
              </span>
            )}
          </For>
        </div>
      </Show>
    </div>
  );
}

export default function Album() {
  const params = useParams<{ id: string; assetId?: string }>();
  const viewer = createViewerRoute(() => `/albums/${params.id}`);
  const navigate = useNavigate();
  const me = createMemo(() => getMe());
  const [album, setAlbum] = createSignal<AlbumData>();
  const [error, setError] = createSignal<string>();
  const [version, setVersion] = createSignal(0);
  const [sharing, setSharing] = createSignal(false);
  const [adding, setAdding] = createSignal(false);
  const [activity, setActivity] = createSignal(false);
  const picked = createSelection();

  const load = () =>
    albums
      .get(params.id)
      .then(setAlbum)
      .catch((error) => setError(error.message));
  onSettled(() => void load());

  const role = createMemo(() => album()?.albumUsers.find((u) => u.user.id === me()?.id)?.role);
  const isOwner = () => role() === "owner";
  const canEdit = () => role() === "owner" || role() === "editor";

  // the grid is rebuilt after assets change, it caches loaded months.
  const refresh = async () => {
    await load();
    setVersion((v) => v + 1);
  };

  // uploads dropped on this page, or picked from its menu, land in the album. the grid refetches in
  // place, rebuilding it would also rebuild the header and drop a description being typed.
  createEffect(
    () => [albumUploaded(), params.id] as const,
    ([batch, id]) => {
      if (batch?.albumId === id) untrack(() => void load().then(viewer.refresh));
    },
  );
  const upload = async () => {
    closeMenu();
    const files = await pickFiles();
    if (files.length) await uploadFiles(files, { albumId: params.id });
  };

  const run = async (task: () => Promise<unknown>) => {
    setError(undefined);
    try {
      await task();
    } catch (error) {
      setError((error as Error).message);
    }
  };

  const update = (changes: Parameters<typeof albums.update>[1]) =>
    run(async () => {
      await albums.update(params.id, changes);
      await load();
    });

  const removeSelected = () =>
    run(async () => {
      await albums.removeAssets(params.id, picked.ids());
      picked.clear();
      await refresh();
    });

  // gallery's shift+l removes the selection, for the owner or from photos all their own.
  onSettled(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key.toLowerCase() !== "l" || !event.shiftKey || event.ctrlKey || event.metaKey || event.altKey) return;
      const target = event.target as HTMLElement | null;
      if (target?.closest("input, textarea, [contenteditable], dialog[open]") || params.assetId) return;
      const owned = picked.assets().every((asset) => !asset.ownerId || asset.ownerId === me()?.id);
      if (!picked.count() || !(isOwner() || owned)) return;
      event.preventDefault();
      void removeSelected();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  const setCover = () =>
    run(async () => {
      await albums.update(params.id, { albumThumbnailAssetId: picked.ids()[0] });
      picked.clear();
      await load();
    });

  const remove = () =>
    run(async () => {
      if (!confirm(`Delete "${album()?.albumName || "Untitled"}"? The photos stay in your library.`)) return;
      await albums.remove(params.id);
      navigate("/albums", { replace: true });
    });

  const leave = () =>
    run(async () => {
      if (!confirm("Leave this album? You will lose access to it.")) return;
      await albums.removeUser(params.id, "me");
      navigate("/albums", { replace: true });
    });

  const closeMenu = () => document.getElementById("album-menu")?.hidePopover();

  const download = (target: { albumId: string } | { assetIds: string[] }) =>
    run(async () => {
      const info = await downloadArchive(album()?.albumName || "album", target);
      if (!info.archives.length) return toast("Nothing to download");
      const parts = info.archives.length > 1 ? ` in ${info.archives.length} archives` : "";
      toast(`Downloading ${formatBytes(info.totalSize)}${parts}`);
      if ("assetIds" in target) picked.clear();
    });

  return (
    <>
      <Title>{`${album()?.albumName || "Album"} · Imora`}</Title>
      <Show when={error() && !album()}>
        {(message) => (
          <div class="mx-auto max-w-md py-24">
            <Alert message={error()!} />
          </div>
        )}
      </Show>
      <Show
        when={album()}
        fallback={
          <Show when={!error()}>
            <div class="grid h-64 place-items-center">
              <Spinner />
            </div>
          </Show>
        }
      >
        {(album) => (
          <div class="stage">
            <div class="absolute right-4 top-4 z-10 flex items-center gap-1 rounded-full border border-hairline bg-card/90 p-1 shadow-lg shadow-black/5 backdrop-blur-xl dark:(border-hairline-dark bg-panel-raised/90) sm:right-20">
              <Show when={canEdit()}>
                <button class="btn-quiet" onClick={() => setAdding(true)}>
                  <IconPhotoPlus class="size-4.5" />
                  <span class="hidden sm:inline">Add photos</span>
                </button>
              </Show>
              <button class="btn-quiet" onClick={() => setSharing(true)}>
                <IconShare class="size-4.5" />
                <span class="hidden sm:inline">Share</span>
              </button>
              <button
                class={["btn-quiet size-9 px-0", { "bg-amethyst/12": activity() }]}
                aria-label="Activity"
                onClick={() => setActivity((v) => !v)}
              >
                <IconMessage class="size-4.5" />
              </button>
              <button class="btn-quiet size-9 px-0" popovertarget="album-menu" aria-label="More">
                <IconDots class="size-4.5" />
              </button>
              <div
                id="album-menu"
                popover="auto"
                class="surface w-64 border border-hairline p-2 text-ink shadow-xl shadow-black/10 dark:(border-hairline-dark text-snow shadow-black/60)"
              >
                <Show when={canEdit()}>
                  <button class="menu-item" onClick={() => void upload()}>
                    <IconUpload class="size-4.5 muted" />
                    Upload photos
                  </button>
                </Show>
                <Show when={album().assetCount > 0}>
                  <button class="menu-item" onClick={() => (closeMenu(), download({ albumId: album().id }))}>
                    <IconDownload class="size-4.5 muted" />
                    Download album
                  </button>
                </Show>
                <Show when={canEdit()}>
                  <button
                    class="menu-item"
                    onClick={() => {
                      closeMenu();
                      update({ order: album().order === "desc" ? "asc" : "desc" });
                      setVersion((v) => v + 1);
                    }}
                  >
                    <IconSort class="size-4.5 muted" />
                    {album().order === "desc" ? "Show oldest first" : "Show newest first"}
                  </button>
                </Show>
                <Show when={isOwner()}>
                  <button
                    class="menu-item"
                    onClick={() => {
                      closeMenu();
                      update({ isActivityEnabled: !album().isActivityEnabled });
                    }}
                  >
                    <IconMessage class="size-4.5 muted" />
                    {album().isActivityEnabled ? "Turn off comments and likes" : "Turn on comments and likes"}
                  </button>
                  <button class="menu-item text-danger dark:text-danger-dark" onClick={() => (closeMenu(), remove())}>
                    <IconTrash class="size-4.5" />
                    Delete album
                  </button>
                </Show>
                <Show when={!isOwner()}>
                  <button class="menu-item text-danger dark:text-danger-dark" onClick={() => (closeMenu(), leave())}>
                    <IconLeave class="size-4.5" />
                    Leave album
                  </button>
                </Show>
              </div>
            </div>

            <For each={[version()]}>
              {() => (
                <Timeline
                  options={{ albumId: album().id, order: album().order }}
                  selection={picked.selection}
                  onOpen={viewer.open}
                  controller={viewer.bind}
                  header={
                    <>
                      <AlbumHeader
                        album={album()}
                        canEdit={canEdit()}
                        onRename={(albumName) => update({ albumName })}
                        onDescribe={(description) => update({ description })}
                      />
                      <Show when={error()}>
                        {(message) => (
                          <div class="max-w-4xl px-3 pb-4 sm:px-7">
                            <Alert message={message()} />
                          </div>
                        )}
                      </Show>
                    </>
                  }
                  empty={
                    <div class="flex flex-col items-center gap-4 py-16 text-center muted">
                      <IconPhoto class="size-12" />
                      <p class="text-[15px]">This album is empty.</p>
                      <Show when={canEdit()}>
                        <button class="btn-primary py-2.5" onClick={() => setAdding(true)}>
                          <IconPhotoPlus class="size-4.5" />
                          Add photos
                        </button>
                      </Show>
                    </div>
                  }
                />
              )}
            </For>

            <SelectionBar count={picked.count()} onClear={picked.clear}>
              <button class="btn-quiet" onClick={() => download({ assetIds: picked.ids() })}>
                <IconDownload class="size-4.5" />
                <span class="hidden sm:inline">Download</span>
              </button>
              <FavoriteButton
                selected={picked.assets()}
                onDone={() => {
                  picked.clear();
                  viewer.refresh();
                }}
              />
              <Show when={canEdit() && picked.count() === 1}>
                <button class="btn-quiet" onClick={setCover}>
                  <IconPhoto class="size-4.5" />
                  Set as cover
                </button>
              </Show>
              <Show when={canEdit()}>
                <button class="btn-danger py-1.5" onClick={removeSelected} title="Remove from album (shift+l)">
                  <IconTrash class="size-4.5" />
                  Remove
                </button>
              </Show>
            </SelectionBar>

            <Show when={params.assetId}>
              {(id) => (
                <Viewer
                  id={id()}
                  me={me() ?? undefined}
                  {...viewer.props}
                  onRemoved={(ids) => {
                    viewer.props.onRemoved?.(ids);
                    void load();
                  }}
                  // trashed photos leave the album's timeline, archived ones stay in it.
                  leaves={(change) => change === "trash" || change === "lock" || change === "delete"}
                  album={{
                    id: album().id,
                    name: album().albumName,
                    canEdit: canEdit(),
                    isOwner: isOwner(),
                    onCover: () => void load(),
                  }}
                />
              )}
            </Show>
            <ShareDialog
              album={album()}
              userId={me()?.id ?? ""}
              open={sharing()}
              onClose={() => setSharing(false)}
              onChange={load}
            />
            <Show when={activity()}>
              <ActivityPanel
                album={album()}
                userId={me()?.id ?? ""}
                isOwner={isOwner()}
                onClose={() => setActivity(false)}
              />
            </Show>
            <Show when={adding()}>
              <AddPhotos
                albumName={album().albumName}
                userId={me()?.id ?? ""}
                onClose={() => setAdding(false)}
                onAdd={async (ids) => {
                  await albums.addAssets(params.id, ids);
                  setAdding(false);
                  await refresh();
                }}
              />
            </Show>
          </div>
        )}
      </Show>
    </>
  );
}
