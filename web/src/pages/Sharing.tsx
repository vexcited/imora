// gallery's sharing page: the albums shared with you or by you. its partner cards are not planned.

import { Title } from "@solidjs/meta";
import { useNavigate } from "@solidjs/router";
import { createSignal, For, onSettled, Show } from "solid-js";
import IconLink from "~icons/tabler/link";
import IconPlus from "~icons/tabler/plus";
import IconUsers from "~icons/tabler/users";

import { albums, type Album } from "../albums/api";
import Alert from "../components/Alert";
import Spinner from "../components/Spinner";
import { AlbumCard } from "./Albums";

// gallery's sharing settings: most recent photo first.
const byRecentPhoto = (a: Album, b: Album) => (b.endDate ?? "").localeCompare(a.endDate ?? "");

export default function Sharing() {
  const navigate = useNavigate();
  const [list, setList] = createSignal<Album[]>();
  const [error, setError] = createSignal<string>();

  onSettled(() => {
    albums
      .list({ isShared: true })
      .then((found) => setList(found.toSorted(byRecentPhoto)))
      .catch((failure: Error) => setError(failure.message));
  });

  // gallery's create action makes an untitled album and opens it.
  const create = async () => {
    try {
      const album = await albums.create("");
      navigate(`/albums/${album.id}`);
    } catch (failure) {
      setError((failure as Error).message);
    }
  };

  return (
    <div class="mx-auto flex max-w-6xl flex-col gap-7">
      <Title>Sharing · Imora</Title>
      <div class="flex flex-wrap items-end justify-between gap-4 px-1">
        <h1 class="display text-4xl">Sharing</h1>
        <div class="flex flex-wrap gap-2">
          <a class="btn-secondary py-2.5" href="/shared-links">
            <IconLink class="size-4.5" />
            Shared links
          </a>
          <button class="btn-primary py-2.5" onClick={() => void create()}>
            <IconPlus class="size-4.5" />
            New album
          </button>
        </div>
      </div>

      <Show when={error()}>
        <Alert message={error()!} />
      </Show>

      <section class="flex flex-col gap-4">
        <h2 class="px-1 text-[15px] font-semibold">Albums</h2>
        <Show when={list()} fallback={<Spinner />}>
          <Show
            when={list()!.length}
            fallback={
              <div class="flex flex-col items-center gap-3 py-16 text-center muted">
                <IconUsers class="size-12" />
                <p class="max-w-sm text-[15px]">
                  Create an album to share photos and videos with people in your network
                </p>
              </div>
            }
          >
            <div class="grid grid-cols-2 gap-x-4 gap-y-6 sm:grid-cols-3 lg:grid-cols-4 xl:grid-cols-5">
              <For each={list()!} keyed={(album) => album.id}>
                {(album) => <AlbumCard album={album()} showOwner />}
              </For>
            </div>
          </Show>
        </Show>
      </section>
    </div>
  );
}
