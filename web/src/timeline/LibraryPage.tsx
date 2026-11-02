import { Title } from "@solidjs/meta";
import { useLocation, useNavigate, useParams } from "@solidjs/router";
import type { JSX } from "@solidjs/web";
import { createEffect, createMemo, createSignal, For, Match, onSettled, Show, Switch, untrack } from "solid-js";
import IconDownload from "~icons/tabler/download";
import IconAlbum from "~icons/tabler/library-photo";
import IconLink from "~icons/tabler/link";
import IconLock from "~icons/tabler/lock";
import IconLockOpen from "~icons/tabler/lock-open";
import IconRestore from "~icons/tabler/restore";
import IconStack from "~icons/tabler/stack-2";
import IconLocation from "~icons/tabler/map-pin";
import IconUnstack from "~icons/tabler/stack-pop";
import IconTrash from "~icons/tabler/trash";
import IconTrashX from "~icons/tabler/trash-x";
import IconX from "~icons/tabler/x";

import AlbumPicker from "../albums/AlbumPicker";
import { albums, type Album } from "../albums/api";
import ConfirmDialog from "../components/ConfirmDialog";
import SelectionBar from "../components/SelectionBar";
import { toast } from "../components/Toast";
import { downloadArchive, formatBytes, sharedLinks } from "../sharing/api";
import LinkDialog from "../sharing/LinkDialog";
import MoveDialog, { type Move } from "../locked/MoveDialog";
import LocationPicker, { type Point } from "../map/LocationPicker";
import { api, type User } from "../api";
import { readGalleryParams, timelineFilters, writeGalleryParams } from "../search/gallery-params";
import { resolveNames } from "../search/names";
import { chips, searchUrl } from "../search/terms";
import { getFeatures, getMe } from "../queries";
import { assetCount as plural, deletePrompt } from "../trash";
import type { TimelineOptions } from "./api";
import { createSelection } from "./selection";
import Timeline from "./Timeline";
import { createViewerRoute } from "../viewer/route";
import { assets, stacks } from "../viewer/api";
import Viewer, { type Change } from "../viewer/Viewer";

type LibraryPageProps = {
  title: string;
  /** where the page lives, its viewer opens at `<base>/photos/<id>`. */
  base: string;
  options: (userId: string) => TimelineOptions;
  heading?: (total: () => number | undefined) => JSX.Element;
  empty?: JSX.Element;
  byAdded?: boolean;
  /** whether the page loses a photo after a viewer change, photos drops archived and trashed ones. */
  leaves?: (change: Change) => boolean;
  /**
   * `locked`: photos move out of the folder and are deleted for good, they cannot be shared or put in
   * albums. `trash`: photos are restored or deleted for good.
   */
  mode?: "locked" | "trash";
  /** offers stack and un-stack, like gallery's photos and recently added pages. */
  stacking?: boolean;
  /** offers change location, gallery's pages that edit metadata. */
  locating?: boolean;
  /** reads gallery's filter params, `?city=` and friends, `?sort=` and `?q=`, like its photos page. */
  filterable?: boolean;
};

/** the owner's timeline with selection actions and the viewer, photos and recently added. */
export default function LibraryPage(props: LibraryPageProps) {
  const navigate = useNavigate();
  const params = useParams<{ assetId?: string }>();
  const location = useLocation();
  const viewer = createViewerRoute(() => props.base);
  const user = createMemo(() => getMe());
  const features = createMemo(() => getFeatures());
  const picked = createSelection();
  const [picking, setPicking] = createSignal(false);
  const [sharing, setSharing] = createSignal<string[]>();
  const [moving, setMoving] = createSignal<Move>();
  const [deleting, setDeleting] = createSignal<string[]>();
  const flash = (message: string) => toast(message);

  const download = async () => {
    try {
      const info = await downloadArchive("photos", { assetIds: picked.ids() });
      const parts = info.archives.length > 1 ? ` in ${info.archives.length} archives` : "";
      flash(`Downloading ${formatBytes(info.totalSize)}${parts}`);
      picked.clear();
    } catch (error) {
      flash((error as Error).message);
    }
  };

  const addTo = async (album: Album) => {
    setPicking(false);
    const results = await albums.addAssets(album.id, picked.ids());
    const added = results.filter((r) => r.success).length;
    picked.clear();
    flash(
      added ? `Added ${added} to ${album.albumName || "the album"}` : `Already in ${album.albumName || "the album"}`,
    );
  };

  const gone = (ids: string[]) => {
    picked.clear();
    viewer.props.onRemoved?.(ids);
  };

  const remove = async () => {
    const ids = deleting() ?? [];
    try {
      await assets.remove(ids);
      toast(`Permanently deleted ${plural(ids.length)}`);
      setDeleting(undefined);
      gone(ids);
    } catch (error) {
      flash((error as Error).message);
    }
  };

  // gallery's delete action: to the trash with an undo, or for good once confirmed when the trash is off.
  const trash = async () => {
    const ids = picked.ids();
    if (!features().trash) return setDeleting(ids);
    try {
      await assets.trash(ids);
      gone(ids);
      toast(`Trashed ${plural(ids.length)}`, 5000, {
        label: "Undo",
        run: () => void assets.restore(ids).catch((error) => flash((error as Error).message)),
      });
    } catch (error) {
      flash((error as Error).message);
    }
  };

  const restore = async () => {
    const ids = picked.ids();
    try {
      const { count } = await assets.restore(ids);
      toast(`Restored ${plural(count)}`);
      gone(ids);
    } catch (error) {
      flash((error as Error).message);
    }
  };

  // gallery's stack action: the first selected photo becomes the primary, stacks it joins are merged.
  const stack = async () => {
    const selected = picked.assets();
    if (selected.length < 2) return;
    try {
      const created = await stacks.create(selected.map((asset) => asset.id));
      picked.clear();
      viewer.refresh();
      toast(`Stacked ${plural(created.assets.length)}`, 5000, {
        label: "View stack",
        run: () => viewer.open({ id: created.primaryAssetId }),
      });
    } catch (error) {
      flash(`Failed to stack assets: ${(error as Error).message}`);
    }
  };

  const unstackable = () => {
    const selected = picked.assets();
    return selected.length === 1 && selected[0].stackId ? selected[0].stackId : undefined;
  };

  const unstack = async () => {
    const id = unstackable();
    if (!id) return;
    try {
      const found = await stacks.get(id);
      await stacks.remove([id]);
      picked.clear();
      viewer.refresh();
      toast(`Un-stacked ${plural(found.assets.length)}`);
    } catch (error) {
      flash(`Failed to un-stack assets: ${(error as Error).message}`);
    }
  };

  // `toggleFavoriteSelected`: the owned photos all become favorites unless they already all are.
  const favorite = async () => {
    const me = user()?.id;
    const owned = picked.assets().filter((asset) => !asset.ownerId || asset.ownerId === me);
    const isFavorite = owned.some((asset) => !asset.isFavorite);
    const ids = owned.filter((asset) => asset.isFavorite !== isFavorite).map((asset) => asset.id);
    try {
      if (ids.length) await api<void>("PUT", "/assets", { ids, isFavorite });
      flash(`${isFavorite ? "Added" : "Removed"} ${plural(ids.length)} ${isFavorite ? "to" : "from"} favorites`);
      picked.clear();
      viewer.refresh();
    } catch (error) {
      flash(`Unable to ${isFavorite ? "add to" : "remove from"} favorites: ${(error as Error).message}`);
    }
  };

  // gallery's timeline shortcuts: `s` stacks the selection, `f` favorites it.
  onSettled(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.ctrlKey || event.metaKey || event.altKey || event.shiftKey) return;
      const target = event.target as HTMLElement | null;
      if (target?.closest("input, textarea, [contenteditable], dialog[open]") || params.assetId) return;
      if (event.key === "s" && props.stacking && picked.count() >= 2) void stack();
      else if (event.key === "f" && props.mode !== "trash" && picked.count()) void favorite();
      else return;
      event.preventDefault();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  const [locating, setLocating] = createSignal(false);
  // `ChangeLocationAction`: only the owner's photos change, others are left with a warning.
  const locate = async ({ lat, lon }: Point) => {
    setLocating(false);
    const me = user()?.id;
    const selected = picked.assets();
    const owned = selected.filter((asset) => !asset.ownerId || asset.ownerId === me).map((asset) => asset.id);
    if (owned.length < selected.length)
      flash(`Can't change the metadata of ${plural(selected.length - owned.length)} you don't own`);
    try {
      await api<void>("PUT", "/assets", { ids: owned, latitude: lat, longitude: lon });
      flash("Location updated");
      picked.clear();
      viewer.refresh();
    } catch (error) {
      flash(`Unable to update the location: ${(error as Error).message}`);
    }
  };

  // gallery's filter params. a smart search `q` is its search results, which is imora's search page.
  const linked = createMemo(() =>
    props.filterable ? readGalleryParams(new URLSearchParams(location.search)) : { terms: {} },
  );
  createEffect(
    () => linked().query,
    (query) => {
      if (query) navigate(searchUrl({ ...untrack(linked).terms, query }), { replace: true });
    },
  );
  // the timeline is built again when the filters change, not when `at` or the viewer does.
  const timelineKey = createMemo(() => JSON.stringify(timelineFilters(props.options(user()?.id ?? ""), linked())));
  const [names, setNames] = createSignal<Record<string, string>>({});
  createEffect(
    () => linked(),
    (current) => {
      resolveNames(current.terms).then((resolved) => {
        const owner = current.ownerId;
        if (!owner) return setNames(resolved);
        api<User>("GET", `/users/${owner}`).then(
          (found) => setNames({ ...resolved, [owner]: found.name }),
          () => setNames(resolved),
        );
      });
    },
  );
  const active = createMemo(() => {
    const current = linked();
    const list = chips(current.terms, names()).map((chip) => ({
      key: chip.key,
      label: chip.label,
      without: () => ({ ...current, terms: chip.remove(current.terms) }),
    }));
    if (current.ownerId)
      list.push({
        key: "owner",
        label: `Owner: ${names()[current.ownerId] ?? "someone"}`,
        without: () => ({ ...current, ownerId: undefined }),
      });
    if (current.sort === "asc")
      list.push({ key: "sort", label: "Oldest first", without: () => ({ ...current, sort: undefined }) });
    return list;
  });
  const refilter = (next: ReturnType<typeof linked>) => {
    const search = writeGalleryParams(next).toString();
    navigate(`${location.pathname}${search ? `?${search}` : ""}`, { replace: true });
  };
  const filterBar = () => (
    <Show when={active().length}>
      <div class="flex flex-wrap items-center gap-1.5 px-3 pb-1 pt-4 sm:px-7">
        <For each={active()} keyed={(chip) => chip.key}>
          {(chip) => (
            <span class="inline-flex items-center gap-1 rounded-full bg-amethyst/12 py-0.5 pl-3 pr-1 text-[13px] font-medium text-grape dark:(bg-wisteria/15 text-wisteria)">
              {chip().label}
              <button
                class="grid size-5 place-items-center rounded-full transition hover:bg-amethyst/20"
                aria-label={`Remove ${chip().label}`}
                onClick={() => refilter(chip().without())}
              >
                <IconX class="size-3.5" />
              </button>
            </span>
          )}
        </For>
        <button class="btn-quiet h-7 px-2.5 text-[13px]" onClick={() => refilter({ terms: {} })}>
          Clear all
        </button>
      </div>
    </Show>
  );

  const createWith = async (name: string) => {
    setPicking(false);
    const album = await albums.create(name, picked.ids());
    picked.clear();
    navigate(`/albums/${album.id}`);
  };

  return (
    <>
      <Title>{props.title} · Imora</Title>
      <Show when={user()}>
        {(user) => (
          <>
            <div class="stage">
              <Show when={timelineKey()} keyed>
                {(key) => (
                  <Timeline
                    selection={picked.selection}
                    onOpen={viewer.open}
                    controller={viewer.bind}
                    header={filterBar()}
                    heading={props.heading}
                    empty={
                      active().length ? (
                        <p class="p-10 text-center muted">No photos match these filters.</p>
                      ) : (
                        props.empty
                      )
                    }
                    options={JSON.parse(key)}
                  />
                )}
              </Show>
            </div>
            <SelectionBar count={picked.count()} onClear={picked.clear}>
              <Switch
                fallback={
                  <>
                    <button class="btn-quiet" onClick={() => setPicking(true)}>
                      <IconAlbum class="size-4.5" />
                      <span class="hidden sm:inline">Add to album</span>
                    </button>
                    <button class="btn-quiet" onClick={() => setSharing(picked.ids())}>
                      <IconLink class="size-4.5" />
                      <span class="hidden sm:inline">Share</span>
                    </button>
                    <button class="btn-quiet" onClick={download}>
                      <IconDownload class="size-4.5" />
                      <span class="hidden sm:inline">Download</span>
                    </button>
                    <Show when={props.stacking && picked.count() >= 2}>
                      <button class="btn-quiet" onClick={stack} title="Stack (s)">
                        <IconStack class="size-4.5" />
                        <span class="hidden sm:inline">Stack</span>
                      </button>
                    </Show>
                    <Show when={props.locating}>
                      <button class="btn-quiet" onClick={() => setLocating(true)}>
                        <IconLocation class="size-4.5" />
                        <span class="hidden sm:inline">Location</span>
                      </button>
                    </Show>
                    <Show when={props.stacking && unstackable()}>
                      <button class="btn-quiet" onClick={unstack}>
                        <IconUnstack class="size-4.5" />
                        <span class="hidden sm:inline">Un-stack</span>
                      </button>
                    </Show>
                    <button class="btn-quiet" onClick={() => setMoving({ ids: picked.ids(), unlock: false })}>
                      <IconLock class="size-4.5" />
                      <span class="hidden sm:inline">Lock</span>
                    </button>
                    <button class="btn-danger" onClick={trash}>
                      <IconTrash class="size-4.5" />
                      <span class="hidden sm:inline">Delete</span>
                    </button>
                  </>
                }
              >
                <Match when={props.mode === "locked"}>
                  <button class="btn-quiet" onClick={() => setMoving({ ids: picked.ids(), unlock: true })}>
                    <IconLockOpen class="size-4.5" />
                    <span class="hidden sm:inline">Move out</span>
                  </button>
                  <button class="btn-quiet" onClick={download}>
                    <IconDownload class="size-4.5" />
                    <span class="hidden sm:inline">Download</span>
                  </button>
                  <button class="btn-quiet" onClick={() => setLocating(true)}>
                    <IconLocation class="size-4.5" />
                    <span class="hidden sm:inline">Location</span>
                  </button>
                  <button class="btn-danger" onClick={() => setDeleting(picked.ids())}>
                    <IconTrashX class="size-4.5" />
                    <span class="hidden sm:inline">Delete</span>
                  </button>
                </Match>
                <Match when={props.mode === "trash"}>
                  <button class="btn-quiet" onClick={restore}>
                    <IconRestore class="size-4.5" />
                    <span class="hidden sm:inline">Restore</span>
                  </button>
                  <button class="btn-danger" onClick={() => setDeleting(picked.ids())}>
                    <IconTrashX class="size-4.5" />
                    <span class="hidden sm:inline">Delete permanently</span>
                  </button>
                </Match>
              </Switch>
            </SelectionBar>
            <MoveDialog move={moving()} onClose={() => setMoving(undefined)} onMoved={(move) => gone(move.ids)} />
            <LocationPicker
              open={locating()}
              onClose={() => setLocating(false)}
              onPick={(point) => void locate(point)}
            />
            <ConfirmDialog
              open={!!deleting()}
              title="Permanently delete"
              confirm="Delete"
              danger
              onConfirm={remove}
              onClose={() => setDeleting(undefined)}
            >
              {deletePrompt(deleting()?.length ?? 0)}
            </ConfirmDialog>
            <LinkDialog
              open={!!sharing()}
              title={`Share ${sharing()?.length ?? 0} ${sharing()?.length === 1 ? "photo" : "photos"}`}
              onClose={() => setSharing(undefined)}
              onSave={async (options) => {
                const link = await sharedLinks.createForAssets(sharing() ?? [], options);
                picked.clear();
                return link;
              }}
            />
            <Show when={params.assetId}>
              {(id) => (
                <Viewer
                  id={id()}
                  me={user()}
                  {...viewer.props}
                  byAdded={props.byAdded}
                  // archived and trashed photos leave the timeline, unarchived ones already were not in it.
                  leaves={props.leaves ?? ((change) => change !== "unarchive")}
                />
              )}
            </Show>
            <AlbumPicker
              userId={user().id}
              open={picking()}
              onClose={() => setPicking(false)}
              onPick={addTo}
              onCreate={createWith}
            />
          </>
        )}
      </Show>
    </>
  );
}
