// gallery's large files utility: the biggest photos and videos first, to see what takes the space.

import { Title } from "@solidjs/meta";
import { useNavigate, useParams } from "@solidjs/router";
import { createMemo, createSignal, For, onSettled, Show } from "solid-js";

import { api } from "../api";
import Spinner from "../components/Spinner";
import { toast } from "../components/Toast";
import { getMe } from "../queries";
import { formatBytes } from "../sharing/api";
import { type Asset, mediaUrl } from "../viewer/api";
import Viewer from "../viewer/Viewer";

export default function LargeFiles() {
  const navigate = useNavigate();
  const params = useParams<{ assetId?: string }>();
  const user = createMemo(() => getMe());
  const [assets, setAssets] = createSignal<Asset[]>();

  onSettled(() => {
    api<Asset[]>("POST", "/search/large-assets?minFileSize=0").then(setAssets, (error: Error) => {
      setAssets([]);
      toast(error.message);
    });
  });

  const neighbor = async (id: string, step: 1 | -1) => {
    const list = assets() ?? [];
    const at = list.findIndex((asset) => asset.id === id);
    return at < 0 ? undefined : list[at + step];
  };

  return (
    <>
      <Title>Large Files · Imora</Title>
      <div class="px-4 py-6 sm:px-8">
        <h1 class="display mb-6 text-2xl">Large Files</h1>
        <Show when={assets()} fallback={<Spinner />}>
          <div class="grid grid-cols-[repeat(auto-fill,minmax(14rem,1fr))] gap-4">
            <For each={assets()!} keyed={(asset) => asset.id}>
              {(asset) => (
                <div
                  class="overflow-hidden rounded-xl bg-black/5 pb-2 dark:bg-white/6"
                  title={asset().originalFileName}
                >
                  <button
                    class="block aspect-square w-full cursor-pointer"
                    onClick={() => navigate(`/utilities/large-files/photos/${asset().id}`)}
                  >
                    <img
                      src={mediaUrl(asset().id, "thumbnail", undefined, asset().thumbhash)}
                      alt={asset().originalFileName ?? ""}
                      class="size-full object-cover"
                      draggable={false}
                    />
                  </button>
                  <p class="truncate px-4 pt-3 text-center text-sm">{asset().originalFileName}</p>
                  <p class="py-2 text-center text-xl font-semibold text-grape dark:text-wisteria">
                    {asset().exifInfo?.fileSizeInByte ? formatBytes(asset().exifInfo!.fileSizeInByte!) : "Invalid Data"}
                  </p>
                </div>
              )}
            </For>
          </div>
        </Show>
      </div>
      <Show when={params.assetId && user()}>
        <Viewer
          id={params.assetId!}
          me={user()!}
          neighbor={neighbor}
          onNavigate={(id) => navigate(`/utilities/large-files/photos/${id}`, { replace: true })}
          onClose={() => navigate("/utilities/large-files", { replace: true })}
          leaves={(change) => change === "trash" || change === "delete" || change === "lock"}
          onRemoved={(ids) => setAssets((list) => list?.filter((asset) => !ids.includes(asset.id)))}
        />
      </Show>
    </>
  );
}
