import { Title } from "@solidjs/meta";
import { useNavigate, useParams } from "@solidjs/router";
import type { JSX } from "@solidjs/web";
import { createMemo, createSignal, Match, Show, Switch } from "solid-js";
import IconDownload from "~icons/tabler/download";
import IconAlbum from "~icons/tabler/library-photo";
import IconLink from "~icons/tabler/link";
import IconLock from "~icons/tabler/lock";
import IconLockOpen from "~icons/tabler/lock-open";
import IconRestore from "~icons/tabler/restore";
import IconTrash from "~icons/tabler/trash";
import IconTrashX from "~icons/tabler/trash-x";

import AlbumPicker from "../albums/AlbumPicker";
import { albums, type Album } from "../albums/api";
import ConfirmDialog from "../components/ConfirmDialog";
import SelectionBar from "../components/SelectionBar";
import { toast } from "../components/Toast";
import { downloadArchive, formatBytes, sharedLinks } from "../sharing/api";
import LinkDialog from "../sharing/LinkDialog";
import MoveDialog, { type Move } from "../locked/MoveDialog";
import { getFeatures, getMe } from "../queries";
import { assetCount as plural, deletePrompt } from "../trash";
import type { TimelineOptions } from "./api";
import { createSelection } from "./selection";
import Timeline from "./Timeline";
import { createViewerRoute } from "../viewer/route";
import { assets } from "../viewer/api";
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
};

/** the owner's timeline with selection actions and the viewer, photos and recently added. */
export default function LibraryPage(props: LibraryPageProps) {
  const navigate = useNavigate();
  const params = useParams<{ assetId?: string }>();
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
              <Timeline
                selection={picked.selection}
                onOpen={viewer.open}
                controller={viewer.bind}
                heading={props.heading}
                empty={props.empty}
                options={props.options(user().id)}
              />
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
