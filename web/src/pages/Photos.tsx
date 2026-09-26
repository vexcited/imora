import { Title } from "@solidjs/meta";
import { useNavigate, useParams } from "@solidjs/router";
import { createMemo, createSignal, Show } from "solid-js";
import IconDownload from "~icons/tabler/download";
import IconAlbum from "~icons/tabler/library-photo";
import IconLink from "~icons/tabler/link";

import AlbumPicker from "../albums/AlbumPicker";
import { albums, type Album } from "../albums/api";
import SelectionBar from "../components/SelectionBar";
import { toast } from "../components/Toast";
import { downloadArchive, formatBytes, sharedLinks } from "../sharing/api";
import LinkDialog from "../sharing/LinkDialog";
import { getMe } from "../queries";
import { createSelection } from "../timeline/selection";
import Timeline from "../timeline/Timeline";
import { createViewerRoute } from "../viewer/route";
import Viewer from "../viewer/Viewer";

export default function Photos() {
  const navigate = useNavigate();
  const params = useParams<{ assetId?: string }>();
  const viewer = createViewerRoute(() => "/photos");
  const user = createMemo(() => getMe());
  const picked = createSelection();
  const [picking, setPicking] = createSignal(false);
  const [sharing, setSharing] = createSignal<string[]>();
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

  const createWith = async (name: string) => {
    setPicking(false);
    const album = await albums.create(name, picked.ids());
    picked.clear();
    navigate(`/albums/${album.id}`);
  };

  // the same options gallery's photos page sends.
  return (
    <>
      <Title>Photos · Imora</Title>
      <Show when={user()}>
        {(user) => (
          <>
            <div class="fixed inset-x-0 bottom-0 top-14">
              <Timeline
                selection={picked.selection}
                onOpen={viewer.open}
                controller={viewer.bind}
                options={{
                  userId: user().id,
                  visibility: "timeline",
                  withStacked: true,
                  withPartners: true,
                  withSharedSpaces: true,
                }}
              />
            </div>
            <SelectionBar count={picked.count()} onClear={picked.clear}>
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
            </SelectionBar>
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
                  // archived and trashed photos leave the timeline, unarchived ones already were not in it.
                  leaves={(change) => change !== "unarchive"}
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
